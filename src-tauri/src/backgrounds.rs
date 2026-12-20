use super::*;
use sha2::{Digest, Sha256};

/// Largest background image accepted, in bytes.
const MAX_BYTES: u64 = 40 * 1024 * 1024;

fn spec(target: &str) -> Result<(&'static str, &'static str), String> {
    match target {
        "ui" => Ok(("ui", "启动器界面背景")),
        "launch" => Ok(("launch", "启动窗口背景")),
        _ => Err("背景类型无效".into()),
    }
}

fn root(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = data_dir(app)?.join("backgrounds");
    guard_path(&dir)?;
    fs::create_dir_all(&dir).map_err(|e| format!("无法创建背景目录：{e}"))?;
    Ok(dir)
}

fn extension(path: &Path) -> Result<&'static str, String> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    match ext.as_str() {
        "png" => Ok("png"),
        "jpg" | "jpeg" => Ok("jpg"),
        "webp" => Ok("webp"),
        "gif" => Ok("gif"),
        "bmp" => Ok("bmp"),
        "avif" => Ok("avif"),
        _ => Err("仅支持 PNG、JPG、WebP、GIF、BMP、AVIF 图片".into()),
    }
}

fn sniff(ext: &str, head: &[u8]) -> bool {
    match ext {
        "png" => head.starts_with(b"\x89PNG\r\n\x1a\n"),
        "jpg" => head.starts_with(&[0xFF, 0xD8, 0xFF]),
        "gif" => head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a"),
        "bmp" => head.starts_with(b"BM"),
        "webp" => head.len() >= 12 && &head[0..4] == b"RIFF" && &head[8..12] == b"WEBP",
        "avif" => head.len() >= 12 && &head[4..8] == b"ftyp" && {
            let brand = &head[8..12];
            brand == b"avif" || brand == b"avis" || brand == b"mif1"
        },
        _ => false,
    }
}

fn mime(ext: &str) -> &'static str {
    match ext {
        "png" => "image/png",
        "jpg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        "avif" => "image/avif",
        _ => "application/octet-stream",
    }
}

fn safe_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 96
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
        && (name.starts_with("ui-") || name.starts_with("launch-"))
}

/// Copies a user-picked image into the app data directory and returns its file name.
pub fn import_background(app: &AppHandle, target: &str, source: &str) -> Result<String, String> {
    let (key, label) = spec(target)?;
    let source = PathBuf::from(source.trim());
    if source.as_os_str().is_empty() {
        return Err(format!("未选择{label}"));
    }
    guard_path(&source)?;
    let meta = fs::metadata(&source).map_err(|e| format!("无法读取{label}文件：{e}"))?;
    if is_link(&meta) || !meta.is_file() {
        return Err(format!("{label}需要一个本地图片文件"));
    }
    if meta.len() == 0 {
        return Err("图片文件为空".into());
    }
    if meta.len() > MAX_BYTES {
        return Err(format!(
            "图片过大（{:.1} MB），最大支持 40 MB",
            meta.len() as f64 / 1_048_576.0
        ));
    }
    let ext = extension(&source)?;
    let bytes = fs::read(&source).map_err(|e| format!("读取{label}失败：{e}"))?;
    if !sniff(ext, &bytes[..bytes.len().min(64)]) {
        return Err("图片内容与扩展名不符，或格式不受支持".into());
    }
    let digest: [u8; 32] = Sha256::digest(&bytes).into();
    let hash: String = digest[..8].iter().map(|b| format!("{b:02x}")).collect();
    let name = format!("{key}-{hash}.{ext}");
    let dir = root(app)?;
    let dest = dir.join(&name);
    guard_path(&dest)?;
    fs::write(&dest, &bytes).map_err(|e| format!("保存{label}失败：{e}"))?;
    // Only one background per target is kept.
    if let Ok(entries) = fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let file = entry.file_name();
            let Some(file) = file.to_str() else { continue };
            if file.starts_with(&format!("{key}-")) && file != name {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
    Ok(name)
}

pub fn remove_background(app: &AppHandle, target: &str) -> Result<(), String> {
    let (key, _) = spec(target)?;
    let dir = root(app)?;
    let entries = fs::read_dir(&dir).map_err(|e| format!("无法读取背景目录：{e}"))?;
    for entry in entries.flatten() {
        let file = entry.file_name();
        let Some(file) = file.to_str() else { continue };
        if file.starts_with(&format!("{key}-")) {
            guard_path(&entry.path())?;
            let _ = fs::remove_file(entry.path());
        }
    }
    Ok(())
}

/// Reads one stored background for the `vstarbg` URI scheme.
pub fn serve(app: &AppHandle, name: &str) -> Result<(Vec<u8>, &'static str), String> {
    if !safe_name(name) {
        return Err("背景名称无效".into());
    }
    let path = root(app)?.join(name);
    guard_path(&path)?;
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if mime(&ext) == "application/octet-stream" {
        return Err("背景格式无效".into());
    }
    let bytes = fs::read(&path).map_err(|_| "背景文件不存在".to_string())?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err("背景文件过大".into());
    }
    Ok((bytes, mime(&ext)))
}
