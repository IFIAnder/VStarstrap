//! One producer shared by continuous recording and the in-memory replay ring.
//! Only a confirmed Player window can start capture. Saving never starts it.
mod ffmpeg;
/// Shared FFmpeg lookup for other tool modules (audio conversion, ...).
pub(super) fn ffmpeg_executable() -> Result<PathBuf, String> {
    ffmpeg::executable()
}
mod ring;
use super::{
    audio,
    native::{self, Player},
    AppHandle, Emitter, Manager, Overlay, Preferences,
};
use crate::lock;
use native::island::{push, Notice};
use serde::Serialize;
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Default, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Status {
    pub recording: bool,
    #[serde(rename = "recordingElapsedMs", serialize_with = "recording_elapsed")]
    pub started: Option<Instant>,
    #[serde(skip)]
    pub player: Option<Player>,
    pub replay: bool,
    pub saving: bool,
    pub monitor: bool,
    pub seconds: u16,
    #[serde(skip)]
    pub display: usize,
    #[serde(skip)]
    pub highlight: Option<Instant>,
    encoder: Option<&'static str>,
    pub(super) pending: bool,
    message: String,
}

fn recording_elapsed<S: serde::Serializer>(
    start: &Option<Instant>,
    s: S,
) -> Result<S::Ok, S::Error> {
    start.map(|t| t.elapsed().as_millis() as u64).serialize(s)
}

fn directory(app: &AppHandle) -> Result<PathBuf, String> {
    #[cfg(test)]
    if let Some(dir) = app.try_state::<PathBuf>() {
        return Ok(dir.inner().clone());
    }
    let dir = app
        .path()
        .video_dir()
        .map_err(|e| e.to_string())?
        .join("VStarstrap");
    crate::guard_path(&dir)?;
    Ok(dir)
}

pub(super) fn media(app: &AppHandle, player: Player, screenshot: bool) -> Result<(), String> {
    let state = app.state::<Overlay>();
    let _guard = state
        .capture
        .media_lock
        .try_lock()
        .map_err(|_| "正在处理上一次操作")?;
    let dir = directory(app)?;
    std::fs::create_dir_all(&dir).map_err(crate::io_error)?;
    crate::guard_path(&dir)?;
    let current = || {
        state.ready.load(Ordering::Acquire)
            && lock(&state.settings).prefs.enabled
            && *lock(&state.target) == Some(player)
            && player.valid()
            && player.foreground(app)
    };
    if !current() {
        return Err("游戏窗口已变化".into());
    }
    if screenshot {
        ffmpeg::screenshot(&ffmpeg::executable()?, player, &dir, current)?;
        push(app, Some(player), Notice::ScreenshotSaved);
    } else {
        let root = std::env::var_os("SystemRoot").ok_or("找不到资源管理器")?;
        std::process::Command::new(PathBuf::from(root).join("explorer.exe"))
            .arg(dir)
            .spawn()
            .map_err(|e| format!("无法打开媒体文件夹：{e}"))?;
    }
    Ok(())
}
enum Message {
    Data(usize, Vec<u8>),
    End(usize, String),
    AudioError(usize, String),
    Record,
    SetReplay(bool),
    SetReplaySeconds(u16),
    Save,
    Stop,
}
struct Worker {
    player: Player,
    replay: bool,
    replay_seconds: u16,
    stop: Arc<AtomicBool>,
    tx: SyncSender<Message>,
    join: thread::JoinHandle<()>,
}
impl Worker {
    fn stop(&self) {
        self.stop.store(true, Ordering::Release);
        let _ = self.tx.try_send(Message::Stop);
    }
}

// Capture reports also wake the foreground pump. An unavailable encoder must
// not create a report -> spawn -> error loop. A new activation may retry, but
// an explicit Stop lasts until the player changes or auto-replay is re-enabled.
#[derive(Default)]
struct ReplayGate {
    attempted: Option<Player>,
    paused: Option<Player>,
}
impl ReplayGate {
    fn reconcile(&mut self, desired: Option<Player>, foreground: bool) {
        if !foreground || desired != self.attempted {
            self.attempted = None;
        }
        if desired != self.paused {
            self.paused = None;
        }
    }
    fn claim(&mut self, player: Player) -> bool {
        if self.attempted == Some(player) || self.paused == Some(player) {
            return false;
        }
        self.attempted = Some(player);
        true
    }
}

#[derive(Default)]
struct Session {
    worker: Option<Worker>,
    gate: ReplayGate,
}
#[derive(Default)]
pub(super) struct Recorder {
    session: Mutex<Session>,
    status: Mutex<Status>,
    media_lock: Mutex<()>,
}
impl Recorder {
    pub fn status_for(&self, player: Option<Player>) -> Status {
        let status = self.status();
        if status.player.is_some() && status.player != player {
            Status::default()
        } else {
            status
        }
    }
    pub fn status(&self) -> Status {
        lock(&self.status).clone()
    }
    pub fn stop(&self) {
        let mut session = lock(&self.session);
        session.gate = ReplayGate::default();
        if let Some(w) = &session.worker {
            w.stop();
        }
    }
    pub fn pause(&self) {
        let mut session = lock(&self.session);
        if let Some(w) = &session.worker {
            w.stop();
            session.gate.paused = Some(w.player);
        }
    }
    /// Release the worker while the player window is minimized, without
    /// clearing an explicit pause. The next activation starts a fresh WGC
    /// session instead of resuming one that outlived a minimize.
    pub fn suspend(&self) {
        let mut session = lock(&self.session);
        session.gate.attempted = None;
        if let Some(w) = &session.worker {
            w.stop();
        }
    }
    pub fn shutdown(&self) {
        let worker = lock(&self.session).worker.take();
        if let Some(w) = worker {
            w.stop();
            let _ = w.join.join();
        }
    }
    pub fn sync(
        &self,
        app: &AppHandle,
        target: Option<Player>,
        foreground: bool,
        prefs: &Preferences,
    ) {
        let mut session = lock(&self.session);
        let target = target.filter(|_| prefs.enabled);
        let desired = target.filter(|_| prefs.auto_replay);
        session.gate.reconcile(desired, foreground);
        let replay = desired.is_some() && session.gate.paused != desired;
        if let Some(active) = &mut session.worker {
            if active.stop.load(Ordering::Acquire) {
                return; // the worker's final report wakes us again
            }
            let status = lock(&self.status);
            if Some(active.player) != target
                || (!replay && !status.recording && active.replay)
                || (status.monitor
                    && (!foreground
                        || !prefs.monitor_fallback
                        || !active.player.fullscreen()
                        || active.player.monitor() != status.display))
            {
                active.stop();
                session.gate.attempted = None;
            } else {
                // A preference change must not interrupt manual recording.
                if active.replay != replay
                    && active.tx.try_send(Message::SetReplay(replay)).is_ok()
                {
                    active.replay = replay;
                }
                if active.replay_seconds != prefs.replay_seconds
                    && active
                        .tx
                        .try_send(Message::SetReplaySeconds(prefs.replay_seconds))
                        .is_ok()
                {
                    active.replay_seconds = prefs.replay_seconds;
                }
            }
            return;
        }
        if let Some(player) = desired.filter(|_| foreground) {
            if session.gate.claim(player) {
                session.worker = Some(Self::start(
                    app,
                    player,
                    false,
                    true,
                    prefs.monitor_fallback,
                    prefs.replay_seconds,
                ));
            }
        }
    }
    pub fn command(
        &self,
        app: &AppHandle,
        player: Player,
        action: &str,
        prefs: &Preferences,
    ) -> Result<(), String> {
        let mut session = lock(&self.session);
        let msg = match action {
            "record" => Message::Record,
            "save" => Message::Save,
            _ => return Err("未知录制操作".into()),
        };
        if let Some(active) = &session.worker {
            if active.player != player || active.stop.load(Ordering::Acquire) {
                return Err("正在完成上一次录制".into());
            }
            if action == "save" {
                let status = lock(&self.status);
                if !active.replay || !status.replay || status.seconds == 0 {
                    return Err("回放正在缓冲，请稍后再试".into());
                }
                if status.saving {
                    return Err("正在保存回放…".into());
                }
            }
            return active
                .tx
                .try_send(msg)
                .map_err(|_| "录制正在结束或繁忙，请稍后再试".into());
        }
        if action == "save" {
            return Err("当前没有可保存的回放".into());
        }
        let replay = prefs.auto_replay && session.gate.paused != Some(player);
        session.worker = Some(Self::start(
            app,
            player,
            true,
            replay,
            prefs.monitor_fallback,
            prefs.replay_seconds,
        ));
        Ok(())
    }
    fn start(
        app: &AppHandle,
        player: Player,
        recording: bool,
        replay: bool,
        fallback: bool,
        replay_seconds: u16,
    ) -> Worker {
        let (tx, rx) = mpsc::sync_channel(64);
        let stop = Arc::new(AtomicBool::new(false));
        let status = Status {
            recording,
            player: Some(player),
            replay,
            pending: true,
            ..Default::default()
        };
        status.report(app);
        let owner = app.clone();
        let sender = tx.clone();
        let cancelled = stop.clone();
        // Filesystem access and encoder probing do not run on the hotkey thread.
        let join = thread::spawn(move || {
            let run = || -> Result<String, String> {
                let exe = ffmpeg::executable()?;
                let dir = directory(&owner)?;
                Runner {
                    app: owner.clone(),
                    exe,
                    dir,
                    player,
                    tx: sender,
                    rx,
                    stop: cancelled,
                    status,
                    replay_seconds,
                }
                .run(fallback)
            };
            let result = run();
            let overlay = owner.state::<Overlay>();
            let mut session = lock(&overlay.capture.session);
            let message = match result {
                Ok(message) => message,
                Err(error) => {
                    if recording {
                        crate::toast(&owner, &error);
                    }
                    error
                }
            };
            // Clear the slot before notifying: on a fast player switch, waiting
            // for JoinHandle::is_finished here would miss the last wake-up.
            session.worker = None;
            Status {
                message,
                ..Default::default()
            }
            .report(&owner);
        });
        Worker {
            player,
            replay,
            replay_seconds,
            stop,
            tx,
            join,
        }
    }
}
// A requested highlight must finish muxing even when the player or app closes.
#[derive(Default)]
struct ReplaySave(Option<thread::JoinHandle<Result<PathBuf, String>>>);
impl Drop for ReplaySave {
    fn drop(&mut self) {
        if let Some(job) = self.0.take() {
            let _ = job.join();
        }
    }
}
struct Runner {
    app: AppHandle,
    exe: PathBuf,
    dir: PathBuf,
    player: Player,
    tx: SyncSender<Message>,
    rx: Receiver<Message>,
    stop: Arc<AtomicBool>,
    status: Status,
    replay_seconds: u16,
}
impl Status {
    fn report(&self, app: &AppHandle) {
        *lock(&app.state::<Overlay>().capture.status) = self.clone();
        let _ = app.emit_to("overlay", "vstarstrap:capture", self);
        let _ = app.emit_to("main", "vstarstrap:capture", self);
        native::notify(app, native::UPDATE);
    }
}
impl Runner {
    fn begin_recording(&mut self, recording: &mut Option<ffmpeg::Mp4>) -> Result<(), String> {
        *recording = Some(ffmpeg::Mp4::open(&self.exe, &self.dir, "record")?);
        self.status.started = Some(Instant::now());
        self.status.message.clear();
        push(
            &self.app,
            Some(self.player),
            Notice::RecordingStarted {
                monitor: self.status.monitor,
            },
        );
        Ok(())
    }
    fn end_recording(
        &mut self,
        recording: &mut Option<ffmpeg::Mp4>,
        stream: &mut ring::Stream,
    ) -> Result<Option<PathBuf>, String> {
        let elapsed = self.status.started.take().map(|t| t.elapsed().as_secs());
        let result = finish(recording, stream);
        if let Some(seconds) = elapsed {
            push(
                &self.app,
                Some(self.player),
                Notice::RecordingStopped {
                    seconds,
                    saved: matches!(&result, Ok(Some(_))),
                },
            );
        }
        result
    }
    fn run(mut self, fallback: bool) -> Result<String, String> {
        let mut recording = None;
        let mut stream = ring::Stream::default();
        let result = self.encode(fallback, &mut recording, &mut stream);
        let end = self.end_recording(&mut recording, &mut stream);
        match (result, end) {
            (Ok(()), Ok(Some(path))) => Ok(saved(&path)),
            (Ok(()), Ok(None)) => Ok(String::new()),
            (Err(e), Ok(Some(path))) => Err(format!("{e} · {}", saved(&path))),
            (Err(error), _) | (_, Err(error)) => Err(error),
        }
    }
    fn encode(
        &mut self,
        fallback: bool,
        recording: &mut Option<ffmpeg::Mp4>,
        stream: &mut ring::Stream,
    ) -> Result<(), String> {
        if fallback
            && self.player.fullscreen()
            && ffmpeg::black(&self.exe, self.player, &self.stop)?
        {
            self.status.monitor = true;
            self.status.display = self.player.monitor();
            self.status.report(&self.app);
        }
        let mut failure = String::new();
        let mut ring = ring::Ring::new(self.replay_seconds);
        let mut saving = ReplaySave::default();
        for (attempt, (label, codec)) in ffmpeg::ENCODERS.iter().enumerate() {
            if self.stop.load(Ordering::Acquire) || !self.player.valid() {
                return Ok(());
            }
            if self.status.monitor
                && (self.status.display == 0
                    || self.status.display != self.player.monitor()
                    || !native::monitor_allowed(&self.app, self.player))
            {
                return Err("显示器采集仅限已授权的前台全屏游戏".into());
            }
            *stream = ring::Stream::default();
            let _encoder = ffmpeg::Encoder::spawn(
                &self.exe,
                self.player,
                self.status.display,
                codec,
                self.tx.clone(),
                attempt,
            )?;
            let mut pending = Vec::with_capacity(32768 + ring::TS);
            let start = Instant::now();
            let mut last_report = start;
            let mut last_data = start;
            while !self.stop.load(Ordering::Acquire) {
                if let Some(j) = saving.0.take() {
                    if j.is_finished() {
                        self.status.saving = false;
                        self.status.message = match j.join() {
                            Ok(Ok(path)) => {
                                self.status.highlight = Some(Instant::now());
                                saved(&path)
                            }
                            Ok(Err(e)) => e,
                            _ => "保存回放失败".into(),
                        };
                        self.status.report(&self.app);
                    } else {
                        saving.0 = Some(j);
                    }
                }
                if !stream.ready() && start.elapsed() > Duration::from_secs(8) {
                    failure = format!("{label} 等待 WGC 帧超时");
                    break;
                }
                if last_data.elapsed() > Duration::from_secs(12) {
                    return Err("未收到新的采集帧，已停止".into());
                }
                match self.rx.recv_timeout(Duration::from_secs(1)) {
                    Ok(Message::Data(n, data)) if n == attempt => {
                        last_data = Instant::now();
                        pending.extend(data);
                        let consumed = pending.len() / ring::TS * ring::TS;
                        for packet in pending[..consumed].as_chunks::<{ ring::TS }>().0 {
                            if let Some(group) = stream.packet(packet)? {
                                if let Some(file) = recording {
                                    file.write(&group.data)?;
                                }
                                if self.status.replay {
                                    ring.push(group);
                                }
                            }
                        }
                        pending.drain(..consumed);
                        if stream.ready() && self.status.pending {
                            self.status.pending = false;
                            self.status.encoder = Some(label);
                            if self.status.recording {
                                self.begin_recording(recording)?;
                            }
                            self.status.report(&self.app);
                        }
                        if self.status.replay && last_report.elapsed() >= Duration::from_secs(1) {
                            let seconds = ring.trim(stream);
                            last_report = Instant::now();
                            if seconds != self.status.seconds {
                                self.status.seconds = seconds;
                                self.status.report(&self.app);
                            }
                        }
                    }
                    Ok(Message::AudioError(n, e)) if n == attempt => {
                        // EPIPE is expected when probing an unavailable encoder.
                        if e.starts_with("进程音频") {
                            return Err(e);
                        }
                        if stream.ready() {
                            return Err(format!("音频管道关闭：{e}"));
                        }
                    }
                    Ok(Message::End(n, e)) if n == attempt => {
                        if stream.ready() {
                            return Err(format!("{label} 采集中断：{e}"));
                        }
                        failure = e;
                        break;
                    }
                    Ok(Message::Stop) => return Ok(()),
                    Ok(Message::Record) => {
                        self.status.recording = !self.status.recording;
                        if self.status.recording && stream.ready() {
                            self.begin_recording(recording)?;
                        } else if let Some(path) = self.end_recording(recording, stream)? {
                            // Finish the current GOP without interrupting replay.
                            self.status.message = saved(&path);
                        }
                        self.status.report(&self.app);
                    }
                    Ok(Message::SetReplay(enabled)) if self.status.replay != enabled => {
                        self.status.replay = enabled;
                        self.status.message.clear();
                        ring = ring::Ring::new(self.replay_seconds);
                        self.status.seconds = 0;
                        self.status.report(&self.app);
                    }
                    Ok(Message::SetReplaySeconds(seconds)) => {
                        self.replay_seconds = seconds;
                        ring.set_limit(seconds);
                        let buffered = ring.trim(stream);
                        if buffered != self.status.seconds {
                            self.status.seconds = buffered;
                        }
                        self.status.report(&self.app);
                    }
                    Ok(Message::Save) if self.status.replay && saving.0.is_none() => {
                        let seconds = ring.trim(stream);
                        match ring.snapshot(stream) {
                            Ok(groups) => {
                                let (exe, dir) = (self.exe.clone(), self.dir.clone());
                                let app = self.app.clone();
                                let player = self.player;
                                saving.0 = Some(thread::spawn(move || {
                                    let result = save_replay(&exe, &dir, groups);
                                    match &result {
                                        Ok(path) => {
                                            push(
                                                &app,
                                                Some(player),
                                                Notice::ReplaySaved { seconds },
                                            );
                                            let _ = app.emit_to(
                                                "main", "vstarstrap:toast",
                                                serde_json::json!({"text":saved(path),"icon":"checkCircle"}),
                                            );
                                        }
                                        Err(e) => crate::toast(&app, e),
                                    }
                                    result
                                }));
                                self.status.saving = true;
                                self.status.message = "正在保存回放…".into();
                            }
                            Err(e) => self.status.message = e,
                        }
                        self.status.report(&self.app);
                    }
                    _ => (),
                }
                if !self.status.replay && !self.status.recording {
                    return Ok(());
                }
            }
        }
        if self.stop.load(Ordering::Acquire) {
            return Ok(());
        }
        Err(format!(
            "WGC 或硬件编码不可用（NVENC / AMF / QSV）。请检查 FFmpeg 与显卡驱动。{failure}"
        ))
    }
}
fn saved(path: &Path) -> String {
    format!(
        "已保存到 视频 / VStarstrap / {}",
        path.file_name().unwrap_or_default().to_string_lossy()
    )
}
fn save_replay(exe: &Path, dir: &Path, groups: Vec<Arc<Vec<u8>>>) -> Result<PathBuf, String> {
    let mut file = ffmpeg::Mp4::open(exe, dir, "replay")?;
    for data in groups {
        file.write(&data)?;
    }
    file.finish()
}
fn finish(
    recording: &mut Option<ffmpeg::Mp4>,
    stream: &mut ring::Stream,
) -> Result<Option<PathBuf>, String> {
    let Some(mut file) = recording.take() else {
        return Ok(None);
    };
    file.write(stream.partial())?;
    file.finish().map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::{core::w, Win32::UI::WindowsAndMessaging::*};
    #[test]
    fn replay_arms_once_and_respects_stop_across_focus_changes() {
        let a = Player { hwnd: 12, pid: 7 };
        let b = Player { hwnd: 13, pid: 8 };
        let mut gate = ReplayGate::default();
        gate.reconcile(Some(a), true);
        assert!(gate.claim(a));
        // Status updates, menu opens and encoder errors are not start actions.
        gate.reconcile(Some(a), true);
        assert!(!gate.claim(a));
        gate.reconcile(Some(a), false);
        gate.reconcile(Some(a), true);
        assert!(gate.claim(a));
        gate.paused = Some(a);
        gate.reconcile(Some(a), false);
        gate.reconcile(Some(a), true);
        assert!(!gate.claim(a));
        gate.reconcile(None, true);
        gate.reconcile(Some(a), true);
        assert!(gate.claim(a));
        gate.paused = Some(a);
        gate.reconcile(Some(b), true);
        assert!(gate.claim(b));
    }
    // No game, other app, or display is captured. This fixture owns its HWND.
    #[test]
    #[ignore = "requires interactive Windows, process loopback, FFmpeg gfxcapture and a GPU encoder"]
    fn external_window_to_mp4() {
        capture_fixture(false);
    }

    #[test]
    #[ignore = "plays a quiet test tone; requires interactive Windows, FFmpeg gfxcapture and a GPU encoder"]
    fn continuous_audio_to_mp4() {
        capture_fixture(true);
    }

    fn test_window() -> (Player, thread::JoinHandle<()>) {
        let (ready, window) = mpsc::channel();
        let thread = thread::spawn(move || unsafe {
            let hwnd = CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!("VStarstrap WGC test"),
                WS_POPUP | WS_VISIBLE | 6,
                20,
                20,
                480,
                240,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            );
            assert!(!hwnd.is_null());
            ready.send(hwnd as usize).unwrap();
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                DispatchMessageW(&msg);
                if IsWindow(hwnd) == 0 {
                    break;
                }
            }
        });
        let player = Player {
            hwnd: window.recv().unwrap(),
            pid: std::process::id(),
        };
        assert!(!player.valid(), "a non-Player window must never qualify");
        (player, thread)
    }

    #[test]
    #[ignore = "requires interactive Windows and FFmpeg gfxcapture; captures only our own test window"]
    fn window_to_png() {
        let exe = ffmpeg::executable().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let (player, thread) = test_window();
        let stale = ffmpeg::screenshot(&exe, player, dir.path(), || false);
        let shot = ffmpeg::screenshot(&exe, player, dir.path(), || unsafe {
            IsWindow(player.window()) != 0
        });
        unsafe { PostMessageW(player.window(), WM_CLOSE, 0, 0) };
        thread.join().unwrap();
        assert!(stale.is_err());
        let shot = shot.unwrap();
        assert_eq!(shot.extension().unwrap(), "png");
        let bytes = std::fs::read(shot).unwrap();
        assert_eq!(&bytes[12..16], b"IHDR");
        assert_eq!(u32::from_be_bytes(bytes[16..20].try_into().unwrap()), 480);
        assert_eq!(u32::from_be_bytes(bytes[20..24].try_into().unwrap()), 240);
        assert_eq!(&bytes[bytes.len() - 8..bytes.len() - 4], b"IEND");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    fn capture_fixture(with_tone: bool) {
        let _tone = with_tone.then(audio::reference_tone);
        let exe = ffmpeg::executable().unwrap();
        let (player, thread) = test_window();
        assert!(!ffmpeg::black(&exe, player, &AtomicBool::default()).unwrap());
        let (tx, rx) = mpsc::sync_channel(64);
        let mut ring = ring::Ring::default();
        let mut stream = ring::Stream::default();
        let mut bytes = Vec::new();
        let dir = tempfile::tempdir().unwrap();
        let dir = std::env::var_os("VSTARSTRAP_TEST_VIDEO")
            .map(PathBuf::from)
            .unwrap_or(dir.path().into());
        let duration = std::env::var("VSTARSTRAP_TEST_SECONDS")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(5);
        let mut record = Some(ffmpeg::Mp4::open(&exe, &dir, "test").unwrap());
        let mut ok = false;
        for (n, (name, codec)) in ffmpeg::ENCODERS.iter().enumerate() {
            let _encoder = ffmpeg::Encoder::spawn(&exe, player, 0, codec, tx.clone(), n).unwrap();
            let now = Instant::now();
            while now.elapsed().as_secs() < duration {
                match rx.recv_timeout(Duration::from_secs(7)).unwrap() {
                    Message::Data(i, data) if i == n => {
                        bytes.extend(data);
                        let consumed = bytes.len() / ring::TS * ring::TS;
                        for packet in bytes[..consumed].as_chunks::<{ ring::TS }>().0 {
                            if let Some(group) = stream.packet(packet).unwrap() {
                                record.as_mut().unwrap().write(&group.data).unwrap();
                                ring.push(group);
                            }
                        }
                        ring.trim(&stream);
                        bytes.drain(..consumed);
                    }
                    Message::End(i, e) if i == n => {
                        eprintln!("{name} ended: {e}");
                        break;
                    }
                    Message::AudioError(i, e) if i == n => eprintln!("audio: {e}"),
                    _ => (),
                }
            }
            if stream.ready() {
                eprintln!("encoder={name}, buffered={}s", ring.trim(&stream));
                ok = true;
                break;
            }
        }
        unsafe {
            PostMessageW(player.window(), WM_CLOSE, 0, 0);
        }
        thread.join().unwrap();
        assert!(ok);
        let replay = save_replay(&exe, &dir, ring.snapshot(&stream).unwrap()).unwrap();
        let full = finish(&mut record, &mut stream).unwrap().unwrap();
        for (path, expected) in [(full, duration), (replay, duration.min(30))] {
            if with_tone {
                assert_continuous_tone(&exe, &path, expected);
            }
            eprintln!(
                "{}: {} bytes",
                path.display(),
                std::fs::metadata(&path).unwrap().len()
            );
        }
    }
    // Inspect the final AAC, not just TS timestamps or the presence of an audio stream.
    fn assert_continuous_tone(exe: &Path, path: &Path, expected: u64) {
        let out = std::process::Command::new(exe)
            .args(["-v", "error", "-nostdin", "-i"])
            .arg(path)
            .args(["-vn", "-ac", "1", "-ar", "48000", "-f", "f32le", "pipe:1"])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let levels: Vec<f32> = out
            .stdout
            .as_chunks::<{ 480 * 4 }>()
            .0
            .iter()
            .map(|block| {
                (block
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|s| f32::from_le_bytes(*s).powi(2))
                    .sum::<f32>()
                    / 480.)
                    .sqrt()
            })
            .collect();
        assert!(
            levels.len() > 100 && levels.len() + 200 > expected as usize * 100,
            "only {} audio blocks",
            levels.len()
        );
        // Exclude AAC priming and GOP boundaries, not gaps in the body.
        let body = &levels[15..levels.len() - 10];
        let peak = body.iter().copied().fold(0., f32::max);
        let gaps = body.iter().filter(|rms| **rms < peak * 0.25).count();
        eprintln!(
            "decoded {} x 10ms, peak rms={peak}, dropouts={gaps}",
            levels.len()
        );
        assert!(peak > 0.0001, "reference tone missing");
        assert_eq!(gaps, 0, "interrupted audio in {}", path.display());
    }
}
