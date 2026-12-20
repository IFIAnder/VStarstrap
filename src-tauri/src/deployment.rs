//! A version is visible to the launcher only after a complete, verified extraction.
mod installation;
use super::*;
use md5::{Digest, Md5};
use std::future::Future;
use std::io::{Read, Write};

#[derive(Clone, Copy, Debug)]
pub(crate) enum Target { Player, Studio }

impl Target {
    pub fn api(self) -> &'static str {
        match self { Self::Player => "WindowsPlayer", Self::Studio => "WindowsStudio64" }
    }
    pub fn exe(self) -> &'static str {
        match self { Self::Player => "RobloxPlayerBeta.exe", Self::Studio => "RobloxStudioBeta.exe" }
    }
    fn archive(self) -> &'static str {
        match self { Self::Player => "RobloxApp.zip", Self::Studio => "RobloxStudio.zip" }
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Version { version: String, client_version_upload: String }

impl Version {
    fn valid(&self) -> bool {
        self.client_version_upload.strip_prefix("version-").is_some_and(|s|
            s.len() == 16 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            && !self.version.is_empty()
    }
}

pub fn normalize_channel(channel: &str) -> Result<String, String> {
    match channel.trim().to_ascii_lowercase().as_str() {
        "live" => Ok("LIVE".into()),
        c @ ("zlive" | "zcanary" | "zintegration") => Ok(c.into()),
        _ => Err("无效的 Roblox 部署分支".into()),
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    pub version: String,
    pub client_version_upload: String,
    pub deployed_at: String,
    pub installed: bool,
}

pub fn normalize_pinned_version(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    let valid = trimmed
        .strip_prefix("version-")
        .is_some_and(|s| s.len() == 16 && s.bytes().all(|b| b.is_ascii_hexdigit()));
    if valid {
        Ok(trimmed)
    } else {
        Err("无效的 Roblox 版本哈希，格式应为 version-xxxxxxxxxxxxxxxx".into())
    }
}

fn parse_deploy_history(
    text: &str,
    target: Target,
    limit: usize,
    root: Option<&Path>,
) -> Vec<HistoryEntry> {
    let marker = match target {
        Target::Player => "New WindowsPlayer ",
        Target::Studio => "New Studio64 ",
    };
    let mut seen = HashSet::new();
    let mut entries = Vec::new();
    for line in text.lines().rev() {
        let Some(rest) = line.trim().strip_prefix(marker) else {
            continue;
        };
        let Some((hash_raw, after_hash)) = rest.split_once(" at ") else {
            continue;
        };
        let Ok(hash) = normalize_pinned_version(hash_raw) else {
            continue;
        };
        if hash.is_empty() || !seen.insert(hash.clone()) {
            continue;
        }
        let (deployed_at, after_time) = match after_hash.split_once(", file version:") {
            Some((ts, tail)) => (ts.trim().to_string(), tail),
            None => (after_hash.trim().to_string(), ""),
        };
        let version = after_time
            .split(", git hash:")
            .next()
            .unwrap_or("")
            .trim()
            .trim_end_matches("...")
            .trim()
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
            .collect::<Vec<_>>()
            .join(".");
        let version = if version.is_empty() {
            hash.clone()
        } else {
            version
        };
        let installed = root.is_some_and(|r| installation::complete(&r.join(&hash), target));
        entries.push(HistoryEntry {
            version,
            client_version_upload: hash,
            deployed_at,
            installed,
        });
        if entries.len() >= limit {
            break;
        }
    }
    entries
}

pub fn list_history(
    app: &AppHandle,
    target: Target,
    channel: &str,
    limit: usize,
) -> Result<Vec<HistoryEntry>, String> {
    let channel = normalize_channel(channel)?;
    let root = data_dir(app)?.join("clients").join(target.api()).join(&channel);
    let http = Client::builder()
        .https_only(true)
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(20))
        .user_agent("VStarstrap/0.1")
        .build()
        .map_err(|e| e.to_string())?;
    let mut last_err = String::new();
    for url in [
        "https://setup-rbxcdn.github.io/DeployHistory.txt",
        "https://setup.rbxcdn.com/DeployHistory.txt",
    ] {
        match http.get(url).send().and_then(|r| r.error_for_status()).and_then(|r| r.text()) {
            Ok(text) => {
                let items = parse_deploy_history(&text, target, limit.clamp(1, 200), Some(&root));
                if !items.is_empty() {
                    return Ok(items);
                }
                last_err = "未解析到可用版本记录".into();
            }
            Err(e) => last_err = e.without_url().to_string(),
        }
    }
    Err(format!("拉取 Roblox 历史版本失败：{last_err}"))
}

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder().https_only(true).connect_timeout(Duration::from_secs(8))
        .read_timeout(Duration::from_secs(25)).timeout(Duration::from_secs(300)).user_agent("VStarstrap/0.1")
        .build().map_err(|e|e.to_string())
}

async fn cancellable<T,F>(app:&AppHandle,future:F)->Result<T,String>
where F:Future<Output=Result<T,reqwest::Error>> {
    tokio::pin!(future);
    loop {
        ensure_not_cancelled(app)?;
        tokio::select! {
            result=&mut future => return result.map_err(|e|e.without_url().to_string()),
            _=tokio::time::sleep(Duration::from_millis(100))=>{}
        }
    }
}

async fn fetch_version(app:&AppHandle,http:&reqwest::Client,target:Target,channel:&str)->Result<Version,String> {
    let suffix = if channel == "LIVE" { String::new() } else { format!("/channel/{channel}") };
    let mut error = String::new();
    for host in ["clientsettingscdn.roblox.com", "clientsettings.roblox.com"] {
        ensure_not_cancelled(app)?;
        let url = format!("https://{host}/v2/client-version/{}{suffix}",target.api());
        let response=match cancellable(app,http.get(url).timeout(Duration::from_secs(9)).send()).await {
            Ok(r)=>r,
            Err(e)=>{ensure_not_cancelled(app)?;error=e;continue;}
        };
        let response=match response.error_for_status(){Ok(r)=>r,Err(e)=>{error=e.without_url().to_string();continue;}};
        match cancellable(app,response.json::<Version>()).await {
            Ok(v) if v.valid() => return Ok(v),
            Ok(_) => error = "版本标识无效".into(),
            Err(e) => {ensure_not_cancelled(app)?;error=e;}
        }
    }
    Err(format!("无法获取 {} 的 {channel} 版本：{error}",target.api()))
}

fn local(root: &Path, target: Target) -> Option<Version> {
    let v = installation::current(root)?;
    installation::complete(&root.join(&v.client_version_upload), target).then_some(v)
}

// This is deliberately local and cheap. It runs independently of tracking and
// also covers channel changes that haven't been saved to config.json yet.
pub fn installations(app: &AppHandle) -> Result<Value, String> {
    let clients = data_dir(app)?.join("clients");
    let mut result = Map::new();
    for channel in ["LIVE", "zlive", "zcanary", "zintegration"] {
        let status = |target: Target| installation::status(&clients.join(target.api()).join(channel), target);
        result.insert(channel.into(), json!({"player": status(Target::Player), "studio": status(Target::Studio)}));
    }
    Ok(Value::Object(result))
}

// A user-requested check is an update, independent of the launch preference.
// Fetch once and never use the offline fallback here: it cannot prove freshness.
pub async fn check_update_internal(app: &AppHandle, channel: &str) -> Result<UpdateResult, String> {
    let target = Target::Player;
    let root = data_dir(app)?.join("clients").join(target.api()).join(channel);
    guard_path(&root.join("current.json"))?;
    require_stopped(target)?;
    progress(app, 3, "正在检查 Player 版本", channel)?;
    let http = client()?;
    let latest = fetch_version(app, &http, target, channel).await?;
    ensure_not_cancelled(app)?;
    let current = local(&root, target);
    let damaged = current.is_none() && installation::status(&root, target) == "damaged";
    let prepared = install(app, &http, &root, target, channel, &latest, false).await?;
    let message = update_message(channel, current.as_ref(), &latest, damaged, prepared.rebuilt);
    Ok(UpdateResult {
        channel: channel.into(), local_version: Some(latest.version.clone()),
        latest_version: Some(latest.version), update_available: false,
        checked_at: Utc::now().to_rfc3339(), message,
    })
}

// Force reinstall: ignore the locally verified copy and fetch the current
// version again. Used when the client is suspected damaged or misbehaving.
pub async fn reinstall_internal(app: &AppHandle, target: Target, channel: &str) -> Result<UpdateResult, String> {
    let root = data_dir(app)?.join("clients").join(target.api()).join(channel);
    guard_path(&root.join("current.json"))?;
    require_stopped(target)?;
    let name = match target { Target::Player => "Player", Target::Studio => "Studio" };
    progress(app, 3, &format!("正在准备重装 {name}"), channel)?;
    let http = client()?;
    let latest = fetch_version(app, &http, target, channel).await?;
    ensure_not_cancelled(app)?;
    install(app, &http, &root, target, channel, &latest, true).await?;
    let message = format!("{channel} · 已重新安装 {name} {}", latest.version);
    Ok(UpdateResult {
        channel: channel.into(), local_version: Some(latest.version.clone()),
        latest_version: Some(latest.version), update_available: false,
        checked_at: Utc::now().to_rfc3339(), message,
    })
}

fn update_message(channel: &str, previous: Option<&Version>, latest: &Version, damaged: bool, rebuilt: bool) -> String {
    let version = &latest.version;
    match previous {
        Some(old) if old.client_version_upload != latest.client_version_upload => {
            format!("{channel} · Player 已更新：{} → {version}", old.version)
        }
        None if !damaged => format!("{channel} · 已安装 Player {version}"),
        _ if damaged || rebuilt => format!("{channel} · 已修复 Player {version}"),
        _ => format!("{channel} · Player 已是最新版本 {version}"),
    }
}

fn destination(name: &str) -> Option<&'static str> {
    Some(match name {
        "RobloxApp.zip" | "RobloxStudio.zip" | "Libraries.zip" | "LibrariesQt5.zip" | "redist.zip" | "WebView2.zip" => "",
        "WebView2RuntimeInstaller.zip" => "WebView2RuntimeInstaller",
        "ssl.zip" => "ssl", "shaders.zip" => "shaders",
        "content-avatar.zip" => "content/avatar", "content-configs.zip" => "content/configs",
        "content-fonts.zip" => "content/fonts", "content-sky.zip" => "content/sky",
        "content-sounds.zip" => "content/sounds", "content-models.zip" => "content/models",
        "content-textures2.zip" => "content/textures", "content-textures3.zip" => "PlatformContent/pc/textures",
        "content-terrain.zip" => "PlatformContent/pc/terrain", "content-platform-fonts.zip" => "PlatformContent/pc/fonts",
        "content-platform-dictionaries.zip" => "PlatformContent/pc/shared_compression_dictionaries",
        "extracontent-luapackages.zip" => "ExtraContent/LuaPackages", "extracontent-translations.zip" => "ExtraContent/translations",
        "extracontent-models.zip" => "ExtraContent/models", "extracontent-textures.zip" => "ExtraContent/textures",
        "extracontent-places.zip" => "ExtraContent/places", "extracontent-scripts.zip" => "ExtraContent/scripts",
        "content-studio_svg_textures.zip" => "content/studio_svg_textures", "content-qt_translations.zip" => "content/qt_translations",
        "content-api-docs.zip" => "content/api_docs", "studiocontent-models.zip" => "StudioContent/models",
        "studiocontent-textures.zip" => "StudioContent/textures", "BuiltInPlugins.zip" => "BuiltInPlugins",
        "BuiltInStandalonePlugins.zip" => "BuiltInStandalonePlugins", "ApplicationConfig.zip" => "ApplicationConfig",
        "Plugins.zip" => "Plugins", "Qml.zip" => "Qml", "StudioFonts.zip" => "StudioFonts", "RibbonConfig.zip" => "RibbonConfig",
        _ => return None,
    })
}

#[derive(Debug)]
struct Package<'a> { name: &'a str, hash: &'a str, size:u64, expanded:u64, dir:&'static str }

fn manifest(text: &str, target: Target) -> Result<Vec<Package<'_>>,String> {
    let mut lines = text.trim().lines().map(str::trim);
    if lines.next() != Some("v0") { return Err("无法识别 Roblox 包清单版本".into()); }
    let mut packages=Vec::new();
    let mut seen=HashSet::new();
    while let Some(name)=lines.next() {
        let hash=lines.next().unwrap_or_default();
        let size=lines.next().and_then(|s|s.parse::<u64>().ok()).unwrap_or(0);
        let expanded=lines.next().and_then(|s|s.parse::<u64>().ok()).unwrap_or(0);
        if !seen.insert(name) || hash.len()!=32 || !hash.bytes().all(|c|c.is_ascii_hexdigit()) || !(1..=1<<30).contains(&size) || !(1..=2<<30).contains(&expanded) {
            return Err(format!("组件清单损坏：{name}"));
        }
        // The bootstrapper is listed alongside the archives; it is not a client component.
        if matches!((target, name), (Target::Player, "RobloxPlayerInstaller.exe") | (Target::Studio, "RobloxStudioInstaller.exe")) {continue;}
        let dir=destination(name).ok_or_else(||format!("未知的 Roblox 组件：{name}，请更新启动器"))?;
        packages.push(Package{name,hash,size,expanded,dir});
    }
    if !seen.contains(target.archive()) || !seen.contains("content-fonts.zip") || packages.iter().map(|p| p.expanded).sum::<u64>() > 8<<30 {
        return Err("Roblox 组件清单不完整或过大".into());
    }
    Ok(packages)
}

fn verify_package(mut reader: impl Read, pkg:&Package, tick:&impl Fn(u64)->Result<(),String>) -> Result<(),String> {
    let mut hash=Md5::new();
    let mut buf=[0;65536];
    let mut total=0;
    loop {
        tick(total)?;
        let n=reader.read(&mut buf).map_err(|e|format!("下载中断：{e}"))?;
        if n==0 {break;}
        total+=n as u64;
        if total>pkg.size {return Err("下载超过清单大小".into());}
        hash.update(&buf[..n]);
    }
    // MD5 is the CDN's integrity field, not an authenticity check. Also verify Authenticode.
    if total!=pkg.size || !format!("{:x}",hash.finalize()).eq_ignore_ascii_case(pkg.hash) {return Err(format!("{} 长度或校验值不匹配",pkg.name));}
    Ok(())
}

// Large archives can take longer than the request timeout on a slow link.
// Keep completed ranges in the same temporary file, but only cache the whole
// archive after its length and manifest digest match.
async fn download_part(app: &AppHandle, mut req: reqwest::RequestBuilder, size: u64,
    start: u64, out: &mut fs::File, tick: &impl Fn(u64) -> Result<(), String>) -> Result<u64, String> {
    use reqwest::header::{CONTENT_RANGE, RANGE};
    const PART: u64 = 4 * 1024 * 1024;
    let mut end = (start + PART).min(size);
    if size > PART {
        req = req.header(RANGE, format!("bytes={start}-{}", end - 1));
    }
    let mut response = cancellable(app, req.send()).await?.error_for_status()
        .map_err(|e| e.without_url().to_string())?;
    match response.status() {
        reqwest::StatusCode::PARTIAL_CONTENT => {
            let expected = format!("bytes {start}-{}/{size}", end - 1);
            if response.headers().get(CONTENT_RANGE).and_then(|h| h.to_str().ok()) != Some(&expected) {
                return Err("下载分段与安装清单不符".into());
            }
        }
        reqwest::StatusCode::OK if start == 0 => end = size,
        _ => return Err("服务器未返回请求的下载分段".into()),
    }
    let mut written = start;
    while let Some(chunk) = cancellable(app, response.chunk()).await? {
        written += chunk.len() as u64;
        if written > end { return Err("下载超过清单大小".into()); }
        out.write_all(&chunk).map_err(io_error)?;
        tick(written)?;
    }
    if written != end { return Err("下载分段不完整".into()); }
    Ok(end)
}

struct PackageSource<'a> {
    http: &'a reqwest::Client,
    bases: Vec<String>,
    preferred: usize,
}

impl PackageSource<'_> {
    async fn fetch_manifest(&mut self, app: &AppHandle, channel: &str) -> Result<String, String> {
        let mut error = String::new();
        for (index, base) in self.bases.iter().enumerate() {
            let request = self.http.get(format!("{base}rbxPkgManifest.txt")).timeout(Duration::from_secs(12));
            let result = async {
                let mut response = cancellable(app, request.send()).await?.error_for_status()
                    .map_err(|e| e.without_url().to_string())?;
                let mut bytes = Vec::new();
                while let Some(chunk) = cancellable(app, response.chunk()).await? {
                    if bytes.len() + chunk.len() > 65536 { return Err("Roblox 安装清单过大".into()); }
                    bytes.extend_from_slice(&chunk);
                }
                String::from_utf8(bytes).map_err(|_| "Roblox 安装清单不是有效 UTF-8".to_string())
            }.await;
            match result {
                Ok(text) => { self.preferred = index; return Ok(text); }
                Err(e) => { ensure_not_cancelled(app)?; error = e; }
            }
        }
        Err(format!("获取 {channel} 安装清单失败：{error}"))
    }
}

async fn get_package(app: &AppHandle, source: &mut PackageSource<'_>, cache: &Path,
    pkg: &Package<'_>, tick: &impl Fn(u64) -> Result<(), String>) -> Result<PathBuf, String> {
    use std::io::{Seek, SeekFrom};
    let file = cache.join(format!("{}.zip", pkg.hash));
    guard_path(&file)?;
    if file.is_file() && verify_package(fs::File::open(&file).map_err(io_error)?, pkg, tick).is_ok() {
        return Ok(file);
    }
    let mut tmp = tempfile::NamedTempFile::new_in(cache).map_err(io_error)?;
    let mut start = 0;
    let mut failures = 0;
    let mut checksum_failures = 0;
    loop {
        tick(start)?;
        tmp.seek(SeekFrom::Start(start)).map_err(io_error)?;
        let result = if start < pkg.size {
            let base = &source.bases[source.preferred];
            let mut request = source.http.get(format!("{base}{}", pkg.name));
            // Don't spend five minutes on a stalled edge before trying the
            // other Roblox CDN. The last attempt keeps the full timeout.
            if failures < 2 { request = request.timeout(Duration::from_secs(25)); }
            download_part(app, request, pkg.size, start, tmp.as_file_mut(), tick).await
        } else {
            tmp.rewind().map_err(io_error)?;
            match verify_package(tmp.as_file_mut(), pkg, &|_| ensure_not_cancelled(app)) {
                Ok(()) => {
                    tmp.persist(&file).map_err(|e| e.to_string())?;
                    return Ok(file);
                }
                Err(e) => {
                    checksum_failures += 1;
                    if checksum_failures >= 2 { return Err(e); }
                    start = 0;
                    Err(e)
                }
            }
        };
        match result {
            Ok(end) => { start = end; failures = 0; }
            Err(e) => {
                ensure_not_cancelled(app)?;
                source.preferred = (source.preferred + 1) % source.bases.len();
                failures += 1;
                if failures >= source.bases.len() + 1 { return Err(format!("下载 {} 失败：{e}", pkg.name)); }
                tmp.as_file().set_len(start).map_err(io_error)?;
            }
        }
    }
}

fn extract(path: &Path, root:&Path, pkg:&Package, check:&impl Fn()->Result<(),String>) -> Result<(),String> {
    let mut zip=zip::ZipArchive::new(fs::File::open(path).map_err(io_error)?).map_err(|e|e.to_string())?;
    let mut remaining=pkg.expanded;
    if zip.len()>100_000 {return Err("组件文件数量异常".into());}
    for i in 0..zip.len() {
        check()?;
        let mut file=zip.by_index(i).map_err(|e|e.to_string())?;
        // Roblox packages commonly store Windows paths with a leading
        // backslash. ZIP separators are normalized before building a relative
        // Windows path, so the root marker never reaches Path::components().
        let name=file.name();
        if name.contains('\0') {return Err("组件中存在无效路径".into());}
        let normalized=name.replace('\\',"/");
        let normalized=match normalized.strip_prefix('/') {
            Some(path) if path.starts_with('/') => return Err(format!("不安全的压缩包条目：{name:?}")),
            Some(path) => path,
            None => normalized.as_str(),
        };
        let normalized=if file.is_dir() {normalized.strip_suffix('/').unwrap_or(normalized)} else {normalized};
        if normalized.is_empty() && file.is_dir() {continue;}
        let relative=Path::new(normalized);
        if normalized.is_empty() || normalized.split('/').any(|part|part.is_empty() || part=="." || part=="..")
            || !normal_path(relative) || file.is_symlink() {
            return Err(format!("不安全的压缩包条目：name={name:?}, mode={:?}",file.unix_mode()));
        }
        let dest=root.join(pkg.dir).join(relative);
        if file.is_dir() { fs::create_dir_all(dest).map_err(io_error)?; continue; }
        remaining=remaining.checked_sub(file.size()).ok_or("组件解压大小超过清单")?;
        fs::create_dir_all(dest.parent().ok_or("无效文件目录")?).map_err(io_error)?;
        let size=file.size();
        let mut out=fs::File::create(&dest).map_err(|e|format!("解压 {} 失败：{e}",dest.display()))?;
        let mut source=(&mut file).take(size+1);
        let mut copied=0u64;
        let mut buffer=[0u8;64*1024];
        loop {
            check()?;
            let read=source.read(&mut buffer).map_err(io_error)?;
            if read==0 {break;}
            copied+=read as u64;
            if copied>size {return Err("解压长度异常".into());}
            check()?;
            out.write_all(&buffer[..read]).map_err(io_error)?;
        }
        if copied!=size {return Err("解压长度异常".into());}
    }
    if remaining!=0 {return Err(format!("{} 解压长度与清单不符",pkg.name));}
    Ok(())
}

#[cfg(windows)]
fn verify_publisher(exe: &Path, check: &impl Fn() -> Result<(), String>) -> Result<bool, String> {
    use std::os::windows::process::CommandExt;
    guard_path(exe)?;
    let ps = system_program("WindowsPowerShell/v1.0/powershell.exe")?;
    // Reserve exit 10 for untrusted binaries. An unavailable trust checker is
    // not evidence of damaged files and reinstalling cannot fix it.
    let script = r#"
        $ErrorActionPreference = 'Stop'
        $files = @($env:VSTARSTRAP_VERIFY)
        if ([IO.Path]::GetFileName($env:VSTARSTRAP_VERIFY) -eq 'RobloxPlayerBeta.exe') {
            $files += [IO.Path]::ChangeExtension($env:VSTARSTRAP_VERIFY, 'dll')
        }
        foreach ($file in $files) {
            if (!(Test-Path -LiteralPath $file -PathType Leaf)) { exit 10 }
            $s = Get-AuthenticodeSignature -LiteralPath $file
            if ($s.Status -ne 'Valid' -or $s.SignerCertificate.GetNameInfo('SimpleName', $false) -ne 'Roblox Corporation') { exit 10 }
        }
        exit 0
    "#;
    // A dev shell may export PowerShell 7's modules. Windows PowerShell 5.1
    // must resolve its own Security cmdlet, not the incompatible newer copy.
    check()?;
    let mut child = Command::new(&ps).creation_flags(0x08000000)
        .env("PSModulePath", ps.with_file_name("Modules"))
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env("VSTARSTRAP_VERIFY", exe).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
        .spawn().map_err(|e| format!("无法检查 Roblox 数字签名：{e}"))?;
    let started = std::time::Instant::now();
    let status = loop {
        if let Some(exit) = child.try_wait().map_err(io_error)? { break exit; }
        let reason = check().err().or_else(|| (started.elapsed() >= Duration::from_secs(60))
            .then(|| "Windows 数字签名检查超时，已停止启动".to_string()));
        if let Some(error) = reason {
            let _ = child.kill();
            let _ = child.wait();
            return Err(error);
        }
        std::thread::sleep(Duration::from_millis(80));
    };
    match status.code() {
        Some(0) => Ok(true),
        Some(10) => Ok(false),
        _ => Err(format!("Windows 数字签名检查未能完成（{status}），已停止启动")),
    }
}

#[cfg(not(windows))]
fn verify_publisher(_: &Path, _: &impl Fn() -> Result<(), String>) -> Result<bool, String> { Err("仅支持 Windows 客户端".into()) }

pub struct PreparedClient {
    pub dir: PathBuf,
    pub rebuilt: bool,
}

fn require_stopped(target: Target) -> Result<(), String> {
    if !activity::running(target.exe())?.is_empty() {
        let name = match target { Target::Player => "Roblox Player", Target::Studio => "Roblox Studio" };
        return Err(format!("请先关闭 {name}，再重试"));
    }
    Ok(())
}

pub fn mark_failed_launch(dir: &Path, target: Target) -> Result<(), String> {
    require_stopped(target)?;
    installation::mark_damaged(dir)
}

async fn install(app: &AppHandle, http: &reqwest::Client, root: &Path, target: Target,
    channel: &str, version: &Version, force: bool) -> Result<PreparedClient, String> {
    let upload = &version.client_version_upload;
    let dest = root.join(upload);
    guard_path(&dest)?;
    let reused = !force && installation::reusable(&dest, target, |exe| {
        progress(app, 5, "正在核对本地客户端", "验证 Roblox 数字签名")?;
        verify_publisher(exe, &|| ensure_not_cancelled(app))
    })?;
    ensure_not_cancelled(app)?;
    let staged = if !reused {
        let data = data_dir(app)?;
        let cache = &data.join("packages");
        let backup = data.join("backups").join(target.api()).join(channel).join(upload);
        let repair = dest.exists() || backup.exists() ||
            (root.join("current.json").exists() && local(root, target).is_none());
        if repair { require_stopped(target)?; }
        let title = if repair { "正在修复 Roblox 客户端" } else { "正在安装 Roblox 组件" };
        let status = |pct: u8, name: &str| {
            ensure_not_cancelled(app)?;
            if !name.is_empty() { progress(app, pct, title, &format!("{channel} · {} · {name}", version.version))?; }
            Ok::<(), String>(())
        };
        status(5, "正在获取官方安装清单")?;
        let mut bases = Vec::new();
        if channel != "LIVE" {
            for host in ["setup.rbxcdn.com", "setup-aws.rbxcdn.com"] {
                bases.push(format!("https://{host}/channel/{channel}/{upload}-"));
            }
        }
        for host in ["setup.rbxcdn.com", "setup-aws.rbxcdn.com"] {
            bases.push(format!("https://{host}/{upload}-"));
        }
        let mut source = PackageSource {
            http,
            bases,
            preferred: 0,
        };
        let text = source.fetch_manifest(app, channel).await?;
        let packages = manifest(&text, target)?;
        guard_path(cache)?;
        fs::create_dir_all(cache).map_err(io_error)?;
        fs::create_dir_all(root).map_err(io_error)?;
        let staging=tempfile::Builder::new().prefix(".install-").tempdir_in(root).map_err(io_error)?;
        let total:u64=packages.iter().map(|p|p.size).sum();
        let mut done=0;
        let last=std::cell::Cell::new(0);
        for pkg in &packages {
            let tick=|n| {
                let pct=(6+69*(done+n)/total) as u8;
                let label=if pct!=last.replace(pct) || n==0 {pkg.name}else{""};
                status(pct,label)
            };
            let path=get_package(app,&mut source,cache,pkg,&tick).await?;
            extract(&path, staging.path(),pkg,&||status(last.get(),""))?;
            done+=pkg.size;
        }
        fs::write(staging.path().join("AppSettings.xml"),r#"<?xml version="1.0" encoding="UTF-8"?>
<Settings><ContentFolder>content</ContentFolder><BaseUrl>http://www.roblox.com</BaseUrl></Settings>"#).map_err(io_error)?;
        status(76, "正在核对新客户端和数字签名")?;
        installation::verify_staged(staging.path(), target, |exe| verify_publisher(exe, &|| ensure_not_cancelled(app)))?;
        if repair || dest.exists() || backup.exists() { require_stopped(target)?; }
        Some((staging, backup))
    } else { None };
    // Atomically refuse late cancellation before the first rename (or before
    // selecting a verified, already cached version). Launch stays cancellable.
    let state = app.state::<RuntimeState>();
    if matches!(*lock(&state.launch), Phase::Updating | Phase::UpdateCancelled) {
        require_stopped(target)?;
        lock(&state.launch).publish_update()?;
        progress(app, 96, "正在确认客户端版本", &format!("{channel} · {}", version.version))?;
    } else if !reused {
        progress(app, 78, "正在切换到已验证的客户端", &version.version)?;
    }
    ensure_not_cancelled(app)?;
    if let Some((staging, backup)) = staged {
        installation::publish(staging.path(), &dest, &backup)?;
    }
    write_json_atomic(&root.join("current.json"), &json!(version))?;
    Ok(PreparedClient { dir: dest, rebuilt: !reused })
}

pub async fn prepare(app:&AppHandle,target:Target,channel:&str,auto:bool,pinned:Option<&str>,warnings:&mut Vec<String>)->Result<PreparedClient,String> {
    let data=data_dir(app)?;
    let root=data.join("clients").join(target.api()).join(channel);
    guard_path(&root.join("current.json"))?;
    let current = installation::current(&root);
    let http = client()?;
    ensure_not_cancelled(app)?;
    let pinned_hash = normalize_pinned_version(pinned.unwrap_or_default())?;
    // A valid pointer selects a version, never establishes that it's usable.
    // Turning updates off or pinning a custom hash keeps that version without disabling repair.
    let version = if !pinned_hash.is_empty() {
        let label = current
            .as_ref()
            .filter(|v| v.client_version_upload.eq_ignore_ascii_case(&pinned_hash))
            .map(|v| v.version.clone())
            .unwrap_or_else(|| pinned_hash.clone());
        Version { version: label, client_version_upload: pinned_hash }
    } else {
        match current {
            Some(v) if !auto => v,
            fallback => match fetch_version(app, &http, target, channel).await {
                Ok(version) => version,
                Err(e) => {
                    ensure_not_cancelled(app)?;
                    let v = fallback.ok_or_else(|| e.clone())?;
                    warnings.push(format!("{e}，使用已记录的版本"));
                    v
                }
            }
        }
    };
    ensure_not_cancelled(app)?;
    install(app, &http, &root, target, channel, &version, false).await
}

pub async fn install_custom(
    app: &AppHandle,
    target: Target,
    channel: &str,
    hash: &str,
    version_label: Option<&str>,
) -> Result<Value, String> {
    let channel = normalize_channel(channel)?;
    let hash = normalize_pinned_version(hash)?;
    if hash.is_empty() {
        return Err("请先选择或输入要下载的 Roblox 版本哈希".into());
    }
    let data = data_dir(app)?;
    let root = data.join("clients").join(target.api()).join(&channel);
    guard_path(&root.join("current.json"))?;
    let http = client()?;
    let label = version_label
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&hash)
        .to_string();
    let version = Version {
        version: label,
        client_version_upload: hash,
    };
    let prepared = install(app, &http, &root, target, &channel, &version, false).await?;
    Ok(json!({
        "target": target.api(),
        "channel": channel,
        "version": version.version,
        "clientVersionUpload": version.client_version_upload,
        "rebuilt": prepared.rebuilt,
        "installations": installations(app)?,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pinned_version_validation_accepts_empty_and_hex_hashes() {
        assert_eq!(normalize_pinned_version("").unwrap(), "");
        assert_eq!(normalize_pinned_version("  ").unwrap(), "");
        assert_eq!(
            normalize_pinned_version("VERSION-C1F9D027352B4852").unwrap(),
            "version-c1f9d027352b4852"
        );
        assert!(normalize_pinned_version("version-short").is_err());
        assert!(normalize_pinned_version("0.751.0.7511602").is_err());
    }

    #[test]
    fn deploy_history_parser_splits_targets_dedups_and_orders_newest_first() {
        let sample = "New WindowsPlayer version-219ebb0408944973 at 12/14/2026 1:08:03 PM, file version: 0, 751, 0, 7511587, git hash: 0.751.0.7511587 ...
New Studio64 version-9b2d1d8c74404035 at 12/14/2026 1:30:38 PM, file version: 0, 751, 0, 7511587, git hash: 0.751.0.7511587 ...
New WindowsPlayer version-c1f9d027352b4852 at 12/18/2026 4:16:11 PM, file version: 0, 751, 0, 7511602, git hash: 0.751.0.7511602 ...
New WindowsPlayer version-c1f9d027352b4852 at 12/18/2026 4:16:48 PM, file version: 0, 751, 0, 7511602, git hash: 0.751.0.7511602 ...
";
        let player = parse_deploy_history(sample, Target::Player, 10, None);
        assert_eq!(player.len(), 2);
        assert_eq!(player[0].client_version_upload, "version-c1f9d027352b4852");
        assert_eq!(player[0].version, "0.751.0.7511602");
        assert_eq!(player[0].deployed_at, "12/18/2026 4:16:48 PM");
        assert_eq!(player[1].client_version_upload, "version-219ebb0408944973");

        let studio = parse_deploy_history(sample, Target::Studio, 10, None);
        assert_eq!(studio.len(), 1);
        assert_eq!(studio[0].client_version_upload, "version-9b2d1d8c74404035");
    }
}
