//! Exercises real .lnk files and reversible registry writes, but only under a
//! unique temporary directory and an otherwise empty HKCU test key.
use super::*;
use std::{cell::RefCell, fs};
use winreg::{enums::REG_CREATED_NEW_KEY, RegKey};

const COMMAND: &str = r"Software\Classes\roblox\shell\open\command";
const ORIGINAL: &str = r#""C:\Other Launcher\app.exe" "%1""#;

struct Fixture {
    setup: Setup,
    root: RegKey,
    key: String,
    _temp: tempfile::TempDir,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        assert!(self.key.starts_with(r"Software\VStarstrapTest-"));
        let _ = HKCU.delete_subkey_all(&self.key);
    }
}

impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path();
        let key = format!(
            r"Software\VStarstrapTest-{}-{}",
            std::process::id(),
            base.file_name().unwrap().to_string_lossy()
        );
        let (root, disposition) = HKCU.create_subkey(&key).unwrap();
        assert_eq!(disposition, REG_CREATED_NEW_KEY);
        let paths = shell::Paths {
            local: base.join("local"),
            config: base.join("roaming"),
            data: base.join("data"),
            desktop: base.join("desktop/VStarstrap.lnk"),
            menu: base.join("start/VStarstrap.lnk"),
        };
        let source = base.join("VStarstrapInstaller.exe");
        fs::create_dir_all(base.join("licenses")).unwrap();
        for name in [
            "VStarstrapInstaller.exe",
            "ffmpeg.exe",
            "WebView2Loader.dll",
            "uninstall.exe",
            "licenses/rb-linker-rs.txt",
            "licenses/ffmpeg.txt",
        ] {
            fs::write(base.join(name), name).unwrap();
        }
        let mut options = paths.options(None, &root).unwrap();
        options.install_path = base.join("游戏 目录").join("VStarstrap");
        let setup = Setup {
            source,
            paths,
            original: None,
            defaults: Defaults {
                options,
                installed: false,
                uninstall_only: false,
                version: "0.1.0".into(),
            },
            version: "0.1.0".into(),
        };
        Self {
            setup,
            root,
            key,
            _temp: temp,
        }
    }
    fn dir(&self) -> &Path {
        &self.setup.defaults.options.install_path
    }
    fn install(&self) -> Request {
        Request::Install {
            options: self.setup.defaults.options.clone(),
        }
    }
    fn remove(&self, keep: bool) -> Request {
        Request::Uninstall {
            uninstall_options: Removal {
                keep_config: keep,
                restore_protocol: true,
            },
        }
    }
    fn run(&mut self, request: Request, cancel_at: Option<u8>) -> Result<PathBuf, String> {
        let job = Job::default();
        job.begin()?;
        let events = RefCell::new(Vec::new());
        let result = self.setup.apply(&self.root, request, &job, |p| {
            events.borrow_mut().push(p.percent);
            if Some(p.percent) == cancel_at {
                assert!(job.cancel());
            }
        });
        assert!(events.borrow().is_sorted());
        if result.is_ok() {
            assert!(!job.cancel());
            assert_eq!(events.borrow().last(), Some(&98));
        }
        self.setup.original = registry::installed_path(&self.root).unwrap();
        result
    }
}

#[test]
fn install_repair_and_uninstall_restore_original_handler_and_preserve_user_files() {
    let mut f = Fixture::new();
    f.root
        .create_subkey(COMMAND)
        .unwrap()
        .0
        .set_value("", &ORIGINAL)
        .unwrap();
    assert!(
        !f.setup
            .paths
            .options(None, &f.root)
            .unwrap()
            .register_protocol
    );
    let dir = f.run(f.install(), None).unwrap();
    assert_eq!(dir, f.dir());
    assert_eq!(f.setup.original.as_deref(), Some(f.dir()));
    assert_eq!(
        registry::protocol(&f.root).unwrap(),
        Some(registry::command(&dir))
    );
    assert_eq!(
        fs::read(dir.join("vstarstrap.exe")).unwrap(),
        b"VStarstrapInstaller.exe"
    );
    assert!(dir.join("ffmpeg.exe").is_file());
    assert!(dir.join("licenses/rb-linker-rs.txt").is_file());
    assert!(dir.join("licenses/ffmpeg.txt").is_file());
    assert!(f.setup.paths.desktop.is_file() && f.setup.paths.menu.is_file());
    fs::write(dir.join("notes.txt"), "mine").unwrap();
    fs::create_dir_all(&f.setup.paths.config).unwrap();
    let config = f.setup.paths.config.join("config.json");
    fs::write(&config, "my config").unwrap();
    f.setup.defaults.options.desktop_shortcut = false;
    f.run(f.install(), None).unwrap();
    assert!(!f.setup.paths.desktop.exists());
    f.run(f.remove(true), None).unwrap();
    assert!(f.setup.original.is_none());
    assert_eq!(
        registry::protocol(&f.root).unwrap().as_deref(),
        Some(ORIGINAL)
    );
    assert!(!f.setup.paths.menu.exists());
    assert!(!dir.join("vstarstrap.exe").exists());
    assert!(!dir.join("ffmpeg.exe").exists());
    assert!(!dir.join("uninstall.exe").exists());
    assert_eq!(fs::read(config).unwrap(), b"my config");
    assert_eq!(fs::read(dir.join("notes.txt")).unwrap(), b"mine");
}

#[test]
fn wizard_payloads_round_trip_with_the_desktop_bridge() {
    let mut f = Fixture::new();
    let options = serde_json::to_value(&f.setup.defaults).unwrap();
    assert_eq!(options["uninstallOnly"], false);
    let mut payload = serde_json::json!({
        "mode": "install",
        "options": options["options"],
        "uninstallOptions": { "keepConfig": true, "restoreProtocol": true }
    });
    payload["options"]["desktopShortcut"] = false.into();
    payload["options"]["registerProtocol"] = false.into();
    let dir = f
        .run(serde_json::from_value(payload.clone()).unwrap(), None)
        .unwrap();
    assert!(!f.setup.paths.desktop.exists() && f.setup.paths.menu.is_file());
    assert!(registry::protocol(&f.root).unwrap().is_none());
    payload["mode"] = "uninstall".into();
    f.run(serde_json::from_value(payload).unwrap(), None)
        .unwrap();
    assert!(!dir.exists());
}

#[test]
fn abandoned_registration_restores_existing_keys_and_leaves_no_protocol_stub() {
    let f = Fixture::new();
    let product = r"Software\vstarstrap\VStarstrap";
    let key = f.root.create_subkey(product).unwrap().0;
    key.set_value("", &"existing").unwrap();
    {
        let mut changes = registry::Changes::new(&f.root);
        changes.install(f.dir(), "1.0.0", 10, true).unwrap();
        assert!(registry::protocol(&f.root).unwrap().is_some());
        // Drop without commit, just like a failure after registering the protocol.
    }
    assert_eq!(key.get_value::<String, _>("").unwrap(), "existing");
    assert!(registry::installed_path(&f.root).unwrap().is_none());
    assert!(f.root.open_subkey(r"Software\Classes\roblox").is_err());
}

#[test]
fn cancellation_rolls_back_files_shortcuts_and_registry() {
    let mut f = Fixture::new();
    for step in [75, 92] {
        assert_eq!(f.run(f.install(), Some(step)).unwrap_err(), "操作已取消");
        assert!(!f.dir().exists() && !f.setup.paths.desktop.exists());
        assert!(f.setup.original.is_none());
        assert!(registry::protocol(&f.root).unwrap().is_none());
    }
    let dir = f.run(f.install(), None).unwrap();
    let uninstall_cancel = 45 + (45 / if cfg!(target_env = "gnu") { 6 } else { 5 }) as u8;
    assert_eq!(f.run(f.remove(true), Some(uninstall_cancel)).unwrap_err(), "操作已取消");
    assert_eq!(f.setup.original.as_ref(), Some(&dir));
    assert!(f.setup.paths.desktop.exists() && dir.join("vstarstrap.exe").exists());
    assert_eq!(
        registry::protocol(&f.root).unwrap(),
        Some(registry::command(&dir))
    );
    f.run(f.remove(true), None).unwrap();
    assert!(!dir.exists());
    assert!(registry::protocol(&f.root).unwrap().is_none());
}

#[test]
fn explicit_config_cleanup_keeps_foreign_shortcuts_and_new_protocol_owner() {
    let mut f = Fixture::new();
    f.run(f.install(), None).unwrap();
    f.root
        .create_subkey(COMMAND)
        .unwrap()
        .0
        .set_value("", &ORIGINAL)
        .unwrap();
    fs::write(&f.setup.paths.desktop, "someone else's link").unwrap();
    fs::create_dir_all(&f.setup.paths.config).unwrap();
    fs::write(f.setup.paths.config.join("config.json"), "settings").unwrap();
    fs::write(f.setup.paths.config.join("overlay-layout.json"), "layout").unwrap();
    fs::write(f.setup.paths.config.join("personal.txt"), "mine").unwrap();
    let linker = f.setup.paths.data.join("rb-linker");
    fs::create_dir_all(&linker).unwrap();
    fs::write(linker.join("bilibili.dat"), "test").unwrap();
    fs::write(linker.join("settings.dat"), "test").unwrap();
    fs::write(linker.join("other.dat"), "mine").unwrap();
    f.run(f.remove(false), None).unwrap();
    assert!(!f.setup.paths.config.join("config.json").exists());
    assert!(!f.setup.paths.config.join("overlay-layout.json").exists());
    assert!(!linker.join("bilibili.dat").exists() && !linker.join("settings.dat").exists());
    assert!(linker.join("other.dat").is_file());
    assert!(f.setup.paths.config.join("personal.txt").is_file());
    assert_eq!(
        registry::protocol(&f.root).unwrap().as_deref(),
        Some(ORIGINAL)
    );
    assert_eq!(
        fs::read(&f.setup.paths.desktop).unwrap(),
        b"someone else's link"
    );
}

#[test]
fn unsafe_paths_and_incomplete_payloads_do_not_modify_existing_files() {
    for path in [
        r"C:\",
        r"relative",
        r"\\host\share\test",
        r"C:\a\..\two",
        r"C:\aux",
        r"C:\x:stream",
        r"\\?\D:\a",
        r"C:\dir.\x",
    ] {
        assert!(engine::check_directory(Path::new(path)).is_err(), "{path}");
    }
    let mut f = Fixture::new();
    assert!(f.run(f.remove(false), None).is_err());
    fs::create_dir_all(f.dir()).unwrap();
    let note = f.dir().join("user.txt");
    fs::write(&note, "mine").unwrap();
    assert!(f.run(f.install(), None).is_err());
    assert_eq!(fs::read(&note).unwrap(), b"mine");
    fs::remove_file(note).unwrap();
    let dir = f.run(f.install(), None).unwrap();
    fs::write(&f.setup.source, "new version").unwrap();
    fs::remove_file(f.setup.source.with_file_name("uninstall.exe")).unwrap();
    assert!(f.run(f.install(), None).is_err());
    assert_eq!(
        fs::read(dir.join("vstarstrap.exe")).unwrap(),
        b"VStarstrapInstaller.exe"
    );
}
