mod activity;
mod accelerator;
mod account;
mod app_update;
mod audio_tools;
mod backgrounds;
mod deployment;
mod diagnostics;
mod discord;
mod game_fonts;
mod i18n;
mod image_tools;
#[cfg(windows)]
mod installer;
mod launch_window;
mod linker;
mod notice;
mod overlay;
mod protocol;
mod resources;
mod tray;
use chrono::Utc;
use deployment::{normalize_channel, check_update_internal, Target};
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::fs;
use std::hash::{Hash, Hasher};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{atomic::{AtomicBool, Ordering}, Mutex};
use std::thread;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};

const PLAYER_ALLOWED_FLAGS: &[&str] = &[
    "DFIntCSGLevelOfDetailSwitchingDistance",
    "DFIntCSGLevelOfDetailSwitchingDistanceL12",
    "DFIntCSGLevelOfDetailSwitchingDistanceL23",
    "DFIntCSGLevelOfDetailSwitchingDistanceL34",
    "FFlagHandleAltEnterFullscreenManually",
    "DFFlagTextureQualityOverrideEnabled",
    "DFIntTextureQualityOverride",
    "FIntDebugForceMSAASamples",
    "DFFlagDisableDPIScale",
    "FFlagDebugGraphicsPreferD3D11",
    "FFlagDebugSkyGray",
    "DFFlagDebugPauseVoxelizer",
    "DFIntDebugFRMQualityLevelOverride",
    "FIntFRMMaxGrassDistance",
    "FIntFRMMinGrassDistance",
    "FFlagDebugGraphicsPreferVulkan",
    "FFlagDebugGraphicsPreferOpenGL",
    "FIntGrassMovementReducedMotionFactor",
];

#[derive(Default)]
pub struct RuntimeState {
    launch: Mutex<Phase>,
    update: Mutex<Option<(app_update::UpdateInfo, app_update::VerifiedInstaller)>>,
    config: Mutex<()>,
    watcher: AtomicBool,
    tracking: Mutex<activity::Preferences>,
    files: Mutex<()>,
    audio: Mutex<Vec<audio_tools::AudioItem>>,
    audio_scanning: AtomicBool,
    audio_exporting: AtomicBool,
    audio_cancel: AtomicBool,
    images: Mutex<Vec<image_tools::ImageItem>>,
    image_scanning: AtomicBool,
    image_exporting: AtomicBool,
    image_cancel: AtomicBool,
    account_login: Mutex<Option<account::PendingLogin>>,
}

#[derive(Default, PartialEq, Debug, Clone, Copy)]
enum Phase { #[default] Idle, Preparing, Cancelled, Submitted, Updating, UpdateCancelled, Publishing, Restarting }

impl Phase {
    fn begin(&mut self) -> Result<(),String> {
        if *self!=Self::Idle {return Err("正在启动或更新，请稍后重试".into());}
        *self=Self::Preparing; Ok(())
    }
    fn begin_update(&mut self) -> Result<(), String> {
        if *self != Self::Idle { return Err("正在启动或更新，请稍后重试".into()); }
        *self = Self::Updating;
        Ok(())
    }
    fn publish_update(&mut self) -> Result<(), String> {
        if *self != Self::Updating { return Err("更新已取消".into()); }
        *self = Self::Publishing;
        Ok(())
    }
    fn cancel(&mut self)->Result<(),String> {
        if *self == Self::Updating { *self = Self::UpdateCancelled; return Ok(()); }
        if *self!=Self::Preparing {return Err("已提交或没有等待中的启动任务，不能取消".into());}
        *self=Self::Cancelled; Ok(())
    }
    fn retry(&mut self) -> Result<(), String> {
        if *self != Self::Submitted { return Err("启动流程已取消".into()); }
        *self = Self::Preparing;
        Ok(())
    }
    fn submit(&mut self)->Result<(),String> {
        if *self!=Self::Preparing {return Err("启动流程已取消".into());}
        *self=Self::Submitted; Ok(())
    }
}

fn lock<T>(m:&Mutex<T>)->std::sync::MutexGuard<'_,T>{m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)}
fn io_error(e:std::io::Error)->String{e.to_string()}
fn data_dir(app:&AppHandle)->Result<PathBuf,String>{app.path().app_local_data_dir().map_err(|e|e.to_string())}
fn system_program(name:&str)->Result<PathBuf,String>{
    let dir=PathBuf::from(std::env::var_os("SystemRoot").ok_or("无法定位 Windows 目录")?);
    Ok(dir.join("System32").join(name))
}

fn is_link(meta:&fs::Metadata)->bool{
    #[cfg(windows)] {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))] {meta.file_type().is_symlink()}
}

fn guard_path(path:&Path)->Result<(),String>{
    for part in path.ancestors().filter(|p| !p.as_os_str().is_empty()) {
        match fs::symlink_metadata(part) {
            Ok(meta) if is_link(&meta)=>return Err(format!("拒绝链接或重解析点：{}",part.display())),
            Err(e) if e.kind()!=std::io::ErrorKind::NotFound=>return Err(format!("无法检查 {}：{e}",part.display())),
            _=>{}
        }
    }
    Ok(())
}

fn normal_path(path:&Path)->bool {
    !path.as_os_str().is_empty() && path.components().all(|p| match p {
        std::path::Component::Normal(s)=>s.to_str().is_some_and(|s| {
            let stem=s.split('.').next().unwrap_or("").trim().to_ascii_uppercase();
            !s.contains([':', '\0']) && !s.ends_with([' ','.']) && !matches!(stem.as_str(),"NUL"|"AUX"|"PRN"|"CON")
                && !(stem.len()==4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.as_bytes()[3].is_ascii_digit())
        }),
        _=>false,
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CacheItem {
    pub id: String,
    pub name: String,
    pub path: String,
    pub size_mb: f64,
    pub selected: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModItem {
    pub id: String,
    pub name: String,
    pub desc: String,
    pub files: u64,
    pub size: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentGame {
    pub id: String,
    pub title: String,
    pub region: String,
    pub time: String,
    #[serde(default)]
    pub letter: String,
}

/// One downsampled point of a session's performance series.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PerfPoint {
    /// Seconds since the session began.
    pub t: u32,
    #[serde(default)]
    pub fps: Option<u16>,
    #[serde(default)]
    pub ping: Option<u16>,
}

/// Per-session performance summary derived from FPS / ping samples.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PerfReport {
    #[serde(default)]
    pub avg_fps: Option<u16>,
    #[serde(default)]
    pub min_fps: Option<u16>,
    /// 1% low: average of the slowest 1% frame times, expressed as FPS.
    #[serde(default)]
    pub low_fps: Option<u16>,
    #[serde(default)]
    pub avg_ping: Option<u16>,
    #[serde(default)]
    pub samples: u32,
    #[serde(default)]
    pub series: Vec<PerfPoint>,
}

/// One finished (or replaced) play session, kept in local history.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameHistoryEntry {
    pub id: String,
    pub title: String,
    pub started: String,
    pub duration_secs: u64,
    #[serde(default)]
    pub region: String,
    #[serde(default)]
    pub letter: String,
    /// Universe the place belongs to; lets sub-places fold under their game.
    #[serde(default)]
    pub universe: Option<u64>,
    /// Scene (sub-place) name; empty when this was the universe's start place.
    #[serde(default)]
    pub scene: String,
    #[serde(default)]
    pub is_main: bool,
    /// Session performance report (FPS / ping samples), when measured.
    #[serde(default)]
    pub performance: Option<PerfReport>,
}

/// One scene (place) played inside a game, folded under its parent stat.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneStat {
    pub place: String,
    pub name: String,
    pub total_secs: u64,
    pub sessions: u64,
    pub last_played: String,
    #[serde(default)]
    pub main: bool,
    /// Daily play time for this scene, used by the per-scene trend chart.
    #[serde(default)]
    pub daily: Vec<DayStat>,
}

/// One calendar day of play time, used by the history trend charts.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DayStat {
    /// Local calendar date in `YYYY-MM-DD` form.
    pub date: String,
    #[serde(default)]
    pub secs: u64,
    #[serde(default)]
    pub sessions: u64,
    /// Time spent in the Roblox app outside any experience (home / menus).
    #[serde(default)]
    pub home_secs: u64,
}

/// Aggregated play time per game (universe), derived from finished sessions.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameStat {
    pub id: String,
    pub title: String,
    pub total_secs: u64,
    pub sessions: u64,
    pub last_played: String,
    #[serde(default)]
    pub letter: String,
    /// Time spent in the universe's start place (main scene).
    #[serde(default)]
    pub main_secs: u64,
    /// Every place played in this universe; sub-places are folded in the UI.
    #[serde(default)]
    pub scenes: Vec<SceneStat>,
    /// Daily totals for this game, kept for the trend charts.
    #[serde(default)]
    pub daily: Vec<DayStat>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ActivityEvent {
    active: bool,
    title: String,
    region: String,
    changed: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackendState {
    pub config: Value,
    pub recent_games: Vec<RecentGame>,
    pub game_history: Vec<GameHistoryEntry>,
    pub game_stats: Vec<GameStat>,
    pub play_daily: Vec<DayStat>,
    pub mods: Vec<ModItem>,
    pub cache_items: Vec<CacheItem>,
    pub fast_flags: Value,
    pub capabilities: Value,
    pub player_allowed_flags: Vec<String>,
    pub player_allowlist_updated_at: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchRequest {
    pub mode: String,
    pub config: Value,
    pub game_id: Option<String>,
    pub rejoin_job: Option<String>,
    #[serde(default)]
    pub rematch: bool,
    #[serde(default)]
    pub from_protocol: bool,
    /// Server instance to join with a game_id (used to follow a friend).
    #[serde(default)]
    pub job_id: Option<String>,
    /// Private server access code needed to join a private server instance.
    #[serde(default)]
    pub access_code: Option<String>,
    /// Safe launch: skip FastFlags, resource packs, custom fonts, frame cap and
    /// the overlay/HUD for this run, and start with the default argument.
    #[serde(default)]
    pub safe: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct LaunchProgress {
    visible: bool,
    cancellable: bool,
    pct: u8,
    title: String,
    sub: String,
    log_line: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ToastEvent {
    text: String,
    icon: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct LaunchResult {
    started: bool,
    mode: String,
    settings_path: Option<String>,
    warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdateResult {
    channel: String,
    latest_version: Option<String>,
    local_version: Option<String>,
    update_available: bool,
    checked_at: String,
    message: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FlagValidation {
    pub accepted: Value,
    pub rejected: Vec<String>,
    pub warnings: Vec<String>,
    pub allowed: Vec<String>,
}

#[tauri::command]
async fn load_backend_state(app: AppHandle, legacy_config: Option<Value>) -> Result<BackendState, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state=app.state::<RuntimeState>();
        let config={
            let _guard=lock(&state.config);
            let mut config=read_config(&app)?;
            if !config_path(&app)?.exists() {
                if let Some(mut legacy)=legacy_config.filter(Value::is_object) {
                    // A web preview must not silently opt the user into running local programs.
                    legacy["customApps"]=json!([]);
                    legacy["overlay"]=json!(overlay::Preferences::default());
                    legacy["integrations"]=default_config()["integrations"].clone();
                    config=normalize_config(legacy)?;
                    write_config(&app,&config)?;
                }
            }
            config
        };
        let mods=scan_mods_internal(&app,&config)?;
        let cache_items=scan_cache_internal(&app)?;
        let recent_games=recent_games_from_config(&config);
        let game_history=game_history_from_config(&config);
        let game_stats=game_stats_from_config(&config);
        let play_daily=play_daily_from_config(&config);
        let fast_flags=config["fastFlags"].clone();
        let (player_allowed_flags, player_allowlist_updated_at)=load_cached_allowlist(&app);
        activity::configure(&app,&config);
        refresh_player_allowlist_background(app.clone());
        let capabilities=json!({"protocolLaunch":protocol::startup().map(|link|link.is_some()),"platform":std::env::consts::OS,"playerFastFlags":"pass-through", "installations":deployment::installations(&app)?,
            "activityTracking":cfg!(windows),"serverLocation":cfg!(windows),"discord":cfg!(windows),"discordJoin":cfg!(windows),"multiInstance":cfg!(windows)});
        Ok(BackendState{config,recent_games,game_history,game_stats,play_daily,mods,cache_items,fast_flags,capabilities,player_allowed_flags,player_allowlist_updated_at})
    }).await.map_err(|e|e.to_string())?
}

#[tauri::command]
fn save_config(app: AppHandle, config: Value) -> Result<(),String> {
    let state=app.state::<RuntimeState>();
    let _guard=lock(&state.config);
    let mut config=normalize_config(config)?;
    // Play history, the last server and pinned friends are written outside the
    // settings form, never by the WebView.
    let stored=read_config(&app)?;
    for key in ["recentGames","gameHistory","gameStats","playDaily","friendsPinned","lastServer"] {
        config[key]=stored[key].clone();
    }
    config["schemaVersion"]=json!(4);
    config["updatedAt"]=json!(Utc::now().to_rfc3339());
    write_config(&app,&config)?;
    i18n::load(&app);
    tray::refresh(&app);
    apply_window_titles(&app);
    activity::configure(&app,&config);
    account::sync_notify_prefs(&app);
    Ok(())
}

/// Keeps native window titles in sync with the interface language.
fn apply_window_titles(app: &AppHandle) {
    let friends = i18n::pick("VStarstrap. 好友列表", "VStarstrap. 好友列表", "VStarstrap. Friends");
    if let Some(window) = app.get_webview_window("friends") {
        let _ = window.set_title(friends);
    }
}

fn valid_discord_id(id: &str) -> bool {
    (16..=20).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit())
        && !id.starts_with('0') && id.parse::<u64>().is_ok()
}

#[tauri::command]
fn configure_activity(app:AppHandle, integrations:Value)->Result<(),String>{
    let Some(values)=integrations.as_object() else{return Err("集成设置格式无效".into());};
    let mut config=default_config();
    for key in ["activityTracking","serverLocation","discordRpc","discordJoin","multiInstance","boosterCheck"] {
        config["integrations"][key]=json!(values.get(key).and_then(Value::as_bool).unwrap_or(false));
    }
    let app_id=values.get("discordAppId").and_then(Value::as_str).unwrap_or_default();
    config["integrations"]["discordAppId"]=json!(app_id);
    if !enabled(&config,"activityTracking") {
        config["integrations"]["serverLocation"]=json!(false);
        config["integrations"]["discordRpc"]=json!(false);
    }
    if !enabled(&config,"discordRpc") {config["integrations"]["discordJoin"]=json!(false);}
    activity::configure(&app,&config);
    Ok(())
}

#[tauri::command]
fn clear_history(app:AppHandle)->Result<(),String> {
    let state=app.state::<RuntimeState>();
    let _guard=lock(&state.config);
    let mut config=read_config(&app)?;
    config["recentGames"]=json!([]);
    config["lastServer"]=Value::Null;
    write_config(&app,&config)?;
    let _=app.emit("vstarstrap:last-server-updated",Value::Null);
    drop(_guard);
    tray::refresh(&app);
    Ok(())
}

#[tauri::command]
fn clear_game_history(app:AppHandle)->Result<(),String> {
    let state=app.state::<RuntimeState>();
    let _guard=lock(&state.config);
    let mut config=read_config(&app)?;
    config["gameHistory"]=json!([]);
    config["gameStats"]=json!([]);
    config["playDaily"]=json!([]);
    write_config(&app,&config)?;
    let _=app.emit("vstarstrap:game-history-updated",json!({"history":[],"stats":[],"daily":[]}));
    Ok(())
}

#[tauri::command]
fn launch(app:AppHandle,request:LaunchRequest)->Result<(),String>{
    start_launch(app,request)
}

/// Shared by the `launch` command and the friends window's join action.
pub(crate) fn start_launch(app:AppHandle,mut request:LaunchRequest)->Result<(),String>{
    launch_argument(&request.mode,request.game_id.as_deref())?;
    if request.from_protocol && (request.mode != "player" || request.game_id.is_some() || request.rejoin_job.is_some() || protocol::startup()?.is_none()) {
        return Err("无效的协议启动请求".into());
    }
    if request.rematch && request.rejoin_job.is_none() { return Err("重新匹配需要当前公开房间".into()); }
    if request.rejoin_job.is_some() && (request.mode!="player" || request.game_id.is_some()) { return Err("重连仅适用于当前 Player".into()); }
    if request.access_code.as_deref().is_some_and(|code| !account::valid_access_code(code)) { return Err("无效的私人服务器访问码".into()); }
    if request.access_code.is_some() && ((request.mode != "player" && request.mode != "multi")
        || request.game_id.is_none()
        || request.job_id.as_deref().filter(|job| account::valid_job_id(job)).is_none()
        || request.rejoin_job.is_some() || request.from_protocol) {
        return Err("私人服务器访问码缺少房间信息".into());
    }
    request.config=normalize_config(request.config)?;
    let mode=request.mode.clone();
    let phase=*lock(&app.state::<RuntimeState>().launch);
    if phase!=Phase::Preparing {
        return Err(if phase==Phase::Cancelled {"启动流程已取消"} else {"没有等待中的启动任务"}.into());
    }
    thread::spawn(move || {
        let result=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||launch_worker(&app,request)))
            .unwrap_or_else(|_|Err("启动任务意外中断，请重试".into()));
        *lock(&app.state::<RuntimeState>().launch)=Phase::Idle;
        match result {
            Ok(result)=>{
                diagnostics::log_launch(&app,&format!("启动完成：mode={} started={} settings={} 警告={}",result.mode,result.started,result.settings_path.as_deref().unwrap_or("-"),result.warnings.len()));
                let _=app.emit("vstarstrap:launch-result",result);
            }
            Err(error)=>{
                diagnostics::log_launch(&app,&format!("启动失败：mode={mode} error={error}"));
                let _=app.emit("vstarstrap:launch-result",json!({"started":false,"mode":mode,"error":error}));
            }
        }
    });
    Ok(())
}

#[tauri::command]
fn begin_launch(state:State<'_,RuntimeState>)->Result<(),String>{lock(&state.launch).begin()}

#[tauri::command]
fn abort_launch(state:State<'_,RuntimeState>)->Result<(),String>{
    let mut phase=lock(&state.launch);
    if !matches!(*phase, Phase::Preparing | Phase::Cancelled) {return Err("没有可撤销的启动任务".into());}
    *phase=Phase::Idle;
    Ok(())
}

#[tauri::command]
fn stop_launch(state:State<'_,RuntimeState>)->Result<(),String>{lock(&state.launch).cancel()}

#[tauri::command]
fn check_update(app: AppHandle, channel: String) -> Result<(), String> {
    let channel = normalize_channel(&channel)?;
    let handle = app.clone();
    lock(&handle.state::<RuntimeState>().launch).begin_update()?;
    thread::Builder::new().spawn(move || {
        let state = app.state::<RuntimeState>();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _files = state.files.try_lock().map_err(|_| "正在操作客户端文件，请稍后重试")?;
            tauri::async_runtime::block_on(check_update_internal(&app, &channel))
        })).unwrap_or_else(|_| Err("客户端更新意外中断，请重试".into()));
        *lock(&state.launch) = Phase::Idle;
        match result {
            Ok(update) => {
                let _ = app.emit("vstarstrap:update-result", update);
            }
            Err(error) => {
                let _ = app.emit("vstarstrap:update-error", json!({ "channel": channel, "message": error }));
            }
        }
    }).map_err(|e| {
        *lock(&handle.state::<RuntimeState>().launch) = Phase::Idle;
        io_error(e)
    })?;
    Ok(())
}

// Re-downloads and replaces the installed client even when the local copy
// still verifies. Runs through the same update phase and events as check_update.
#[tauri::command]
fn reinstall_roblox(app: AppHandle, target: String, channel: String) -> Result<(), String> {
    let target = match target.trim().to_ascii_lowercase().as_str() {
        "studio" => Target::Studio,
        "player" | "" => Target::Player,
        _ => return Err("未知的客户端目标".into()),
    };
    let channel = normalize_channel(&channel)?;
    let handle = app.clone();
    lock(&handle.state::<RuntimeState>().launch).begin_update()?;
    thread::Builder::new().spawn(move || {
        let state = app.state::<RuntimeState>();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _files = state.files.try_lock().map_err(|_| "正在操作客户端文件，请稍后重试")?;
            tauri::async_runtime::block_on(deployment::reinstall_internal(&app, target, &channel))
        })).unwrap_or_else(|_| Err("重装客户端意外中断，请重试".into()));
        *lock(&state.launch) = Phase::Idle;
        match result {
            Ok(update) => {
                let _ = app.emit("vstarstrap:update-result", update);
            }
            Err(error) => {
                let _ = app.emit("vstarstrap:update-error", json!({ "channel": channel, "message": error }));
            }
        }
    }).map_err(|e| {
        *lock(&handle.state::<RuntimeState>().launch) = Phase::Idle;
        io_error(e)
    })?;
    Ok(())
}

#[tauri::command]
async fn list_roblox_versions(
    app: AppHandle,
    target: String,
    channel: String,
) -> Result<Vec<deployment::HistoryEntry>, String> {
    let target = match target.trim().to_ascii_lowercase().as_str() {
        "studio" => Target::Studio,
        "player" | "" => Target::Player,
        _ => return Err("未知的客户端目标".into()),
    };
    let channel = normalize_channel(&channel)?;
    tauri::async_runtime::spawn_blocking(move || deployment::list_history(&app, target, &channel, 60))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn install_roblox_version(
    app: AppHandle,
    target: String,
    channel: String,
    version_hash: String,
    version_label: Option<String>,
) -> Result<Value, String> {
    let target = match target.trim().to_ascii_lowercase().as_str() {
        "studio" => Target::Studio,
        "player" | "" => Target::Player,
        _ => return Err("未知的客户端目标".into()),
    };
    let channel = normalize_channel(&channel)?;
    let hash = deployment::normalize_pinned_version(&version_hash)?;
    if hash.is_empty() {
        return Err("请先选择或输入要下载的 Roblox 版本哈希".into());
    }
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let state = handle.state::<RuntimeState>();
        let _files = state
            .files
            .try_lock()
            .map_err(|_| "正在操作客户端文件，请稍后重试".to_string())?;
        if *lock(&state.launch) != Phase::Idle {
            return Err("已有启动任务正在执行，请稍后再下载版本".into());
        }
        tauri::async_runtime::block_on(deployment::install_custom(
            &handle,
            target,
            &channel,
            &hash,
            version_label.as_deref(),
        ))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn scan_cache(app: AppHandle) -> Result<Vec<CacheItem>, String> {
    tauri::async_runtime::spawn_blocking(move ||scan_cache_internal(&app)).await.map_err(|e|e.to_string())?
}

#[tauri::command]
async fn clean_cache(app: AppHandle, ids: Vec<String>) -> Result<Vec<CacheItem>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state=app.state::<RuntimeState>();
        let _files=state.files.try_lock().map_err(|_|"正在操作客户端文件，请稍后重试")?;
        if ids.is_empty(){return Err("请先选择要清理的目录".into());}
        for (_,path) in cache_candidates(&app) {
            if !ids.contains(&stable_id(&path)) || !path.exists() { continue; }
            guard_path(&path)?;
            if path.is_dir() {
                fs::remove_dir_all(&path).map_err(|e|format!("清理 {} 失败：{e}",path.display()))?;
            }
        }
        scan_cache_internal(&app)
    }).await.map_err(|e|e.to_string())?
}

#[tauri::command]
async fn scan_audio(app: AppHandle, extra_dirs: Option<Vec<String>>) -> Result<audio_tools::AudioScan, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<RuntimeState>();
        if state.audio_scanning.swap(true, Ordering::SeqCst) {
            return Err("正在扫描或清理 Roblox 缓存，请稍候".to_string());
        }
        if state.audio_exporting.load(Ordering::SeqCst) {
            state.audio_scanning.store(false, Ordering::SeqCst);
            return Err("正在导出音频，请稍候再扫描".to_string());
        }
        state.audio_cancel.store(false, Ordering::SeqCst);
        let extra = extra_dirs.unwrap_or_default();
        let result = audio_tools::scan(&extra, &state.audio_cancel);
        state.audio_scanning.store(false, Ordering::SeqCst);
        let scan = result?;
        *lock(&state.audio) = scan.items.clone();
        Ok(scan)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn clear_audio_cache(app: AppHandle, extra_dirs: Option<Vec<String>>) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<RuntimeState>();
        if state.audio_scanning.swap(true, Ordering::SeqCst) {
            return Err("正在扫描或清理 Roblox 缓存，请稍候".to_string());
        }
        if state.audio_exporting.load(Ordering::SeqCst) {
            state.audio_scanning.store(false, Ordering::SeqCst);
            return Err("正在导出音频，请稍候再清理缓存".to_string());
        }
        state.audio_cancel.store(false, Ordering::SeqCst);
        let extra = extra_dirs.unwrap_or_default();
        let outcome = audio_tools::clear(&extra, &state.audio_cancel);
        let scan = audio_tools::scan(&extra, &state.audio_cancel);
        state.audio_scanning.store(false, Ordering::SeqCst);
        let outcome = outcome?;
        let scan = scan?;
        *lock(&state.audio) = scan.items.clone();
        Ok(json!({
            "removed": outcome.removed,
            "freedBytes": outcome.freed_bytes,
            "failed": outcome.failed,
            "scan": scan,
        }))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn export_audio(app: AppHandle, ids: Vec<String>, format: String, output_dir: String) -> Result<Value, String> {
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || export_audio_internal(&handle, &ids, &format, &output_dir))
        .await
        .map_err(|e| e.to_string())?
}

fn export_audio_internal(app: &AppHandle, ids: &[String], format: &str, output_dir: &str) -> Result<Value, String> {
    let state = app.state::<RuntimeState>();
    if state.audio_scanning.load(Ordering::SeqCst) {
        return Err("正在扫描 Roblox 缓存，请稍候再导出".to_string());
    }
    if state.audio_exporting.swap(true, Ordering::SeqCst) {
        return Err("正在导出音频，请稍候".to_string());
    }
    let result = (|| -> Result<Value, String> {
        let format = format.trim().to_ascii_lowercase();
        if !matches!(format.as_str(), "ogg" | "mp3") {
            return Err("导出格式仅支持 OGG 或 MP3".into());
        }
        if ids.is_empty() {
            return Err("请先选择要导出的音频".into());
        }
        let items = lock(&state.audio).clone();
        let selected: Vec<audio_tools::AudioItem> = ids
            .iter()
            .filter_map(|id| items.iter().find(|item| &item.id == id).cloned())
            .collect();
        if selected.is_empty() {
            return Err("选中的音频已不在扫描结果中，请重新扫描缓存".into());
        }
        let root = audio_tools::prepare_output_dir(output_dir)?;
        let ffmpeg = audio_tools::ffmpeg()?;
        state.audio_cancel.store(false, Ordering::SeqCst);
        let total = selected.len();
        let mut outputs: Vec<String> = Vec::new();
        let mut failures: Vec<Value> = Vec::new();
        for (index, item) in selected.iter().enumerate() {
            if state.audio_cancel.load(Ordering::SeqCst) {
                break;
            }
            let outcome = audio_tools::export_item(&ffmpeg, item, &format, &root);
            let payload = match &outcome {
                Ok(path) => {
                    let text = path.display().to_string();
                    outputs.push(text.clone());
                    json!({ "done": index + 1, "total": total, "id": item.id, "ok": true, "output": text })
                }
                Err(error) => {
                    failures.push(json!({ "id": item.id, "name": item.name, "error": error }));
                    json!({ "done": index + 1, "total": total, "id": item.id, "ok": false, "error": error })
                }
            };
            let _ = app.emit("vstarstrap:audio-progress", payload);
        }
        let cancelled = state.audio_cancel.load(Ordering::SeqCst);
        Ok(json!({
            "total": total,
            "exported": outputs.len(),
            "failed": failures,
            "outputs": outputs,
            "cancelled": cancelled,
            "outputDir": root.display().to_string(),
        }))
    })();
    state.audio_exporting.store(false, Ordering::SeqCst);
    result
}

#[tauri::command]
fn cancel_audio_export(app: AppHandle) -> Result<(), String> {
    app.state::<RuntimeState>().audio_cancel.store(true, Ordering::SeqCst);
    Ok(())
}

#[tauri::command]
async fn scan_images(app: AppHandle, extra_dirs: Option<Vec<String>>) -> Result<image_tools::ImageScan, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<RuntimeState>();
        if state.image_scanning.swap(true, Ordering::SeqCst) {
            return Err("正在扫描或清理图像缓存，请稍候".to_string());
        }
        if state.image_exporting.load(Ordering::SeqCst) {
            state.image_scanning.store(false, Ordering::SeqCst);
            return Err("正在导出图像，请稍候再扫描".to_string());
        }
        state.image_cancel.store(false, Ordering::SeqCst);
        let extra = extra_dirs.unwrap_or_default();
        let result = image_tools::scan(&extra, &state.image_cancel);
        state.image_scanning.store(false, Ordering::SeqCst);
        let scan = result?;
        *lock(&state.images) = scan.items.clone();
        Ok(scan)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn clear_image_cache(app: AppHandle, extra_dirs: Option<Vec<String>>) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<RuntimeState>();
        if state.image_scanning.swap(true, Ordering::SeqCst) {
            return Err("正在扫描或清理图像缓存，请稍候".to_string());
        }
        if state.image_exporting.load(Ordering::SeqCst) {
            state.image_scanning.store(false, Ordering::SeqCst);
            return Err("正在导出图像，请稍候再清理缓存".to_string());
        }
        state.image_cancel.store(false, Ordering::SeqCst);
        let extra = extra_dirs.unwrap_or_default();
        let outcome = image_tools::clear(&extra, &state.image_cancel);
        let scan = image_tools::scan(&extra, &state.image_cancel);
        state.image_scanning.store(false, Ordering::SeqCst);
        let outcome = outcome?;
        let scan = scan?;
        *lock(&state.images) = scan.items.clone();
        Ok(json!({
            "removed": outcome.removed,
            "freedBytes": outcome.freed_bytes,
            "failed": outcome.failed,
            "scan": scan,
        }))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn export_images(app: AppHandle, ids: Vec<String>, format: String, output_dir: String) -> Result<Value, String> {
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || export_images_internal(&handle, &ids, &format, &output_dir))
        .await
        .map_err(|e| e.to_string())?
}

fn export_images_internal(app: &AppHandle, ids: &[String], format: &str, output_dir: &str) -> Result<Value, String> {
    let state = app.state::<RuntimeState>();
    if state.image_scanning.load(Ordering::SeqCst) {
        return Err("正在扫描 Roblox 缓存，请稍候再导出".to_string());
    }
    if state.image_exporting.swap(true, Ordering::SeqCst) {
        return Err("正在导出图像，请稍候".to_string());
    }
    let result = (|| -> Result<Value, String> {
        let format = format.trim().to_ascii_lowercase();
        if !matches!(format.as_str(), "original" | "png" | "jpg") {
            return Err("导出格式仅支持原始图像、PNG 或 JPG".into());
        }
        if ids.is_empty() {
            return Err("请先选择要导出的图像".into());
        }
        let items = lock(&state.images).clone();
        let selected: Vec<image_tools::ImageItem> = ids
            .iter()
            .filter_map(|id| items.iter().find(|item| &item.id == id).cloned())
            .collect();
        if selected.is_empty() {
            return Err("选中的图像已不在扫描结果中，请重新扫描缓存".into());
        }
        let root = image_tools::prepare_output_dir(output_dir)?;
        let ffmpeg = if format == "original" { None } else { Some(image_tools::ffmpeg()?) };
        state.image_cancel.store(false, Ordering::SeqCst);
        let total = selected.len();
        let mut outputs: Vec<String> = Vec::new();
        let mut failures: Vec<Value> = Vec::new();
        for (index, item) in selected.iter().enumerate() {
            if state.image_cancel.load(Ordering::SeqCst) {
                break;
            }
            let outcome = match ffmpeg.as_deref() {
                Some(path) => image_tools::export_item(path, item, &format, &root),
                None => image_tools::export_item(Path::new(""), item, &format, &root),
            };
            let payload = match &outcome {
                Ok(path) => {
                    let text = path.display().to_string();
                    outputs.push(text.clone());
                    json!({ "done": index + 1, "total": total, "id": item.id, "ok": true, "output": text })
                }
                Err(error) => {
                    failures.push(json!({ "id": item.id, "name": item.name, "error": error }));
                    json!({ "done": index + 1, "total": total, "id": item.id, "ok": false, "error": error })
                }
            };
            let _ = app.emit("vstarstrap:image-progress", payload);
        }
        let cancelled = state.image_cancel.load(Ordering::SeqCst);
        Ok(json!({
            "total": total,
            "exported": outputs.len(),
            "failed": failures,
            "outputs": outputs,
            "cancelled": cancelled,
            "outputDir": root.display().to_string(),
        }))
    })();
    state.image_exporting.store(false, Ordering::SeqCst);
    result
}

#[tauri::command]
fn cancel_image_export(app: AppHandle) -> Result<(), String> {
    app.state::<RuntimeState>().image_cancel.store(true, Ordering::SeqCst);
    Ok(())
}

/// Streams a scanned cached image to an `<img>` tag through the `vstarimage`
/// URI scheme. Only ids that are present in the current scan result can be
/// requested, so arbitrary files can never be read through this protocol.
fn image_payload(app: &AppHandle, id: &str) -> Result<(Vec<u8>, &'static str), String> {
    let state = app.state::<RuntimeState>();
    let item = lock(&state.images)
        .iter()
        .find(|item| item.id == id)
        .cloned()
        .ok_or_else(|| "图像不在当前扫描结果中".to_string())?;
    let path = PathBuf::from(&item.path);
    guard_path(&path)?;
    let mut file = fs::File::open(&path).map_err(|e| format!("无法读取缓存文件：{e}"))?;
    use std::io::{Read, Seek, SeekFrom};
    file.seek(SeekFrom::Start(item.offset)).map_err(io_error)?;
    let mut bytes = vec![0u8; item.length as usize];
    file.read_exact(&mut bytes).map_err(|e| format!("读取图像数据失败：{e}"))?;
    let mime = match item.format.as_str() {
        "png" => "image/png",
        "webp" => "image/webp",
        "jpg" => "image/jpeg",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        _ => "application/octet-stream",
    };
    Ok((bytes, mime))
}

/// Streams a scanned cached audio file to an `<audio>` element through the
/// `vstaraudio` URI scheme. Single-range requests are honoured so seeking
/// works; only ids present in the current scan result can be requested.
fn audio_payload(
    app: &AppHandle,
    id: &str,
    range_header: Option<&str>,
) -> Result<(Vec<u8>, &'static str, Option<(u64, u64, u64)>), String> {
    let state = app.state::<RuntimeState>();
    let item = lock(&state.audio)
        .iter()
        .find(|item| item.id == id)
        .cloned()
        .ok_or_else(|| "音频不在当前扫描结果中".to_string())?;
    let path = PathBuf::from(&item.path);
    guard_path(&path)?;
    let total = item.length;
    if total == 0 {
        return Err("音频数据为空".to_string());
    }
    let parsed = range_header.and_then(|value| parse_byte_range(value, total));
    let (start, end) = parsed.unwrap_or((0, total - 1));
    let length = end - start + 1;
    let mut file = fs::File::open(&path).map_err(|e| format!("无法读取缓存文件：{e}"))?;
    use std::io::{Read, Seek, SeekFrom};
    file.seek(SeekFrom::Start(item.offset + start)).map_err(io_error)?;
    let mut bytes = vec![0u8; length as usize];
    file.read_exact(&mut bytes).map_err(|e| format!("读取音频数据失败：{e}"))?;
    let mime = match item.format.as_str() {
        "ogg" => "audio/ogg",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        _ => "application/octet-stream",
    };
    Ok((bytes, mime, parsed.map(|(start, end)| (start, end, total))))
}

/// Parses a single `bytes=` range header into inclusive offsets, clamping the
/// end to the payload length. Returns `None` for anything it cannot serve.
fn parse_byte_range(value: &str, total: u64) -> Option<(u64, u64)> {
    let spec = value.trim().strip_prefix("bytes=")?;
    if spec.contains(',') {
        return None;
    }
    let (raw_start, raw_end) = spec.split_once('-')?;
    let start = if raw_start.trim().is_empty() {
        0
    } else {
        raw_start.trim().parse::<u64>().ok()?
    };
    if start >= total {
        return None;
    }
    let end = if raw_end.trim().is_empty() {
        total - 1
    } else {
        raw_end.trim().parse::<u64>().ok()?.min(total - 1)
    };
    if end < start {
        return None;
    }
    Some((start, end))
}

/// Copies a user-picked image into the app data directory for use as the
/// launcher or launch-window background. Returns the stored file name.
#[tauri::command]
async fn import_background(app: AppHandle, target: String, source: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || backgrounds::import_background(&app, &target, &source))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn remove_background(app: AppHandle, target: String) -> Result<(), String> {
    backgrounds::remove_background(&app, &target)
}

/// Reads a file the user picked through the native dialog. WebView2 does not
/// open its file chooser for `<input type="file">` here, so imports go through
/// the dialog plugin and this command instead. The bytes are returned raw to
/// keep large font files out of JSON.
#[tauri::command]
async fn read_chosen_file(path: String, max_bytes: u64) -> Result<tauri::ipc::Response, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let path = PathBuf::from(path.trim().trim_matches('"'));
        if !path.is_absolute() {
            return Err("所选文件路径无效".into());
        }
        let limit = max_bytes.clamp(1, 256 * 1024 * 1024);
        let meta = fs::metadata(&path).map_err(|_| "无法读取所选文件，文件可能已被移动或没有访问权限".to_string())?;
        if !meta.is_file() {
            return Err("所选路径不是文件".into());
        }
        if meta.len() > limit {
            return Err(format!("文件超过 {} MiB 大小限制", limit / (1024 * 1024)));
        }
        let bytes = fs::read(&path).map_err(io_error)?;
        if bytes.len() as u64 > limit {
            return Err(format!("文件超过 {} MiB 大小限制", limit / (1024 * 1024)));
        }
        Ok(tauri::ipc::Response::new(bytes))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn scan_mods(app:AppHandle)->Result<Vec<ModItem>,String> {
    tauri::async_runtime::spawn_blocking(move ||scan_mods_internal(&app,&read_config(&app)?)).await.map_err(|e|e.to_string())?
}

#[tauri::command]
async fn import_mod(app: AppHandle, source_path: String) -> Result<Vec<ModItem>, String> {
    tauri::async_runtime::spawn_blocking(move ||{
        let state=app.state::<RuntimeState>();
        let _files=state.files.try_lock().map_err(|_|"正在操作客户端文件，请稍后重试")?;
        resources::import(&PathBuf::from(source_path),&mods_root(&app)?)?;
        scan_mods_internal(&app,&read_config(&app)?)
    }).await.map_err(|e|e.to_string())?
}

#[tauri::command]
fn open_mods_folder(app: AppHandle) -> Result<(), String> {
    let root = mods_root(&app)?;
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    Command::new(PathBuf::from(std::env::var_os("SystemRoot").ok_or("找不到资源管理器")?).join("explorer.exe"))
        .arg(root)
        .spawn()
        .map_err(|e| format!("无法打开 Mods 文件夹: {e}"))?;
    Ok(())
}

/// One-click support bundle: redacted config, logs, app version and system
/// information written to a zip, then revealed in Explorer.
#[tauri::command]
async fn export_diagnostics(app: AppHandle) -> Result<String, String> {
    let handle = app.clone();
    let path = tauri::async_runtime::spawn_blocking(move || diagnostics::export(&handle))
        .await
        .map_err(|error| format!("导出诊断包失败：{error}"))??;
    if let Some(root) = std::env::var_os("SystemRoot") {
        let _ = Command::new(PathBuf::from(root).join("explorer.exe"))
            .arg(format!("/select,{path}"))
            .spawn();
    }
    Ok(path)
}

/// Open a whitelisted external link in the system default browser.
#[tauri::command]
fn open_url(url: String) -> Result<(), String> {
    const ALLOWED: [&str; 3] = [
        "https://github.com/Flowstrap/Flowstrap",
        "https://www.gnu.org/licenses/gpl-3.0.html",
        "https://github.com/IFIAnder/VStarstrap",
    ];
    if !ALLOWED.contains(&url.as_str()) {
        return Err("不支持的链接".into());
    }
    open_external_url(&url)
}

fn open_external_url(url: &str) -> Result<(), String> {
    let system_root = std::env::var_os("SystemRoot").ok_or("找不到系统目录")?;
    Command::new(PathBuf::from(system_root).join("System32").join("rundll32.exe"))
        .args(["url.dll,FileProtocolHandler", url])
        .spawn()
        .map_err(|e| format!("无法打开链接: {e}"))?;
    Ok(())
}

// ---- Roblox account (quick login code) and friends ----

#[tauri::command]
async fn account_status(app: AppHandle) -> Result<account::AccountStatus, String> {
    tauri::async_runtime::spawn_blocking(move || account::status(&app)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn account_login_start(app: AppHandle) -> Result<account::LoginStart, String> {
    tauri::async_runtime::spawn_blocking(move || account::login_start(&app)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn account_login_poll(app: AppHandle) -> Result<account::LoginPoll, String> {
    tauri::async_runtime::spawn_blocking(move || account::login_poll(&app)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn account_login_cancel(app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || account::login_cancel(&app)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn account_logout(app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || account::logout(&app)).await.map_err(|e| e.to_string())?
}

/// Switches to another saved account without signing in again.
#[tauri::command]
async fn account_switch(app: AppHandle, user_id: u64) -> Result<account::AccountStatus, String> {
    tauri::async_runtime::spawn_blocking(move || account::switch_account(&app, user_id))
        .await
        .map_err(|e| e.to_string())?
}

/// Forgets one saved account (the active one falls back to the next).
#[tauri::command]
async fn account_remove(app: AppHandle, user_id: u64) -> Result<account::AccountStatus, String> {
    tauri::async_runtime::spawn_blocking(move || account::remove_account(&app, user_id))
        .await
        .map_err(|e| e.to_string())?
}

/// Pending incoming friend requests for the signed-in account.
#[tauri::command]
async fn friend_requests(app: AppHandle) -> Result<Vec<account::FriendRequest>, String> {
    tauri::async_runtime::spawn_blocking(move || account::friend_requests(&app))
        .await
        .map_err(|e| e.to_string())?
}

/// Accepts or declines a friend request.
#[tauri::command]
async fn respond_friend_request(app: AppHandle, user_id: u64, accept: bool) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || account::respond_friend_request(&app, user_id, accept))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn friends_snapshot(app: AppHandle, refresh: Option<bool>) -> Result<account::FriendsSnapshot, String> {
    let refresh = refresh.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || account::friends_snapshot(&app, refresh)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn set_friend_pinned(app: AppHandle, user_id: u64, pinned: bool) -> Result<Vec<u64>, String> {
    tauri::async_runtime::spawn_blocking(move || account::set_friend_pinned(&app, user_id, pinned))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn friend_join(app: AppHandle, user_id: u64) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || account::friend_join(&app, user_id)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
fn open_roblox_profile(user_id: u64) -> Result<(), String> {
    if user_id == 0 {
        return Err("用户 ID 无效".into());
    }
    open_external_url(&format!("https://www.roblox.com/users/{user_id}/profile"))
}

/// Opens (or focuses) the separate Steam-style friends window.
///
/// The command is async on purpose: creating a WebView2 window from the main
/// thread (where synchronous commands run on Windows, right inside the IPC
/// callback) re-enters the WebView2 message loop and deadlocks, leaving the
/// window blank and unresponsive. Running the builder on a worker thread lets
/// Tauri dispatch the creation to the event loop, exactly like the overlay and
/// island windows do.
#[tauri::command]
async fn open_friends_window(app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || open_friends_window_now(&app))
        .await
        .map_err(|error| format!("无法打开好友列表：{error}"))?
}

fn open_friends_window_now(app: &AppHandle) -> Result<(), String> {
    if let Some(window) = app.get_webview_window("friends") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        return Ok(());
    }
    // The friends window opens at the launcher's current height so the two
    // side-by-side windows line up; clamp it to a usable range.
    let height = app
        .get_webview_window("main")
        .and_then(|main| {
            let scale = main.scale_factor().unwrap_or(1.0);
            main.inner_size().ok().map(|size| size.to_logical::<f64>(scale).height)
        })
        .unwrap_or(820.0)
        .clamp(420.0, 1200.0);
    tauri::WebviewWindowBuilder::new(app, "friends", tauri::WebviewUrl::App("friends.html".into()))
        .title(i18n::pick("VStarstrap. 好友列表", "VStarstrap. 好友列表", "VStarstrap. Friends"))
        .inner_size(360.0, height)
        .min_inner_size(320.0, 420.0)
        .decorations(false)
        .transparent(false)
        .background_color(tauri::window::Color(24, 12, 40, 255))
        .shadow(true)
        .resizable(true)
        .disable_drag_drop_handler()
        .devtools(cfg!(debug_assertions))
        .build()
        .map_err(|e| format!("无法打开好友列表：{e}"))?;
    Ok(())
}

/// Creates or removes the tray icon at runtime. The setting itself lives in
/// the config as `trayIcon`; this only applies it immediately.
#[tauri::command]
fn apply_tray(app: AppHandle, enabled: bool) -> Result<(), String> {
    tray::sync(&app, enabled)
}

/// Sends the sample friend notification through the same path the watcher
/// uses, so the settings toggle can be tried without waiting for a friend.
#[tauri::command]
fn preview_friend_notification(app: AppHandle) -> Result<(), String> {
    account::preview_notification(&app)
}

/// Applies the online-notification switches without waiting for a settings
/// save, so toggling them takes effect within one watcher poll.
#[tauri::command]
fn apply_friend_notify(notify: bool, game_only: bool, in_game_only: bool, pinned_only: bool) -> Result<(), String> {
    account::set_notify_prefs(notify, game_only, in_game_only, pinned_only);
    Ok(())
}

#[tauri::command]
fn notice_ready(app: AppHandle) -> Result<(), String> {
    notice::ready(&app)
}

#[tauri::command]
fn notice_done(app: AppHandle) -> Result<(), String> {
    notice::done(&app)
}

#[tauri::command]
fn validate_fast_flags(app: AppHandle, mode: String, flags: Value) -> Result<FlagValidation, String> {
    if !matches!(mode.as_str(), "player" | "studio") {
        return Err("校验模式必须是 player 或 studio".to_string());
    }
    let (allowed, _) = load_cached_allowlist(&app);
    Ok(validate_flags_for_mode(&mode, &flags, &allowed))
}


#[tauri::command]
async fn check_app_update(app: AppHandle) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<RuntimeState>();
        let mut pending = state.update.try_lock().map_err(|_| "正在检查启动器更新")?;
        if let Some((info, _)) = pending.as_ref() {
            return Ok(json!({"release": info, "staged": true, "managed": true}));
        }
        let info = app_update::check_latest(&app.package_info().version.to_string())?;
        #[cfg(windows)]
        let managed = installer::managed_launcher()?;
        #[cfg(not(windows))]
        let managed = false;
        if managed && info.installer.is_some() {
            let mut last = None;
            let verified = info.download(&data_dir(&app)?, |percent| {
                if last.replace(percent) != Some(percent) {
                    let _ = app.emit_to("main", "vstarstrap:app-update-progress",
                        json!({"percent": percent, "version": info.latest_version}));
                }
                Ok(())
            })?;
            *pending = Some((info.clone(), verified));
        }
        Ok(json!({"release": info, "staged": pending.is_some(), "managed": managed}))
    }).await.map_err(|_| "启动器更新意外中断".to_string())?
}

#[tauri::command]
async fn list_app_versions(app: AppHandle) -> Result<Value, String> {
    let current = app.package_info().version.to_string();
    let versions = tauri::async_runtime::spawn_blocking(move || app_update::list_versions(&current))
        .await
        .map_err(|_| "读取启动器版本列表意外中断".to_string())??;
    Ok(json!({"currentVersion": app.package_info().version.to_string(), "versions": versions}))
}

#[tauri::command]
async fn stage_app_update(app: AppHandle, version: String) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<RuntimeState>();
        let mut pending = state.update.try_lock().map_err(|_| "正在检查或下载启动器更新")?;
        let current = app.package_info().version.to_string();
        let info = app_update::check_version(&current, &version)?;
        #[cfg(windows)]
        let managed = installer::managed_launcher()?;
        #[cfg(not(windows))]
        let managed = false;
        if !managed {
            return Ok(json!({"release": info, "staged": false, "managed": false}));
        }
        let dir = data_dir(&app)?;
        let mut last = None;
        let verified = info.download(&dir, |percent| {
            if last.replace(percent) != Some(percent) {
                let _ = app.emit_to("main", "vstarstrap:app-update-progress",
                    json!({"percent": percent, "version": info.latest_version}));
            }
            Ok(())
        })?;
        *pending = Some((info.clone(), verified));
        Ok(json!({"release": info, "staged": true, "managed": true}))
    })
    .await
    .map_err(|_| "下载启动器更新意外中断".to_string())?
}

fn apply_pending_update(app: &AppHandle, restart: bool) -> Result<(), String> {
    let state = app.state::<RuntimeState>();
    // Never block shutdown on a network request or run a partial download.
    let mut pending = state.update.try_lock().map_err(|_| "安装包尚未就绪")?;
    let Some((info, setup)) = pending.as_ref() else {
        return if restart { Err("安装包尚未就绪".into()) } else { Ok(()) };
    };
    let allow_version_change =
        !app_update::is_newer(&info.latest_version, &app.package_info().version.to_string());
    let _files = state.files.try_lock().map_err(|_| "正在操作客户端文件，请稍后重试")?;
    let mut phase = lock(&state.launch);
    if *phase != Phase::Idle { return Err("请等待当前任务完成".into()); }
    #[cfg(windows)] {
        if !installer::managed_launcher()? { return Err("安装目录已变更，请重新检查更新".into()); }
        if activity::running("vstarstrap.exe")?.iter().any(|id| *id != std::process::id()) {
            return Err("请先关闭其他 VStarstrap 窗口".into());
        }
        if restart && (overlay::capture_busy(app) || !activity::running(Target::Player.exe())?.is_empty()
            || !activity::running(Target::Studio.exe())?.is_empty()) {
            return Err("请先结束录制并关闭 Roblox 和 Studio".into());
        }
    }
    setup.launch_update(restart, allow_version_change)?;
    *pending = None;
    *phase = Phase::Restarting;
    Ok(())
}

#[tauri::command]
fn restart_for_update(app: AppHandle) -> Result<(), String> {
    apply_pending_update(&app, true)?;
    app.exit(0);
    Ok(())
}

/// Turn a silent "Failed to setup app" panic (WebView2 refused to start) into a
/// readable dialog, so a double-clicked build never just flashes away.
#[cfg(windows)]
fn install_panic_dialog() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let text = info.to_string();
        if text.contains("Failed to setup app") || text.to_lowercase().contains("webview") {
            use windows::core::HSTRING;
            use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR};
            let message = match i18n::system() {
                i18n::Language::Simplified => format!(
                    "无法显示 VStarstrap 的界面（WebView2 启动失败）。\n\n\
                     请检查以下可能原因：\n\
                     · 尚未安装 Microsoft Edge WebView2 运行时：安装后重试；\n\
                     · 程序或安装包位于受限目录（受管控的工作区、只读位置等）：\n\
                       请把它移到桌面或下载文件夹等普通目录后再运行；\n\
                     · 也可以尝试右键“以管理员身份运行”。\n\n\
                     技术信息：{text}"
                ),
                i18n::Language::Traditional => format!(
                    "無法顯示 VStarstrap 的介面（WebView2 啟動失敗）。\n\n\
                     請檢查以下可能原因：\n\
                     · 尚未安裝 Microsoft Edge WebView2 執行階段：安裝後重試；\n\
                     · 程式或安裝包位於受限目錄（受管控的工作區、唯讀位置等）：\n\
                       請將它移到桌面或下載資料夾等一般目錄後再執行；\n\
                     · 也可以嘗試右鍵「以系統管理員身分執行」。\n\n\
                     技術資訊：{text}"
                ),
                i18n::Language::English => format!(
                    "VStarstrap could not show its interface (WebView2 failed to start).\n\n\
                     Check these possible causes:\n\
                     · Microsoft Edge WebView2 Runtime is not installed: install it and try again;\n\
                     · The program or installer is in a restricted location (managed workspace, read-only folder, etc.):\n\
                       move it to a normal folder such as Desktop or Downloads and run it again;\n\
                     · You can also try right-clicking it and choosing \"Run as administrator\".\n\n\
                     Technical details: {text}"
                ),
            };
            unsafe {
                MessageBoxW(
                    std::ptr::null_mut(),
                    HSTRING::from(message).as_ptr(),
                    HSTRING::from("VStarstrap").as_ptr(),
                    MB_ICONERROR,
                );
            }
        }
        previous(info);
    }));
}

/// Keeps a single VStarstrap instance per session. A second launch asks the
/// running instance to bring its main window to the front, then exits.
#[cfg(windows)]
mod single_instance {
    use std::sync::OnceLock;
    use windows_sys::Win32::Foundation::{
        CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, WAIT_OBJECT_0,
    };
    use windows_sys::Win32::System::Threading::{
        CreateEventW, CreateMutexW, SetEvent, WaitForSingleObject, INFINITE,
    };

    static SHOW_EVENT: OnceLock<isize> = OnceLock::new();

    /// Returns true when this process is the first instance. A later instance
    /// signals the show event and returns false.
    pub(super) fn claim() -> bool {
        let event_name: Vec<u16> = "Local\\VStarstrap.ShowMain\0".encode_utf16().collect();
        let mutex_name: Vec<u16> = "Local\\VStarstrap.Launcher\0".encode_utf16().collect();
        unsafe {
            let event = CreateEventW(std::ptr::null(), 0, 0, event_name.as_ptr());
            let mutex = CreateMutexW(std::ptr::null(), 0, mutex_name.as_ptr());
            let already_running = !mutex.is_null() && GetLastError() == ERROR_ALREADY_EXISTS;
            if !already_running {
                // Keep the mutex handle open for the process lifetime.
                if !event.is_null() {
                    let _ = SHOW_EVENT.set(event as isize);
                }
                return true;
            }
            // Signal the running instance. It shows the window through Tauri so
            // the window's visibility state stays in sync; a raw ShowWindow from
            // this process would leave Tauri thinking the window is still
            // hidden, and closing it to the tray would stop working.
            if !event.is_null() {
                SetEvent(event);
                CloseHandle(event);
            }
            if !mutex.is_null() {
                CloseHandle(mutex);
            }
            false
        }
    }

    /// Waits for later launches and brings the main window forward.
    pub(super) fn watch(app: tauri::AppHandle) {
        let Some(event) = SHOW_EVENT.get().copied() else {
            return;
        };
        std::thread::spawn(move || unsafe {
            let event = event as HANDLE;
            loop {
                if WaitForSingleObject(event, INFINITE) == WAIT_OBJECT_0 {
                    crate::tray::show_main(&app);
                }
            }
        });
    }
}

pub fn run() {
    #[cfg(windows)]
    install_panic_dialog();
    #[cfg(not(debug_assertions))]
    {
        std::env::remove_var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS");
    }
    #[allow(unused_mut)]
    let mut context = tauri::generate_context!();
    #[cfg(not(debug_assertions))]
    for window in &mut context.config_mut().app.windows {
        window.devtools = Some(false);
    }
    #[cfg(windows)]
    match std::env::args_os().nth(1).as_deref().and_then(|s| s.to_str()) {
        Some("--vstarstrap-setup") => return installer::run(context, false),
        Some("--vstarstrap-uninstall") => return installer::run(context, true),
        _ => {}
    }
    #[cfg(windows)]
    if !single_instance::claim() {
        return;
    }
    let handlers: Box<tauri::ipc::InvokeHandler<tauri::Wry>> = Box::new(
        tauri::generate_handler![
            linker::rb_linker_get_config,
            linker::rb_linker_save_config,
            linker::rb_linker_start,
            linker::rb_linker_stop,
            linker::rb_linker_status,
            linker::rb_linker_qr,
            linker::rb_linker_logout,
            linker::danmaku_send,
            activity::recent_game_icon,
            overlay::island_signal,
            overlay::danmaku_signal,
            overlay::danmaku_input_close,
            overlay::configure_overlay,
            overlay::overlay_snapshot,
            overlay::overlay_room_icon,
            overlay::layout::save_overlay_layout,
            overlay::overlay_audio,
            overlay::overlay_action,
            overlay::overlay_temp,
            game_fonts::import_game_font,
            game_fonts::read_game_font,
            launch_window::set_launch_region,
            check_app_update,
            list_app_versions,
            stage_app_update,
            restart_for_update,
            load_backend_state,
            save_config,
            configure_activity,
            clear_history,
            clear_game_history,
            begin_launch,
            abort_launch,
            launch,
            stop_launch,
            check_update,
            reinstall_roblox,
            list_roblox_versions,
            install_roblox_version,
            scan_cache,
            clean_cache,
            scan_audio,
            clear_audio_cache,
            export_audio,
            cancel_audio_export,
            scan_images,
            clear_image_cache,
            export_images,
            cancel_image_export,
            import_background,
            remove_background,
            read_chosen_file,
            scan_mods,
            import_mod,
            open_mods_folder,
            export_diagnostics,
            open_url,
            account_status,
            account_login_start,
            account_login_poll,
            account_login_cancel,
            account_logout,
            account_switch,
            account_remove,
            friend_requests,
            respond_friend_request,
            friends_snapshot,
            set_friend_pinned,
            friend_join,
            open_roblox_profile,
            open_friends_window,
            apply_tray,
            preview_friend_notification,
            apply_friend_notify,
            accelerator::accelerator_status,
            notice_ready,
            notice_done,
            validate_fast_flags
        ]
    );
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(RuntimeState::default())
        .manage(overlay::Overlay::default())
        .manage(linker::Linker::default())
        .setup(|app| {
            i18n::load(app.handle());
            #[cfg(windows)]
            single_instance::watch(app.handle().clone());
            overlay::setup(app)?;
            let handle=app.handle().clone();
            thread::spawn(move ||watch_clients(handle));
            if let Err(error) = notice::build(app.handle()) {
                eprintln!("{error}");
            }
            if tray::enabled(app.handle()) {
                if let Err(error) = tray::sync(app.handle(), true) {
                    eprintln!("{error}");
                }
            }
            let notify = app.handle().clone();
            thread::spawn(move || account::watch_notifications(notify));
            Ok(())
        })
        .on_window_event(|window, event| {
            // With the tray icon enabled, closing the main window keeps
            // VStarstrap running in the tray; the tray menu can quit for real.
            if window.label() == "main" {
                if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                    if tray::enabled(window.app_handle()) {
                        api.prevent_close();
                        let _ = window.hide();
                    }
                }
            }
        })
        .invoke_handler(move |invoke| {
            let allowed = match invoke.message.webview_ref().label() {
                "main" => !matches!(invoke.message.command(), "island_signal" | "save_overlay_layout" | "overlay_room_icon"),
                "overlay" => matches!(invoke.message.command(), "overlay_snapshot" | "overlay_room_icon" | "overlay_audio" | "overlay_action" | "overlay_temp" | "save_overlay_layout"),
                "island" => invoke.message.command() == "island_signal",
                "danmaku" => invoke.message.command() == "danmaku_signal",
                "danmaku-input" => matches!(invoke.message.command(), "danmaku_signal" | "danmaku_send" | "danmaku_input_close"),
                // The friends window is our own local page. It needs the window
                // plugin (drag region, minimize/close) and events (launch results)
                // in addition to the friend/account commands, so treat it like the
                // main window instead of a game overlay.
                "friends" => !matches!(invoke.message.command(), "island_signal" | "save_overlay_layout" | "overlay_room_icon"),
                "notice" => matches!(invoke.message.command(), "notice_ready" | "notice_done" | "load_backend_state"),
                _ => false,
            };
            if !allowed {
                invoke.resolver.reject("游戏内窗口无权执行该操作");
                return true;
            }
            handlers(invoke)
        })
        .register_uri_scheme_protocol("vstarimage", |ctx, request| {
            let id = request.uri().path().trim_start_matches('/').to_string();
            match image_payload(ctx.app_handle(), &id) {
                Ok((bytes, mime)) => tauri::http::Response::builder()
                    .status(200)
                    .header(tauri::http::header::CONTENT_TYPE, mime)
                    .header(tauri::http::header::CACHE_CONTROL, "no-store")
                    .body(bytes)
                    .unwrap_or_else(|_| tauri::http::Response::new(Vec::new())),
                Err(_) => tauri::http::Response::builder()
                    .status(404)
                    .body(Vec::new())
                    .unwrap_or_else(|_| tauri::http::Response::new(Vec::new())),
            }
        })
        .register_uri_scheme_protocol("vstaraudio", |ctx, request| {
            let id = request.uri().path().trim_start_matches('/').to_string();
            let range = request
                .headers()
                .get(tauri::http::header::RANGE)
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned);
            match audio_payload(ctx.app_handle(), &id, range.as_deref()) {
                Ok((bytes, mime, range)) => {
                    let mut builder = tauri::http::Response::builder()
                        .status(if range.is_some() { 206 } else { 200 })
                        .header(tauri::http::header::CONTENT_TYPE, mime)
                        .header(tauri::http::header::ACCEPT_RANGES, "bytes")
                        .header(tauri::http::header::CACHE_CONTROL, "no-store");
                    if let Some((start, end, total)) = range {
                        builder = builder
                            .header(
                                tauri::http::header::CONTENT_RANGE,
                                format!("bytes {start}-{end}/{total}"),
                            )
                            .header(
                                tauri::http::header::CONTENT_LENGTH,
                                (end - start + 1).to_string(),
                            );
                    }
                    builder
                        .body(bytes)
                        .unwrap_or_else(|_| tauri::http::Response::new(Vec::new()))
                }
                Err(_) => tauri::http::Response::builder()
                    .status(404)
                    .body(Vec::new())
                    .unwrap_or_else(|_| tauri::http::Response::new(Vec::new())),
            }
        })
        .register_uri_scheme_protocol("vstarbg", |ctx, request| {
            let name = request.uri().path().trim_start_matches('/').to_string();
            match backgrounds::serve(ctx.app_handle(), &name) {
                Ok((bytes, mime)) => tauri::http::Response::builder()
                    .status(200)
                    .header(tauri::http::header::CONTENT_TYPE, mime)
                    .header(tauri::http::header::CACHE_CONTROL, "max-age=31536000, immutable")
                    // The WebView reads the image to derive a theme color from it.
                    .header(tauri::http::header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
                    .body(bytes)
                    .unwrap_or_else(|_| tauri::http::Response::new(Vec::new())),
                Err(_) => tauri::http::Response::builder()
                    .status(404)
                    .header(tauri::http::header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
                    .body(Vec::new())
                    .unwrap_or_else(|_| tauri::http::Response::new(Vec::new())),
            }
        })
        .build(context)
        .expect("error while building VStarstrap")
        .run(|app, event| {
            if matches!(event, tauri::RunEvent::Exit) {
                #[cfg(windows)]
                overlay::stop_trace();
                // Only a real exit, never an intercepted close, preview or minimize.
                if let Err(error) = apply_pending_update(app, false) {
                    eprintln!("VStarstrap 退出时未能更新：{error}");
                }
            }
        });
}

fn watch_clients(app: AppHandle) {
    let mut last: Option<Value> = None;
    let mut installations: Option<Value> = None;
    let mut tick: u32 = 0;
    loop {
        // Installation folders only change after an update; scanning PE headers
        // and shader directories every second is wasted work.
        if installations.is_none() || tick % 5 == 0 {
            if let Ok(value) = deployment::installations(&app) {
                installations = Some(value);
            }
        }
        tick = tick.wrapping_add(1);
        let mut snapshot = json!({});
        if let Some(installations) = &installations {
            snapshot["installations"] = installations.clone();
        }
        for (target, key) in [(Target::Player, "playerRunning"), (Target::Studio, "studioRunning")] {
            if let Ok(ids) = activity::running(target.exe()) {
                snapshot[key] = json!(!ids.is_empty());
            }
        }
        if last.as_ref() != Some(&snapshot) {
            last = Some(snapshot.clone());
            let _ = app.emit("vstarstrap:client-state", snapshot);
        }
        thread::sleep(Duration::from_secs(1));
    }
}

pub(crate) fn enabled(config:&Value,key:&str)->bool {config["integrations"][key].as_bool()==Some(true)}

fn launch_argument(mode:&str, place:Option<&str>)->Result<Option<String>,String>{
    match (mode,place){
        ("studio"|"player"|"multi",None)=>Ok(None),
        ("player"|"multi",Some(id)) if id.bytes().all(|b| b.is_ascii_digit()) && id.parse::<u64>().is_ok_and(|n|n>0 && n.to_string()==id)=>Ok(Some(format!("roblox://experiences/start?placeId={id}"))),
        _=>Err("启动模式或 Place ID 无效".into())
    }
}

/// Builds the Player join URI. Roblox rejects a link that carries both a game
/// instance and a private server access code ("Ambiguous key combination in
/// JSON for NotificationType::LAUNCH_GAME"), so the access code replaces the
/// job id whenever it is known.
fn join_uri(place:&str, job:Option<&str>, access_code:Option<&str>)->String{
    let mut uri=format!("roblox://experiences/start?placeId={place}");
    if let Some(code)=access_code {
        uri.push_str("&accessCode=");
        uri.push_str(code);
    } else if let Some(job)=job {
        uri.push_str("&gameInstanceId=");
        uri.push_str(job);
    }
    uri
}

fn launch_worker(app:&AppHandle,request:LaunchRequest)->Result<LaunchResult,String>{
    let state=app.state::<RuntimeState>();
    let _files=lock(&state.files);
    let config=&request.config;
    let studio=request.mode=="studio";
    let target=if studio {Target::Studio}else{Target::Player};
    let channel=normalize_channel(config["deployment"]["channel"].as_str().unwrap_or("LIVE"))?;
    // Safe launch: no FastFlags, no resource packs or custom fonts, no frame cap
    // override and no overlay/HUD; the client starts with its default argument.
    let safe=request.safe;
    overlay::set_safe_session(app,safe);
    let rejoining=!safe && request.rejoin_job.is_some();
    let auto=!rejoining && config["deployment"]["autoUpdate"].as_bool()!=Some(false);
    let pinned_key = if studio { "pinnedStudioVersion" } else { "pinnedPlayerVersion" };
    let pinned = deployment::normalize_pinned_version(
        config["deployment"][pinned_key].as_str().unwrap_or_default()
    )?;
    let pinned_opt = (!pinned.is_empty()).then_some(pinned.as_str());
    let arg=if safe { None } else { match request.rejoin_job.as_deref() {
        Some(job)=>Some(overlay::reconnect(app,job,request.rematch)?),
        None if request.from_protocol => protocol::startup()?,
        None=>{
            let mut arg=launch_argument(&request.mode,request.game_id.as_deref())?;
            if let (Some(uri),Some(job),Some(place))=(arg.as_mut(),request.job_id.as_deref().filter(|job| account::valid_job_id(job)),request.game_id.as_deref()) {
                let place_id=place.parse::<u64>().ok();
                let code=request.access_code.clone().or_else(|| place_id.and_then(|place| activity::private_join_access_code(place,job)));
                if let (Some(place),Some(code))=(place_id,code.as_deref()) { activity::remember_private_join(place,job,code); }
                *uri=join_uri(place,Some(job),code.as_deref());
            }
            arg
        }
    } };
    let mut warnings=Vec::new();
    if safe { warnings.push("安全启动：本次未应用 FastFlags、资源包、自定义字体与帧率上限，叠加层与状态胶囊已停用，启动参数使用默认值。".into()); }
    let running=activity::running(target.exe())?;
    let multi=!safe && !rejoining && !studio && (request.mode=="multi" || enabled(config,"multiInstance"));
    if !running.is_empty() && !multi {return Err(format!("{} 已在运行，请先关闭已有客户端再应用设置",target.exe()));}
    diagnostics::log_launch(app,&format!("启动请求：mode={} channel={} safe={} game={} job={} rejoining={}",request.mode,channel,safe,request.game_id.as_deref().unwrap_or("-"),request.job_id.as_deref().unwrap_or("-"),rejoining));
    progress(app,4,if safe {"安全启动 · 正在查找本地客户端"}else if auto {"正在检查 Roblox 版本"}else{"正在查找本地客户端"},&format!("{} · {channel}",target.api()))?;
    let mut prepared = tauri::async_runtime::block_on(deployment::prepare(app, target, &channel, auto, pinned_opt, &mut warnings))?;
    let mut retry = running.is_empty() && !prepared.rebuilt;
    let settings_path = loop {
        ensure_not_cancelled(app)?;
        let prior_warnings = warnings.len();
        let path = if running.is_empty() {
            apply_client_settings(app, target, &channel, &prepared.dir, config, &mut warnings, safe)?
        } else {
            warnings.push("已有 Player 正在运行，未改写使用中的设置或资源。新窗口由客户端决定是否保留。".into());
            None
        };
        // Hand the signed-in Roblox session to the client so Player and Studio
        // start signed in to the same account the launcher is using.
        if let Err(error)=account::seed_client_cookie(app) {
            warnings.push(format!("自动登录写入失败：{error}"));
        }
        match start_client(app, target, &prepared.dir, arg.as_deref(), &running)? {
            StartOutcome::Started => break path,
            StartOutcome::Broken(reason) if retry => {
                retry = false;
                // No accepted process survives. Resume cancellable preparation
                // and rebuild once; never recursively retry settings or apps.
                deployment::mark_failed_launch(&prepared.dir, target)?;
                lock(&state.launch).retry()?;
                progress(app, 4, "客户端未能启动，正在自动修复", &reason)?;
                warnings.truncate(prior_warnings);
                prepared = tauri::async_runtime::block_on(deployment::prepare(app, target, &channel, false, pinned_opt, &mut warnings))?;
                warnings.push("已修复客户端并重新启动".into());
            }
            StartOutcome::Broken(reason) if prepared.rebuilt => {
                return Err(format!("已重新安装并验证客户端，但仍无法启动：{reason}"));
            }
            StartOutcome::Broken(reason) => return Err(reason),
        }
    };
    for item in config["customApps"].as_array().into_iter().flatten().filter(|i|!rejoining && !safe && i["enabled"]==true){
        let path=PathBuf::from(item["path"].as_str().unwrap_or_default());
        if !local_exe(&path) || !path.is_file() || std::env::current_exe().is_ok_and(|p| p==path) {
            warnings.push(format!("跳过无效的联动程序：{}",path.display()));continue;
        }
        if let Err(e)=Command::new(&path).current_dir(path.parent().unwrap()).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn(){
            warnings.push(format!("联动程序启动失败：{}，{e}",path.display()));
        }
    }
    Ok(LaunchResult{started:true,mode:request.mode,settings_path,warnings})
}

fn apply_client_settings(app: &AppHandle, target: Target, channel: &str, dir: &Path,
    config: &Value, warnings: &mut Vec<String>, safe: bool) -> Result<Option<String>, String> {
    let studio = matches!(target, Target::Studio);
    let (allowed,_)=load_cached_allowlist(app);
    let validation=validate_flags_for_mode(if studio {"studio"}else{"player"},&config["fastFlags"],&allowed);
    warnings.extend(validation.warnings.iter().cloned());
    // Safe launch: nothing from the settings is written. An empty flag set makes
    // `resources::flags` restore whatever this launcher managed earlier.
    let accepted = if safe { json!({}) } else { validation.accepted.clone() };
    let flags_sub = if safe { "安全启动 · 不应用 FastFlags".to_string() } else { format!("{} 项 FastFlags", object_len(&accepted)) };
    progress(app,81,"正在准备客户端设置",&flags_sub)?;
    let data=data_dir(app)?;
    let backup=data.join("backups").join(target.api()).join(channel).join(dir.file_name().ok_or("版本目录无效")?);
    let settings_path=resources::flags(dir,&backup,&accepted)?;
    if !studio {
        ensure_not_cancelled(app)?;
        let resources_sub = if safe { "安全启动 · 跳过资源包与自定义字体".to_string() } else { game_fonts::display_name(config).to_string() };
        progress(app,87,"正在应用资源包与字体",&resources_sub)?;
        // Safe launch passes a config that selects no mods and the default font,
        // so `resources::apply` restores any previously applied overlay and adds
        // nothing new.
        let safe_config = json!({"mods": [], "font": "Builder Sans", "fontScope": "all", "customFont": Value::Null});
        let resources_config = if safe { &safe_config } else { config };
        warnings.extend(resources::apply(&mods_root(app)?,&data.join("fonts"),dir,&backup,resources_config,&||ensure_not_cancelled(app))?);
        ensure_not_cancelled(app)?;
        let fps=if safe {0} else {config["engine"]["fps"].as_u64().unwrap_or_default()};
        if let Some(root)=roblox_root(){
            if let Err(error)=resources::fps(&root.join("GlobalBasicSettings_13.xml"),&data.join("original-fps.json"),fps){warnings.push(error);}
        }
    }
    Ok(settings_path)
}

enum StartOutcome { Started, Broken(String) }

fn repairable_spawn(error: &std::io::Error) -> bool {
    // Missing file/path/module, bad image, missing entry point or DLL init failure.
    // In particular, never download again for access denied or system policy.
    matches!(error.raw_os_error(), Some(2 | 3 | 126 | 127 | 193 | 216 | 267 | 1114))
}

fn repairable_exit(code: Option<i32>) -> bool {
    // An orderly exit (including a console close) is not evidence of a crash.
    code.is_some_and(|n| n != 0 && n as u32 != 0xc000013a)
}

fn start_client(app: &AppHandle, target: Target, dir: &Path, arg: Option<&str>, running: &[u32])
    -> Result<StartOutcome, String> {
    progress(app, 96, "正在启动客户端", target.exe())?;
    let mut command = Command::new(dir.join(target.exe()));
    command.current_dir(dir);
    if let Some(arg) = arg { command.arg(arg); }
    // Cancellation and crossing the process boundary are mutually exclusive.
    lock(&app.state::<RuntimeState>().launch).submit()?;
    let mut child = match command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
        Ok(child) => child,
        Err(error) => {
            let reason = format!("无法启动 {}：{error}", target.exe());
            return if repairable_spawn(&error) { Ok(StartOutcome::Broken(reason)) } else { Err(reason) };
        }
    };
    let _ = progress(app, 98, "正在打开客户端", target.exe());
    thread::sleep(Duration::from_millis(if running.is_empty() { 1200 } else { 3000 }));
    if let Some(exit) = child.try_wait().map_err(io_error)? {
        let reason = format!("客户端已提前退出（{exit}）");
        return if repairable_exit(exit.code()) { Ok(StartOutcome::Broken(reason)) } else { Err(reason) };
    }
    if !running.is_empty() {
        let now = activity::running(target.exe())?;
        if !now.contains(&child.id()) || !running.iter().any(|pid| now.contains(pid)) {
            return Err("未检测到两个同时运行的 Player，当前版本可能不支持多开".into());
        }
    }
    Ok(StartOutcome::Started)
}

fn local_exe(path:&Path)->bool {
    path.is_absolute() && path.extension().is_some_and(|s|s.eq_ignore_ascii_case("exe"))
        && !path.to_string_lossy().starts_with([ '\\','/' ]) && path.parent().is_some()
}

pub(crate) fn progress(app:&AppHandle,pct:u8,title:&str,sub:&str)->Result<(),String>{
    let cancellable = matches!(*lock(&app.state::<RuntimeState>().launch), Phase::Preparing | Phase::Updating);
    app.emit("vstarstrap:launch-progress", LaunchProgress {
        visible: true, cancellable, pct, title: title.into(), sub: sub.into(),
        log_line: format!("{pct}% · {title} · {sub}"),
    }).map_err(|e| e.to_string())
}

fn toast(app:&AppHandle,text:&str){
    let _=app.emit("vstarstrap:toast",ToastEvent{text:text.into(),icon:"alert".into()});
}

pub(crate) fn default_config() -> Value {
    json!({
        "schemaVersion": 4,
        "language": "zh-CN",
        "theme": {
            "color": "#C9B6F2",
            "scheme": "dark",
            "variant": "vibrant",
            "expressiveMotion": true,
            "splashStyle": "m3e",
            "followSystem": false
        },
        "overlay": overlay::Preferences::default(),
        "integrations": {
            "activityTracking": true,
            "serverLocation": true,
            "discordRpc": false,
            "discordAppId": "",
            "discordJoin": false,
            "multiInstance": false,
            "boosterCheck": false
        },
        "customApps": [],
        "engine": {
            "fps": 0,
            "renderer": "Automatic",
            "lighting": "Game",
            "texture": "Auto",
            "msaa": "Auto",
            "disableShadows": false,
            "disableAltEnter": false
        },
        "fastFlags": {},
        "font": "Builder Sans",
        "fontScope": "all",
        "customFont": null,
        "mods": [],
        "deployment": { "channel": "LIVE", "autoUpdate": true, "pinnedPlayerVersion": "", "pinnedStudioVersion": "" },
        "recentGames": [],
        "gameHistory": [],
        "gameStats": [],
        "playDaily": [],
        "lastServer": null,
        "friendsPinned": [],
        "trayIcon": true,
        "friendsNotify": true,
        "friendsNotifyGameOnly": false,
        "friendsNotifyInGameOnly": false,
        "friendsNotifyPinnedOnly": false,
        "backgrounds": {
            "ui": { "image": "", "fill": "auto", "blur": 0, "opacity": 100 },
            "launch": { "image": "", "fill": "auto", "blur": 0, "opacity": 100 }
        }
    })
}

fn config_path(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_config_dir()
        .map_err(|e| format!("无法定位 VStarstrap 配置目录: {e}"))?;
    guard_path(&dir.join("config.json"))?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join("config.json"))
}

fn mods_root(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_local_data_dir()
        .map_err(|e| format!("无法定位 VStarstrap 数据目录: {e}"))?
        .join("mods");
    guard_path(&dir)?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

fn read_config(app: &AppHandle) -> Result<Value, String> {
    let path = config_path(app)?;
    if !path.exists() {
        return Ok(default_config());
    }
    let text = fs::read_to_string(&path).map_err(|e| format!("读取配置失败: {e}"))?;
    let parsed=serde_json::from_str::<Value>(&text).map_err(|e|format!("配置损坏，保留原文件 {}：{e}",path.display()))?;
    normalize_config(parsed)
}

fn normalize_config(mut cfg:Value)->Result<Value,String>{
    if !cfg.is_object(){return Err("配置必须是 JSON 对象".into());}
    if let Some(rows)=cfg["fastFlags"].as_array(){
        let mut map=Map::new();
        for row in rows {
            let name=row["name"].as_str().ok_or("旧版 FastFlag 缺少名称")?;
            map.insert(name.into(),row["value"].clone());
        }
        cfg["fastFlags"]=Value::Object(map);
    }
    // Keep the scope of existing, explicitly configured Builder Sans overrides.
    if cfg.get("fontScope").is_none() && matches!(cfg["font"].as_str(),Some("Inter"|"Noto Sans SC"|"JetBrains Mono")) {
        cfg["fontScope"] = json!("builder");
    }
    // Before configurable pills, `hud` only affected the location, never recording.
    if let Some(old) = cfg["overlay"]["hud"].as_bool().filter(|_| cfg["overlay"].get("hudRegion").is_none()) {
        cfg["overlay"]["hudRegion"]=json!(old);
        cfg["overlay"]["hud"]=json!(true);
    }
    let old_schema = cfg.get("schemaVersion").and_then(Value::as_u64);
    let mut cfg=merge_defaults(default_config(),cfg);
    // 0.6.0 turns activity tracking and server location on by default. Older
    // saved configs that still carry the pre-0.6 schema get the new defaults
    // once; configs without a schema come from the settings form and are kept.
    if old_schema.is_some_and(|version| version < 4) {
        cfg["integrations"]["activityTracking"]=json!(true);
        cfg["integrations"]["serverLocation"]=json!(true);
    }
    cfg["schemaVersion"]=json!(4);
    if !matches!(cfg["language"].as_str(),Some("zh-CN"|"zh-TW"|"en")) {
        cfg["language"]=json!("zh-CN");
    }
    for field in ["theme","engine","integrations","deployment","fastFlags"]{
        if !cfg[field].is_object(){return Err(format!("配置项 {field} 必须是对象"));}
    }
    for field in ["mods","customApps","recentGames","gameHistory","gameStats","playDaily"]{
        if !cfg[field].as_array().is_some_and(|a|a.iter().all(Value::is_object)) {return Err(format!("配置项 {field} 格式错误"));}
    }
    if !cfg["friendsPinned"].as_array().is_some_and(|a|a.iter().all(Value::is_u64)) {return Err("配置项 friendsPinned 格式错误".into());}
    if !cfg["engine"]["fps"].as_u64().is_some_and(|fps|fps<=360 || fps==resources::FPS_UNLIMITED){return Err("帧率必须在 0–360 内".into());}
    let theme=&cfg["theme"];
    if !theme["color"].as_str().and_then(|s|s.strip_prefix('#')).is_some_and(|s|s.len()==6 && s.bytes().all(|b|b.is_ascii_hexdigit()))
        || !matches!(theme["scheme"].as_str(),Some("dark"|"light"))
        || !matches!(theme["variant"].as_str(),Some("tonal-spot"|"vibrant"|"expressive"|"monochrome"))
        || !matches!(theme["splashStyle"].as_str(),Some("m3e"|"fluent"|"vista"|"minimal"))
        || !theme["followSystem"].is_boolean() {return Err("外观配置无效".into());}
    match &cfg["lastServer"] {
        Value::Null => {}
        Value::Object(entry) => {
            let valid_place = entry["placeId"].as_str().is_some_and(|id| !id.is_empty() && id.len() <= 20 && id.bytes().all(|b| b.is_ascii_digit()));
            let valid_job = entry["jobId"].as_str().is_some_and(|job| job.is_empty() || ((8..=64).contains(&job.len()) && job.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')));
            let valid_title = entry["title"].as_str().is_some_and(|title| title.len() <= 200);
            if !valid_place || !valid_job || !valid_title { return Err("配置项 lastServer 格式错误".into()); }
        }
        _ => return Err("配置项 lastServer 格式错误".into()),
    }
    for key in ["activityTracking","serverLocation","discordRpc","discordJoin","multiInstance","boosterCheck"] {
        if !cfg["integrations"][key].is_boolean(){return Err(format!("集成开关 {key} 格式错误"));}
    }
    for key in ["friendsNotify","friendsNotifyGameOnly","friendsNotifyInGameOnly","friendsNotifyPinnedOnly","trayIcon"] {
        if !cfg[key].is_boolean(){return Err(format!("配置项 {key} 格式错误"));}
    }
    if !enabled(&cfg,"activityTracking"){cfg["integrations"]["serverLocation"]=json!(false);cfg["integrations"]["discordRpc"]=json!(false);}
    if !enabled(&cfg,"discordRpc"){cfg["integrations"]["discordJoin"]=json!(false);}
    let overlay:overlay::Preferences=serde_json::from_value(cfg["overlay"].clone()).map_err(|_|"游戏内菜单设置无效")?;
    overlay.validate()?;
    cfg["overlay"]=json!(overlay);
    if !cfg["backgrounds"].is_object() { return Err("背景图片配置无效".into()); }
    for (target, prefix) in [("ui","ui-"),("launch","launch-")] {
        let item = &cfg["backgrounds"][target];
        let image = item["image"].as_str().unwrap_or("\u{0}");
        let valid_image = image.is_empty()
            || (image.len() <= 96
                && image.starts_with(prefix)
                && image.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.'));
        if !item.is_object()
            || !valid_image
            || !matches!(item["fill"].as_str(), Some("auto"|"tile"|"center"|"stretch"))
            || !item["blur"].as_u64().is_some_and(|v| v <= 30)
            || !item["opacity"].as_u64().is_some_and(|v| v <= 100)
        {
            return Err("背景图片配置无效".into());
        }
    }
    game_fonts::validate_config(&cfg)?;
    let channel=normalize_channel(cfg["deployment"]["channel"].as_str().unwrap_or_default())?;
    cfg["deployment"]["channel"]=json!(channel);
    for key in ["pinnedPlayerVersion", "pinnedStudioVersion"] {
        let pinned = deployment::normalize_pinned_version(cfg["deployment"][key].as_str().unwrap_or_default())?;
        cfg["deployment"][key] = json!(pinned);
    }
    let id=cfg["integrations"]["discordAppId"].as_str().unwrap_or_default();
    if enabled(&cfg,"discordRpc") && !valid_discord_id(id) {
        return Err("请在「集成」中填写 Discord Application ID，或关闭 Discord 状态".into());
    }
    let invalid=validate_flags_for_mode("studio",&cfg["fastFlags"],&[]).rejected;
    if !invalid.is_empty() || object_len(&cfg["fastFlags"])>4096 {return Err("FastFlags 名称、值或数量无效".into());}
    Ok(cfg)
}

fn merge_defaults(defaults: Value, current: Value) -> Value {
    match (defaults, current) {
        (Value::Object(mut defaults), Value::Object(current)) => {
            for (key, value) in current {
                defaults.insert(
                    key.clone(),
                    if let Some(default_value) = defaults.get(&key).cloned() {
                        merge_defaults(default_value, value)
                    } else {
                        value
                    },
                );
            }
            Value::Object(defaults)
        }
        (_, current) => current,
    }
}

fn write_config(app: &AppHandle, config: &Value) -> Result<(), String> {
    let path = config_path(app)?;
    write_json_atomic(&path, config)
}

fn write_json_atomic(path: &Path, value: &Value) -> Result<(), String> {
    let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    write_text_atomic(path, &format!("{text}\n"))
}

fn write_text_atomic(path:&Path,text:&str)->Result<(),String>{write_bytes(path,text.as_bytes())}

fn write_bytes(path:&Path,bytes:&[u8])->Result<(),String>{
    guard_path(path)?;
    let parent=path.parent().ok_or("文件路径无效")?;
    fs::create_dir_all(parent).map_err(io_error)?;
    let mut tmp=tempfile::NamedTempFile::new_in(parent).map_err(io_error)?;
    tmp.write_all(bytes).map_err(io_error)?;
    tmp.as_file().sync_all().map_err(io_error)?;
    tmp.persist(path).map_err(|e|format!("写入 {} 失败：{e}",path.display()))?;
    Ok(())
}

pub(crate) fn recent_games_from_config(config: &Value) -> Vec<RecentGame> {
    serde_json::from_value(config.get("recentGames").cloned().unwrap_or_else(|| json!([])))
        .unwrap_or_default()
}

pub(crate) fn game_history_from_config(config: &Value) -> Vec<GameHistoryEntry> {
    serde_json::from_value(config.get("gameHistory").cloned().unwrap_or_else(|| json!([])))
        .unwrap_or_default()
}

pub(crate) fn game_stats_from_config(config: &Value) -> Vec<GameStat> {
    serde_json::from_value(config.get("gameStats").cloned().unwrap_or_else(|| json!([])))
        .unwrap_or_default()
}

pub(crate) fn play_daily_from_config(config: &Value) -> Vec<DayStat> {
    serde_json::from_value(config.get("playDaily").cloned().unwrap_or_else(|| json!([])))
        .unwrap_or_default()
}

/// Adds one day's totals to a daily series, keeping it sorted and bounded.
pub(crate) fn add_day_stat(days: &mut Vec<DayStat>, date: &str, secs: u64, sessions: u64, home_secs: u64) {
    if secs == 0 && sessions == 0 && home_secs == 0 { return; }
    match days.iter_mut().find(|day| day.date == date) {
        Some(day) => {
            day.secs = day.secs.saturating_add(secs);
            day.sessions = day.sessions.saturating_add(sessions);
            day.home_secs = day.home_secs.saturating_add(home_secs);
        }
        None => days.push(DayStat { date: date.to_owned(), secs, sessions, home_secs }),
    }
    days.sort_by(|a, b| a.date.cmp(&b.date));
    if days.len() > 366 {
        let extra = days.len() - 366;
        days.drain(0..extra);
    }
}

fn roblox_root() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).map(|p| p.join("Roblox"))
}

fn cache_candidates(app:&AppHandle)->Vec<(String,PathBuf)>{
    let mut candidates=Vec::new();
    if let Some(root)=roblox_root(){
        for (name,dir) in [("Roblox 日志","logs"),("Roblox 下载缓存","Downloads")] {candidates.push((name.into(),root.join(dir)));}
    }
    if let Ok(dir)=data_dir(app){candidates.push(("VStarstrap 安装包缓存".into(),dir.join("packages")));}
    candidates
}

fn scan_cache_internal(app: &AppHandle) -> Result<Vec<CacheItem>, String> {
    let mut result = Vec::new();
    for (name, path) in cache_candidates(app) {
        if !path.is_dir() || guard_path(&path).is_err()
        {
            continue;
        }
        let size_mb = bytes_to_mb(directory_size(&path));
        result.push(CacheItem {
            id: stable_id(&path),
            name,
            path: path.display().to_string(),
            size_mb,
            selected: path.ends_with("packages"),
        });
    }
    Ok(result)
}

fn directory_size(path: &Path) -> u64 {
    let Ok(metadata) = fs::symlink_metadata(path) else {
        return 0;
    };
    if is_link(&metadata) {
        return 0;
    }
    if metadata.is_file() {
        return metadata.len();
    }
    if !metadata.is_dir() { return 0; }
    let Ok(entries) = fs::read_dir(path) else {
        return 0;
    };
    entries
        .flatten()
        .map(|entry| directory_size(&entry.path()))
        .sum()
}

fn bytes_to_mb(bytes: u64) -> f64 {
    let value = bytes as f64 / 1024.0 / 1024.0;
    (value * 10.0).round() / 10.0
}

fn scan_mods_internal(app: &AppHandle, config: &Value) -> Result<Vec<ModItem>, String> {
    let root = mods_root(app)?;
    let enabled = config
        .get("mods")
        .and_then(Value::as_array)
        .map(|mods| {
            mods.iter()
                .filter(|m|m["enabled"].as_bool()==Some(true))
                .filter_map(|mod_item| {
                    mod_item
                        .get("id")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                        .or_else(|| mod_item.get("name").and_then(Value::as_str).map(str::to_string))
                })
                .collect::<HashSet<_>>()
        })
        .unwrap_or_default();

    let mut result = Vec::new();
    for entry in fs::read_dir(root).map_err(|e| e.to_string())?.flatten() {
        let path = entry.path();
        let Ok(metadata) = fs::symlink_metadata(&path) else {
            continue;
        };
        if is_link(&metadata) || !metadata.is_dir() || entry.file_name().to_string_lossy().starts_with(".import-") {
            continue;
        }
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("未命名 Mod")
            .to_string();
        let id = format!("mod-{}", stable_id(&path));
        let desc = read_mod_description(&path).unwrap_or_else(|| "本地资源覆盖包".to_string());
        let file_count = count_files(&path).saturating_sub(u64::from(path.join("mod.json").is_file()));
        let size = format_bytes(directory_size(&path));
        let is_enabled = enabled.contains(&id) || enabled.contains(&name);
        result.push(ModItem {
            id,
            name,
            desc,
            files: file_count,
            size,
            enabled: is_enabled,
        });
    }
    result.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    Ok(result)
}

pub(crate) fn read_mod_description(path: &Path) -> Option<String> {
    let manifest = path.join("mod.json");
    guard_path(&manifest).ok()?;
    if fs::metadata(&manifest).ok()?.len()>65536 {return None;}
    let text = fs::read_to_string(manifest).ok()?;
    let value = serde_json::from_str::<Value>(&text).ok()?;
    value
        .get("description")
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn count_files(path: &Path) -> u64 {
    let Ok(metadata) = fs::symlink_metadata(path) else {
        return 0;
    };
    if is_link(&metadata) {
        return 0;
    }
    if metadata.is_file() {
        return 1;
    }
    fs::read_dir(path)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| count_files(&entry.path()))
        .sum()
}

fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 * 1024 {
        format!("{} KB", (bytes as f64 / 1024.0).ceil() as u64)
    } else {
        format!("{:.1} MB", bytes as f64 / 1024.0 / 1024.0)
    }
}

pub(crate) fn stable_id(path: &Path) -> String {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    path.to_string_lossy().to_lowercase().hash(&mut hasher);
    format!("{:x}", hasher.finish())
}

fn allowlist_cache_path(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app
        .path()
        .app_config_dir()
        .map_err(|e| e.to_string())?
        .join("player-fastflags.json"))
}

fn load_cached_allowlist(app: &AppHandle) -> (Vec<String>, Option<String>) {
    let fallback = PLAYER_ALLOWED_FLAGS.iter().map(|value| value.to_string()).collect::<Vec<_>>();
    let Ok(path) = allowlist_cache_path(app) else {
        return (fallback, None);
    };
    let Ok(text) = fs::read_to_string(path) else {
        return (fallback, None);
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return (fallback, None);
    };
    let flags = value
        .get("flags")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .filter(|flag| is_valid_flag_name(flag))
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .filter(|items| items.len() >= 12)
        .unwrap_or(fallback);
    let updated_at = value
        .get("updatedAt")
        .and_then(Value::as_str)
        .map(str::to_string);
    (flags, updated_at)
}

fn refresh_player_allowlist_background(app: AppHandle) {
    thread::spawn(move || {
        let result = fetch_player_allowlist();
        let Ok(flags) = result else {
            return;
        };
        let updated_at = Utc::now().to_rfc3339();
        let value = json!({ "source": "Roblox DevForum", "updatedAt": updated_at, "flags": flags });
        let Ok(path) = allowlist_cache_path(&app) else {
            return;
        };
        if write_json_atomic(&path, &value).is_ok() {
            let _ = app.emit("vstarstrap:allowlist-updated", value);
        }
    });
}

fn fetch_player_allowlist() -> Result<Vec<String>, String> {
    let topic: Value = Client::builder()
        .timeout(Duration::from_secs(10))
        .user_agent("VStarstrap/0.1 (FastFlag allowlist reader)")
        .build()
        .map_err(|e| e.to_string())?
        .get("https://devforum.roblox.com/t/allowlist-for-local-client-configuration-via-fast-flags/3966569.json")
        .send()
        .map_err(|e| e.to_string())?
        .error_for_status()
        .map_err(|e| e.to_string())?
        .json()
        .map_err(|e| e.to_string())?;
    let post = topic
        .pointer("/post_stream/posts")
        .and_then(Value::as_array)
        .and_then(|posts| {
            posts.iter().find(|post| {
                post.get("username").and_then(Value::as_str) == Some("Roblox")
            })
        })
        .and_then(|post| post.get("cooked").and_then(Value::as_str))
        .ok_or_else(|| "Roblox FastFlag 公告格式已更改".to_string())?;
    let pattern = regex::Regex::new(r"<li>\s*((?:DFFlag|DFInt|FFlag|FInt|FString)[A-Za-z0-9_]*)\s*</li>")
        .map_err(|e| e.to_string())?;
    let mut flags = pattern
        .captures_iter(post)
        .filter_map(|capture| capture.get(1).map(|value| value.as_str().to_string()))
        .collect::<Vec<_>>();
    flags.sort();
    flags.dedup();
    if flags.len() < 12 {
        return Err("Roblox FastFlag 公告返回的允许列表不完整".to_string());
    }
    Ok(flags)
}

fn is_valid_flag_name(flag: &str) -> bool {
    !flag.is_empty()
        && flag.len() <= 160
        && flag
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == '_')
        && flag.chars().next().is_some_and(|character| character.is_ascii_alphabetic())
}

fn ensure_not_cancelled(app: &AppHandle) -> Result<(), String> {
    match *lock(&app.state::<RuntimeState>().launch) {
        Phase::Cancelled => Err("启动流程已取消".into()),
        Phase::UpdateCancelled => Err("更新已取消".into()),
        _ => Ok(()),
    }
}

fn validate_flags_for_mode(mode: &str, flags: &Value, allowed_flags: &[String]) -> FlagValidation {
    let mut accepted = Map::new();
    let mut rejected = Vec::new();
    let mut warnings = Vec::new();
    let Some(object) = flags.as_object() else {
        return FlagValidation {
            accepted: json!({}),
            rejected: vec!["fastFlags 不是 JSON 对象".to_string()],
            warnings: vec!["FastFlags 已忽略".to_string()],
            allowed: allowed_flags.to_vec(),
        };
    };

    for (key, value) in object {
        let valid_name = is_valid_flag_name(key);
        let valid_value = matches!(value, Value::Bool(_) | Value::Number(_) | Value::String(_))
            && value.as_str().map(|text| text.len() <= 1024).unwrap_or(true);
        if valid_name && valid_value {
            accepted.insert(key.clone(), value.clone());
        } else {
            rejected.push(key.clone());
        }
    }
    if mode == "player" && object.iter().any(|(key,value)| {
        is_valid_flag_name(key)
            && (matches!(value, Value::Bool(_) | Value::Number(_) | Value::String(_))
                && value.as_str().map(|text|text.len()<=1024).unwrap_or(true))
            && !allowed_flags.iter().any(|flag|flag==key)
    }) {
        warnings.push("Player 将尝试写入允许列表外的 FastFlags；Roblox 可能忽略这些设置".to_string());
    }
    if mode == "player" && !rejected.is_empty() {
        warnings.push("Player 有格式无效的 FastFlags，已跳过这些项目".to_string());
    }
    if mode == "studio" && !object.is_empty() {
        warnings.push("Studio 设置将写入本地 ClientAppSettings.json，请以 Studio 内置 Flag Editor 的实际结果为准".to_string());
    }
    FlagValidation {
        accepted: Value::Object(accepted),
        rejected,
        warnings,
        allowed: allowed_flags.to_vec(),
    }
}

fn object_len(value: &Value) -> usize {
    value.as_object().map(Map::len).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::{add_day_stat, join_uri, normalize_config};

    #[test]
    fn private_server_links_never_mix_instance_and_access_code() {
        let link = join_uri(
            "113024561482870",
            Some("8ef08afc-7d9a-4f97-af0b-28b088eba29c"),
            Some("abcd-1234"),
        );
        assert_eq!(link, "roblox://experiences/start?placeId=113024561482870&accessCode=abcd-1234");
        assert!(!link.contains("gameInstanceId"));
    }

    #[test]
    fn public_joins_keep_the_job_id() {
        let job = "8ef08afc-7d9a-4f97-af0b-28b088eba29c";
        assert_eq!(
            join_uri("94895358436991", Some(job), None),
            format!("roblox://experiences/start?placeId=94895358436991&gameInstanceId={job}")
        );
        assert_eq!(
            join_uri("94895358436991", None, None),
            "roblox://experiences/start?placeId=94895358436991"
        );
    }

    #[test]
    fn day_stats_merge_sort_and_keep_a_year() {
        let mut days = Vec::new();
        add_day_stat(&mut days, "2026-12-30", 60, 1, 0);
        add_day_stat(&mut days, "2026-12-31", 120, 2, 30);
        add_day_stat(&mut days, "2026-12-30", 40, 1, 10);
        assert_eq!(days.len(), 2);
        assert_eq!(days[0].date, "2026-12-30");
        assert_eq!(days[0].secs, 100);
        assert_eq!(days[0].sessions, 2);
        assert_eq!(days[0].home_secs, 10);
        for index in 0..400 {
            add_day_stat(&mut days, &format!("2026-{index:03}"), 1, 1, 0);
        }
        assert_eq!(days.len(), 366);
    }

    #[test]
    fn older_configs_turn_activity_tracking_on_once() {
        let old = serde_json::json!({
            "schemaVersion": 3,
            "integrations": {"activityTracking": false, "serverLocation": false}
        });
        let config = normalize_config(old).unwrap();
        assert_eq!(config["integrations"]["activityTracking"], true);
        assert_eq!(config["integrations"]["serverLocation"], true);
        assert_eq!(config["schemaVersion"], 4);
        // Settings-form saves carry no schemaVersion and keep the user's choices.
        let form = serde_json::json!({
            "integrations": {"activityTracking": false, "serverLocation": false}
        });
        let config = normalize_config(form).unwrap();
        assert_eq!(config["integrations"]["activityTracking"], false);
        assert_eq!(config["integrations"]["serverLocation"], false);
    }
}

