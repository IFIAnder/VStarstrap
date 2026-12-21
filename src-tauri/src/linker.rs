//! RB-Linker is explicitly started by the user, independently of the drawer
//! and game lifetime. Only the main window may invoke these commands.
use rb_linker::{
    config::AppConfig,
    engine::{run_engine, DanmakuRequest},
    models::{LinkerEvent, SharedDashboard},
    vault,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    sync::{Arc, OnceLock},
};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::{
    sync::{broadcast, mpsc, oneshot, Mutex},
    task::JoinHandle,
};

#[derive(Default, Serialize, Deserialize)]
struct Stored {
    config: AppConfig,
    account: String,
}

fn directory(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_local_data_dir()
        .map(|dir| dir.join("rb-linker"))
        .map_err(|_| "无法定位 RB-Linker 配置目录")?;
    crate::guard_path(&dir.join("settings.dat"))?;
    crate::guard_path(&dir.join("bilibili.dat"))?;
    Ok(dir)
}

fn load(dir: &std::path::Path) -> Result<Stored, String> {
    vault::read(&dir.join("settings.dat"))
        .map(Option::unwrap_or_default)
        .map_err(|_| {
            "无法解密 RB-Linker 配置，请使用保存时的 Windows 账户。原配置未被覆盖。".into()
        })
}

/// The launcher's signed-in Roblox session: (cookie value, username, display name).
fn launcher_account(app: &AppHandle) -> Option<(String, String, String)> {
    let session = crate::account::active_account(app)?;
    let raw = session.cookie.trim();
    let cookie = raw.strip_prefix(".ROBLOSECURITY=").unwrap_or(raw).trim();
    if cookie.is_empty() {
        return None;
    }
    Some((cookie.to_string(), session.name, session.display_name))
}

impl Stored {
    fn public(&self, launcher: Option<(String, String, String)>) -> Value {
        let mut data = json!({
            "config": &self.config,
            "hasAccount": launcher.is_some() || !self.account.is_empty(),
            "usingLauncher": launcher.is_some(),
        });
        if let Some((_, name, display_name)) = launcher {
            data["accountName"] = json!(name);
            data["accountDisplayName"] = json!(display_name);
        }
        data
    }

    fn update(&mut self, config: AppConfig, account: Option<String>) -> Result<(), String> {
        config.validate_settings().map_err(|e| e.to_string())?;
        if let Some(raw) = account.filter(|s| !s.trim().is_empty()) {
            let value = raw.trim();
            let value = value.strip_prefix(".ROBLOSECURITY=").unwrap_or(value);
            if value.is_empty()
                || value.len() > 8192
                || value.bytes().any(|b| !b.is_ascii_graphic() || b == b';')
            {
                return Err("Roblox 凭据格式不正确，请勿输入完整的 Cookie 头。".into());
            }
            self.account = value.into();
        }
        self.config = config;
        Ok(())
    }
}

#[derive(Default)]
pub(crate) struct Linker(Mutex<Option<Run>>);

struct Run {
    task: JoinHandle<()>,
    dashboard: SharedDashboard,
    failure: Arc<OnceLock<&'static str>>,
    /// Manual danmaku replies from the in-game reply box.
    control: mpsc::Sender<DanmakuRequest>,
}

impl Run {
    fn running(&self) -> bool {
        self.failure.get().is_none() && !self.task.is_finished()
    }

    async fn status(&self) -> Value {
        let mut status = self.dashboard.status().await;
        let running = self.running();
        status["running"] = json!(running);
        if !running {
            status["hasQr"] = json!(false);
            status["error"] = json!(self
                .failure
                .get()
                .copied()
                .unwrap_or("联动已意外停止，请重新启动。"));
        }
        status
    }
}

fn changed(app: &AppHandle) {
    // Only the main window can pull a QR image. No login data in broadcast events.
    let _ = app.emit_to("main", "rb-linker-status", ());
}

async fn serve(
    app: AppHandle,
    config: AppConfig,
    dashboard: SharedDashboard,
    failure: Arc<OnceLock<&'static str>>,
    control: mpsc::Receiver<DanmakuRequest>,
) {
    let (tx, mut rx) = broadcast::channel::<LinkerEvent>(256);
    let mut changes = dashboard.subscribe();
    let engine = run_engine(Arc::new(config), dashboard.clone(), Some(tx), Some(control));
    tokio::pin!(engine);
    let result = loop {
        tokio::select! {
            result = &mut engine => break result,
            _ = changes.changed() => changed(&app),
            message = rx.recv() => match message {
                Ok(event) => match event {
                    // Live danmaku goes straight to the capture-excluded overlay
                    // window; the launcher page only cares about friend events.
                    LinkerEvent::Danmaku { .. } => {
                        let _ = app.emit_to("danmaku", "vstarstrap:danmaku", &event);
                    }
                    other => {
                        let _ = app.emit_to("main", "rb-linker-event", &other);
                        crate::overlay::linker_event(&app, &other);
                    }
                },
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => break Ok(()),
            }
        }
    };
    // The engine only returns static UI messages, never raw HTTP errors or QR URLs.
    let _ = failure.set(result.err().unwrap_or("联动已停止，请重新启动。"));
    dashboard.set_qr(None);
    crate::overlay::set_linker_active(&app, false);
    changed(&app);
}

#[tauri::command]
pub(crate) async fn rb_linker_get_config(
    app: AppHandle,
    state: State<'_, Linker>,
) -> Result<Value, String> {
    let _guard = state.0.lock().await;
    Ok(load(&directory(&app)?)?.public(launcher_account(&app)))
}

#[tauri::command]
pub(crate) async fn rb_linker_save_config(
    app: AppHandle,
    state: State<'_, Linker>,
    config: AppConfig,
    account: Option<String>,
) -> Result<Value, String> {
    let mut guard = state.0.lock().await;
    if guard.as_ref().is_some_and(Run::running) {
        return Err("请先停止 RB-Linker 再更改配置".into());
    }
    let dir = directory(&app)?;
    let mut saved = load(&dir)?;
    saved.update(config, account)?;
    vault::write(&dir.join("settings.dat"), &saved).map_err(|_| "无法安全保存 RB-Linker 配置")?;
    *guard = None;
    Ok(saved.public(launcher_account(&app)))
}

#[tauri::command]
pub(crate) async fn rb_linker_start(
    app: AppHandle,
    state: State<'_, Linker>,
) -> Result<(), String> {
    let mut guard = state.0.lock().await;
    if guard.as_ref().is_some_and(Run::running) {
        return Ok(());
    }
    let dir = directory(&app)?;
    let Stored {
        mut config,
        account,
    } = load(&dir)?;
    // Prefer the launcher's active account; a cookie saved by an older build
    // remains a fallback so existing setups keep working.
    config.roblox_security_cookie = launcher_account(&app)
        .map(|(cookie, _, _)| cookie)
        .unwrap_or(account);
    if config.roblox_security_cookie.is_empty() {
        return Err("请先在启动器右上角登录 Roblox 账号，再启动 RB-Linker".into());
    }
    config.bili_credential_cache_file = dir.join("bilibili.dat");
    config.validate().map_err(|e| e.to_string())?;
    let dashboard = SharedDashboard::new(64);
    let failure = Arc::new(OnceLock::new());
    let (control, control_rx) = mpsc::channel::<DanmakuRequest>(16);
    let task = tokio::spawn(serve(
        app.clone(),
        config,
        dashboard.clone(),
        failure.clone(),
        control_rx,
    ));
    *guard = Some(Run {
        task,
        dashboard,
        failure,
        control,
    });
    crate::overlay::set_linker_active(&app, true);
    changed(&app);
    Ok(())
}

async fn stop(state: &Linker) {
    let mut guard = state.0.lock().await;
    if let Some(run) = guard.take() {
        run.task.abort();
        let _ = run.task.await;
    }
}

pub(crate) fn shutdown(app: AppHandle) {
    tauri::async_runtime::spawn(async move { stop(&app.state::<Linker>()).await });
}

#[tauri::command]
pub(crate) async fn rb_linker_stop(app: AppHandle, state: State<'_, Linker>) -> Result<(), String> {
    stop(&state).await;
    crate::overlay::set_linker_active(&app, false);
    changed(&app);
    Ok(())
}

/// Send one manual reply typed in the in-game reply box.
#[tauri::command]
pub(crate) async fn danmaku_send(
    state: State<'_, Linker>,
    text: String,
) -> Result<(), String> {
    let text = text.trim().to_string();
    if text.is_empty() || text.chars().count() > 20 || text.chars().any(char::is_control) {
        return Err("请输入 1–20 个字的弹幕".into());
    }
    let guard = state.0.lock().await;
    let Some(run) = guard.as_ref().filter(|run| run.running()) else {
        return Err("RB-Linker 未运行".into());
    };
    let (reply, response) = oneshot::channel();
    run.control
        .send((text, reply))
        .await
        .map_err(|_| "RB-Linker 已停止".to_string())?;
    drop(guard);
    response
        .await
        .map_err(|_| "RB-Linker 已停止".to_string())?
}

#[tauri::command]
pub(crate) async fn rb_linker_status(state: State<'_, Linker>) -> Result<Value, String> {
    let guard = state.0.lock().await;
    let Some(run) = guard.as_ref() else {
        return Ok(json!({"running":false}));
    };
    Ok(run.status().await)
}

#[tauri::command]
pub(crate) async fn rb_linker_qr(state: State<'_, Linker>) -> Result<Option<String>, String> {
    Ok(state
        .0
        .lock()
        .await
        .as_ref()
        .filter(|run| run.running())
        .and_then(|run| run.dashboard.qr()))
}

#[tauri::command]
pub(crate) async fn rb_linker_logout(
    app: AppHandle,
    state: State<'_, Linker>,
) -> Result<(), String> {
    let mut guard = state.0.lock().await;
    if guard.as_ref().is_some_and(Run::running) {
        return Err("请先停止 RB-Linker".into());
    }
    let dir = directory(&app)?;
    let mut saved = load(&dir)?;
    saved.account.clear();
    vault::write(&dir.join("settings.dat"), &saved).map_err(|_| "无法清除 Roblox 凭据")?;
    *guard = None;
    match std::fs::remove_file(dir.join("bilibili.dat")) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err("无法清除 B 站登录缓存".into()),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn startup_failure_reports_only_its_stage_and_clears_the_qr() {
        let dashboard = SharedDashboard::new(8);
        dashboard.set_qr(Some("test-only-qr".into()));
        dashboard.error("private diagnostics".to_owned()).await;
        let run = Run {
            task: tokio::spawn(std::future::pending()),
            dashboard,
            failure: Arc::default(),
            control: mpsc::channel(1).0,
        };
        run.failure.set("未找到直播间，请检查直播间号。").unwrap();
        let status = run.status().await;
        assert_eq!(status["error"], "未找到直播间，请检查直播间号。");
        assert_eq!(status["hasQr"], false);
        assert_eq!(status["running"], false);
        assert!(!status.to_string().contains("test-only-qr"));
        assert!(!status.to_string().contains("private diagnostics"));
        run.task.abort();
    }

    #[tokio::test]
    async fn stop_cancels_the_run_and_releases_the_qr() {
        let state = Linker::default();
        let dashboard = SharedDashboard::new(32);
        let mut updates = dashboard.subscribe();
        dashboard.set_qr(Some("test-only-qr".into()));
        updates.changed().await.unwrap();
        let status = dashboard.status().await;
        assert_eq!(status["hasQr"], true);
        assert!(!status.to_string().contains("test-only-qr"));
        let (sender, receiver) = tokio::sync::oneshot::channel::<()>();
        let task = tokio::spawn(async move {
            let _ = receiver.await;
        });
        *state.0.lock().await = Some(Run {
            task,
            dashboard,
            failure: Arc::default(),
            control: mpsc::channel(1).0,
        });
        stop(&state).await;
        assert!(sender.is_closed());
        assert!(state.0.lock().await.is_none());
        stop(&state).await;
    }

    #[test]
    fn no_secret_in_config_or_status() {
        let mut stored = Stored::default();
        let cfg = AppConfig {
            bili_room_id: 123,
            ..Default::default()
        };
        stored
            .update(cfg.clone(), Some("test-only-credential".into()))
            .unwrap();
        stored.update(cfg.clone(), None).unwrap();
        stored.update(cfg, Some(String::new())).unwrap();
        assert_eq!(stored.account, "test-only-credential");
        assert_eq!(stored.public(None)["hasAccount"], true);
        assert!(!stored.public(None).to_string().contains("test-only-credential"));
        assert!(stored.update(AppConfig::default(), None).is_err());
        assert!(!stored.config.auto_accept);
        #[cfg(windows)]
        {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("settings.dat");
            vault::write(&path, &stored).unwrap();
            assert_eq!(load(dir.path()).unwrap().account, stored.account);
            assert!(
                !String::from_utf8_lossy(&std::fs::read(&path).unwrap()).contains(&stored.account)
            );
        }
    }
}
