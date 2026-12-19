//! Cheap local checks for the status badges; Authenticode is still mandatory
//! on the launch path, both for a reused client and for a staged replacement.
use super::{guard_path, io_error, normal_path, Target, Version};
use std::{
    fs,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

const NEEDS_REPAIR: &str = ".vstarstrap-repair";

fn small_file(path: &Path, limit: u64) -> Option<Vec<u8>> {
    if !path.is_file() {
        return None;
    }
    guard_path(path).ok()?;
    let mut bytes = Vec::new();
    fs::File::open(path)
        .ok()?
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() as u64 <= limit && !bytes.is_empty()).then_some(bytes)
}

pub(super) fn current(root: &Path) -> Option<Version> {
    let raw = small_file(&root.join("current.json"), 65536)?;
    let version: Version = serde_json::from_slice(&raw).ok()?;
    version.valid().then_some(version)
}

fn executable(path: &Path) -> bool {
    // Read just the DOS header and PE signature, not a full file hash every second.
    if guard_path(path).is_err()
        || !fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() >= 4096)
    {
        return false;
    }
    let Ok(mut f) = fs::File::open(path) else {
        return false;
    };
    let mut header = [0; 64];
    if f.read_exact(&mut header).is_err() || &header[..2] != b"MZ" {
        return false;
    }
    let offset = u32::from_le_bytes(header[60..64].try_into().unwrap());
    let mut signature = [0; 4];
    f.seek(SeekFrom::Start(offset.into()))
        .and_then(|_| f.read_exact(&mut signature))
        .is_ok()
        && signature == *b"PE\0\0"
}

pub(super) fn complete(dir: &Path, target: Target) -> bool {
    if !executable(&dir.join(target.exe())) || dir.join(NEEDS_REPAIR).exists() {
        return false;
    }
    if matches!(target, Target::Player) {
        let shaders = dir.join("shaders");
        if !executable(&dir.join("RobloxPlayerBeta.dll"))
            || guard_path(&shaders).is_err()
            || !fs::read_dir(&shaders).is_ok_and(|mut entries| {
                entries.any(|entry| {
                    entry.is_ok_and(|file| {
                        file.path()
                            .extension()
                            .is_some_and(|s| s.eq_ignore_ascii_case("pack"))
                            && file
                                .metadata()
                                .is_ok_and(|m| m.is_file() && m.len() > 0 && !super::is_link(&m))
                    })
                })
            })
        {
            return false;
        }
    }
    let Some(xml) = small_file(&dir.join("AppSettings.xml"), 65536) else {
        return false;
    };
    if !std::str::from_utf8(&xml)
        .is_ok_and(|s| s.contains("<Settings>") && s.contains("</Settings>"))
    {
        return false;
    }
    let Some(bytes) = small_file(
        &dir.join("content/fonts/families/BuilderSans.json"),
        1 << 20,
    ) else {
        return false;
    };
    let json = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
    serde_json::from_slice::<serde_json::Value>(json).is_ok_and(|family| {
        family["faces"].as_array().is_some_and(|faces| {
            !faces.is_empty()
                && faces
                    .iter()
                    .all(|f| f["assetId"].as_str().is_some_and(|s| !s.is_empty()))
        })
    })
}

pub(super) fn status(root: &Path, target: Target) -> &'static str {
    let Some(version) = current(root) else {
        return if root.join("current.json").exists() {
            "damaged"
        } else {
            "missing"
        };
    };
    let dir = root.join(version.client_version_upload);
    if !dir.join(target.exe()).is_file() {
        "missing"
    } else if complete(&dir, target) {
        "installed"
    } else {
        "damaged"
    }
}

pub(super) fn mark_damaged(dir: &Path) -> Result<(), String> {
    if dir.is_dir() {
        super::write_bytes(&dir.join(NEEDS_REPAIR), b"1")?;
    }
    Ok(())
}

// Missing files should never go to the signature checker. A failed trust
// check on an existing binary triggers a clean rebuild, not a waiver.
pub(super) fn reusable(
    dir: &Path,
    target: Target,
    verify: impl FnOnce(&Path) -> Result<bool, String>,
) -> Result<bool, String> {
    if !complete(dir, target) {
        return Ok(false);
    }
    if verify(&dir.join(target.exe()))? {
        return Ok(true);
    }
    mark_damaged(dir)?;
    Ok(false)
}

pub(super) fn verify_staged(
    dir: &Path,
    target: Target,
    verify: impl FnOnce(&Path) -> Result<bool, String>,
) -> Result<(), String> {
    if !complete(dir, target) {
        return Err("解压后的 Roblox 客户端缺少必要文件，未替换本地版本".into());
    }
    if !verify(&dir.join(target.exe()))? {
        return Err("重新获取的 Roblox 客户端未通过数字签名校验，已阻止启动。请检查系统时间和 Windows 证书。".into());
    }
    Ok(())
}

// Rename, never merge. A repair of the same version must retire its overlay
// journal too, or the next launch can restore damaged files over a fresh copy.
pub(super) fn publish(staged: &Path, dest: &Path, backup: &Path) -> Result<(), String> {
    guard_path(staged)?;
    guard_path(dest)?;
    guard_path(backup)?;
    let root = dest.parent().ok_or("无效的版本目录")?;
    if staged.parent() != Some(root)
        || !dest
            .file_name()
            .is_some_and(|name| normal_path(Path::new(name)))
    {
        return Err("无效的客户端暂存目录".into());
    }
    if !dest.exists() && !backup.exists() {
        return fs::rename(staged, dest).map_err(io_error);
    }
    // Keep unrecognized files in a separate recovery folder, even on rollback
    // failure. Never let a TempDir destructor own the user's old directory.
    let recovery = tempfile::Builder::new()
        .prefix(".replaced-")
        .tempdir_in(root)
        .map_err(io_error)?
        .keep();
    let old = recovery.join("client");
    let journal = recovery.join("backups");
    let swapped = (|| -> std::io::Result<()> {
        if dest.exists() {
            fs::rename(dest, &old)?;
        }
        if backup.exists() {
            fs::rename(backup, &journal)?;
        }
        fs::rename(staged, dest)
    })();
    if let Err(error) = swapped {
        let mut failed = false;
        if journal.exists() {
            failed |= fs::rename(&journal, backup).is_err();
        }
        if old.exists() {
            failed |= fs::rename(&old, dest).is_err();
        }
        if failed {
            return Err(format!(
                "切换版本失败：{error}。原文件保留在 {}",
                recovery.display()
            ));
        }
        let _ = fs::remove_dir(recovery);
        return Err(format!(
            "无法替换客户端，请关闭所有 Roblox 窗口后重试：{error}"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{deployment::local, Phase};

    const UPLOAD: &str = "version-0123456789abcdef";
    const PLAYER: Target = Target::Player;

    fn pointer(root: &Path) {
        let v = Version {
            client_version_upload: UPLOAD.into(),
            version: "1.2.3".into(),
        };
        fs::write(root.join("current.json"), serde_json::to_vec(&v).unwrap()).unwrap();
    }

    fn populate(dir: &Path, target: Target) {
        let mut pe = [0u8; 4096];
        pe[..2].copy_from_slice(b"MZ");
        pe[60] = 128;
        pe[128..130].copy_from_slice(b"PE");
        fs::create_dir_all(dir.join("content/fonts/families")).unwrap();
        fs::write(dir.join(target.exe()), pe).unwrap();
        fs::write(dir.join("AppSettings.xml"), "<Settings></Settings>").unwrap();
        fs::write(
            dir.join("content/fonts/families/BuilderSans.json"),
            r#"{"faces":[{"assetId":"font"}]}"#,
        )
        .unwrap();
        if matches!(target, Target::Player) {
            fs::write(dir.join("RobloxPlayerBeta.dll"), pe).unwrap();
            fs::create_dir_all(dir.join("shaders")).unwrap();
            fs::write(dir.join("shaders/test.pack"), [1]).unwrap();
        }
    }

    fn no_verify(_: &Path) -> Result<bool, String> {
        panic!("an incomplete or quarantined client must not be sent to Authenticode");
    }

    #[test]
    fn deleting_a_running_launchers_client_invalidates_both_status_and_reuse() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let dir = root.join(UPLOAD);
        assert_eq!(status(root, PLAYER), "missing");
        pointer(root);
        assert_eq!(status(root, PLAYER), "missing");
        fs::create_dir(&dir).unwrap();
        assert!(!reusable(&dir, PLAYER, no_verify).unwrap());
        populate(&dir, PLAYER);
        assert_eq!(status(root, PLAYER), "installed");
        assert!(local(root, PLAYER).is_some());
        assert!(reusable(&dir, PLAYER, |path| Ok(path == dir.join(PLAYER.exe()))).unwrap());
        for name in [
            PLAYER.exe(),
            "RobloxPlayerBeta.dll",
            "AppSettings.xml",
            "content/fonts/families/BuilderSans.json",
            "shaders/test.pack",
        ] {
            fs::remove_file(dir.join(name)).unwrap();
            assert_eq!(
                status(root, PLAYER),
                if name == PLAYER.exe() {
                    "missing"
                } else {
                    "damaged"
                }
            );
            assert!(local(root, PLAYER).is_none());
            assert!(!reusable(&dir, PLAYER, no_verify).unwrap());
            populate(&dir, PLAYER);
        }
        for name in ["AppSettings.xml", "content/fonts/families/BuilderSans.json"] {
            fs::write(dir.join(name), "truncated").unwrap();
            assert_eq!(status(root, PLAYER), "damaged");
            assert!(!reusable(&dir, PLAYER, no_verify).unwrap());
            populate(&dir, PLAYER);
        }
        fs::write(dir.join(PLAYER.exe()), b"MZ").unwrap();
        assert_eq!(status(root, PLAYER), "damaged");
        assert!(!reusable(&dir, PLAYER, no_verify).unwrap());
        fs::rename(&dir, root.join("moved-out")).unwrap();
        assert_eq!(status(root, PLAYER), "missing");
        assert!(!reusable(&dir, PLAYER, no_verify).unwrap());
    }

    #[test]
    fn studio_and_untrusted_pointers_are_checked_independently() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        pointer(root);
        populate(&root.join(UPLOAD), Target::Studio);
        assert_eq!(status(root, Target::Studio), "installed");
        assert_eq!(status(root, PLAYER), "missing");
        fs::write(
            root.join("current.json"),
            r#"{"version":"v","clientVersionUpload":"../x"}"#,
        )
        .unwrap();
        assert!(current(root).is_none());
        assert_eq!(status(root, Target::Studio), "damaged");
    }

    #[test]
    fn untrusted_client_is_rebuilt_without_merging_old_files_or_overlays() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let dir = root.join(UPLOAD);
        pointer(root);
        populate(&dir, PLAYER);
        assert!(reusable(&dir, PLAYER, |_| Err("checker unavailable".into())).is_err());
        assert!(!dir.join(NEEDS_REPAIR).exists());
        assert!(!reusable(&dir, PLAYER, |_| Ok(false)).unwrap());
        assert_eq!(status(root, PLAYER), "damaged");
        assert!(!reusable(&dir, PLAYER, no_verify).unwrap());
        let backup = root.join("journal");
        fs::create_dir(&backup).unwrap();
        fs::write(backup.join("overlays.json"), "old").unwrap();
        fs::write(dir.join("personal.txt"), "keep").unwrap();
        let stage = tempfile::tempdir_in(root).unwrap();
        assert!(verify_staged(stage.path(), PLAYER, no_verify).is_err());
        populate(stage.path(), PLAYER);
        assert!(verify_staged(stage.path(), PLAYER, |_| Ok(false)).is_err());
        assert_eq!(status(root, PLAYER), "damaged");
        verify_staged(stage.path(), PLAYER, |_| Ok(true)).unwrap();
        publish(stage.path(), &dir, &backup).unwrap();
        assert_eq!(status(root, PLAYER), "installed");
        assert!(!backup.exists() && !dir.join("personal.txt").exists());
        let retired = fs::read_dir(root)
            .unwrap()
            .flatten()
            .find(|e| e.file_name().to_string_lossy().starts_with(".replaced-"))
            .unwrap()
            .path();
        assert_eq!(
            fs::read(retired.join("client/personal.txt")).unwrap(),
            b"keep"
        );
        assert_eq!(
            fs::read(retired.join("backups/overlays.json")).unwrap(),
            b"old"
        );
    }

    #[test]
    fn failed_swap_restores_client_and_journal() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let dest = root.join(UPLOAD);
        populate(&dest, PLAYER);
        let backup = root.join("journal");
        fs::create_dir(&backup).unwrap();
        fs::write(backup.join("overlays.json"), "keep").unwrap();
        assert!(publish(&root.join("vanished"), &dest, &backup).is_err());
        assert!(complete(&dest, PLAYER));
        assert_eq!(fs::read(backup.join("overlays.json")).unwrap(), b"keep");
    }

    #[test]
    fn standalone_updates_are_exclusive_and_cancel_only_before_publish() {
        let mut phase = Phase::Idle;
        phase.begin_update().unwrap();
        assert!(phase.begin_update().is_err());
        assert!(phase.begin().is_err());
        assert!(phase.submit().is_err());
        phase.cancel().unwrap();
        assert!(phase.publish_update().is_err());
        assert!(phase.begin().is_err());
        phase = Phase::Idle;
        phase.begin_update().unwrap();
        phase.publish_update().unwrap();
        assert!(phase.cancel().is_err());
        assert!(phase.begin().is_err());
        phase = Phase::Idle;
        phase.begin().unwrap();
        assert!(phase.begin_update().is_err());
    }

    #[test]
    fn update_result_describes_installed_state_not_a_future_launch() {
        use super::super::update_message;
        let old = Version {
            client_version_upload: UPLOAD.into(),
            version: "1".into(),
        };
        let new = Version {
            client_version_upload: "version-0123456789abcdee".into(),
            version: "2".into(),
        };
        for (previous, damaged, rebuilt, expected) in [
            (None, false, true, "已安装"),
            (None, true, true, "已修复"),
            (Some(&old), false, false, "已更新"),
            (Some(&new), false, false, "已是最新"),
            (Some(&new), false, true, "已修复"),
        ] {
            let msg = update_message("LIVE", previous, &new, damaged, rebuilt);
            assert!(msg.contains(expected), "{msg}");
        }
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "downloads a signed Roblox Player into a new test profile; never starts it"]
    fn standalone_update_installs_verifies_and_repairs_in_isolation() {
        use crate::{data_dir, lock, RuntimeState};
        use tauri::Manager;
        let mut context = tauri::generate_context!();
        let temp = tempfile::Builder::new()
            .prefix("com.vstarstrap.updatetest.")
            .tempdir_in(std::env::var_os("LOCALAPPDATA").unwrap())
            .unwrap();
        let name = temp
            .path()
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();
        context.config_mut().identifier = name.clone();
        context.config_mut().app.windows.clear();
        let app = tauri::Builder::default()
            .any_thread()
            .manage(RuntimeState::default())
            .build(context)
            .unwrap();
        let data = data_dir(app.handle()).unwrap();
        assert_eq!(data, temp.path());
        crate::guard_path(&data).unwrap();
        let root = data.join("clients/WindowsPlayer/LIVE");
        let update = || {
            let state = app.state::<RuntimeState>();
            lock(&state.launch).begin_update().unwrap();
            let result = tauri::async_runtime::block_on(super::super::check_update_internal(
                app.handle(),
                "LIVE",
            ))
            .unwrap();
            assert_eq!(*lock(&state.launch), Phase::Publishing);
            *lock(&state.launch) = Phase::Idle;
            assert_eq!(status(&root, PLAYER), "installed");
            assert_eq!(result.latest_version, result.local_version);
            assert!(!result.update_available);
            eprintln!("{}", result.message);
            result.message
        };
        assert!(update().contains("已安装"));
        assert!(update().contains("已是最新"));
        let dir = root.join(current(&root).unwrap().client_version_upload);
        mark_damaged(&dir).unwrap();
        assert!(update().contains("已修复"));
        assert!(crate::activity::running(PLAYER.exe()).unwrap().is_empty());
    }

    #[test]
    fn failed_spawn_can_resume_cancellable_preparation_but_not_after_cancel() {
        let mut phase = Phase::Idle;
        phase.begin().unwrap();
        phase.submit().unwrap();
        assert!(phase.cancel().is_err());
        phase.retry().unwrap();
        phase.cancel().unwrap();
        assert!(phase.submit().is_err());
        assert!(phase.retry().is_err());
        for code in [2, 3, 126, 193, 1114] {
            assert!(crate::repairable_spawn(&std::io::Error::from_raw_os_error(
                code
            )));
        }
        assert!(!crate::repairable_spawn(
            &std::io::Error::from_raw_os_error(5)
        ));
        assert!(!crate::repairable_exit(Some(0)));
        assert!(!crate::repairable_exit(Some(0xc000013au32 as i32)));
        assert!(crate::repairable_exit(Some(0xc0000135u32 as i32)));
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "requires VSTARSTRAP_TEST_CLIENT pointing at an existing official Player directory"]
    fn real_windows_publisher_on_signed_and_corrupted_copies() {
        let verify_publisher = |exe: &Path| super::super::verify_publisher(exe, &|| Ok(()));
        use std::io::Write;
        let source = std::path::PathBuf::from(std::env::var_os("VSTARSTRAP_TEST_CLIENT").unwrap());
        verify_staged(&source, PLAYER, verify_publisher).unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let dir = root.join(UPLOAD);
        pointer(root);
        populate(&dir, PLAYER);
        let exe = dir.join(PLAYER.exe());
        fs::copy(source.join(PLAYER.exe()), &exe).unwrap();
        let dll = "RobloxPlayerBeta.dll";
        fs::copy(source.join(dll), dir.join(dll)).unwrap();
        let mut corrupt = fs::OpenOptions::new().write(true).open(&exe).unwrap();
        corrupt.seek(SeekFrom::Start(8192)).unwrap();
        corrupt.write_all(b"testing the trust check").unwrap();
        drop(corrupt);
        assert!(!reusable(&dir, PLAYER, verify_publisher).unwrap());
        assert_eq!(status(root, PLAYER), "damaged");
        let stage = tempfile::tempdir_in(root).unwrap();
        populate(stage.path(), PLAYER);
        fs::copy(source.join(PLAYER.exe()), stage.path().join(PLAYER.exe())).unwrap();
        assert!(verify_staged(stage.path(), PLAYER, verify_publisher).is_err());
        fs::copy(source.join(dll), stage.path().join(dll)).unwrap();
        verify_staged(stage.path(), PLAYER, verify_publisher).unwrap();
        publish(stage.path(), &dir, &root.join("backup")).unwrap();
        assert_eq!(status(root, PLAYER), "installed");
        assert!(reusable(&dir, PLAYER, verify_publisher).unwrap());
    }
}
