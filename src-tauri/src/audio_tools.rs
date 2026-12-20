//! Roblox cached audio discovery, classification and export for the Tools page.
//!
//! Cached assets usually live inside an RBXH envelope (`rbx-storage`). Bundled
//! sounds and raw cache files are recognised by their magic bytes instead.

use super::*;
use chrono::{Local, TimeZone};
use std::io::{Read, Seek, SeekFrom};
use std::time::{Instant, UNIX_EPOCH};

const MAX_SCAN_FILES: usize = 60_000;
const MAX_NEST_DEPTH: usize = 8;
const MAX_RAW_SEARCH: u64 = 1 << 20;
const MIN_AUDIO_BYTES: u64 = 512;
const MAX_EXPORT_BYTES: u64 = 256 * 1024 * 1024;
const EXPORT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(180);
const HEAD_LEN: usize = 64;
const READ_CHUNK: usize = 8192;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioItem {
    pub id: String,
    pub path: String,
    pub name: String,
    pub source: String,
    /// `ogg` | `mp3` | `wav` | `flac`
    pub format: String,
    pub codec: String,
    /// Bytes of the audio payload inside the cache file.
    pub size_bytes: u64,
    pub duration_ms: Option<u64>,
    pub mtime_ms: Option<i64>,
    pub offset: u64,
    pub length: u64,
    pub cache: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioSource {
    pub label: String,
    pub path: String,
    pub files: u64,
    pub audio: u64,
    pub cache: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioScan {
    pub items: Vec<AudioItem>,
    pub sources: Vec<AudioSource>,
    pub scanned_files: u64,
    pub elapsed_ms: u64,
    pub default_output_dir: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClearOutcome {
    pub removed: u64,
    pub freed_bytes: u64,
    pub failed: Vec<String>,
}

struct DirSpec {
    label: String,
    path: PathBuf,
    cache: bool,
}

fn directory_specs(extra: &[String]) -> Vec<DirSpec> {
    let mut list: Vec<DirSpec> = Vec::new();
    let mut add = |label: String, path: PathBuf, cache: bool| {
        if !path.is_dir() {
            return;
        }
        let key = path.to_string_lossy().to_lowercase();
        if list.iter().any(|spec| spec.path.to_string_lossy().to_lowercase() == key) {
            return;
        }
        list.push(DirSpec { label, path, cache });
    };
    if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        let root = local.join("Roblox");
        add("Roblox 资源缓存（rbx-storage）".into(), root.join("rbx-storage"), true);
        add("Roblox 资源缓存（rbx-storage-sc）".into(), root.join("rbx-storage-sc"), true);
        let versions = root.join("Versions");
        if let Ok(entries) = fs::read_dir(&versions) {
            let mut dirs: Vec<_> = entries.flatten().filter(|entry| entry.path().is_dir()).collect();
            dirs.sort_by_key(|entry| entry.file_name());
            for entry in dirs {
                for sub in ["content", "ExtraContent", "StudioContent"] {
                    add(
                        format!("Roblox 客户端内置音效（{sub}/sounds）"),
                        entry.path().join(sub).join("sounds"),
                        false,
                    );
                }
            }
        }
    }
    let mut temps: Vec<PathBuf> = Vec::new();
    for key in ["TEMP", "TMP"] {
        if let Some(value) = std::env::var_os(key) {
            temps.push(PathBuf::from(value));
        }
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        temps.push(local.join("Temp"));
    }
    for base in temps {
        let cache = base.join("Roblox");
        for (name, dir) in [
            ("http", cache.join("http")),
            ("http-wob", cache.join("http-wob")),
            ("sounds", cache.join("sounds")),
        ] {
            add(format!("Roblox 临时缓存（{name}）"), dir, true);
        }
        if let Ok(entries) = fs::read_dir(&cache) {
            let mut dirs: Vec<_> = entries.flatten().filter(|entry| entry.path().is_dir()).collect();
            dirs.sort_by_key(|entry| entry.file_name());
            for entry in dirs {
                let name = entry.file_name().to_string_lossy().to_string();
                if name.starts_with("ContentProvider_") {
                    add(format!("Roblox 临时缓存（{name}）"), entry.path(), true);
                }
            }
        }
    }
    for raw in extra.iter().take(8) {
        let raw = raw.trim();
        if raw.is_empty() {
            continue;
        }
        let path = PathBuf::from(raw);
        if path.is_dir() && guard_path(&path).is_ok() {
            let label = path
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_else(|| "自定义目录".into());
            add(format!("自定义目录（{label}）"), path, false);
        }
    }
    list
}

pub fn default_output_dir() -> String {
    let home = std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let music = home.join("Music");
    let base = if music.is_dir() { music } else { home };
    base.join("VStarstrap Audio").display().to_string()
}

pub fn prepare_output_dir(raw: &str) -> Result<PathBuf, String> {
    let trimmed = raw.trim().trim_matches('"');
    if trimmed.is_empty() {
        return Err("请先选择导出目录".into());
    }
    let path = PathBuf::from(trimmed);
    if !path.is_absolute() {
        return Err("导出目录必须是完整路径（例如 D:\\Music\\VStarstrap Audio）".into());
    }
    if path.parent().is_none() {
        return Err("不能把音频直接导出到磁盘根目录，请选择子文件夹".into());
    }
    let lower = path.to_string_lossy().to_lowercase();
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let root = PathBuf::from(local).join("Roblox").to_string_lossy().to_lowercase();
        if lower == root || lower.starts_with(&format!("{root}\\")) {
            return Err("导出目录不能位于 Roblox 目录内，请选择其他位置".into());
        }
    }
    for key in ["TEMP", "TMP"] {
        if let Some(temp) = std::env::var_os(key) {
            let root = PathBuf::from(temp).join("Roblox").to_string_lossy().to_lowercase();
            if lower == root || lower.starts_with(&format!("{root}\\")) {
                return Err("导出目录不能位于 Roblox 临时缓存内，请选择其他位置".into());
            }
        }
    }
    guard_path(&path)?;
    fs::create_dir_all(&path).map_err(|e| format!("无法创建导出目录 {}：{e}", path.display()))?;
    guard_path(&path)?;
    Ok(path)
}

pub(crate) fn collect_files(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if out.len() >= MAX_SCAN_FILES || depth > MAX_NEST_DEPTH {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if out.len() >= MAX_SCAN_FILES {
            break;
        }
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if is_link(&meta) {
            continue;
        }
        if meta.is_dir() {
            collect_files(&path, depth + 1, out);
        } else if meta.is_file() {
            out.push(path);
        }
    }
}

pub(crate) fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|window| window == needle)
}

fn rfind(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    (0..=haystack.len() - needle.len())
        .rev()
        .find(|&index| &haystack[index..index + needle.len()] == needle)
}

pub(crate) fn read_up_to(file: &mut fs::File, buffer: &mut [u8]) -> usize {
    let mut filled = 0usize;
    while filled < buffer.len() {
        match file.read(&mut buffer[filled..]) {
            Ok(0) => break,
            Ok(read) => filled += read,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    filled
}

fn classify(head: &[u8]) -> Option<(String, String)> {
    if head.len() >= 10 && head[0..4] == *b"OggS" && head[4] == 0 && (head[5] & 0xF8) == 0 {
        let codec = if find(head, b"OpusHead").is_some() {
            "Opus"
        } else if find(head, b"\x01vorbis").is_some() {
            "Vorbis"
        } else {
            "Ogg"
        };
        return Some(("ogg".into(), codec.into()));
    }
    if head.len() >= 8 && head[0..4] == *b"fLaC" && (head[4] & 0x7F) == 0 {
        return Some(("flac".into(), "FLAC".into()));
    }
    if head.len() >= 12 && head[0..4] == *b"RIFF" && head[8..12] == *b"WAVE" {
        return Some(("wav".into(), "PCM".into()));
    }
    if head.len() >= 10
        && head[0..3] == *b"ID3"
        && (2..=4).contains(&head[3])
        && head[4] == 0
        && head[6] < 0x80
        && head[7] < 0x80
        && head[8] < 0x80
        && head[9] < 0x80
    {
        return Some(("mp3".into(), "MP3".into()));
    }
    if head.len() >= 4
        && head[0] == 0xFF
        && (head[1] & 0xE0) == 0xE0
        && (head[1] & 0x18) != 0x08
        && (head[1] & 0x06) != 0
        && !matches!((head[2] >> 4) & 0x0F, 0 | 15)
        && ((head[2] >> 2) & 0x03) != 3
    {
        return Some(("mp3".into(), "MP3".into()));
    }
    None
}

/// Extracts the audio payload out of an RBXH cache envelope.
fn rbxh_payload(file: &mut fs::File, file_size: u64) -> Option<(String, String, u64, u64)> {
    let (offset, content_len) = rbxh_content(file, file_size, MIN_AUDIO_BYTES)?;
    let mut head = [0u8; HEAD_LEN];
    file.seek(SeekFrom::Start(offset)).ok()?;
    let read = read_up_to(file, &mut head);
    let (format, codec) = classify(&head[..read])?;
    Some((format, codec, offset, content_len))
}

/// Reads the RBXH cache envelope and returns the payload position and length
/// when the entry is a successful response with a payload of at least `min_len`.
/// Shared by the audio and image scanners.
pub(crate) fn rbxh_content(file: &mut fs::File, file_size: u64, min_len: u64) -> Option<(u64, u64)> {
    let mut header = [0u8; 12];
    file.seek(SeekFrom::Start(0)).ok()?;
    file.read_exact(&mut header).ok()?;
    if header[0..4] != *b"RBXH" {
        return None;
    }
    let link_len = u32::from_le_bytes(header[8..12].try_into().ok()?) as u64;
    if link_len > 4096 {
        return None;
    }
    let fixed = 12u64.checked_add(link_len)?;
    if fixed + 25 > file_size {
        return None;
    }
    let mut fields = [0u8; 17];
    file.seek(SeekFrom::Start(fixed)).ok()?;
    file.read_exact(&mut fields).ok()?;
    let status = u32::from_le_bytes(fields[1..5].try_into().ok()?);
    let header_len = u32::from_le_bytes(fields[5..9].try_into().ok()?) as u64;
    let content_len = u32::from_le_bytes(fields[13..17].try_into().ok()?) as u64;
    if status >= 300 || content_len < min_len || header_len > (1 << 20) {
        return None;
    }
    let offset = fixed + 25 + header_len;
    if offset + content_len > file_size {
        return None;
    }
    Some((offset, content_len))
}

fn raw_payload(file: &mut fs::File, file_size: u64) -> Option<(String, String, u64, u64)> {
    let probe = file_size.min(MAX_RAW_SEARCH) as usize;
    let mut buffer = vec![0u8; probe];
    file.seek(SeekFrom::Start(0)).ok()?;
    let read = read_up_to(file, &mut buffer);
    let buffer = &buffer[..read];
    if let Some((format, codec)) = classify(buffer) {
        return Some((format, codec, 0, file_size));
    }
    for magic in [&b"OggS"[..], &b"fLaC"[..], &b"ID3"[..]] {
        if let Some(index) = find(buffer, magic) {
            if let Some((format, codec)) = classify(&buffer[index..]) {
                return Some((format, codec, index as u64, file_size - index as u64));
            }
        }
    }
    let mut start = 0usize;
    while let Some(found) = find(&buffer[start..], b"RIFF") {
        let index = start + found;
        if index + 12 <= buffer.len() && buffer[index + 8..index + 12] == *b"WAVE" {
            return Some(("wav".into(), "PCM".into(), index as u64, file_size - index as u64));
        }
        start = index + 4;
    }
    None
}

fn inspect(path: &Path, spec: &DirSpec) -> Option<AudioItem> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || is_link(&meta) {
        return None;
    }
    let file_size = meta.len();
    if file_size < MIN_AUDIO_BYTES {
        return None;
    }
    let mtime_ms = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|elapsed| elapsed.as_millis() as i64);
    let mut file = fs::File::open(path).ok()?;
    // RBXH envelopes wrap one resource each: when the payload at the recorded
    // offset is not audio, scanning the rest of the file is wasted I/O. Only
    // raw (header-less) files get the magic search that tolerates prefixes.
    file.seek(SeekFrom::Start(0)).ok()?;
    let mut magic = [0u8; 4];
    file.read_exact(&mut magic).ok()?;
    let payload = if &magic == b"RBXH" {
        rbxh_payload(&mut file, file_size)
    } else {
        raw_payload(&mut file, file_size)
    }?;
    let (format, codec, offset, length) = payload;
    let duration_ms = duration_ms(&mut file, offset, length, &format);
    Some(AudioItem {
        id: format!("audio-{}-{}", stable_id(path), offset),
        path: path.display().to_string(),
        name: path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default(),
        source: spec.label.clone(),
        format,
        codec,
        size_bytes: length,
        duration_ms,
        mtime_ms,
        offset,
        length,
        cache: spec.cache,
    })
}

fn duration_ms(file: &mut fs::File, offset: u64, length: u64, format: &str) -> Option<u64> {
    match format {
        "ogg" => ogg_duration(file, offset, length),
        "mp3" => mp3_duration(file, offset, length),
        "wav" => wav_duration(file, offset, length),
        "flac" => flac_duration(file, offset, length),
        _ => None,
    }
}

fn ogg_duration(file: &mut fs::File, offset: u64, length: u64) -> Option<u64> {
    let head_len = length.min(READ_CHUNK as u64) as usize;
    let mut head = vec![0u8; head_len];
    file.seek(SeekFrom::Start(offset)).ok()?;
    let read = read_up_to(file, &mut head);
    let head = &head[..read];
    let rate: u64 = if let Some(index) = find(head, b"\x01vorbis") {
        let rate = u32::from_le_bytes(head.get(index + 12..index + 16)?.try_into().ok()?) as u64;
        if (8000..=192_000).contains(&rate) { rate } else { 0 }
    } else if find(head, b"OpusHead").is_some() {
        48_000
    } else {
        0
    };
    if rate == 0 {
        return None;
    }
    let tail_len = length.min(READ_CHUNK as u64) as usize;
    let mut tail = vec![0u8; tail_len];
    file.seek(SeekFrom::Start(offset + length - tail_len as u64)).ok()?;
    let read = read_up_to(file, &mut tail);
    let tail = &tail[..read];
    let mut end = tail.len();
    while let Some(index) = rfind(&tail[..end], b"OggS") {
        if index + 14 <= tail.len() {
            let granule = i64::from_le_bytes(tail[index + 6..index + 14].try_into().ok()?);
            if granule > 0 {
                let milliseconds = (granule as u64).saturating_mul(1000) / rate;
                if milliseconds > 0 && milliseconds < 24 * 3600 * 1000 * 4 {
                    return Some(milliseconds);
                }
            }
        }
        end = index;
    }
    None
}

fn mp3_duration(file: &mut fs::File, offset: u64, length: u64) -> Option<u64> {
    let head_len = length.min(65536) as usize;
    let mut head = vec![0u8; head_len];
    file.seek(SeekFrom::Start(offset)).ok()?;
    let read = read_up_to(file, &mut head);
    let head = &head[..read];
    let mut audio_start = 0usize;
    if head.len() >= 10 && head[0..3] == *b"ID3" {
        let size = ((head[6] as usize) << 21) | ((head[7] as usize) << 14) | ((head[8] as usize) << 7) | head[9] as usize;
        audio_start = 10 + size + if head[5] & 0x10 != 0 { 10 } else { 0 };
    }
    let mut index = audio_start;
    while index + 4 <= head.len() {
        let b1 = head[index + 1];
        let b2 = head[index + 2];
        if head[index] == 0xFF && (b1 & 0xE0) == 0xE0 {
            let version = (b1 >> 3) & 0x03; // 0 = MPEG 2.5, 2 = MPEG 2, 3 = MPEG 1
            let layer_iii = ((b1 >> 1) & 0x03) == 1;
            let bitrate_index = (b2 >> 4) & 0x0F;
            let rate_index = (b2 >> 2) & 0x03;
            if version != 1 && layer_iii && (1..=14).contains(&bitrate_index) && rate_index < 3 {
                const MPEG1: [u32; 15] = [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320];
                const MPEG2: [u32; 15] = [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];
                let bitrate = if version == 3 { MPEG1[bitrate_index as usize] } else { MPEG2[bitrate_index as usize] };
                if bitrate == 0 {
                    break;
                }
                let bytes = length.saturating_sub(audio_start as u64);
                let milliseconds = bytes.saturating_mul(8) / bitrate as u64;
                if milliseconds > 0 {
                    return Some(milliseconds);
                }
                return None;
            }
        }
        index += 1;
    }
    None
}

fn wav_duration(file: &mut fs::File, offset: u64, length: u64) -> Option<u64> {
    let head_len = length.min(4096) as usize;
    let mut head = vec![0u8; head_len];
    file.seek(SeekFrom::Start(offset)).ok()?;
    let read = read_up_to(file, &mut head);
    let head = &head[..read];
    if head.len() < 12 || head[0..4] != *b"RIFF" || head[8..12] != *b"WAVE" {
        return None;
    }
    let mut byte_rate = 0u64;
    let mut data_size = 0u64;
    let mut position = 12usize;
    while position + 8 <= head.len() {
        let size = u32::from_le_bytes(head[position + 4..position + 8].try_into().ok()?) as u64;
        if &head[position..position + 4] == b"fmt " {
            if position + 20 <= head.len() {
                byte_rate = u32::from_le_bytes(head[position + 16..position + 20].try_into().ok()?) as u64;
            }
        } else if &head[position..position + 4] == b"data" {
            data_size = size;
            break;
        }
        let step = 8 + size + (size & 1);
        if step == 0 || step > head.len() as u64 {
            break;
        }
        position += step as usize;
    }
    if byte_rate == 0 || data_size == 0 {
        return None;
    }
    Some(data_size.saturating_mul(1000) / byte_rate)
}

fn flac_duration(file: &mut fs::File, offset: u64, length: u64) -> Option<u64> {
    if length < 42 {
        return None;
    }
    let mut head = [0u8; 42];
    file.seek(SeekFrom::Start(offset)).ok()?;
    let read = read_up_to(file, &mut head);
    if read < 42 || head[0..4] != *b"fLaC" {
        return None;
    }
    let rate = ((head[18] as u32) << 12) | ((head[19] as u32) << 4) | (head[20] as u32 >> 4);
    let total = ((head[21] as u64 & 0x0F) << 32)
        | ((head[22] as u64) << 24)
        | ((head[23] as u64) << 16)
        | ((head[24] as u64) << 8)
        | head[25] as u64;
    if rate == 0 || total == 0 {
        return None;
    }
    Some(total.saturating_mul(1000) / rate as u64)
}

pub fn duration_bucket(duration_ms: Option<u64>) -> &'static str {
    match duration_ms {
        None => "unknown",
        Some(milliseconds) if milliseconds < 30_000 => "short",
        Some(milliseconds) if milliseconds < 120_000 => "medium",
        Some(milliseconds) if milliseconds < 300_000 => "long",
        Some(_) => "verylong",
    }
}

pub fn duration_folder(duration_ms: Option<u64>) -> &'static str {
    match duration_bucket(duration_ms) {
        "short" => "短音效（30 秒内）",
        "medium" => "中等（30 秒–2 分钟）",
        "long" => "长音频（2–5 分钟）",
        "verylong" => "超长（5 分钟以上）",
        _ => "未知时长",
    }
}

pub fn date_folder(mtime_ms: Option<i64>) -> String {
    mtime_ms
        .and_then(|milliseconds| Local.timestamp_millis_opt(milliseconds).single())
        .map(|moment| moment.format("%Y-%m-%d").to_string())
        .unwrap_or_else(|| "未知日期".into())
}

pub fn scan(extra: &[String], cancel: &AtomicBool) -> Result<AudioScan, String> {
    let started = Instant::now();
    let mut items: Vec<AudioItem> = Vec::new();
    let mut sources: Vec<AudioSource> = Vec::new();
    let mut scanned = 0u64;
    let mut seen: HashSet<(String, String, u64)> = HashSet::new();
    for spec in directory_specs(extra) {
        if cancel.load(Ordering::Relaxed) {
            return Err("扫描已取消".into());
        }
        let mut files: Vec<PathBuf> = Vec::new();
        collect_files(&spec.path, 0, &mut files);
        let file_count = files.len() as u64;
        let mut audio = 0u64;
        for path in files {
            if cancel.load(Ordering::Relaxed) {
                return Err("扫描已取消".into());
            }
            scanned += 1;
            let Some(item) = inspect(&path, &spec) else {
                continue;
            };
            let key = (item.format.clone(), item.name.to_lowercase(), item.length);
            if !seen.insert(key) {
                continue;
            }
            audio += 1;
            items.push(item);
        }
        sources.push(AudioSource {
            label: spec.label,
            path: spec.path.display().to_string(),
            files: file_count,
            audio,
            cache: spec.cache,
        });
    }
    items.sort_by(|a, b| b.mtime_ms.cmp(&a.mtime_ms).then_with(|| a.name.cmp(&b.name)));
    Ok(AudioScan {
        items,
        sources,
        scanned_files: scanned,
        elapsed_ms: started.elapsed().as_millis() as u64,
        default_output_dir: default_output_dir(),
    })
}

/// Deletes cached audio payloads so the next scan only shows what Roblox loads
/// afterwards. Installed game files and custom directories are never touched.
pub fn clear(extra: &[String], cancel: &AtomicBool) -> Result<ClearOutcome, String> {
    let mut removed = 0u64;
    let mut freed = 0u64;
    let mut failed: Vec<String> = Vec::new();
    for spec in directory_specs(extra).into_iter().filter(|spec| spec.cache) {
        let mut files: Vec<PathBuf> = Vec::new();
        collect_files(&spec.path, 0, &mut files);
        for path in files {
            if cancel.load(Ordering::Relaxed) {
                return Err("清理已取消".into());
            }
            if inspect(&path, &spec).is_none() {
                continue;
            }
            let bytes = fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
            match fs::remove_file(&path) {
                Ok(()) => {
                    removed += 1;
                    freed += bytes;
                }
                Err(error) => {
                    if failed.len() < 8 {
                        let name = path
                            .file_name()
                            .map(|name| name.to_string_lossy().to_string())
                            .unwrap_or_default();
                        failed.push(format!("{name}：{error}"));
                    }
                }
            }
        }
    }
    Ok(ClearOutcome {
        removed,
        freed_bytes: freed,
        failed,
    })
}

pub(crate) fn file_stem(name: &str) -> String {
    let stem = Path::new(name)
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or(name);
    let cleaned: String = stem
        .chars()
        .filter(|ch| !ch.is_control() && !matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'))
        .take(80)
        .collect();
    let cleaned = cleaned.trim().trim_end_matches(|ch| ch == '.' || ch == ' ').trim();
    if cleaned.is_empty() {
        "audio".to_string()
    } else {
        cleaned.to_string()
    }
}

pub fn export_item(ffmpeg: &Path, item: &AudioItem, format: &str, output_root: &Path) -> Result<PathBuf, String> {
    guard_path(Path::new(&item.path))?;
    if item.length > MAX_EXPORT_BYTES {
        return Err("音频体积超过导出上限".into());
    }
    let mut source = fs::File::open(&item.path).map_err(|e| format!("无法读取缓存文件：{e}"))?;
    source.seek(SeekFrom::Start(item.offset)).map_err(io_error)?;
    let mut bytes = vec![0u8; item.length as usize];
    source.read_exact(&mut bytes).map_err(|e| format!("读取音频数据失败：{e}"))?;
    let extension = format!("{}", item.format);
    let mut input = tempfile::Builder::new()
        .prefix("vstar-audio-")
        .suffix(&format!(".{extension}"))
        .tempfile()
        .map_err(|e| format!("无法创建临时文件：{e}"))?;
    input.write_all(&bytes).map_err(io_error)?;
    input.flush().map_err(io_error)?;
    let (extension, codec, quality) = if format == "mp3" {
        ("mp3", "libmp3lame", "2")
    } else {
        ("ogg", "libvorbis", "5")
    };
    let folder = output_root
        .join(date_folder(item.mtime_ms))
        .join(duration_folder(item.duration_ms));
    fs::create_dir_all(&folder).map_err(|e| format!("无法创建输出目录：{e}"))?;
    let output = folder.join(format!("{}.{extension}", file_stem(&item.name)));
    let mut command = Command::new(ffmpeg);
    command
        .args(["-hide_banner", "-nostdin", "-y", "-loglevel", "error", "-i"])
        .arg(input.path())
        .args(["-vn", "-map_metadata", "-1", "-c:a", codec, "-q:a", quality, "-f", extension])
        .arg(&output)
        .env_remove("FFREPORT")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let mut child = command.spawn().map_err(|e| format!("无法启动 FFmpeg：{e}"))?;
    let stderr = child.stderr.take();
    let reader = thread::spawn(move || {
        let mut text = String::new();
        if let Some(mut pipe) = stderr {
            let mut buffer = [0u8; 2048];
            loop {
                match pipe.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(read) => {
                        if text.len() < 2000 {
                            text.push_str(&String::from_utf8_lossy(&buffer[..read]));
                        }
                    }
                }
            }
        }
        text
    });
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {
                if started.elapsed() > EXPORT_TIMEOUT {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                thread::sleep(std::time::Duration::from_millis(40));
            }
            Err(_) => break None,
        }
    };
    let message = reader.join().unwrap_or_default();
    let Some(status) = status else {
        let _ = fs::remove_file(&output);
        return Err("转码超时或 FFmpeg 异常退出".into());
    };
    if !status.success() || !output.is_file() {
        let _ = fs::remove_file(&output);
        let detail = message.trim();
        return Err(if detail.is_empty() {
            format!("FFmpeg 转码失败（退出码 {:?}）", status.code())
        } else {
            format!("FFmpeg 转码失败：{}", detail.chars().take(240).collect::<String>())
        });
    }
    Ok(output)
}

pub fn ffmpeg() -> Result<PathBuf, String> {
    #[cfg(windows)]
    {
        crate::overlay::ffmpeg_executable().map_err(|_| {
            "未找到内置 FFmpeg（ffmpeg.exe），无法转码音频。请重新运行 VStarstrap 安装程序修复。"
                .to_string()
        })
    }
    #[cfg(not(windows))]
    {
        Err("音频转码仅支持 Windows".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_recognises_audio_magic() {
        let mut ogg = vec![0u8; 64];
        ogg[0..4].copy_from_slice(b"OggS");
        ogg[28..35].copy_from_slice(b"\x01vorbis");
        assert_eq!(classify(&ogg), Some(("ogg".into(), "Vorbis".into())));
        assert_eq!(classify(&[0u8; 64]), None);
    }

    #[test]
    fn duration_buckets_match_folder_names() {
        assert_eq!(duration_bucket(None), "unknown");
        assert_eq!(duration_bucket(Some(5_000)), "short");
        assert_eq!(duration_bucket(Some(60_000)), "medium");
        assert_eq!(duration_bucket(Some(180_000)), "long");
        assert_eq!(duration_bucket(Some(400_000)), "verylong");
        assert_eq!(duration_folder(Some(5_000)), "短音效（30 秒内）");
        assert_eq!(duration_folder(None), "未知时长");
    }

    #[test]
    fn file_stem_drops_invalid_characters() {
        assert_eq!(file_stem("abc123.ogg"), "abc123");
        // On Windows `a:` is parsed as a drive prefix, so only `b?c` remains.
        assert_eq!(file_stem("a:b?c.mp3"), if cfg!(windows) { "bc" } else { "abc" });
        assert_eq!(file_stem("a?b*c.mp3"), "abc");
        assert_eq!(file_stem("..."), "audio");
    }

    /// Environment-dependent smoke test: scans the local Roblox cache and
    /// converts the smallest discovered track. Run manually with
    /// `cargo test --lib audio_tools:: -- --nocapture`.
    #[test]
    #[ignore]
    fn real_cache_scan_and_export_smoke() {
        let scan = scan(&[], &AtomicBool::new(false)).unwrap();
        println!(
            "scanned={} items={} sources={} elapsed={}ms",
            scan.scanned_files,
            scan.items.len(),
            scan.sources.len(),
            scan.elapsed_ms
        );
        for source in &scan.sources {
            println!(
                "  {} -> {} files, {} audio (cache={})",
                source.label, source.files, source.audio, source.cache
            );
        }
        assert!(!scan.items.is_empty(), "expected cached Roblox audio on this machine");
        let item = scan
            .items
            .iter()
            .min_by_key(|item| item.size_bytes)
            .unwrap();
        println!(
            "smallest: {} format={} codec={} duration={:?} offset={} length={}",
            item.name, item.format, item.codec, item.duration_ms, item.offset, item.length
        );
        let ffmpeg = ffmpeg().unwrap();
        let dir = std::env::temp_dir().join(format!("vstar-audio-smoke-{}", std::process::id()));
        let root = prepare_output_dir(&dir.display().to_string()).unwrap();
        let out = export_item(&ffmpeg, item, "ogg", &root).unwrap();
        let size = fs::metadata(&out).map(|meta| meta.len()).unwrap_or(0);
        println!("exported -> {} ({size} bytes)", out.display());
        assert!(size > 0);
        let _ = fs::remove_dir_all(&dir);
    }
}
