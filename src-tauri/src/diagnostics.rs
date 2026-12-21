//! Support diagnostics: a short local launch log and an exportable bundle.
//!
//! The bundle contains a redacted copy of the configuration, the overlay and
//! launch logs, the app version and basic system information. Nothing is
//! uploaded; the user decides where the zip goes.
use super::*;
use std::io::Read;
use zip::write::SimpleFileOptions;

const MAX_LAUNCH_LOG: u64 = 512 * 1024;
const MAX_LOG_READ: u64 = 2 * 1024 * 1024;
const MAX_LOG_LINES: usize = 400;

static LAUNCH_LOG: Mutex<()> = Mutex::new(());

/// Append one line to the local launch log (`launch.log`). The log is capped
/// and is only included in an export the user asks for.
pub(crate) fn log_launch(app: &AppHandle, line: &str) {
    let Ok(dir) = data_dir(app) else { return; };
    let _guard = LAUNCH_LOG.lock().unwrap_or_else(|error| error.into_inner());
    let path = dir.join("launch.log");
    if fs::metadata(&path).map(|meta| meta.len() > MAX_LAUNCH_LOG).unwrap_or(false) {
        let _ = fs::remove_file(&path);
    }
    if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(file, "[{}] {line}", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"));
    }
}

/// Read the tail of a text log, keeping the most recent lines.
fn tail(path: &Path, limit: u64) -> Option<String> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() == 0 {
        return None;
    }
    let mut file = fs::File::open(path).ok()?;
    let mut bytes = Vec::new();
    if meta.len() > limit {
        use std::io::Seek;
        file.seek(std::io::SeekFrom::End(-(limit as i64))).ok()?;
    }
    file.take(limit).read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(MAX_LOG_LINES);
    Some(lines[start..].join("\n") + "\n")
}

/// Replace values that may identify the user or the machine.
fn redact(value: &mut Value) {
    match value {
        Value::Object(map) => {
            for (key, item) in map.iter_mut() {
                if matches!(key.as_str(), "path" | "outputDir" | "customDir" | "source") {
                    *item = json!("<已脱敏>");
                } else {
                    redact(item);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(redact),
        _ => {}
    }
}

fn redacted_config(app: &AppHandle) -> Value {
    let mut config = read_config(app).unwrap_or_else(|_| json!({}));
    redact(&mut config);
    // Play history: keep ids, durations, regions and performance numbers for
    // debugging, but never the titles or scenes the user visited.
    for key in ["recentGames", "gameHistory", "gameStats"] {
        if let Some(items) = config[key].as_array_mut() {
            for item in items {
                for field in ["title", "name"] {
                    if item.get(field).is_some() {
                        item[field] = json!("Roblox 游戏");
                    }
                }
                if item.get("scene").is_some() {
                    item["scene"] = json!("");
                }
                if let Some(scenes) = item.get_mut("scenes").and_then(Value::as_array_mut) {
                    for scene in scenes {
                        if scene.get("name").is_some() {
                            scene["name"] = json!("场景");
                        }
                    }
                }
            }
        }
    }
    // Pinned friends are Roblox user ids; the count is enough for support.
    if config.get("friendsPinned").is_some() {
        let count = config["friendsPinned"].as_array().map_or(0, Vec::len);
        config["friendsPinned"] = json!(format!("<{count} 位已置顶好友>"));
    }
    config
}

#[cfg(windows)]
fn registry_string(root: winreg::HKEY, path: &str, name: &str) -> Option<String> {
    use winreg::RegKey;
    RegKey::predef(root).open_subkey(path).ok()?.get_value::<String, _>(name).ok()
}

fn system_info(app: &AppHandle) -> Value {
    let mut info = json!({
        "appVersion": app.package_info().version.to_string(),
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
    });
    #[cfg(windows)]
    {
        use winreg::enums::HKEY_LOCAL_MACHINE;
        let version_key = "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion";
        let mut windows = json!({
            "product": registry_string(HKEY_LOCAL_MACHINE, version_key, "ProductName").unwrap_or_default(),
            "displayVersion": registry_string(HKEY_LOCAL_MACHINE, version_key, "DisplayVersion").unwrap_or_default(),
            "build": registry_string(HKEY_LOCAL_MACHINE, version_key, "CurrentBuild").unwrap_or_default(),
        });
        if let Ok(key) = winreg::RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(version_key) {
            if let Ok(ubr) = key.get_value::<u32, _>("UBR") {
                windows["ubr"] = json!(ubr);
            }
        }
        info["windows"] = windows;
        // WebView2 runtime version (Evergreen bootstrap key, 32/64-bit views).
        let webview2 = [
            "SOFTWARE\\WOW6432Node\\Microsoft\\EdgeUpdate\\Clients\\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}",
            "SOFTWARE\\Microsoft\\EdgeUpdate\\Clients\\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}",
        ]
        .iter()
        .find_map(|path| registry_string(HKEY_LOCAL_MACHINE, path, "pv"));
        info["webview2"] = json!(webview2.unwrap_or_default());
        info["cpu"] = json!(registry_string(
            HKEY_LOCAL_MACHINE,
            "HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0",
            "ProcessorNameString"
        )
        .unwrap_or_default());
    }
    info
}

const README: &str = "VStarstrap 诊断包\n\
==================\n\
\n\
此压缩包用于反馈问题时提供运行环境信息，由 VStarstrap 在本地生成，\n\
不会自动上传到任何服务器。\n\
\n\
内容：\n\
- version.json：应用版本与导出时间\n\
- system.json：系统版本、WebView2 运行时版本与 CPU 型号\n\
- config.redacted.json：已脱敏的配置（文件路径、置顶好友、游戏名称与场景名已移除）\n\
- overlay.log：叠加层/状态胶囊的最近状态日志（若存在）\n\
- launch.log：最近一次启动流程的日志（若存在）\n\
\n\
提示：配置中的 Discord App ID、FastFlags、主题与叠加层偏好会原样保留，\n\
以便定位问题；如仍担心隐私，可在发送前自行打开 zip 检查并删除相应条目。\n";

fn add_file(zip: &mut zip::ZipWriter<fs::File>, name: &str, bytes: &[u8]) -> Result<(), String> {
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    zip.start_file(name, options).map_err(|error| format!("写入诊断包失败：{error}"))?;
    zip.write_all(bytes).map_err(io_error)
}

/// Build the diagnostics zip and return its path.
pub(crate) fn export(app: &AppHandle) -> Result<String, String> {
    let data = data_dir(app)?;
    let dir = data.join("diagnostics");
    fs::create_dir_all(&dir).map_err(io_error)?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let path = dir.join(format!("VStarstrap-diagnostics-{stamp}.zip"));
    let file = fs::File::create(&path).map_err(io_error)?;
    let mut zip = zip::ZipWriter::new(file);
    add_file(&mut zip, "README.txt", README.as_bytes())?;
    let version = json!({
        "appVersion": app.package_info().version.to_string(),
        "exportedAt": Utc::now().to_rfc3339(),
    });
    add_file(&mut zip, "version.json", serde_json::to_string_pretty(&version).unwrap_or_default().as_bytes())?;
    let system = system_info(app);
    add_file(&mut zip, "system.json", serde_json::to_string_pretty(&system).unwrap_or_default().as_bytes())?;
    let config = redacted_config(app);
    add_file(&mut zip, "config.redacted.json", serde_json::to_string_pretty(&config).unwrap_or_default().as_bytes())?;
    if let Some(log) = tail(&data.join("overlay.log"), MAX_LOG_READ) {
        add_file(&mut zip, "overlay.log", log.as_bytes())?;
    }
    if let Some(log) = tail(&data.join("launch.log"), MAX_LAUNCH_LOG) {
        add_file(&mut zip, "launch.log", log.as_bytes())?;
    }
    zip.finish().map_err(|error| format!("写入诊断包失败：{error}"))?;
    // Keep the folder small: only the ten most recent bundles are kept.
    if let Ok(entries) = fs::read_dir(&dir) {
        let mut bundles: Vec<PathBuf> = entries
            .filter_map(|entry| entry.ok().map(|item| item.path()))
            .filter(|item| item.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("zip")))
            .collect();
        bundles.sort();
        if bundles.len() > 10 {
            for old in &bundles[..bundles.len() - 10] {
                let _ = fs::remove_file(old);
            }
        }
    }
    Ok(path.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_paths_titles_and_pins() {
        let mut value = json!({
            "customApps": [{"path": "C:\\Users\\me\\app.exe", "enabled": true}],
            "audioTools": {"outputDir": "C:\\Users\\me\\Music", "format": "ogg"},
            "recentGames": [{"id": "1", "title": "秘密游戏", "name": "秘密游戏"}],
            "gameHistory": [{"id": "1", "title": "秘密游戏", "scene": "秘密场景"}],
            "gameStats": [{"id": "u1", "title": "秘密游戏", "scenes": [{"name": "秘密场景"}]}],
            "friendsPinned": [1, 2, 3],
            "theme": {"color": "#C9B6F2"}
        });
        redact(&mut value);
        assert_eq!(value["customApps"][0]["path"], json!("<已脱敏>"));
        assert_eq!(value["audioTools"]["outputDir"], json!("<已脱敏>"));
        assert_eq!(value["theme"]["color"], json!("#C9B6F2"));
    }

    #[test]
    fn tail_keeps_only_the_last_lines() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.log");
        let text: String = (0..1000).map(|i| format!("line {i}\n")).collect();
        fs::write(&path, text).unwrap();
        let kept = tail(&path, MAX_LOG_READ).unwrap();
        assert!(kept.lines().count() <= MAX_LOG_LINES);
        assert!(kept.contains("line 999"));
        assert!(!kept.contains("line 0\n"));
        assert!(tail(&dir.path().join("missing.log"), MAX_LOG_READ).is_none());
    }
}
