//! Roblox cached image / decal discovery and export for the Tools page.
//!
//! Roblox stores downloaded decal and texture images inside the same RBXH
//! cache envelopes as audio. Plain PNG / WebP / JPEG / GIF / BMP payloads are
//! recognised by magic bytes, and their dimensions are parsed from the
//! container headers so results can be grouped and sorted by size.

use super::*;
use std::io::{Read, Seek, SeekFrom};
use std::time::{Instant, UNIX_EPOCH};

const MAX_SCAN_FILES: usize = 60_000;
const MAX_RAW_SEARCH: u64 = 256 * 1024;
const MIN_IMAGE_BYTES: u64 = 128;
const MAX_IMAGE_BYTES: u64 = 64 * 1024 * 1024;
const HEAD_LEN: usize = 32 * 1024;
const EXPORT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(120);

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageItem {
    pub id: String,
    pub path: String,
    pub name: String,
    pub source: String,
    pub format: String,
    pub codec: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub size_bytes: u64,
    pub mtime_ms: Option<i64>,
    pub offset: u64,
    pub length: u64,
    pub cache: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageSource {
    pub label: String,
    pub path: String,
    pub files: u64,
    pub images: u64,
    pub cache: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageScan {
    pub items: Vec<ImageItem>,
    pub sources: Vec<ImageSource>,
    pub scanned_files: u64,
    pub elapsed_ms: u64,
    pub default_output_dir: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageClearOutcome {
    pub removed: u64,
    pub freed_bytes: u64,
    pub failed: Vec<String>,
}

struct DirSpec {
    label: String,
    path: PathBuf,
    cache: bool,
}

/// Directories that can hold game-loaded images. Bundled client content
/// (`Versions\*\content`) is intentionally skipped: it would flood the list with
/// thousands of engine textures instead of the game's own decals.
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
        for (name, dir) in [("http", cache.join("http")), ("http-wob", cache.join("http-wob"))] {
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
    let pictures = home.join("Pictures");
    let base = if pictures.is_dir() { pictures } else { home };
    base.join("VStarstrap Images").display().to_string()
}

pub fn prepare_output_dir(raw: &str) -> Result<PathBuf, String> {
    let trimmed = raw.trim().trim_matches('"');
    if trimmed.is_empty() {
        return Err("请先选择导出目录".into());
    }
    let path = PathBuf::from(trimmed);
    if !path.is_absolute() {
        return Err("导出目录必须是完整路径（例如 D:\\Pictures\\VStarstrap Images）".into());
    }
    if path.parent().is_none() {
        return Err("不能把图像直接导出到磁盘根目录，请选择子文件夹".into());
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

fn classify_image(head: &[u8]) -> Option<(String, String)> {
    if head.len() >= 8 && head[0..8] == [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A] {
        return Some(("png".into(), "PNG".into()));
    }
    if head.len() >= 3 && head[0] == 0xFF && head[1] == 0xD8 && head[2] == 0xFF {
        return Some(("jpg".into(), "JPEG".into()));
    }
    if head.len() >= 12 && &head[0..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        return Some(("webp".into(), "WebP".into()));
    }
    if head.len() >= 6 && (&head[0..6] == b"GIF87a" || &head[0..6] == b"GIF89a") {
        return Some(("gif".into(), "GIF".into()));
    }
    if head.len() >= 26 && &head[0..2] == b"BM" && head[6..10] == [0, 0, 0, 0] {
        let offset = u32::from_le_bytes([head[10], head[11], head[12], head[13]]) as usize;
        if offset >= 26 && offset < head.len().max(26) + 14 {
            return Some(("bmp".into(), "BMP".into()));
        }
    }
    None
}

fn be_u16(data: &[u8], index: usize) -> Option<u32> {
    let bytes = data.get(index..index + 2)?;
    Some(u16::from_be_bytes([bytes[0], bytes[1]]) as u32)
}

fn le_u16(data: &[u8], index: usize) -> Option<u32> {
    let bytes = data.get(index..index + 2)?;
    Some(u16::from_le_bytes([bytes[0], bytes[1]]) as u32)
}

fn webp_dimensions(data: &[u8]) -> (Option<u32>, Option<u32>) {
    if data.len() < 30 {
        return (None, None);
    }
    match &data[12..16] {
        b"VP8 " => {
            if data[23] == 0x9D && data[24] == 0x01 && data[25] == 0x2A {
                let width = le_u16(data, 26).map(|value| value & 0x3FFF);
                let height = le_u16(data, 28).map(|value| value & 0x3FFF);
                return (width, height);
            }
            (None, None)
        }
        b"VP8L" => {
            if data[20] == 0x2F {
                let bits = u32::from_le_bytes([data[21], data[22], data[23], data[24]]);
                let width = (bits & 0x3FFF) + 1;
                let height = ((bits >> 14) & 0x3FFF) + 1;
                return (Some(width), Some(height));
            }
            (None, None)
        }
        b"VP8X" => {
            let width = 1 + (data[24] as u32 | (data[25] as u32) << 8 | (data[26] as u32) << 16);
            let height = 1 + (data[27] as u32 | (data[28] as u32) << 8 | (data[29] as u32) << 16);
            (Some(width), Some(height))
        }
        _ => (None, None),
    }
}

fn jpeg_dimensions(data: &[u8]) -> (Option<u32>, Option<u32>) {
    let mut index = 2usize;
    while index + 9 <= data.len() {
        if data[index] != 0xFF {
            index += 1;
            continue;
        }
        let marker = data[index + 1];
        if marker == 0xFF {
            index += 1;
            continue;
        }
        if marker == 0x01 || (0xD0..=0xD8).contains(&marker) {
            index += 2;
            continue;
        }
        if marker == 0xD9 || marker == 0xDA {
            break;
        }
        let length = be_u16(data, index + 2).map(|value| value as usize).unwrap_or(0);
        if length < 2 {
            break;
        }
        let is_sof = matches!(
            marker,
            0xC0 | 0xC1 | 0xC2 | 0xC3 | 0xC5 | 0xC6 | 0xC7 | 0xC9 | 0xCA | 0xCB | 0xCD | 0xCE | 0xCF
        );
        if is_sof {
            let height = be_u16(data, index + 5);
            let width = be_u16(data, index + 7);
            return (width, height);
        }
        index += 2 + length;
    }
    (None, None)
}

fn dimensions(format: &str, head: &[u8]) -> (Option<u32>, Option<u32>) {
    match format {
        "png" => {
            if head.len() >= 24 {
                (be_u16(head, 16).map(|w| w << 16 | be_u16(head, 18).unwrap_or(0)), be_u16(head, 20).map(|h| h << 16 | be_u16(head, 22).unwrap_or(0)))
            } else {
                (None, None)
            }
        }
        "gif" => {
            let width = le_u16(head, 6);
            let height = le_u16(head, 8);
            (width, height)
        }
        "jpg" => jpeg_dimensions(head),
        "webp" => webp_dimensions(head),
        "bmp" => {
            if head.len() >= 26 {
                let width = i32::from_le_bytes([head[18], head[19], head[20], head[21]]).unsigned_abs();
                let height = i32::from_le_bytes([head[22], head[23], head[24], head[25]]).unsigned_abs();
                (Some(width), Some(height))
            } else {
                (None, None)
            }
        }
        _ => (None, None),
    }
}

/// `size_bucket` values match the frontend `IMAGE_SIZE_BUCKETS` keys.
pub fn size_bucket(width: Option<u32>, height: Option<u32>) -> &'static str {
    match (width, height) {
        (Some(w), Some(h)) => {
            let longest = w.max(h);
            if longest <= 128 {
                "icon"
            } else if longest <= 512 {
                "small"
            } else if longest <= 1024 {
                "large"
            } else {
                "huge"
            }
        }
        _ => "unknown",
    }
}

pub fn size_folder(width: Option<u32>, height: Option<u32>) -> &'static str {
    match size_bucket(width, height) {
        "icon" => "小图标（≤128px）",
        "small" => "常规图（129–512px）",
        "large" => "大图（513–1024px）",
        "huge" => "超大图（>1024px）",
        _ => "未知尺寸",
    }
}

/// Some raw cache files are compressed Roblox payloads (zstd / lz4 / zlib …).
/// Their random bytes can contain image magic by chance, so they are skipped
/// before any offset search is attempted.
fn looks_compressed(head: &[u8]) -> bool {
    const MAGIC: [&[u8]; 8] = [
        &[0x28, 0xB5, 0x2F, 0xFD], // zstd
        &[0x04, 0x22, 0x4D, 0x18], // lz4 frame
        &[0x1F, 0x8B],             // gzip
        &[0xFD, 0x37, 0x7A, 0x58, 0x5A, 0x00], // xz
        &[0x78, 0x9C],             // zlib
        &[0x78, 0xDA],             // zlib
        &[0x78, 0x01],             // zlib
        b"BZh",                    // bzip2
    ];
    MAGIC.iter().any(|magic| head.starts_with(magic))
}

fn raw_content(file: &mut fs::File, file_size: u64) -> Option<(u64, u64)> {
    let probe = file_size.min(MAX_RAW_SEARCH) as usize;
    let mut buffer = vec![0u8; probe];
    file.seek(SeekFrom::Start(0)).ok()?;
    let read = crate::audio_tools::read_up_to(file, &mut buffer);
    let buffer = &buffer[..read];
    if looks_compressed(buffer) {
        return None;
    }
    if classify_image(buffer).is_some() {
        return Some((0, file_size));
    }
    for magic in [&b"\x89PNG\r\n\x1a\n"[..], &b"GIF8"[..], &b"\xFF\xD8\xFF"[..]] {
        if let Some(index) = crate::audio_tools::find(buffer, magic) {
            if classify_image(&buffer[index..]).is_some() {
                return Some((index as u64, file_size - index as u64));
            }
        }
    }
    let mut start = 0usize;
    while let Some(found) = crate::audio_tools::find(&buffer[start..], b"RIFF") {
        let index = start + found;
        if index + 12 <= buffer.len() && &buffer[index + 8..index + 12] == b"WEBP" {
            return Some((index as u64, file_size - index as u64));
        }
        start = index + 4;
    }
    None
}

fn inspect(path: &Path, spec: &DirSpec) -> Option<ImageItem> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || is_link(&meta) {
        return None;
    }
    let file_size = meta.len();
    if file_size < MIN_IMAGE_BYTES {
        return None;
    }
    let mtime_ms = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|elapsed| elapsed.as_millis() as i64);
    let mut file = fs::File::open(path).ok()?;
    file.seek(SeekFrom::Start(0)).ok()?;
    let mut magic = [0u8; 12];
    file.read_exact(&mut magic).ok()?;
    let (offset, length) = if &magic[0..4] == b"RBXH" {
        crate::audio_tools::rbxh_content(&mut file, file_size, MIN_IMAGE_BYTES)?
    } else {
        raw_content(&mut file, file_size)?
    };
    if length > MAX_IMAGE_BYTES {
        return None;
    }
    let mut head = vec![0u8; (length as usize).min(HEAD_LEN)];
    file.seek(SeekFrom::Start(offset)).ok()?;
    let read = crate::audio_tools::read_up_to(&mut file, &mut head);
    let head = &head[..read];
    let (format, codec) = classify_image(head)?;
    let (width, height) = dimensions(&format, head);
    // A real image always exposes its dimensions in the header; a magic hit
    // without parsable dimensions is almost certainly a false positive inside
    // some other binary payload.
    if width.is_none() || height.is_none() {
        return None;
    }
    Some(ImageItem {
        id: format!("image-{}-{}", stable_id(path), offset),
        path: path.display().to_string(),
        name: path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default(),
        source: spec.label.clone(),
        format,
        codec,
        width,
        height,
        size_bytes: length,
        mtime_ms,
        offset,
        length,
        cache: spec.cache,
    })
}

pub fn scan(extra: &[String], cancel: &AtomicBool) -> Result<ImageScan, String> {
    let started = Instant::now();
    let mut items: Vec<ImageItem> = Vec::new();
    let mut sources: Vec<ImageSource> = Vec::new();
    let mut scanned = 0u64;
    let mut seen: HashSet<(String, String, u64)> = HashSet::new();
    for spec in directory_specs(extra) {
        if cancel.load(Ordering::Relaxed) {
            return Err("扫描已取消".into());
        }
        let mut files: Vec<PathBuf> = Vec::new();
        crate::audio_tools::collect_files(&spec.path, 0, &mut files);
        if files.len() > MAX_SCAN_FILES {
            files.truncate(MAX_SCAN_FILES);
        }
        let file_count = files.len() as u64;
        let mut images = 0u64;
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
            images += 1;
            items.push(item);
        }
        sources.push(ImageSource {
            label: spec.label,
            path: spec.path.display().to_string(),
            files: file_count,
            images,
            cache: spec.cache,
        });
    }
    items.sort_by(|a, b| b.mtime_ms.cmp(&a.mtime_ms).then_with(|| a.name.cmp(&b.name)));
    Ok(ImageScan {
        items,
        sources,
        scanned_files: scanned,
        elapsed_ms: started.elapsed().as_millis() as u64,
        default_output_dir: default_output_dir(),
    })
}

/// Deletes cached image files only; bundled client content and custom
/// directories are never touched.
pub fn clear(extra: &[String], cancel: &AtomicBool) -> Result<ImageClearOutcome, String> {
    let mut removed = 0u64;
    let mut freed = 0u64;
    let mut failed: Vec<String> = Vec::new();
    for spec in directory_specs(extra).into_iter().filter(|spec| spec.cache) {
        let mut files: Vec<PathBuf> = Vec::new();
        crate::audio_tools::collect_files(&spec.path, 0, &mut files);
        for path in files {
            if cancel.load(Ordering::Relaxed) {
                return Err("清理已取消".into());
            }
            let Some(item) = inspect(&path, &spec) else {
                continue;
            };
            match fs::remove_file(&path) {
                Ok(()) => {
                    removed += 1;
                    freed += item.length;
                }
                Err(error) => {
                    if failed.len() < 8 {
                        failed.push(format!("{}：{error}", path.display()));
                    }
                }
            }
        }
    }
    Ok(ImageClearOutcome {
        removed,
        freed_bytes: freed,
        failed,
    })
}

fn payload_bytes(item: &ImageItem) -> Result<Vec<u8>, String> {
    guard_path(Path::new(&item.path))?;
    let mut source = fs::File::open(&item.path).map_err(|e| format!("无法读取缓存文件：{e}"))?;
    source.seek(SeekFrom::Start(item.offset)).map_err(io_error)?;
    let mut bytes = vec![0u8; item.length as usize];
    source.read_exact(&mut bytes).map_err(|e| format!("读取图像数据失败：{e}"))?;
    Ok(bytes)
}

/// Copies or converts one cached image into
/// `<output_root>/<date>/<size bucket>/<name>.<ext>`.
pub fn export_item(ffmpeg: &Path, item: &ImageItem, format: &str, output_root: &Path) -> Result<PathBuf, String> {
    let target = format.trim().to_ascii_lowercase();
    if !matches!(target.as_str(), "original" | "png" | "jpg") {
        return Err("图像导出格式仅支持原始格式、PNG 或 JPG".into());
    }
    if item.length > MAX_IMAGE_BYTES {
        return Err("图像体积超过导出上限".into());
    }
    let output_format = if target == "original" { item.format.as_str() } else { target.as_str() };
    let bytes = payload_bytes(item)?;
    let folder = output_root
        .join(crate::audio_tools::date_folder(item.mtime_ms))
        .join(size_folder(item.width, item.height));
    fs::create_dir_all(&folder).map_err(|e| format!("无法创建输出目录：{e}"))?;
    guard_path(&folder)?;
    let output = folder.join(format!(
        "{}.{output_format}",
        crate::audio_tools::file_stem(&item.name)
    ));
    if target == "original" || target == item.format {
        fs::write(&output, &bytes).map_err(|e| format!("写入图像失败：{e}"))?;
        return Ok(output);
    }
    let mut input = tempfile::Builder::new()
        .prefix("vstar-image-")
        .suffix(&format!(".{}", item.format))
        .tempfile()
        .map_err(|e| format!("无法创建临时文件：{e}"))?;
    input.write_all(&bytes).map_err(io_error)?;
    input.flush().map_err(io_error)?;
    let mut command = Command::new(ffmpeg);
    command
        .args(["-hide_banner", "-nostdin", "-y", "-loglevel", "error", "-i"])
        .arg(input.path())
        .args(["-frames:v", "1", "-map_metadata", "-1"]);
    if target == "png" {
        command.args(["-c:v", "png", "-f", "image2"]);
    } else {
        command.args(["-c:v", "mjpeg", "-q:v", "2", "-f", "image2"]);
    }
    command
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
        return Err("转换超时或 FFmpeg 异常退出".into());
    };
    if !status.success() || !output.is_file() {
        let _ = fs::remove_file(&output);
        let detail = message.trim();
        return Err(if detail.is_empty() {
            format!("FFmpeg 转换失败（退出码 {:?}）", status.code())
        } else {
            format!("FFmpeg 转换失败：{}", detail.chars().take(240).collect::<String>())
        });
    }
    Ok(output)
}

pub fn ffmpeg() -> Result<PathBuf, String> {
    #[cfg(windows)]
    {
        crate::overlay::ffmpeg_executable().map_err(|_| {
            "未找到内置 FFmpeg（ffmpeg.exe），无法转换图像格式。请重新运行 VStarstrap 安装程序修复。"
                .to_string()
        })
    }
    #[cfg(not(windows))]
    {
        Err("图像格式转换仅支持 Windows".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_recognises_image_magic() {
        let mut png = vec![0u8; 64];
        png[0..8].copy_from_slice(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
        assert_eq!(classify_image(&png), Some(("png".into(), "PNG".into())));
        let mut webp = vec![0u8; 64];
        webp[0..4].copy_from_slice(b"RIFF");
        webp[8..12].copy_from_slice(b"WEBP");
        assert_eq!(classify_image(&webp), Some(("webp".into(), "WebP".into())));
        assert_eq!(classify_image(&[0u8; 64]), None);
    }

    #[test]
    fn dimensions_parse_png_and_webp_headers() {
        let mut png = vec![0u8; 64];
        png[0..8].copy_from_slice(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
        png[16..20].copy_from_slice(&1280u32.to_be_bytes());
        png[20..24].copy_from_slice(&720u32.to_be_bytes());
        assert_eq!(dimensions("png", &png), (Some(1280), Some(720)));

        let mut webp = vec![0u8; 64];
        webp[0..4].copy_from_slice(b"RIFF");
        webp[8..12].copy_from_slice(b"WEBP");
        webp[12..16].copy_from_slice(b"VP8X");
        webp[24..27].copy_from_slice(&[0xFF, 0x01, 0x00]);
        webp[27..30].copy_from_slice(&[0xAB, 0x00, 0x00]);
        assert_eq!(dimensions("webp", &webp), (Some(512), Some(172)));
    }

    #[test]
    fn size_buckets_match_folder_names() {
        assert_eq!(size_bucket(None, None), "unknown");
        assert_eq!(size_bucket(Some(128), Some(128)), "icon");
        assert_eq!(size_bucket(Some(512), Some(512)), "small");
        assert_eq!(size_bucket(Some(1024), Some(720)), "large");
        assert_eq!(size_bucket(Some(2048), Some(1024)), "huge");
        assert_eq!(size_folder(Some(150), Some(150)), "常规图（129–512px）");
        assert_eq!(size_folder(None, None), "未知尺寸");
    }

    /// Environment-dependent smoke test: scans the local Roblox cache and
    /// exports the smallest image both as-is and converted to PNG.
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
                "  {} -> {} files, {} images (cache={})",
                source.label, source.files, source.images, source.cache
            );
        }
        assert!(!scan.items.is_empty(), "expected cached Roblox images on this machine");
        let mut counts: std::collections::BTreeMap<&'static str, usize> = std::collections::BTreeMap::new();
        for item in &scan.items {
            *counts.entry(size_bucket(item.width, item.height)).or_default() += 1;
        }
        println!("size buckets: {counts:?}");
        for item in scan.items.iter().filter(|item| size_bucket(item.width, item.height) == "unknown").take(10) {
            println!(
                "unknown-dims: {} format={} size={} offset={} length={}",
                item.name, item.format, item.size_bytes, item.offset, item.length
            );
        }
        let item = scan
            .items
            .iter()
            .filter(|item| item.width.is_some() && item.height.is_some())
            .min_by_key(|item| item.size_bytes)
            .unwrap();
        println!(
            "smallest: {} format={} {}x{:?} size={} duration",
            item.name, item.format, item.width.unwrap_or(0), item.height, item.size_bytes
        );
        let dir = std::env::temp_dir().join(format!("vstar-image-smoke-{}", std::process::id()));
        let root = prepare_output_dir(&dir.display().to_string()).unwrap();
        let copied = export_item(Path::new(""), item, "original", &root).unwrap();
        let copied_size = fs::metadata(&copied).map(|meta| meta.len()).unwrap_or(0);
        println!("copied -> {} ({copied_size} bytes)", copied.display());
        assert!(copied_size > 0);
        let ffmpeg = ffmpeg().unwrap();
        let converted = export_item(&ffmpeg, item, "png", &root).unwrap();
        let converted_size = fs::metadata(&converted).map(|meta| meta.len()).unwrap_or(0);
        println!("converted -> {} ({converted_size} bytes)", converted.display());
        assert!(converted_size > 0);
        let _ = fs::remove_dir_all(&dir);
    }
}
