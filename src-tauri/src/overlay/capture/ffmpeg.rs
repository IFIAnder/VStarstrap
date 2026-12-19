//! WGC and hardware H.264 are provided by FFmpeg's gfxcapture filter. Only
//! encoded transport packets cross the pipe, except for a tiny opt-in probe.
use super::{native::Player, Message};
use std::{
    fs,
    io::{Read, Write},
    os::windows::{
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, SyncSender},
        Arc,
    },
    thread,
    time::Duration,
};
use windows_sys::Win32::System::JobObjects::*;

pub const ENCODERS: [(&str, &str); 3] = [
    ("NVENC", "h264_nvenc"),
    ("AMF", "h264_amf"),
    ("QSV", "h264_qsv"),
];

pub fn executable() -> Result<PathBuf, String> {
    // Never execute a PATH / current-directory hit or a path received over IPC.
    let beside = std::env::current_exe()
        .map_err(crate::io_error)?
        .with_file_name("ffmpeg.exe");
    let root = PathBuf::from(std::env::var_os("SystemRoot").ok_or("缺少 Windows 目录")?);
    let program = PathBuf::from(std::env::var_os("ProgramFiles").ok_or("缺少 Program Files 目录")?);
    [
        // Cargo runs unit tests from deps/, one level below Tauri's resources.
        #[cfg(test)]
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources/ffmpeg.exe"),
        beside,
        root.join("ffmpeg.exe"),
        root.join("System32/ffmpeg.exe"),
        program.join("ffmpeg/bin/ffmpeg.exe"),
    ]
    .into_iter()
    .find(|p| p.is_file() && crate::guard_path(p).is_ok())
    .ok_or("未找到内置 FFmpeg（ffmpeg.exe），请重新运行安装包修复，或在 VStarStrap 目录放入带 gfxcapture 的 ffmpeg.exe".into())
}
fn command(exe: &Path) -> Command {
    let mut c = Command::new(exe);
    c.creation_flags(0x08000000)
        .args(["-hide_banner", "-nostdin", "-loglevel", "error"])
        .env_remove("FFREPORT")
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    c
}
fn source(player: Player, monitor: usize) -> String {
    let display = if monitor != 0 {
        format!("hmonitor={monitor}")
    } else {
        format!("hwnd={}", player.hwnd)
    };
    format!("gfxcapture={display}:display_border=0:capture_cursor=0:resize_mode=scale_aspect")
}

// When the parent crashes Windows must still stop the capture process.
struct Job(OwnedHandle);
impl Job {
    fn new() -> Result<Self, String> {
        unsafe {
            let h = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if h.is_null() {
                return Err(std::io::Error::last_os_error().to_string());
            }
            let h = OwnedHandle::from_raw_handle(h);
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            if SetInformationJobObject(
                h.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                &info as *const _ as _,
                std::mem::size_of_val(&info) as _,
            ) == 0
            {
                return Err(std::io::Error::last_os_error().to_string());
            }
            Ok(Self(h))
        }
    }
    fn spawn(&self, c: &mut Command) -> Result<Child, String> {
        let mut child = c.spawn().map_err(crate::io_error)?;
        if unsafe { AssignProcessToJobObject(self.0.as_raw_handle(), child.as_raw_handle()) } == 0 {
            let err = std::io::Error::last_os_error();
            let _ = child.kill();
            let _ = child.wait();
            return Err(err.to_string());
        }
        Ok(child)
    }
}

// A still is always a single WGC window frame, never a monitor fallback. Do
// not publish a partial image or a result from a previous Player session.
pub(super) fn screenshot(
    exe: &Path,
    player: Player,
    dir: &Path,
    current: impl Fn() -> bool,
) -> Result<PathBuf, String> {
    crate::guard_path(dir)?;
    let tmp = tempfile::Builder::new()
        .suffix(".partial")
        .tempfile_in(dir)
        .map_err(crate::io_error)?
        .into_temp_path();
    let graph = format!(
        "{},hwdownload,format=bgra,format=rgb24[v]",
        source(player, 0)
    );
    let job = Job::new()?;
    if !current() {
        return Err("游戏窗口已变化".into());
    }
    let mut child = job.spawn(
        command(exe)
            .args([
                "-filter_complex",
                &graph,
                "-map",
                "[v]",
                "-frames:v",
                "1",
                "-c:v",
                "png",
                "-f",
                "image2",
                "-update",
                "1",
                "-y",
            ])
            .arg(&tmp)
            .stdout(Stdio::null()),
    )?;
    let deadline = std::time::Instant::now() + Duration::from_secs(8);
    loop {
        if let Some(exit) = child.try_wait().map_err(crate::io_error)? {
            if !exit.success() {
                return Err("截图失败，请检查游戏窗口和 FFmpeg".into());
            }
            break;
        }
        if !current() || std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err("截图超时或游戏窗口已变化".into());
        }
        thread::sleep(Duration::from_millis(80));
    }
    let mut header = [0; 8];
    fs::File::open(&tmp)
        .and_then(|mut f| f.read_exact(&mut header))
        .map_err(crate::io_error)?;
    if &header != b"\x89PNG\r\n\x1a\n" || !current() {
        return Err("未获取有效的游戏画面".into());
    }
    let path = dir.join(format!(
        "VStarStrap-shot-{}.png",
        chrono::Local::now().format("%Y%m%d-%H%M%S-%3f")
    ));
    tmp.persist_noclobber(&path).map_err(|e| e.to_string())?;
    Ok(path)
}

// Do not infer black from a small compressed packet (a static lobby can also
// compress well). Probe only at startup, only if monitor capture is allowed.
pub fn black(exe: &Path, player: Player, stop: &AtomicBool) -> Result<bool, String> {
    let filter = format!(
        "{}:width=64:height=36:max_framerate=4,hwdownload,format=bgra[v]",
        source(player, 0)
    );
    let job = Job::new()?;
    let mut child = job.spawn(
        command(exe)
            .args([
                "-filter_complex",
                &filter,
                "-map",
                "[v]",
                "-frames:v",
                "8",
                "-fps_mode",
                "passthrough",
                "-c:v",
                "rawvideo",
                "-f",
                "rawvideo",
                "pipe:1",
            ])
            .stdout(Stdio::piped()),
    )?;
    let mut out = child.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut frame = [0; 64 * 36 * 4];
        for _ in 0..8 {
            if out.read_exact(&mut frame).is_err()
                || frame
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|p| p[..3].iter().any(|&v| v > 12))
            {
                let _ = tx.send(false);
                return;
            }
        }
        let _ = tx.send(true);
    });
    let result = rx.recv_timeout(Duration::from_secs(5)).unwrap_or(false);
    let _ = child.kill();
    let _ = child.wait();
    Ok(result && !stop.load(Ordering::Acquire))
}

pub struct Encoder {
    child: Child,
    stop: Arc<AtomicBool>,
    _job: Job,
}
impl Drop for Encoder {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Encoder {
    pub fn spawn(
        exe: &Path,
        player: Player,
        monitor: usize,
        codec: &str,
        tx: SyncSender<Message>,
        attempt: usize,
    ) -> Result<Self, String> {
        let convert = if codec == "h264_qsv" {
            ",hwmap=derive_device=qsv,format=qsv,vpp_qsv=format=nv12"
        } else {
            ""
        };
        let graph = format!(
            "{}:width=-2:height=-2:max_framerate=60{convert}[v]",
            source(player, monitor)
        );
        let job = Job::new()?;
        let mut c = command(exe);
        c.args([
            "-f",
            "f32le",
            "-ar",
            "48000",
            "-ac",
            "2",
            "-probesize",
            "32",
            "-analyzeduration",
            "0",
            "-i",
            "pipe:0",
            "-filter_complex",
            &graph,
            "-map",
            "[v]",
            "-map",
            "0:a:0",
            "-c:v",
            codec,
            "-b:v",
            "12M",
            "-maxrate",
            "18M",
            "-bufsize",
            "24M",
            "-g",
            "60",
            "-bf",
            "0",
            "-force_key_frames",
            "expr:gte(t,n_forced)",
            "-fps_mode",
            "passthrough",
            "-c:a",
            "aac",
            "-b:a",
            "160k",
            "-mpegts_start_pid",
            "256",
            "-mpegts_pmt_start_pid",
            "4096",
            "-muxdelay",
            "0",
            "-flush_packets",
            "1",
            "-f",
            "mpegts",
            "pipe:1",
        ]);
        let mut child = job.spawn(
            c.stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped()),
        )?;
        let mut output = child.stdout.take().unwrap();
        let errors = child.stderr.take().unwrap();
        let input = child.stdin.take().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let audio_stop = stop.clone();
        let audio_tx = tx.clone();
        thread::spawn(move || {
            if let Err(e) = super::audio::loopback(player.pid, input, audio_stop.clone()) {
                if !audio_stop.load(Ordering::Acquire) {
                    let _ = audio_tx.send(Message::AudioError(attempt, e));
                }
            }
        });
        let error_log = thread::spawn(move || {
            let mut text = String::new();
            let _ = errors.take(4096).read_to_string(&mut text);
            text.lines()
                .next()
                .unwrap_or_default()
                .chars()
                .take(180)
                .collect::<String>()
        });
        thread::spawn(move || {
            let mut chunk = [0; 32768];
            while let Ok(count) = output.read(&mut chunk) {
                if count == 0 {
                    break;
                }
                if tx
                    .send(Message::Data(attempt, chunk[..count].to_vec()))
                    .is_err()
                {
                    return;
                }
            }
            let _ = tx.send(Message::End(attempt, error_log.join().unwrap_or_default()));
        });
        Ok(Self {
            child,
            stop,
            _job: job,
        })
    }
}

// Stream-copy only; finalization never competes for another GPU encode session.
pub struct Mp4 {
    child: Child,
    tmp: tempfile::TempPath,
    path: PathBuf,
    _job: Job,
}
impl Mp4 {
    pub fn open(exe: &Path, dir: &Path, kind: &str) -> Result<Self, String> {
        crate::guard_path(dir)?;
        fs::create_dir_all(dir).map_err(crate::io_error)?;
        let tmp = tempfile::Builder::new()
            .suffix(".partial")
            .tempfile_in(dir)
            .map_err(crate::io_error)?
            .into_temp_path();
        let path = dir.join(format!(
            "VStarStrap-{kind}-{}.mp4",
            chrono::Local::now().format("%Y%m%d-%H%M%S-%3f")
        ));
        let job = Job::new()?;
        let child = job.spawn(
            command(exe)
                .args([
                    "-f",
                    "mpegts",
                    "-i",
                    "pipe:0",
                    "-map",
                    "0:v:0",
                    "-map",
                    "0:a:0",
                    "-c",
                    "copy",
                    "-bsf:a",
                    "aac_adtstoasc",
                    "-f",
                    "mp4",
                    "-y",
                ])
                .arg(&tmp)
                .stdin(Stdio::piped())
                .stdout(Stdio::null()),
        )?;
        Ok(Self {
            child,
            tmp,
            path,
            _job: job,
        })
    }
    pub fn write(&mut self, data: &[u8]) -> Result<(), String> {
        self.child
            .stdin
            .as_mut()
            .unwrap()
            .write_all(data)
            .map_err(crate::io_error)
    }
    pub fn finish(mut self) -> Result<PathBuf, String> {
        drop(self.child.stdin.take());
        if !self.child.wait().map_err(crate::io_error)?.success()
            || fs::metadata(&self.tmp).map_err(crate::io_error)?.len() < 1024
        {
            return Err("没有可保存的音视频帧，MP4 未生成".into());
        }
        self.tmp
            .persist_noclobber(&self.path)
            .map_err(|e| e.to_string())?;
        Ok(self.path)
    }
}
