//! Detects whether a game accelerator or proxy is available before launching
//! Roblox. Only process names, proxy settings and a TCP reachability probe are
//! inspected; nothing is persisted.
use super::*;
use serde::Serialize;
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

/// Result reported to the launcher windows before a launch.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AcceleratorStatus {
    /// Whether the setting is enabled at all.
    pub enabled: bool,
    /// Whether an accelerator, proxy or a direct route to Roblox was found.
    pub ok: bool,
    /// Short machine-readable reason: proxy, accelerator, reachable or none.
    pub reason: String,
}

/// Processes that are commonly used as game accelerators or local proxies.
const PROCESS_NAMES: &[&str] = &[
    "uu.exe",
    "uubooster.exe",
    "uu_booster.exe",
    "neteaseuu.exe",
    "xunyou.exe",
    "xunyouclient.exe",
    "xyclient.exe",
    "leigod.exe",
    "leigodhelper.exe",
    "qiyou.exe",
    "qiyouhelper.exe",
    "dolphin.exe",
    "dolphinhelper.exe",
    "tencentgamebooster.exe",
    "gamebooster.exe",
    "clash.exe",
    "clash-meta.exe",
    "clash-win64.exe",
    "mihomo.exe",
    "clash-verge.exe",
    "clash-verge-service.exe",
    "v2ray.exe",
    "v2rayn.exe",
    "xray.exe",
    "sing-box.exe",
    "shadowsocks.exe",
    "ss-local.exe",
    "nekoray.exe",
    "nekobox.exe",
    "proxifier.exe",
];

#[cfg(windows)]
fn proxy_enabled() -> bool {
    for key in ["HTTPS_PROXY", "HTTP_PROXY", "ALL_PROXY", "https_proxy", "http_proxy", "all_proxy"] {
        if std::env::var_os(key).is_some_and(|value| !value.is_empty()) {
            return true;
        }
    }
    let output = std::process::Command::new("reg")
        .args(["query", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings", "/v", "ProxyEnable"])
        .output();
    match output {
        Ok(output) => {
            let text = String::from_utf8_lossy(&output.stdout);
            text.lines().any(|line| {
                let lower = line.to_ascii_lowercase();
                lower.contains("proxyenable") && lower.split_whitespace().last() == Some("0x1")
            })
        }
        Err(_) => false,
    }
}

#[cfg(not(windows))]
fn proxy_enabled() -> bool {
    ["HTTPS_PROXY", "HTTP_PROXY", "ALL_PROXY", "https_proxy", "http_proxy", "all_proxy"]
        .iter()
        .any(|key| std::env::var_os(key).is_some_and(|value| !value.is_empty()))
}

#[cfg(windows)]
fn accelerator_running() -> bool {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::{Foundation::INVALID_HANDLE_VALUE, System::Diagnostics::ToolHelp::*};
    let raw = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if raw == INVALID_HANDLE_VALUE {
        return false;
    }
    let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
    let mut more = unsafe { Process32FirstW(handle.as_raw_handle(), &mut entry) };
    while more != 0 {
        let end = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
        let name = String::from_utf16_lossy(&entry.szExeFile[..end]).to_ascii_lowercase();
        if PROCESS_NAMES.contains(&name.as_str()) {
            return true;
        }
        more = unsafe { Process32NextW(handle.as_raw_handle(), &mut entry) };
    }
    false
}

#[cfg(not(windows))]
fn accelerator_running() -> bool {
    false
}

/// A short TCP probe that succeeds when Roblox is directly reachable.
fn roblox_reachable() -> bool {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let reachable = ("www.roblox.com", 443)
            .to_socket_addrs()
            .map(|addrs| addrs.take(4).any(|addr| TcpStream::connect_timeout(&addr, Duration::from_secs(2)).is_ok()))
            .unwrap_or(false);
        let _ = tx.send(reachable);
    });
    rx.recv_timeout(Duration::from_secs(4)).unwrap_or(false)
}

fn detect() -> (bool, &'static str) {
    if proxy_enabled() {
        return (true, "proxy");
    }
    if accelerator_running() {
        return (true, "accelerator");
    }
    if roblox_reachable() {
        return (true, "reachable");
    }
    (false, "none")
}

/// Whether an accelerator or proxy is enabled and reachable.
#[tauri::command]
pub(crate) fn accelerator_status(app: AppHandle) -> AcceleratorStatus {
    let enabled = read_config(&app)
        .ok()
        .map(|config| config["integrations"]["boosterCheck"].as_bool().unwrap_or(false))
        .unwrap_or(false);
    if !enabled {
        return AcceleratorStatus { enabled: false, ok: true, reason: "disabled".into() };
    }
    let (ok, reason) = detect();
    AcceleratorStatus { enabled: true, ok, reason: reason.into() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn process_list_is_lowercase_and_has_no_duplicates() {
        let mut names: Vec<&str> = PROCESS_NAMES.to_vec();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), PROCESS_NAMES.len());
        for name in PROCESS_NAMES {
            assert_eq!(*name, name.to_ascii_lowercase());
        }
    }
}
