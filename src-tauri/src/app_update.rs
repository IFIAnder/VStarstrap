//! Only the native release resolver chooses the executable, size and digest.
//! Both the launcher and the NSIS wizard use this exact download path.
mod download;
use reqwest::blocking::Client;
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

const RELEASES_API_URL: &str =
    "https://api.github.com/repos/IFIAnder/VStarstrap/releases?per_page=20";
const RELEASE_FEED: &str = "https://github.com/IFIAnder/VStarstrap/releases.atom";
const ASSET_BASE: &str = "https://github.com/IFIAnder/VStarstrap/releases/download";
const MAX_INSTALLER_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    current_version: String,
    pub latest_version: String,
    pub update_available: bool,
    pub installer: Option<InstallerAsset>,
}

#[derive(Debug, Clone, Serialize)]
pub struct InstallerAsset {
    name: String,
    size: u64,
    #[serde(skip)]
    url: String,
    #[serde(skip)]
    sha256: [u8; 32],
}

#[derive(Debug, Deserialize)]
struct GithubRelease {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    assets: Vec<GithubAsset>,
}

#[derive(Debug, Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
    digest: Option<String>,
}

fn http_client(current_version: &str, timeout: Duration) -> Result<Client, String> {
    Client::builder()
        .user_agent(format!("VStarstrap/{current_version}"))
        .https_only(true)
        .timeout(timeout)
        .redirect(github_redirects())
        .build()
        .map_err(|e| format!("初始化网络客户端失败：{e}"))
}

fn github_redirects() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= 5 || !is_allowed_github_url(attempt.url().as_str()) {
            attempt.error("更新地址重定向异常")
        } else {
            attempt.follow()
        }
    })
}

fn is_allowed_github_url(url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(url) else {
        return false;
    };
    parsed.scheme() == "https"
        && parsed.port().is_none()
        && parsed.username().is_empty()
        && parsed.password().is_none()
        && matches!(
            parsed.host_str(),
            Some(
                "github.com"
                    | "api.github.com"
                    | "objects.githubusercontent.com"
                    | "release-assets.githubusercontent.com"
            )
        )
}

fn parse_version(raw: &str) -> Option<Version> {
    Version::parse(raw.strip_prefix(['v', 'V']).unwrap_or(raw)).ok()
}

pub fn is_newer(latest: &str, current: &str) -> bool {
    parse_version(latest)
        .zip(parse_version(current))
        .is_some_and(|(new, old)| new.cmp_precedence(&old).is_gt())
}

fn pick_latest_release<'a>(
    releases: &'a [GithubRelease],
    current_version: &str,
) -> Option<&'a GithubRelease> {
    let current = parse_version(current_version)?;
    let include_pre = current.major == 0 || !current.pre.is_empty();
    releases
        .iter()
        .filter(|r| !r.draft)
        .filter_map(|r| {
            let v = parse_version(&r.tag_name)?;
            (include_pre || (!r.prerelease && v.pre.is_empty())).then_some((v, r))
        })
        .max_by(|a, b| a.0.cmp_precedence(&b.0))
        .map(|(_, r)| r)
}

fn checksum(text: &str, name: &str) -> Option<String> {
    let mut matching = text
        .trim_start_matches('\u{feff}')
        .lines()
        .filter_map(|line| {
            let (hash, file) = line.split_once("  ")?;
            (file == name).then_some(hash)
        });
    let hash = matching.next()?;
    matching.next().is_none().then(|| hash.to_owned())
}

fn installer_name(tag: &str) -> Result<String, String> {
    let version = parse_version(tag).ok_or("版本号无效")?;
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "x86" => "x86",
        "aarch64" => "arm64",
        _ => return Err("不支持当前处理器架构".into()),
    };
    Ok(format!("VStarstrap_{version}_{arch}-setup.exe"))
}

fn pick_installer_asset(
    release: &GithubRelease,
    fetch_sums: impl FnOnce(&str) -> Result<String, String>,
) -> Result<Option<InstallerAsset>, String> {
    let tag = &release.tag_name;
    let name = installer_name(tag)?;
    let find = |name: &str| {
        release.assets.iter().find(|a| {
            a.name == name && a.browser_download_url == format!("{ASSET_BASE}/{tag}/{name}")
        })
    };
    // Release Please publishes the tag before the Windows build has finished.
    let Some(asset) = find(&name) else {
        return Ok(None);
    };
    if !(1024..=MAX_INSTALLER_BYTES).contains(&asset.size) {
        return Err("安装包大小异常".into());
    }
    let hash = if let Some(digest) = &asset.digest {
        digest
            .strip_prefix("sha256:")
            .ok_or("不支持的安装包摘要")?
            .to_owned()
    } else {
        let Some(sums) = find("SHA256SUMS.txt") else {
            return Ok(None);
        };
        checksum(&fetch_sums(&sums.browser_download_url)?, &name).ok_or("校验清单与安装包不符")?
    };
    if hash.len() != 64 || !hash.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err("安装包 SHA-256 格式无效".into());
    }
    let mut sha256 = [0; 32];
    for (i, byte) in sha256.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hash[i * 2..i * 2 + 2], 16)
            .map_err(|_| "安装包 SHA-256 格式无效")?;
    }
    Ok(Some(InstallerAsset {
        name,
        size: asset.size,
        url: asset.browser_download_url.clone(),
        sha256,
    }))
}

fn release_list(client: &Client) -> Result<Vec<GithubRelease>, String> {
    client
        .get(RELEASES_API_URL)
        .header("Accept", "application/vnd.github+json")
        .send()
        .and_then(|r| r.error_for_status())
        .and_then(|r| r.json())
        .map_err(|e| format!("检查 GitHub 版本失败：{}", e.without_url()))
}

fn feed_tags(feed: &str) -> Vec<GithubRelease> {
    // Match only GitHub's own entry links, not text in escaped release notes.
    let links = regex::Regex::new(r#"(?m)^[ \t]*<link rel="alternate" type="text/html" href="https://github\.com/IFIAnder/VStarstrap/releases/tag/([vV]?[0-9][0-9A-Za-z.+-]{0,79})"\s*/>"#).unwrap();
    links
        .captures_iter(feed)
        .filter_map(|c| {
            parse_version(&c[1])?;
            Some(GithubRelease {
                tag_name: c[1].to_owned(),
                draft: false,
                prerelease: true,
                published_at: None,
                assets: vec![],
            })
        })
        .collect()
}

// Shared networks can exhaust the public REST quota. The GitHub release feed
// doesn't mark prereleases, so never use it for stable-only channels. Rebuild
// URLs locally and still require GitHub's own size and checksum, not a mirror's.
fn feed_fallback(client: &Client, current: &str) -> Result<Vec<GithubRelease>, String> {
    let mut text = String::new();
    client
        .get(RELEASE_FEED)
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|e| e.without_url().to_string())?
        .take(2 * 1024 * 1024 + 1)
        .read_to_string(&mut text)
        .map_err(crate::io_error)?;
    if text.len() > 2 * 1024 * 1024 {
        return Err("版本列表过大".into());
    }
    let candidates = feed_tags(&text);
    let tag = &pick_latest_release(&candidates, current)
        .ok_or("未能确认 GitHub 版本")?
        .tag_name;
    let mut release = GithubRelease {
        tag_name: tag.clone(),
        draft: false,
        prerelease: true,
        published_at: None,
        assets: Vec::new(),
    };
    if is_newer(tag, current) {
        let name = installer_name(tag)?;
        let url = format!("{ASSET_BASE}/{tag}/{name}");
        let response = client
            .head(&url)
            .send()
            .map_err(|e| e.without_url().to_string())?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(vec![release]);
        }
        let response = response
            .error_for_status()
            .map_err(|e| e.without_url().to_string())?;
        let size = response
            .headers()
            .get("Content-Length")
            .and_then(|v| v.to_str().ok()?.parse().ok())
            .ok_or("无法确认安装包大小")?;
        release.assets.push(GithubAsset {
            name,
            browser_download_url: url,
            size,
            digest: None,
        });
        release.assets.push(GithubAsset {
            name: "SHA256SUMS.txt".into(),
            browser_download_url: format!("{ASSET_BASE}/{tag}/SHA256SUMS.txt"),
            size: 0,
            digest: None,
        });
    }
    Ok(vec![release])
}

pub fn check_latest(current_version: &str) -> Result<UpdateInfo, String> {
    let client = http_client(current_version, Duration::from_secs(15))?;
    let releases = release_list(&client).or_else(|error| {
        if parse_version(current_version).is_some_and(|v| v.major == 0 || !v.pre.is_empty()) {
            feed_fallback(&client, current_version).map_err(|_| error)
        } else {
            Err(error)
        }
    })?;
    let release = pick_latest_release(&releases, current_version);
    let latest_version = release
        .map(|r| r.tag_name.trim_start_matches(['v', 'V']))
        .unwrap_or(current_version);
    let update_available = is_newer(latest_version, current_version);
    let installer = if let Some(r) = release.filter(|_| update_available) {
        pick_installer_asset(r, |url| {
            let mut text = String::new();
            client
                .get(url)
                .send()
                .and_then(|r| r.error_for_status())
                .map_err(|e| format!("下载校验清单失败：{}", e.without_url()))?
                .take(65537)
                .read_to_string(&mut text)
                .map_err(crate::io_error)?;
            if text.len() > 65536 {
                return Err("校验清单过大".into());
            }
            Ok(text)
        })?
    } else {
        None
    };
    Ok(UpdateInfo {
        current_version: current_version.into(),
        latest_version: latest_version.into(),
        update_available,
        installer,
    })
}

/// One entry in the launcher's version picker. Whether an installer exists is
/// decided by the native resolver, never by the web UI.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppReleaseSummary {
    pub version: String,
    pub tag: String,
    pub prerelease: bool,
    pub published_at: Option<String>,
    pub newer: bool,
    pub older: bool,
    pub current: bool,
    pub installer: bool,
    pub size: Option<u64>,
}

fn read_checksum(client: &Client, url: &str) -> Result<String, String> {
    let mut text = String::new();
    client
        .get(url)
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("下载校验清单失败：{}", e.without_url()))?
        .take(65537)
        .read_to_string(&mut text)
        .map_err(crate::io_error)?;
    if text.len() > 65536 {
        return Err("校验清单过大".into());
    }
    Ok(text)
}

pub fn list_versions(current_version: &str) -> Result<Vec<AppReleaseSummary>, String> {
    let client = http_client(current_version, Duration::from_secs(15))?;
    let current = parse_version(current_version).ok_or("当前版本号无效")?;
    let releases = release_list(&client)?;
    let mut versions: Vec<AppReleaseSummary> = releases
        .iter()
        .filter(|r| !r.draft)
        .filter_map(|r| {
            let parsed = parse_version(&r.tag_name)?;
            let version = r.tag_name.trim_start_matches(['v', 'V']).to_owned();
            let asset = installer_name(&r.tag_name).ok().and_then(|name| {
                r.assets.iter().find(|a| {
                    a.name == name
                        && a.browser_download_url == format!("{ASSET_BASE}/{}/{name}", r.tag_name)
                })
            });
            let (newer, older) = match parsed.cmp_precedence(&current) {
                std::cmp::Ordering::Greater => (true, false),
                std::cmp::Ordering::Less => (false, true),
                std::cmp::Ordering::Equal => (false, false),
            };
            Some(AppReleaseSummary {
                version,
                tag: r.tag_name.clone(),
                prerelease: r.prerelease || !parsed.pre.is_empty(),
                published_at: r.published_at.clone(),
                newer,
                older,
                current: !newer && !older,
                installer: asset.is_some_and(|a| (1024..=MAX_INSTALLER_BYTES).contains(&a.size)),
                size: asset.map(|a| a.size),
            })
        })
        .collect();
    versions.sort_by(|a, b| {
        match (parse_version(&a.version), parse_version(&b.version)) {
            (Some(x), Some(y)) => y.cmp_precedence(&x),
            _ => a.version.cmp(&b.version),
        }
    });
    versions.dedup_by(|a, b| a.version == b.version);
    Ok(versions)
}

/// Resolve one exact release the user picked (upgrade, reinstall or downgrade).
pub fn check_version(current_version: &str, requested: &str) -> Result<UpdateInfo, String> {
    let wanted = parse_version(requested).ok_or("版本号无效")?;
    let client = http_client(current_version, Duration::from_secs(15))?;
    let releases = release_list(&client)?;
    let release = releases
        .iter()
        .filter(|r| !r.draft)
        .find(|r| parse_version(&r.tag_name) == Some(wanted.clone()))
        .ok_or_else(|| format!("未找到版本 {requested}"))?;
    let installer = pick_installer_asset(release, |url| read_checksum(&client, url))?
        .ok_or_else(|| format!("版本 {} 没有可用的 Windows 安装包", release.tag_name))?;
    let version = release.tag_name.trim_start_matches(['v', 'V']).to_owned();
    Ok(UpdateInfo {
        current_version: current_version.into(),
        latest_version: version.clone(),
        update_available: is_newer(&version, current_version),
        installer: Some(installer),
    })
}

/// The read handle denies writes and deletion on Windows until CreateProcess.
/// No path or hash is ever taken from an IPC argument or a previous session.
pub struct VerifiedInstaller {
    path: PathBuf,
    _file: File,
}

impl InstallerAsset {
    fn verify(&self, path: &Path) -> Result<VerifiedInstaller, String> {
        crate::guard_path(path)?;
        let mut options = File::options();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(1); // FILE_SHARE_READ
        }
        let mut file = options.open(path).map_err(crate::io_error)?;
        self.check_contents(&mut file)?;
        Ok(VerifiedInstaller {
            path: path.into(),
            _file: file,
        })
    }

    fn check_contents(&self, file: &mut File) -> Result<(), String> {
        let mut header = [0; 2];
        file.read_exact(&mut header).map_err(crate::io_error)?;
        if header != *b"MZ" || file.metadata().map_err(crate::io_error)?.len() != self.size {
            return Err("安装包格式或大小不符".into());
        }
        let mut hash = Sha256::new();
        hash.update(header);
        let mut buf = vec![0; 256 * 1024];
        loop {
            let n = file.read(&mut buf).map_err(crate::io_error)?;
            if n == 0 {
                break;
            }
            hash.update(&buf[..n]);
        }
        if hash.finalize().as_slice() != self.sha256 {
            return Err("安装包 SHA-256 校验失败，已停止更新".into());
        }
        Ok(())
    }
}

impl UpdateInfo {
    pub fn download(
        &self,
        data: &Path,
        mut progress: impl FnMut(u8) -> Result<(), String>,
    ) -> Result<VerifiedInstaller, String> {
        let asset = self.installer.as_ref().ok_or("安装包尚未发布")?;
        let dir = data.join("updates");
        let dest = dir.join("VStarstrap-setup.exe");
        crate::guard_path(&dest)?;
        progress(0)?;
        // Bounded cache: even a retry after an interrupted handoff needs a
        // fresh match against the release metadata before it can run.
        if let Ok(verified) = asset.verify(&dest) {
            return Ok(verified);
        }
        fs::create_dir_all(&dir).map_err(crate::io_error)?;
        let tmp = tauri::async_runtime::block_on(download::fetch(
            asset,
            &self.current_version,
            &dir,
            &mut progress,
        ))?;
        progress(100)?;
        tmp.as_file().sync_all().map_err(crate::io_error)?;
        drop(
            tmp.persist(&dest)
                .map_err(|e| format!("保存安装包失败：{e}"))?,
        );
        asset.verify(&dest)
    }
}

impl VerifiedInstaller {
    pub fn command(&self) -> Result<Command, String> {
        crate::guard_path(&self.path)?;
        Ok(Command::new(&self.path))
    }

    pub fn launch_update(&self, restart: bool, allow_version_change: bool) -> Result<(), String> {
        let mut cmd = self.command()?;
        cmd.args(["/S", "/UPDATE"]);
        if restart {
            cmd.arg("/R");
        }
        if allow_version_change {
            cmd.arg("/ALLOWCHANGE");
        }
        cmd.spawn().map_err(|e| format!("无法启动更新程序：{e}"))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_release(tag: &str, prerelease: bool, draft: bool) -> GithubRelease {
        GithubRelease {
            tag_name: tag.into(),
            draft,
            prerelease,
            published_at: None,
            assets: vec![],
        }
    }

    #[test]
    fn semver_comparison_handles_tags_and_prereleases() {
        assert!(is_newer("0.2.0", "0.1.0"));
        assert!(is_newer("v1.0.0", "0.9.9"));
        assert!(is_newer("0.1.1", "0.1.0"));
        assert!(is_newer("0.1.1-alpha.1", "0.1.0"));
        assert!(is_newer("0.1.1-alpha.10", "0.1.1-alpha.2"));
        assert!(is_newer("0.2.0", "0.2.0-rc.1"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("v0.1.0", "0.1.0"));
        assert!(!is_newer("0.1.0-beta.1", "0.1.0"));
        assert!(!is_newer("0.1.1-alpha.2", "0.1.1-alpha.10"));
        assert!(!is_newer("0.0.9", "0.1.0"));
    }

    #[test]
    fn release_picker_includes_prereleases_before_1_0_and_skips_after() {
        let releases = vec![
            sample_release("v0.1.1-alpha.1", true, false),
            sample_release("v0.1.1-alpha.2", true, false),
            sample_release("v0.2.0-alpha.1", true, true),
        ];
        let picked = pick_latest_release(&releases, "0.1.0").unwrap();
        assert_eq!(picked.tag_name, "v0.1.1-alpha.2");

        let stable_releases = vec![
            sample_release("v1.0.0", false, false),
            sample_release("v1.1.0-alpha.1", true, false),
        ];
        let picked_stable = pick_latest_release(&stable_releases, "1.0.0").unwrap();
        assert_eq!(picked_stable.tag_name, "v1.0.0");
    }

    #[test]
    fn github_feed_fallback_never_promotes_an_unmarked_build_to_stable() {
        let tags = feed_tags(
            r#"<feed>
          <link rel="alternate" type="text/html" href="https://github.com/IFIAnder/VStarstrap/releases/tag/v0.4.2-alpha"/>
          <link rel="alternate" type="text/html" href="https://github.com/IFIAnder/VStarstrap/releases/tag/v0.4.3"/>
          <link rel="alternate" type="text/html" href="https://github.com/other/repo/releases/tag/v8.0.0"/>
          <link rel="alternate" type="text/html" href="https://github.com/IFIAnder/VStarstrap/releases/tag/v9.0.0?x=1"/>
        </feed>"#,
        );
        assert_eq!(tags.len(), 2);
        assert_eq!(
            pick_latest_release(&tags, "0.1.0").unwrap().tag_name,
            "v0.4.3"
        );
        assert!(pick_latest_release(&tags, "1.0.0").is_none());
    }

    #[test]
    fn github_url_allowlist_blocks_untrusted_hosts() {
        assert!(is_allowed_github_url(
            "https://github.com/IFIAnder/VStarstrap/releases/download/v0.2.0/VStarstrap_0.2.0_x64-setup.exe"
        ));
        assert!(is_allowed_github_url(
            "https://release-assets.githubusercontent.com/12345/VStarstrap.exe"
        ));
        assert!(!is_allowed_github_url(
            "http://github.com/IFIAnder/VStarstrap/releases/latest"
        ));
        assert!(!is_allowed_github_url(
            "https://evil.example.com/VStarstrap_0.2.0_x64-setup.exe"
        ));
    }

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn release_must_have_a_matching_setup_and_digest() {
        let mut r = sample_release("v0.2.0", false, false);
        let pick =
            |r: &GithubRelease| pick_installer_asset(r, |_| panic!("unexpected checksum fetch"));
        assert!(pick(&r).unwrap().is_none());
        let asset = |name: &str| GithubAsset {
            name: name.into(),
            browser_download_url: format!("{ASSET_BASE}/v0.2.0/{name}"),
            size: 8192,
            digest: Some(format!("sha256:{}", "ab".repeat(32))),
        };
        let name = "VStarstrap_0.2.0_x64-setup.exe";
        r.assets = vec![
            asset("other.exe"),
            asset("VStarstrap_0.2.0_arm64-setup.exe"),
            asset(name),
        ];
        r.assets[2].browser_download_url =
            format!("https://github.com/other/repo/releases/download/v0.2.0/{name}");
        assert!(pick(&r).unwrap().is_none());
        r.assets[2] = asset(name);
        assert_eq!(pick(&r).unwrap().unwrap().name, name);
        r.assets[2].digest = Some("sha256:abc".into());
        assert!(pick(&r).is_err());
        r.assets[2].digest = None;
        assert!(pick(&r).unwrap().is_none());
        r.assets.push(asset("SHA256SUMS.txt"));
        let sums = format!("\u{feff}{}  {name}\r\n", "df".repeat(32));
        assert_eq!(
            pick_installer_asset(&r, |_| Ok(sums.clone()))
                .unwrap()
                .unwrap()
                .sha256,
            [0xdf; 32]
        );
        assert!(checksum(&sums.repeat(2), name).is_none());
        assert!(!is_newer("v1.0.0.9", "0.1.0"));
        assert!(!is_newer("0.1.2+123", "0.1.2"));
    }

    #[test]
    fn cached_setup_is_verified_and_locked_before_handoff() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("updates").join("VStarstrap-setup.exe");
        fs::create_dir(path.parent().unwrap()).unwrap();
        let mut data = vec![0; 4096];
        data[..2].copy_from_slice(b"MZ");
        let asset = InstallerAsset {
            name: "test.exe".into(),
            size: data.len() as u64,
            url: String::new(),
            sha256: Sha256::digest(&data).into(),
        };
        fs::write(&path, &data).unwrap();
        let info = UpdateInfo {
            current_version: "0.1.0".into(),
            latest_version: "0.2.0".into(),
            update_available: true,
            installer: Some(asset),
        };
        let verified = info.download(dir.path(), |_| Ok(())).unwrap();
        assert_eq!(verified.command().unwrap().get_program(), path.as_os_str());
        #[cfg(windows)]
        assert!(fs::write(&path, b"other").is_err());
        drop(verified);
        let asset = info.installer.unwrap();
        data[2048] = 9;
        fs::write(&path, &data).unwrap();
        assert!(asset.verify(&path).is_err());
        fs::write(&path, &data[..2048]).unwrap();
        assert!(asset.verify(&path).is_err());
    }

    #[test]
    #[ignore = "downloads a real release into a temporary directory, never executes it"]
    fn verify_published_installer_without_running_it() {
        let dir = tempfile::tempdir().unwrap();
        let info = check_latest("0.0.0").unwrap();
        let staged = info.download(dir.path(), |_| Ok(())).unwrap();
        assert!(staged.path.starts_with(dir.path()));
        println!("Verified {}", info.installer.unwrap().name);
    }
}
