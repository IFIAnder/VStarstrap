//! Only loaded by the NSIS wrapper. Never expose install commands in the
//! launcher or reuse its profile, config migration, overlay, or game watcher.
mod engine;
mod registry;
mod shell;

use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::Mutex,
};
use tauri::{ipc::Channel, Manager, State};
use winreg::HKCU;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Options {
    install_path: PathBuf,
    desktop_shortcut: bool,
    start_menu_shortcut: bool,
    register_protocol: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Removal {
    keep_config: bool,
    restore_protocol: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", tag = "mode")]
enum Request {
    Install {
        options: Options,
    },
    Uninstall {
        #[serde(rename = "uninstallOptions")]
        uninstall_options: Removal,
    },
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Defaults {
    options: Options,
    installed: bool,
    uninstall_only: bool,
    version: String,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
struct Progress {
    percent: u8,
    step_index: u8,
    cancellable: bool,
}

#[derive(Default, PartialEq)]
enum Phase {
    #[default]
    Idle,
    Working,
    Cancelling,
    Committing,
}

#[derive(Default)]
struct Job {
    phase: Mutex<Phase>,
    launch: Mutex<Option<PathBuf>>,
    update: Mutex<Option<crate::app_update::UpdateInfo>>,
}

impl Job {
    fn begin(&self) -> Result<(), String> {
        let mut phase = crate::lock(&self.phase);
        if *phase != Phase::Idle {
            return Err("已有任务正在进行".into());
        }
        *phase = Phase::Working;
        *crate::lock(&self.launch) = None;
        Ok(())
    }
    fn cancel(&self) -> bool {
        let mut phase = crate::lock(&self.phase);
        if *phase == Phase::Working {
            *phase = Phase::Cancelling;
        }
        *phase == Phase::Cancelling
    }
    fn check(&self, committing: bool) -> Result<(), String> {
        let mut phase = crate::lock(&self.phase);
        if *phase == Phase::Cancelling {
            return Err("操作已取消".into());
        }
        if committing {
            *phase = Phase::Committing;
        }
        Ok(())
    }
}

struct Setup {
    source: PathBuf,
    original: Option<PathBuf>,
    defaults: Defaults,
    paths: shell::Paths,
    version: String,
}

// Never silently install over a different copy, e.g. from a development build.
pub(super) fn managed_launcher() -> Result<bool, String> {
    let exe = std::env::current_exe().map_err(crate::io_error)?;
    crate::guard_path(&exe)?;
    Ok(registry::installed_path(HKCU)?.is_some_and(|dir| {
        dir.join("vstarstrap.exe")
            .as_os_str()
            .eq_ignore_ascii_case(exe.as_os_str())
    }))
}

impl Setup {
    fn execute(
        &self,
        request: Request,
        job: &Job,
        self_update: bool,
        allow_version_change: bool,
        send: impl Fn(Progress),
    ) -> Result<PathBuf, String> {
        if self.defaults.uninstall_only && matches!(request, Request::Install { .. }) {
            return Err("请使用完整安装包进行安装".into());
        }
        let _lock = self.paths.acquire_lock()?;
        if registry::installed_path(HKCU)? != self.original {
            return Err("安装状态已改变，请重新打开安装程序".into());
        }
        if self_update
            && (self.original.is_none()
                || (!allow_version_change
                    && !crate::app_update::is_newer(&self.version, &registry::installed_version(HKCU)?)))
        {
            return Err("已安装版本发生变化，已跳过更新".into());
        }
        if !crate::activity::running("vstarstrap.exe")?.is_empty() {
            return Err("请先退出正在运行的 VStarstrap，再重试".into());
        }
        let dir = self.apply(HKCU, request, job, send)?;
        shell::notify_associations();
        Ok(dir)
    }
}

#[tauri::command]
fn installer_info(setup: State<'_, Setup>) -> Defaults {
    setup.defaults.clone()
}

#[tauri::command]
async fn installer_execute(
    app: tauri::AppHandle,
    request: Request,
    progress: Channel<Progress>,
) -> Result<PathBuf, String> {
    let job = app.state::<Job>();
    job.begin()?;
    let handle = app.clone();
    let install = matches!(request, Request::Install { .. });
    let result = tauri::async_runtime::spawn_blocking(move || {
        let job = handle.state::<Job>();
        handle.state::<Setup>().execute(request, &job, false, false, |p| {
            let _ = progress.send(p);
        })
    })
    .await
    .unwrap_or_else(|_| Err("安装任务意外中断，请重试".into()));
    if let (true, Ok(dir)) = (install, &result) {
        *crate::lock(&job.launch) = Some(dir.clone());
    }
    *crate::lock(&job.phase) = Phase::Idle;
    result
}

#[tauri::command]
fn installer_cancel(job: State<'_, Job>) -> bool {
    job.cancel()
}

fn launch(dir: &Path) -> Result<(), String> {
    let exe = dir.join("vstarstrap.exe");
    crate::guard_path(&exe)?;
    Command::new(exe)
        .current_dir(dir)
        .spawn()
        .map_err(|e| format!("无法启动 VStarstrap：{e}"))?;
    Ok(())
}

#[tauri::command]
fn installer_launch(job: State<'_, Job>) -> Result<(), String> {
    let mut dir = crate::lock(&job.launch);
    launch(dir.as_deref().ok_or("请先完成安装")?)?;
    *dir = None;
    Ok(())
}

#[tauri::command]
async fn installer_check_update(
    setup: State<'_, Setup>,
    job: State<'_, Job>,
) -> Result<crate::app_update::UpdateInfo, String> {
    let current = setup.version.clone();
    let update =
        tauri::async_runtime::spawn_blocking(move || crate::app_update::check_latest(&current))
            .await
            .map_err(|_| "检查最新版本任务意外中断".to_string())??;
    *crate::lock(&job.update) = Some(update.clone());
    Ok(update)
}

#[tauri::command]
async fn installer_download_latest(
    app: tauri::AppHandle,
    progress: Channel<Progress>,
) -> Result<(), String> {
    let job = app.state::<Job>();
    let update = crate::lock(&job.update)
        .clone()
        .ok_or("请先检查安装包版本")?;
    job.begin()?;
    let handle = app.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let job = handle.state::<Job>();
        let _ = progress.send(Progress {
            percent: 2,
            step_index: 0,
            cancellable: true,
        });
        let exe = update.download(&handle.state::<Setup>().paths.data, |pct| {
            job.check(false)?;
            let percent = 5 + (u16::from(pct) * 88 / 100) as u8;
            let _ = progress.send(Progress {
                percent,
                step_index: 0,
                cancellable: true,
            });
            Ok(())
        })?;
        job.check(true)?;
        let _ = progress.send(Progress {
            percent: 98,
            step_index: 1,
            cancellable: false,
        });
        exe.command()?.spawn().map_err(crate::io_error)?;
        Ok(())
    })
    .await
    .unwrap_or_else(|_| Err("下载新版安装包任务意外中断，请重试".into()));
    *crate::lock(&job.phase) = Phase::Idle;
    if result.is_ok() {
        app.exit(0);
    }
    result
}

pub(super) fn run(mut context: tauri::Context<tauri::Wry>, uninstall_only: bool) {
    let args: Vec<_> = std::env::args_os().skip(2).collect();
    let has = |flag: &str| args.iter().skip(1).any(|s| s == flag);
    let self_update = !uninstall_only && has("--quiet") && has("--self-update");
    let allow_version_change = has("--allow-version-change");
    let setup = (|| -> Result<Setup, String> {
        let source = std::env::current_exe().map_err(crate::io_error)?;
        let paths = shell::Paths::current(&context.config().identifier)?;
        let original = registry::installed_path(HKCU)?;
        let specified = args.first().filter(|p| !p.is_empty()).map(PathBuf::from);
        if uninstall_only && (original.is_none() || specified != original) {
            return Err("卸载程序与已登记的安装路径不一致，请重新打开完整安装包".into());
        }
        let mut options = paths.options(original.as_deref(), HKCU)?;
        if let Some(path) = specified.filter(|_| !self_update) {
            if has("--quiet") || original.is_none() {
                options.install_path = path;
            }
        }
        if !self_update && has("--no-shortcuts") {
            options.desktop_shortcut = false;
            options.start_menu_shortcut = false;
        }
        Ok(Setup {
            source,
            paths,
            version: context.package_info().version.to_string(),
            defaults: Defaults {
                installed: original.is_some(),
                options,
                uninstall_only,
                version: context.package_info().version.to_string(),
            },
            original,
        })
    })();
    if has("--quiet") {
        let result = setup.and_then(|setup| {
            if self_update {
                // The verified launcher package is already the chosen release.
                // Let the old process release its executable; never kill it.
                for _ in 0..100 {
                    if crate::activity::running("vstarstrap.exe")?.is_empty() {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(150));
                }
            } else if !uninstall_only {
                if let Ok(info) = crate::app_update::check_latest(&setup.version) {
                    if let Ok(exe) = info.download(&setup.paths.data, |_| Ok(())) {
                        let mut cmd = exe.command()?;
                        cmd.arg("/S");
                        if has("--no-shortcuts") {
                            cmd.arg("/NS");
                        }
                        if has("--run") {
                            cmd.arg("/R");
                        }
                        if let Some(path) = args.first().filter(|p| !p.is_empty()) {
                            cmd.arg(format!("/D={}", path.to_string_lossy()));
                        }
                        let status = cmd
                            .status()
                            .map_err(|e| format!("无法运行新版安装程序：{e}"))?;
                        std::process::exit(status.code().unwrap_or(1));
                    }
                }
            }
            let request = if uninstall_only {
                Request::Uninstall {
                    uninstall_options: Removal {
                        keep_config: true,
                        restore_protocol: true,
                    },
                }
            } else {
                Request::Install {
                    options: setup.defaults.options.clone(),
                }
            };
            let job = Job::default();
            job.begin()?;
            let dir = setup.execute(request, &job, self_update, allow_version_change, |_| {})?;
            if !uninstall_only && has("--run") {
                launch(&dir)?;
            }
            Ok(())
        });
        if self_update && has("--run") {
            if let Err(error) = &result {
                shell::fatal(error);
            }
        }
        std::process::exit(i32::from(result.is_err()));
    }
    let setup = setup.unwrap_or_else(|error| shell::fatal(&error));
    context.set_default_window_icon(Some(tauri::include_image!("icons/installer.png")));
    let config = context.config_mut();
    config.identifier = "com.vstarstrap.installer".into();
    let window = &mut config.app.windows[0];
    window.label = "installer".into();
    window.title = "VStarstrap. 安装程序".into();
    window.url = tauri::WebviewUrl::App("installer/index.html".into());
    window.width = 950.;
    window.height = 620.;
    window.min_width = Some(720.);
    window.min_height = Some(500.);
    window.transparent = false;
    window.shadow = true;
    window.maximizable = false;
    window.background_color = Some(tauri::window::Color(23, 29, 30, 255));
    window.devtools = Some(cfg!(debug_assertions));
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(setup)
        .manage(Job::default())
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let job = window.state::<Job>();
                if *crate::lock(&job.phase) != Phase::Idle {
                    api.prevent_close();
                    job.cancel();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            installer_info,
            installer_check_update,
            installer_download_latest,
            installer_execute,
            installer_cancel,
            installer_launch
        ])
        .run(context)
        .unwrap_or_else(|e| shell::fatal(&e.to_string()));
}

#[cfg(test)]
mod tests;
