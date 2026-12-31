//! Follow only fresh Player log records. No log line, job ID or server IP is persisted.
mod experience;
use super::*;
use experience::{Catalog, Experience};
use regex::Regex;
use std::io::{Read, Seek, SeekFrom};
use std::net::Ipv4Addr;
use std::sync::{mpsc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

#[cfg(windows)]
pub(super) fn running(exe:&str)->Result<Vec<u32>,String> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::{Foundation::INVALID_HANDLE_VALUE, System::Diagnostics::ToolHelp::*};
    // The snapshot is read-only. It contains process names and IDs, not process memory.
    let raw=unsafe{CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS,0)};
    if raw==INVALID_HANDLE_VALUE {return Err(io_error(std::io::Error::last_os_error()));}
    let handle=unsafe{OwnedHandle::from_raw_handle(raw)};
    let mut entry=PROCESSENTRY32W{dwSize:std::mem::size_of::<PROCESSENTRY32W>() as u32,..Default::default()};
    let mut more=unsafe{Process32FirstW(handle.as_raw_handle(),&mut entry)};
    let mut ids=Vec::new();
    while more!=0 {
        let end=entry.szExeFile.iter().position(|&c|c==0).unwrap_or(entry.szExeFile.len());
        if String::from_utf16_lossy(&entry.szExeFile[..end]).eq_ignore_ascii_case(exe) {ids.push(entry.th32ProcessID);}
        more=unsafe{Process32NextW(handle.as_raw_handle(),&mut entry)};
    }
    Ok(ids)
}

#[cfg(not(windows))]
pub(super) fn running(_: &str)->Result<Vec<u32>,String>{Err("仅支持 Windows".into())}

// Never bootstrap a newly opened Player from a previous process's crash log.
#[cfg(windows)]
fn player_started(pid:u32)->Option<SystemTime> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::{Foundation::FILETIME, System::Threading::*};
    unsafe {
        let handle=OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION,0,pid);
        if handle.is_null() {return None;}
        let handle=OwnedHandle::from_raw_handle(handle);
        let [mut created,mut exited,mut kernel,mut user]=[FILETIME::default();4];
        if GetProcessTimes(handle.as_raw_handle(),&mut created,&mut exited,&mut kernel,&mut user)==0 {return None;}
        let ticks=(u64::from(created.dwHighDateTime)<<32) | u64::from(created.dwLowDateTime);
        // FILETIME counts 100 ns ticks from 1601; log timestamps are RFC 3339.
        let micros=ticks.checked_sub(116_444_736_000_000_000)?/10;
        SystemTime::UNIX_EPOCH.checked_add(Duration::from_micros(micros))
    }
}
#[cfg(not(windows))]
fn player_started(_:u32)->Option<SystemTime>{None}

#[derive(Clone, Default)]
pub(super) struct Preferences {
    since: Option<SystemTime>,
    location: bool,
    discord: Option<String>,
    join: bool,
}

pub(super) fn configure(app:&AppHandle,config:&Value){
    overlay::tracking(app,config);
    let state=app.state::<RuntimeState>();
    if !enabled(config,"activityTracking") {
        *lock(&state.tracking)=Preferences::default();
        let _=app.emit("vstarstrap:activity",ActivityEvent{active:false,changed:false,title:String::new(),region:String::new()});
        return;
    }
    {
        let mut prefs=lock(&state.tracking);
        prefs.since.get_or_insert_with(SystemTime::now);
        prefs.location=enabled(config,"serverLocation");
        prefs.discord=if enabled(config,"discordRpc") {
            let id=config["integrations"]["discordAppId"].as_str().unwrap_or_default();
            valid_discord_id(id)
                .then(||id.to_owned())
        } else {None};
        prefs.join=enabled(config,"discordJoin");
    }
    if !state.watcher.swap(true,Ordering::AcqRel) {
        let app=app.clone();
        thread::spawn(move ||watch(app));
    }
}

#[derive(Default)]
struct Tail { path: PathBuf, offset: u64, partial: Vec<u8> }

impl Tail {
    fn newest(root:&Path,since:Option<SystemTime>)->Option<PathBuf>{
        guard_path(root).ok()?;
        fs::read_dir(root).ok()?.flatten().filter_map(|entry| {
            let name=entry.file_name().to_string_lossy().to_ascii_lowercase();
            if !name.contains("_player_") || name.contains("crashhandler") || !name.ends_with(".log"){return None;}
            let meta=fs::symlink_metadata(entry.path()).ok()?;
            if is_link(&meta) || !meta.is_file() || since.is_some_and(|since|meta.modified().ok().is_none_or(|modified|modified<since)) {return None;}
            Some((meta.created().ok()?,entry.path()))
        }).max().map(|(_,p)|p)
    }

    fn read(&mut self,path:PathBuf,initial_lookback:u64)->std::io::Result<(bool,Vec<u8>)>{
        let mut file=fs::File::open(&path)?;
        let len=file.metadata()?.len();
        let rotated=self.path!=path || len<self.offset;
        if rotated {
            self.path=path;
            self.partial.clear();
            self.offset=len.saturating_sub(initial_lookback);
        }
        file.seek(SeekFrom::Start(self.offset))?;
        let limit=if rotated {initial_lookback}else{1024*1024};
        self.offset+=file.take(limit).read_to_end(&mut self.partial)? as u64;
        let end=self.partial.iter().rposition(|&b|b==b'\n').map_or(0,|p|p+1);
        let full=self.partial.drain(..end).collect();
        if self.partial.len()>65536 {self.partial.clear();}
        Ok((rotated,full))
    }
}

/// Joins VStarstrap started into a friend's private server. Modern Player logs
/// do not mark them, so remember the room for a while.
struct PrivateJoin {
    place: u64,
    job: String,
    code: String,
    expires: Instant,
}

fn private_joins() -> &'static Mutex<Vec<PrivateJoin>> {
    static JOINS: OnceLock<Mutex<Vec<PrivateJoin>>> = OnceLock::new();
    JOINS.get_or_init(|| Mutex::new(Vec::new()))
}

pub(crate) fn remember_private_join(place: u64, job: &str, code: &str) {
    let mut joins = lock(private_joins());
    let now = Instant::now();
    joins.retain(|join| join.expires > now && !(join.place == place && join.job.eq_ignore_ascii_case(job)));
    joins.push(PrivateJoin {
        place,
        job: job.to_ascii_lowercase(),
        code: code.to_owned(),
        expires: now + Duration::from_secs(6 * 60 * 60),
    });
    if joins.len() > 16 {
        joins.remove(0);
    }
}

fn is_private_join(place: u64, job: &str) -> bool {
    let now = Instant::now();
    lock(private_joins())
        .iter()
        .any(|join| join.place == place && join.expires > now && job.eq_ignore_ascii_case(&join.job))
}

/// The access code of a private room this session launched into recently.
pub(crate) fn private_join_access_code(place: u64, job: &str) -> Option<String> {
    let now = Instant::now();
    lock(private_joins())
        .iter()
        .find(|join| join.place == place && join.expires > now && job.eq_ignore_ascii_case(&join.job))
        .map(|join| join.code.clone())
}

struct Candidate {
    place: u64,
    universe: Option<u64>,
    job: String,
    ip: Ipv4Addr,
    relay: Option<(u16, i64)>, // port and Player's UDMUX timestamp in milliseconds
    metrics: overlay::Metrics,
    seen: Instant,
    started: i64,
    restricted: bool,
    reserved: bool,
}

struct PlayTime {
    universe: u64,
    started: i64,
    teleported: Option<i64>,
}

struct Signals {
    joining: Regex,
    relay: Regex,
    accepted: Regex,
    joined: Regex,
    pending: Option<Candidate>,
    clock: Option<PlayTime>,
    restricted: bool,
    reserved: bool,
}
enum Signal {
    Leave,
    Join(Candidate),
}

impl Signals {
    fn new() -> Self {
        Self {
            joining:Regex::new(r"^[^\[]*\[FLog::Output\] ! Joining game '([0-9a-fA-F]{8}(?:-[0-9a-fA-F]{4}){3}-[0-9a-fA-F]{12})' place ([1-9][0-9]{0,19}) at ([0-9.]+)").unwrap(),
            relay:Regex::new(r"^[^\[]*\[FLog::Network\] UDMUX Address = ([0-9.]+), Port = ([0-9]+) \| RCC Server Address = ([0-9.]+),").unwrap(),
            accepted:Regex::new(r"^[^\[]*\[D?FLog::NetworkClient\] Connection accepted from ([0-9.]+)\|([0-9]+)\b").unwrap(),
            joined:Regex::new(r"^[^\[]*\[FLog::Network\] serverId: ([0-9.]+)\|([0-9]+)\b").unwrap(),
            pending:None,
            clock:None,
            restricted:false,
            reserved:false,
        }
    }

    fn parse(&mut self, line: &str, since: SystemTime) -> Option<Signal> {
        if !line.contains("[FLog::") && !line.contains("[DFLog::NetworkClient]") {
            return None;
        }
        let (stamp, _) = line.split_once(',')?;
        let stamp = chrono::DateTime::parse_from_rfc3339(stamp).ok()?;
        if stamp < chrono::DateTime::<Utc>::from(since) {
            return None;
        }
        let time = stamp.timestamp();
        if line.contains("[FLog::SingleSurfaceApp] leaveUGCGameInternal") {
            self.pending = None;
            self.clock = None;
            self.restricted = false;
            self.reserved = false;
            return Some(Signal::Leave);
        }
        if line.contains("[FLog::Network] Time to disconnect replication data") {
            self.pending = None;
            // A transfer disconnects before the Teleported marker. Clear the server immediately.
            return Some(Signal::Leave);
        }
        if line.contains("[FLog::SessionTransitionFSM] Teleported")
            || line.contains("[FLog::GameJoinUtil] GameJoinUtil::initiateTeleportToPlace")
        {
            if let Some(clock) = &mut self.clock {
                clock.teleported = Some(time);
            }
            return None;
        }
        if line.contains("[FLog::GameJoinUtil] GameJoinUtil::joinGamePostPrivateServer")
            || line.contains("[FLog::GameJoinUtil] GameJoinUtil::initiateTeleportToReservedServer")
        {
            let reserved = line.contains("initiateTeleportToReservedServer");
            if let Some(game) = &mut self.pending {
                game.restricted = true;
                game.reserved |= reserved;
            } else {
                self.restricted = true;
                self.reserved |= reserved;
            }
            return None;
        }
        // Modern clients mark reserved/private joins on the doTeleport entry:
        // join types 4 (NewGamePrivateGame) and 6 (SpecificPrivateGame).
        if line.contains("[FLog::UgcExperienceController] UgcExperienceController: doTeleport: joinScriptUrl") {
            let join_type = line
                .split_once("JoinTypeId\"%3a")
                .and_then(|(_, tail)| tail.split_once("%2c"))
                .and_then(|(digits, _)| digits.parse::<u32>().ok());
            if matches!(join_type, Some(4 | 6)) {
                if let Some(game) = &mut self.pending {
                    game.restricted = true;
                    game.reserved = true;
                } else {
                    self.restricted = true;
                    self.reserved = true;
                }
            }
            return None;
        }
        if let Some(c) = self.joining.captures(line) {
            let place = c[2].parse().ok()?;
            let job = c[1].to_owned();
            self.pending = Some(Candidate {
                place,
                universe: None,
                restricted: is_private_join(place, &job) || std::mem::take(&mut self.restricted),
                reserved: std::mem::take(&mut self.reserved),
                job,
                ip: c[3].parse().ok()?,
                relay: None,
                metrics: overlay::Metrics::default(),
                seen: Instant::now(),
                started: time,
            });
            return None;
        }
        let pending = self.pending.as_mut()?;
        if let Some((_, report)) = line.split_once("[FLog::GameJoinLoadTime] Report game_join_loadtime:") {
            // Match this join only. Ignore user IDs and the other unrelated log fields.
            let field = |key: &str| {
                report.split(',').find_map(|s| s.trim().strip_prefix(key))?.trim().parse::<u64>().ok()
            };
            if field("placeid:") == Some(pending.place) {
                pending.universe = field("universeid:").filter(|&id| id != 0);
                let referral = report
                    .split(',')
                    .find_map(|s| s.trim().strip_prefix("referral_page:"))
                    .unwrap_or_default();
                if referral.contains("RequestPrivateGame") || referral.contains("GameDetailPageJSHybridEvent") {
                    pending.restricted = true;
                }
            }
        } else if let Some(c) = self.relay.captures(line) {
            let port = c[2].parse::<u16>().ok()?;
            if port != 0 && c[3].parse::<Ipv4Addr>().ok()? == pending.ip && time >= pending.started {
                pending.ip = c[1].parse().ok()?;
                pending.relay = Some((port, stamp.timestamp_millis()));
                pending.metrics.connect_ms = None;
            }
        } else if let Some(c) = self.accepted.captures(line) {
            // This measures connection setup, not an RTT. Require the exact
            // same relay on all three records; never time log tail polling.
            let (port, since) = pending.relay?;
            let elapsed = stamp.timestamp_millis() - since;
            if c[1].parse::<Ipv4Addr>().ok()? == pending.ip && c[2].parse::<u16>().ok()? == port
                && (1..=60_000).contains(&elapsed) && pending.metrics.connect_ms.is_none()
            {
                pending.metrics.connect_ms = Some(elapsed as u16);
            }
        } else if let Some(c) = self.joined.captures(line) {
            let port = c[2].parse::<u16>().ok()?;
            if c[1].parse::<Ipv4Addr>().ok()? == pending.ip
                && port != 0 && pending.relay.is_none_or(|(p, _)| p == port)
                && pending.seen.elapsed() < Duration::from_secs(120)
                && (0..=120).contains(&(time - pending.started))
            {
                let mut game = self.pending.take()?;
                game.started = time;
                if let Some(clock) = &self.clock {
                    if Some(clock.universe) == game.universe
                        && clock.teleported.is_some_and(|t| (0..=120).contains(&(time - t)))
                    {
                        game.started = clock.started;
                    }
                }
                self.clock = game.universe.map(|universe| PlayTime {
                    universe,
                    started: game.started,
                    teleported: None,
                });
                return Some(Signal::Join(game));
            }
        }
        None
    }
}

fn activity_client() -> Option<Client> {
    Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(5))
        .user_agent("VStarstrap/0.1")
        .build()
        .ok()
}

fn lookup(http:&Client,url:String)->Option<Value>{
    let r=http.get(url).send().ok()?.error_for_status().ok()?;
    serde_json::from_reader(r.take(256*1024)).ok()
}

// Old history contains only a place ID. Never accept a URL or session data
// from the WebView, or hold the configuration lock while loading artwork.
#[tauri::command]
pub(crate) async fn recent_game_icon(place_id: String) -> Option<String> {
    static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);
    static HTTP: std::sync::OnceLock<Option<Client>> = std::sync::OnceLock::new();
    let place = place_id.parse::<u64>().ok().filter(|&id| id > 0)?;
    let permit = SLOTS.acquire().await.ok()?;
    tauri::async_runtime::spawn_blocking(move || {
        let _permit = permit;
        experience::history_icon(HTTP.get_or_init(activity_client).as_ref()?, place)
    }).await.ok().flatten()
}

fn region(http:&Client,ip:Ipv4Addr)->Option<String>{
    if ip.is_private() || ip.is_loopback() || ip.is_link_local() || ip.is_multicast() || ip.is_unspecified() || ip.is_broadcast() {return None;}
    let info=lookup(http,format!("https://ipwho.is/{ip}?fields=success,country,city"))?;
    if info["success"]!=true{return None;}
    let text=["city","country"].iter().filter_map(|&k|info[k].as_str()).filter(|s|!s.is_empty()).collect::<Vec<_>>().join(", ");
    (!text.is_empty()).then(||text.chars().take(80).collect())
}

// History starts at the confirmed join. Announce the name only when available,
// never a temporary label or a location-only refresh.
enum Change {
    Joined,
    Resolving,
    Named,
    Other,
}

fn publish(app: &AppHandle, game: Option<&RecentGame>, change: Change) {
    let new = matches!(change, Change::Joined | Change::Resolving);
    let _ = app.emit(
        "vstarstrap:activity",
        ActivityEvent {
            active: game.is_some(),
            changed: matches!(change, Change::Joined | Change::Named),
            title: game.map(|g| g.title.clone()).unwrap_or_default(),
            region: game.map(|g| g.region.clone()).unwrap_or_default(),
        },
    );
    let Some(game) = game else {
        overlay::room(app,None);
        let _ = app.emit("vstarstrap:discord-join", Value::Null);
        return;
    };
    if let Err(e) = record(app, game, new) {
        toast(app, &format!("更新最近游戏失败：{e}"));
    }
}

fn record(app:&AppHandle,game:&RecentGame,new:bool)->Result<(),String>{
    let state=app.state::<RuntimeState>();
    let _guard=lock(&state.config);
    let prefs=lock(&state.tracking);
    if prefs.since.is_none(){return Ok(());}
    let mut config=read_config(app)?;
    let mut games=recent_games_from_config(&config);
    // A metadata response must never recreate a record cleared while it was in flight.
    if !new && !games.iter().any(|g|g.id==game.id && g.time==game.time){return Ok(());}
    games.retain(|g|g.id!=game.id);
    games.insert(0,game.clone());
    games.truncate(24);
    config["recentGames"]=json!(games);
    write_config(app,&config)?;
    let _=app.emit("vstarstrap:recent-games-updated",json!({"games":games}));
    let tray_app=app.clone();
    let _=thread::spawn(move || crate::tray::refresh(&tray_app));
    Ok(())
}

/// Remembers the last server joined (place + instance) so the launch menu can
/// rejoin it quickly, even after the client has been closed.
fn save_last_server(app:&AppHandle,place:&str,job:&str,title:&str){
    let state=app.state::<RuntimeState>();
    let _guard=lock(&state.config);
    let Ok(mut config)=read_config(app) else {return;};
    let title:String=title.chars().take(120).collect();
    let same=config["lastServer"]["placeId"].as_str()==Some(place)
        && config["lastServer"]["jobId"].as_str()==Some(job)
        && config["lastServer"]["title"].as_str()==Some(title.as_str());
    if same {return;}
    let entry=json!({"placeId":place,"jobId":job,"title":title,"updatedAt":Utc::now().to_rfc3339()});
    config["lastServer"]=entry.clone();
    if write_config(app,&config).is_ok() {
        let _=app.emit("vstarstrap:last-server-updated",entry);
    }
}

/// Persists one finished session and updates the per-game totals. Totals are
/// derived from finished sessions so an interrupted session never counts twice.
/// Sessions in sub-places fold under their universe: the game accumulates the
/// total, the start place keeps its own main-scene total, and each sub-place
/// keeps its own scene total and name.
fn record_history(app:&AppHandle,session:&Session)->Result<(),String>{
    let state=app.state::<RuntimeState>();
    let _guard=lock(&state.config);
    let prefs=lock(&state.tracking);
    if prefs.since.is_none(){return Ok(());}
    let duration=session.began.elapsed().as_secs().max(1);
    let now=Utc::now().to_rfc3339();
    let started=chrono::DateTime::<Utc>::from_timestamp(session.started,0)
        .map(|t|t.to_rfc3339())
        .unwrap_or_else(||now.clone());
    let title=session.entry.title.clone();
    let place=session.entry.id.clone();
    let region=session.entry.region.clone();
    let letter=session.entry.letter.clone();
    let universe=session.experience.universe();
    let place_id=place.parse::<u64>().unwrap_or(0);
    let is_main=session.experience.root_place().map_or(true,|root|root==place_id);
    // The place's own name is the scene name for sub-places; the start place
    // keeps an empty scene name because its parent game title is the same name.
    let place_name=session.experience.place_name().unwrap_or("").trim().chars().take(96).collect::<String>();
    let scene=if is_main{String::new()}else{place_name.clone()};
    let game_id=universe.map(|id|format!("u{id}")).unwrap_or_else(||place.clone());
    let date=chrono::Local::now().format("%Y-%m-%d").to_string();
    let mut config=read_config(app)?;
    let mut history=game_history_from_config(&config);
    history.insert(0,GameHistoryEntry{
        id:place.clone(),title:title.clone(),started,duration_secs:duration,region,letter:letter.clone(),
        universe,scene,is_main,performance:perf_report(&session.perf),
    });
    history.truncate(200);
    let mut stats=game_stats_from_config(&config);
    match stats.iter_mut().find(|s|s.id==game_id) {
        Some(stat)=>{
            stat.title=title;
            stat.letter=letter;
            stat.total_secs=stat.total_secs.saturating_add(duration);
            stat.sessions=stat.sessions.saturating_add(1);
            stat.last_played=now.clone();
            if is_main { stat.main_secs=stat.main_secs.saturating_add(duration); }
            add_scene_stat(stat,&place,&place_name,duration,is_main,&now,&date);
            add_day_stat(&mut stat.daily,&date,duration,1,0);
        }
        None=>{
            let mut stat=GameStat{
                id:game_id,title,total_secs:duration,sessions:1,last_played:now.clone(),letter,
                main_secs:if is_main{duration}else{0},scenes:Vec::new(),daily:Vec::new(),
            };
            add_scene_stat(&mut stat,&place,&place_name,duration,is_main,&now,&date);
            add_day_stat(&mut stat.daily,&date,duration,1,0);
            stats.insert(0,stat)
        }
    }
    stats.sort_by(|a,b|b.last_played.cmp(&a.last_played));
    stats.truncate(200);
    let mut daily=play_daily_from_config(&config);
    add_day_stat(&mut daily,&date,duration,1,0);
    config["gameHistory"]=json!(history);
    config["gameStats"]=json!(stats);
    config["playDaily"]=json!(daily);
    write_config(app,&config)?;
    let _=app.emit("vstarstrap:game-history-updated",json!({"history":history,"stats":stats,"daily":daily}));
    Ok(())
}

/// Adds one session to the scene row of a game. The start place is recorded as
/// the main scene; sub-places are added by their own place id and name.
fn add_scene_stat(stat:&mut GameStat,place:&str,name:&str,duration:u64,main:bool,now:&str,date:&str){
    match stat.scenes.iter_mut().find(|s|s.place==place) {
        Some(scene)=>{
            scene.total_secs=scene.total_secs.saturating_add(duration);
            scene.sessions=scene.sessions.saturating_add(1);
            scene.last_played=now.to_owned();
            scene.main|=main;
            if scene.name.is_empty() && !name.is_empty() { scene.name=name.to_owned(); }
            add_day_stat(&mut scene.daily,date,duration,1,0);
        }
        None=>{
            stat.scenes.push(SceneStat{
                place:place.to_owned(),name:name.to_owned(),total_secs:duration,sessions:1,
                last_played:now.to_owned(),main,daily:Vec::new(),
            });
            if let Some(scene)=stat.scenes.last_mut() {
                add_day_stat(&mut scene.daily,date,duration,1,0);
            }
        }
    }
}

/// Builds the per-session performance report: mean / minimum / 1% low FPS,
/// mean ping and a downsampled series for the history chart. Readings come from
/// the same opt-in Player log tail the overlay uses (one sample per tick).
fn perf_report(samples:&[(f64,Option<u16>,Option<u16>)])->Option<PerfReport>{
    let fps:Vec<u16>=samples.iter().filter_map(|(_,fps,_)|*fps).collect();
    let pings:Vec<u16>=samples.iter().filter_map(|(_,_,ping)|*ping).collect();
    if fps.is_empty() && pings.is_empty() {return None;}
    let avg_fps=(!fps.is_empty()).then(||mean_u16(&fps));
    let min_fps=fps.iter().copied().min();
    // 1% low: average of the slowest 1% of the per-tick FPS samples.
    let low_fps=if fps.is_empty(){None}else{
        let mut sorted=fps.clone();
        sorted.sort_unstable();
        let count=(((sorted.len() as f64)*0.01).ceil() as usize).clamp(1,sorted.len());
        Some(mean_u16(&sorted[..count]))
    };
    let avg_ping=(!pings.is_empty()).then(||mean_u16(&pings));
    Some(PerfReport{avg_fps,min_fps,low_fps,avg_ping,samples:fps.len() as u32,series:downsample_perf(samples,120)})
}

fn mean_u16(values:&[u16])->u16{
    if values.is_empty(){return 0;}
    (values.iter().map(|value|*value as f64).sum::<f64>()/values.len() as f64).round() as u16
}

/// Downsamples the tick samples into at most `limit` points, averaging each
/// bucket so the chart stays light on both disk and the WebView.
fn downsample_perf(samples:&[(f64,Option<u16>,Option<u16>)],limit:usize)->Vec<PerfPoint>{
    if samples.is_empty(){return Vec::new();}
    let step=((samples.len() as f64)/(limit.max(1) as f64)).ceil().max(1.0) as usize;
    samples.chunks(step).map(|chunk|{
        let fps:Vec<u16>=chunk.iter().filter_map(|(_,fps,_)|*fps).collect();
        let ping:Vec<u16>=chunk.iter().filter_map(|(_,_,ping)|*ping).collect();
        PerfPoint{
            t:chunk[0].0.max(0.0).round() as u32,
            fps:(!fps.is_empty()).then(||mean_u16(&fps)),
            ping:(!ping.is_empty()).then(||mean_u16(&ping)),
        }
    }).collect()
}

/// Ends the current session, recording it once. Returns whether one existed.
fn end_session(app:&AppHandle,session:&mut Option<Session>)->bool{
    match session.take() {
        Some(finished)=>{
            if let Err(e)=record_history(app,&finished){toast(app,&format!("更新游戏历史失败：{e}"));}
            true
        }
        None=>false,
    }
}

struct Session {
    player: Option<u32>,
    metrics: overlay::Metrics,
    /// One entry per tick: seconds since the session began, FPS and ping.
    perf: Vec<(f64, Option<u16>, Option<u16>)>,
    #[cfg(windows)]
    ping: overlay::ServerPing,
    #[cfg(windows)]
    fps: overlay::PresentFps,
    notice_pending: Option<Instant>,
    job: String,
    announced: bool,
    entry: RecentGame,
    public_link: Option<String>,
    join_status: Option<&'static str>,
    started: i64,
    began: Instant,
    server_ip: Ipv4Addr,
    restricted: bool,
    reserved: bool,
    experience: Experience,
    location: Option<mpsc::Receiver<String>>,
}

impl Session {
    fn begin(
        app: &AppHandle,
        joined: Candidate,
        http: Option<&Client>,
        prefs: &Preferences,
        catalog: &Catalog,
    ) -> Self {
        let Candidate { place, universe, job, ip, started, restricted, reserved, metrics, .. } = joined;
        let experience = catalog.start(place, universe);
        let entry = RecentGame {
            id: place.to_string(),
            title: experience.title().into(),
            time: Utc::now().to_rfc3339(),
            region: String::new(),
            letter: experience.title().chars().take(1).collect(),
        };
        publish(
            app,
            Some(&entry),
            if experience.details.is_some() { Change::Joined } else { Change::Resolving },
        );
        save_last_server(app, &entry.id, &job, &entry.title);
        // Location is optional and must not delay either the title or artwork.
        let location = http.filter(|_| prefs.location).map(|http| {
            let (tx, rx) = mpsc::channel();
            let (app, since, http) = (app.clone(), prefs.since, http.clone());
            thread::spawn(move || {
                let current = lock(&app.state::<RuntimeState>().tracking).clone();
                if current.location && current.since == since {
                    if let Some(city) = region(&http, ip) {
                        let _ = tx.send(city);
                    }
                }
            });
            rx
        });
        let public_link = (!restricted).then(|| discord::join_url(&entry.id, &job));
        // Player logs do not identify a process reliably during multi-instance play.
        let player=running(Target::Player.exe()).ok().and_then(|ids|match ids.as_slice(){ [pid]=>Some(*pid), _=>None });
        Self {
            player, job, announced: false, entry, public_link, join_status: None,
            started, began: Instant::now(), server_ip: ip, restricted, reserved,
            experience, location, metrics,
            perf: Vec::new(),
            #[cfg(windows)]
            ping: overlay::ServerPing::new(ip),
            #[cfg(windows)]
            fps: overlay::PresentFps::default(),
            notice_pending: player.map(|_| Instant::now()),
        }
    }

    fn tick(
        &mut self,
        app: &AppHandle,
        prefs: &Preferences,
        discord: &mut discord::Presence,
        http: Option<&Client>,
        catalog: &mut Catalog,
    ) {
        let unresolved = self.experience.details.is_none();
        if let Some(http) = http {
            self.experience.poll(http, catalog, prefs.discord.is_some());
        }
        let mut changed = false;
        if self.entry.title != self.experience.title() {
            self.entry.title = self.experience.title().to_owned();
            self.entry.letter = self.entry.title.chars().take(1).collect();
            changed = true;
        }
        if !prefs.location {
            self.location = None;
            changed |= !self.entry.region.is_empty();
            self.entry.region.clear();
        } else if let Some(rx) = &self.location {
            match rx.try_recv() {
                Ok(city) => {
                    self.entry.region = city;
                    self.location = None;
                    changed = true;
                }
                Err(mpsc::TryRecvError::Disconnected) => self.location = None,
                Err(mpsc::TryRecvError::Empty) => (),
            }
        }
        if changed {
            let named = unresolved && self.experience.details.is_some();
            publish(app, Some(&self.entry), if named { Change::Named } else { Change::Other });
        }
        self.metrics.expire(Utc::now().timestamp_millis());
        #[cfg(windows)]
        let metrics = {
            let mut metrics = self.ping.sample(app, self.player, self.metrics);
            if let Some(fps) = self.player.and_then(|pid| self.fps.sample(pid)) {
                metrics.measured(Utc::now().timestamp_millis(), fps);
            }
            metrics
        };
        #[cfg(not(windows))]
        let metrics = self.metrics;
        // Record the live reading for the end-of-session performance report.
        let (fps_now, ping_now) = metrics.values(Utc::now().timestamp_millis());
        self.perf.push((self.began.elapsed().as_secs_f64(), fps_now, ping_now));
        if changed || !self.announced {
            self.announced = true;
            overlay::room(app, self.player.map(|pid|overlay::Room {
                pid, title:self.entry.title.clone(), region:self.entry.region.clone(), place_id:self.entry.id.clone(),
                job_id:self.job.clone(), link:self.public_link.clone(), started:self.started, metrics,
                server_ip:self.server_ip.to_string(), restricted:self.restricted, reserved:self.reserved,
            }));
        } else if let Some(pid) = self.player {
            overlay::update_metrics(app, pid, &self.job, metrics);
        }
        // Resolve the title and optional location independently; one notice per confirmed join.
        if self.notice_pending.is_some_and(|since| {
            (self.experience.details.is_some() && self.location.is_none()) || since.elapsed() >= Duration::from_secs(5)
        }) {
            self.notice_pending = None;
            if let Some(pid) = self.player { overlay::joined(app, pid, &self.job); }
        }
        if let Some(id) = prefs.discord.as_deref() {
            let link = self.public_link.as_deref().filter(|_| prefs.join);
            let activity = discord::activity(
                self.experience.title(),
                self.experience.details.as_ref().and_then(|d| d.creator.as_deref()),
                self.experience.icon.as_deref(),
                self.started,
                link,
            );
            if let Err(message) = discord.update(id, activity) {
                toast(app, message);
            }
        } else {
            discord.clear();
        }
        let sharing = prefs.join && prefs.discord.is_some();
        let status = sharing.then(|| if self.public_link.is_some() { discord.join_status() } else { "restricted" });
        if status != self.join_status {
            self.join_status = status;
            // Ephemeral UI event only; never put a server invite in settings or recent games.
            let payload = status.map(|status| json!({"status":status, "url":self.public_link}));
            let _ = app.emit("vstarstrap:discord-join", payload);
        }
    }
}

/// Adds time spent in the Roblox app outside any experience to today's totals.
fn record_home_time(app:&AppHandle,secs:u64){
    if secs==0{return;}
    let state=app.state::<RuntimeState>();
    let _guard=lock(&state.config);
    let Ok(mut config)=read_config(app) else{return;};
    let date=chrono::Local::now().format("%Y-%m-%d").to_string();
    let mut daily=play_daily_from_config(&config);
    add_day_stat(&mut daily,&date,0,0,secs);
    config["playDaily"]=json!(daily);
    if write_config(app,&config).is_ok() {
        let _=app.emit("vstarstrap:play-daily-updated",json!({"daily":daily}));
    }
}

/// Counts the time the Player process is open without a confirmed experience.
struct HomeTracker { since: Option<Instant> }
impl HomeTracker {
    fn tick(&mut self, app:&AppHandle, tracking:bool, on_home:bool) {
        let now=Instant::now();
        if tracking && on_home {
            let since=*self.since.get_or_insert(now);
            let elapsed=now.duration_since(since);
            if elapsed>=Duration::from_secs(30) {
                self.since=Some(now);
                record_home_time(app,elapsed.as_secs());
            }
        } else if let Some(since)=self.since.take() {
            let elapsed=now.duration_since(since);
            if elapsed>=Duration::from_secs(5) {record_home_time(app,elapsed.as_secs());}
        }
    }
}

fn watch(app:AppHandle){
    let state=app.state::<RuntimeState>();
    let http=activity_client();
    let mut catalog=Catalog::default();
    let mut discord=discord::Presence::default();
    let mut root:Option<PathBuf>=None;
    let mut tail=Tail::default();
    let mut signals=Signals::new();
    let mut session:Option<Session>=None;
    let mut previous=None;
    let mut last_poll=Instant::now();
    let mut home=HomeTracker{since:None};
    loop {
        thread::sleep(Duration::from_millis(900));
        let prefs=lock(&state.tracking).clone();
        let preference_changed=prefs.since!=previous;
        if preference_changed {
            if end_session(&app,&mut session) {publish(&app,None,Change::Other);}
            discord.clear();
            previous=prefs.since;
            catalog=Catalog::default();
            signals=Signals::new();
            tail=Tail::default();
        }
        let next_root=roblox_root().map(|p|p.join("logs"));
        let root_changed=next_root!=root;
        if root_changed {
            if end_session(&app,&mut session){discord.clear();publish(&app,None,Change::Other);}
            root=next_root;
            signals=Signals::new();
            tail=Tail::default();
        }
        let Some(root)=root.as_deref() else{home.tick(&app,false,false);continue;};
        let Some(since)=prefs.since else{home.tick(&app,false,false);continue;};

        // If tracking is enabled after Player already opened its log, bootstrap its current
        // confirmed join instead of waiting for the next game. This only reads the recent tail.
        let bootstrap = (preference_changed || root_changed).then(||running(Target::Player.exe()).ok()).flatten()
            .and_then(|ids| match ids.as_slice() { [pid]=>player_started(*pid), _=>None });
        if let Some(started)=bootstrap {
            if let Some(path)=Tail::newest(root,Some(started)) {
                if let Ok((_,bytes))=tail.read(path,8*1024*1024) {
                    let mut active=None;
                    let now = Utc::now().timestamp_millis();
                    for line in String::from_utf8_lossy(&bytes).lines() {
                        match signals.parse(line,started) {
                            Some(Signal::Join(candidate))=>active=Some(candidate),
                            Some(Signal::Leave)=>active=None,
                            None=>if let Some(game) = &mut active { game.metrics.observe(line, game.started, now); }
                        }
                    }
                    if let Some(candidate)=active {
                        session=Some(Session::begin(&app,candidate,http.as_ref(),&prefs,&catalog));
                    }
                }
            }
        }

        if let Some((rotated,bytes))=Tail::newest(root,Some(since)).and_then(|p|tail.read(p,1024*1024).ok()) {
            if rotated {
                signals=Signals::new();
                if end_session(&app,&mut session){discord.clear();publish(&app,None,Change::Other);}
            }
            let now = Utc::now().timestamp_millis();
            for line in String::from_utf8_lossy(&bytes).lines() {
                match signals.parse(line,since){
                    Some(Signal::Join(candidate))=>{
                        end_session(&app,&mut session);
                        session=Some(Session::begin(&app,candidate,http.as_ref(),&prefs,&catalog));
                    }
                    Some(Signal::Leave) if end_session(&app,&mut session)=>{discord.clear();publish(&app,None,Change::Other);}
                    _=> if let Some(game) = session.as_mut().filter(|s| s.player.is_some()) {
                        game.metrics.observe(line, game.started, now);
                    }
                }
            }
        }
        // Crash/forced exit can leave the log without a disconnect record.
        if session.is_some() && last_poll.elapsed()>Duration::from_secs(5) {
            last_poll=Instant::now();
            if running(Target::Player.exe()).is_ok_and(|ids|ids.is_empty()) || !tail.path.is_file() {
                end_session(&app,&mut session);
                signals=Signals::new();
                discord.clear();
                publish(&app,None,Change::Other);
            }
        }
        if let Some(game)=session.as_mut(){game.tick(&app,&prefs,&mut discord,http.as_ref(),&mut catalog);}
        let on_home=session.is_none() && running(Target::Player.exe()).is_ok_and(|ids|!ids.is_empty());
        home.tick(&app,true,on_home);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(signals: &mut Signals, second: u32, message: &str) -> Option<Signal> {
        signals.parse(&format!("2026-01-01T00:00:{second:02}.000Z,0,0,0 {message}"), SystemTime::UNIX_EPOCH)
    }

    fn join(signals: &mut Signals, second: u32, place: u64, universe: u64) -> Candidate {
        line(signals, second, &format!("[FLog::Output] ! Joining game '00000000-1111-2222-3333-444444444444' place {place} at 192.0.2.1"));
        line(signals, second, &format!("[FLog::GameJoinLoadTime] Report game_join_loadtime: placeid:{place}, join_time:13, universeid:{universe}, userid:1,"));
        assert!(line(signals, second, "[FLog::Network] serverId: 192.0.2.2|3000").is_none());
        assert!(line(signals, second, "[FLog::Output] [FLog::Network] serverId: 192.0.2.1|3000").is_none());
        let Some(Signal::Join(game)) = line(signals, second, "[FLog::Network] serverId: 192.0.2.1|3000")
        else {
            panic!("expected a confirmed join");
        };
        game
    }

    #[test]
    fn setup_time_belongs_only_to_the_confirmed_relay_and_is_not_live_ping() {
        let mut s = Signals::new();
        let start = "[FLog::Output] ! Joining game '00000000-1111-2222-3333-444444444444' place 1 at 10.1.2.3";
        let relay = "2026-01-01T00:00:02.812Z,0,0,7 [FLog::Network] UDMUX Address = 192.0.2.2, Port = 3000 | RCC Server Address = 10.1.2.3, Port = 3000";
        let accepted = "2026-01-01T00:00:02.985Z,0,0,6,Info [DFLog::NetworkClient] Connection accepted from 192.0.2.2|3000";
        for (event, expected) in [
            (accepted.to_owned(), Some(173)),
            (accepted.replace("3000", "3001"), None),
            (accepted.replace("192.0.2.2", "192.0.2.3"), None),
            (accepted.replace("[DFLog", "[FLog::Output] [DFLog"), None),
            (accepted.replace(".985Z", ".810Z"), None),
        ] {
            line(&mut s, 1, start);
            s.parse(relay, SystemTime::UNIX_EPOCH);
            s.parse(&event, SystemTime::UNIX_EPOCH);
            assert!(line(&mut s, 3, "[FLog::Network] serverId: 192.0.2.2|3010").is_none());
            let Some(Signal::Join(game)) = line(&mut s, 3, "[FLog::Network] serverId: 192.0.2.2|3000")
            else { panic!("expected a confirmed relay"); };
            assert_eq!(game.metrics.connect_ms, expected);
            assert!(game.metrics.values(3_000).1.is_none());
            line(&mut s, 4, "[FLog::Network] Time to disconnect replication data:");
            assert_eq!(join(&mut s, 5, 2, 30).metrics.connect_ms, None);
        }
    }

    #[test]
    fn same_universe_teleport_keeps_time_but_changes_place() {
        let mut s = Signals::new();
        let first = join(&mut s, 1, 90184287580174, 10112019404);
        assert_eq!(first.universe, Some(10112019404));
        line(&mut s, 15, "[FLog::Network] Time to disconnect replication data:");
        line(&mut s, 16, "[FLog::SessionTransitionFSM] Teleported");
        let second = join(&mut s, 18, 105401128498345, 10112019404);
        assert_ne!(first.place, second.place);
        assert_eq!(first.started, second.started);
        line(&mut s, 20, "[FLog::Network] Time to disconnect replication data:");
        line(&mut s, 20, "[FLog::SessionTransitionFSM] Teleported");
        assert_ne!(join(&mut s, 21, 33, 22).started, first.started);
    }

    #[test]
    fn rejoin_without_a_teleport_starts_a_new_clock() {
        let mut s = Signals::new();
        let first = join(&mut s, 1, 21, 30);
        line(&mut s, 15, "[FLog::Network] Time to disconnect replication data:");
        let next = join(&mut s, 18, 21, 30);
        assert_ne!(first.started, next.started);
    }

    #[test]
    fn explicit_leave_resets_time_and_restricted_servers_are_detected() {
        let mut s = Signals::new();
        line(&mut s, 1, "[FLog::GameJoinUtil] GameJoinUtil::joinGamePostPrivateServer");
        let first = join(&mut s, 2, 11, 55);
        assert!(first.restricted);
        line(&mut s, 3, "[FLog::SingleSurfaceApp] leaveUGCGameInternal");
        line(&mut s, 4, "[FLog::Network] Time to disconnect replication data:");
        let next = join(&mut s, 6, 11, 55);
        assert!(!next.restricted);
        assert_ne!(next.started, first.started);
    }

    #[test]
    fn friend_joins_with_an_access_code_are_private_servers() {
        let mut s = Signals::new();
        let job = "00000000-1111-2222-3333-444444444444";
        remember_private_join(77, job, "server-access-code-0123456789");
        assert_eq!(
            private_join_access_code(77, job).as_deref(),
            Some("server-access-code-0123456789")
        );
        assert_eq!(private_join_access_code(77, "00000000-1111-2222-3333-555555555555"), None);
        let game = join(&mut s, 2, 77, 55);
        assert!(game.restricted);
        assert!(!game.reserved);
        let other = join(&mut s, 4, 78, 55);
        assert!(!other.restricted);
    }

    #[test]
    fn modern_private_join_markers_are_detected() {
        let mut s = Signals::new();
        let job = "00000000-1111-2222-3333-444444444444";
        line(&mut s, 1, &format!("[FLog::Output] ! Joining game '{job}' place 15 at 192.0.2.1"));
        line(&mut s, 1, "[FLog::GameJoinLoadTime] Report game_join_loadtime: placeid:15, join_time:13, universeid:55, referral_page:RequestPrivateGame, userid:1,");
        let Some(Signal::Join(game)) = line(&mut s, 1, "[FLog::Network] serverId: 192.0.2.1|3000") else {
            panic!("expected a confirmed join");
        };
        assert!(game.restricted);

        let mut s = Signals::new();
        line(&mut s, 1, "[FLog::UgcExperienceController] UgcExperienceController: doTeleport: joinScriptUrl JoinTypeId\"%3a4%2c");
        line(&mut s, 2, &format!("[FLog::Output] ! Joining game '{job}' place 16 at 192.0.2.1"));
        let Some(Signal::Join(game)) = line(&mut s, 2, "[FLog::Network] serverId: 192.0.2.1|3000") else {
            panic!("expected a confirmed join");
        };
        assert!(game.restricted && game.reserved);
    }
}
