//! Keep the original NSIS registration, and change only the roblox:// values
//! we own. Roll back individual values: registry transactions (KTM) are not
//! available on every Windows profile.
use std::{
    io,
    path::{Path, PathBuf},
};
use winreg::{types::ToRegValue, RegKey, RegValue};

const PRODUCT: &str = r"Software\vstarstrap\VStarstrap";
const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\VStarstrap";
const PROTOCOL: &str = r"Software\Classes\roblox";
const COMMAND: &str = r"Software\Classes\roblox\shell\open\command";
const PREVIOUS: &str = "PreviousRobloxCommand";
const ADDED_MARKER: &str = "CreatedUrlMarker";

fn optional<T>(result: io::Result<T>) -> io::Result<Option<T>> {
    match result {
        Ok(v) => Ok(Some(v)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

pub(super) fn installed_path(root: &RegKey) -> Result<Option<PathBuf>, String> {
    let Some(key) = optional(root.open_subkey(UNINSTALL)).map_err(crate::io_error)? else {
        return Ok(None);
    };
    // A third-party value may keep an otherwise uninstalled ARP key alive.
    let Some(dir) =
        optional(key.get_value::<String, _>("InstallLocation")).map_err(crate::io_error)?
    else {
        if optional(key.get_raw_value("UninstallString"))
            .map_err(crate::io_error)?
            .is_none()
        {
            return Ok(None);
        }
        return Err("安装记录缺少路径，未改动任何文件".into());
    };
    let dir = PathBuf::from(dir.trim_matches('"'));
    let value = |name| key.get_value::<String, _>(name).unwrap_or_default();
    if value("DisplayName") != "VStarstrap."
        || !value("MainBinaryName").eq_ignore_ascii_case("vstarstrap.exe")
        || !value("UninstallString")
            .eq_ignore_ascii_case(&format!(r#""{}""#, dir.join("uninstall.exe").display()))
    {
        return Err("已有的安装记录与 VStarstrap 不匹配，未改动任何文件".into());
    }
    super::engine::check_directory(&dir)?;
    Ok(Some(dir))
}

pub(super) fn installed_version(root: &RegKey) -> Result<String, String> {
    root.open_subkey(UNINSTALL)
        .and_then(|key| key.get_value("DisplayVersion"))
        .map_err(crate::io_error)
}

pub(super) fn protocol(root: &RegKey) -> io::Result<Option<String>> {
    optional(root.open_subkey(COMMAND).and_then(|key| key.get_value("")))
}

pub(super) fn command(dir: &Path) -> String {
    format!(
        r#""{}" --roblox-url "%1""#,
        dir.join("vstarstrap.exe").display()
    )
}

const APP_VALUES: &[&str] = &[
    "DisplayName",
    "DisplayVersion",
    "Publisher",
    "MainBinaryName",
    "DisplayIcon",
    "InstallLocation",
    "UninstallString",
    "QuietUninstallString",
    "EstimatedSize",
    "NoModify",
    "NoRepair",
];

struct Undo {
    key: &'static str,
    name: &'static str,
    old: Option<RegValue<'static>>,
}

pub(super) struct Changes<'a> {
    root: &'a RegKey,
    undo: Vec<Undo>,
    created: Vec<&'static str>,
    clean_association: bool,
    remove_app: bool,
}

impl<'a> Changes<'a> {
    pub fn new(root: &'a RegKey) -> Self {
        Self {
            root,
            undo: Vec::new(),
            created: Vec::new(),
            clean_association: false,
            remove_app: false,
        }
    }

    fn read(&self, key: &str, name: &str) -> io::Result<Option<RegValue<'static>>> {
        optional(
            self.root
                .open_subkey(key)
                .and_then(|k| k.get_raw_value(name)),
        )
    }

    fn writable_key(&mut self, key: &'static str) -> io::Result<RegKey> {
        if let Some(target) = optional(
            self.root
                .open_subkey_with_flags(key, winreg::enums::KEY_SET_VALUE),
        )? {
            return Ok(target);
        }
        // RegCreateKeyEx reports only the last component. Journal new parents
        // too, so a failed registration cannot leave an empty roblox\shell\open.
        if let Some((parent, _)) = key.rsplit_once('\\') {
            if optional(self.root.open_subkey(parent))?.is_none() {
                self.writable_key(parent)?;
            }
        }
        let (target, created) = self.root.create_subkey(key)?;
        if created == winreg::enums::REG_CREATED_NEW_KEY {
            self.created.push(key);
        }
        Ok(target)
    }

    fn write(
        &mut self,
        key: &'static str,
        name: &'static str,
        value: Option<RegValue<'_>>,
    ) -> io::Result<()> {
        let old = self.read(key, name)?;
        if old == value {
            return Ok(());
        }
        let target = self.writable_key(key)?;
        if let Some(v) = value {
            target.set_raw_value(name, &v)?;
        } else {
            target.delete_value(name)?;
        }
        self.undo.push(Undo { key, name, old });
        Ok(())
    }

    fn set(
        &mut self,
        key: &'static str,
        name: &'static str,
        value: impl ToRegValue,
    ) -> io::Result<()> {
        self.write(key, name, Some(value.to_reg_value()))
    }

    fn associate(&mut self, dir: &Path, register: bool, restore: bool) -> io::Result<()> {
        let ours = command(dir);
        let owned = protocol(self.root)?.as_deref() == Some(&ours);
        if register == owned {
            return Ok(());
        }
        if register {
            self.write(PRODUCT, PREVIOUS, self.read(COMMAND, "")?)?;
            let marker = self.read(PROTOCOL, "URL Protocol")?.is_none();
            if marker {
                self.set(PROTOCOL, "URL Protocol", "")?;
            }
            self.set(PRODUCT, ADDED_MARKER, u32::from(marker))?;
            self.set(COMMAND, "", ours)?;
        } else {
            let old = self.read(PRODUCT, PREVIOUS)?.filter(|_| restore);
            self.write(COMMAND, "", old)?;
            if self.read(PRODUCT, ADDED_MARKER)? == Some(1u32.to_reg_value())
                && self.read(PROTOCOL, "URL Protocol")? == Some("".to_reg_value())
            {
                self.write(PROTOCOL, "URL Protocol", None)?;
            }
            self.write(PRODUCT, PREVIOUS, None)?;
            self.write(PRODUCT, ADDED_MARKER, None)?;
            self.clean_association = true;
        }
        Ok(())
    }

    pub fn install(
        &mut self,
        dir: &Path,
        version: &str,
        size: u32,
        register: bool,
    ) -> io::Result<()> {
        self.set(PRODUCT, "", dir.as_os_str())?;
        self.associate(dir, register, true)?;
        let uninstall = format!(r#""{}""#, dir.join("uninstall.exe").display());
        self.set(UNINSTALL, "DisplayName", "VStarstrap.")?;
        self.set(UNINSTALL, "DisplayVersion", version)?;
        self.set(UNINSTALL, "Publisher", "VStarstrap")?;
        self.set(UNINSTALL, "MainBinaryName", "vstarstrap.exe")?;
        self.set(
            UNINSTALL,
            "DisplayIcon",
            format!(r#""{}""#, dir.join("vstarstrap.exe").display()),
        )?;
        self.set(
            UNINSTALL,
            "InstallLocation",
            format!(r#""{}""#, dir.display()),
        )?;
        self.set(UNINSTALL, "UninstallString", uninstall.as_str())?;
        self.set(UNINSTALL, "QuietUninstallString", format!("{uninstall} /S"))?;
        self.set(UNINSTALL, "EstimatedSize", size)?;
        self.set(UNINSTALL, "NoModify", 1u32)?;
        self.set(UNINSTALL, "NoRepair", 1u32)
    }

    pub fn uninstall(&mut self, dir: &Path, restore: bool) -> io::Result<()> {
        self.associate(dir, false, restore)?;
        for name in ["", PREVIOUS, ADDED_MARKER] {
            self.write(PRODUCT, name, None)?;
        }
        for name in APP_VALUES {
            self.write(UNINSTALL, name, None)?;
        }
        self.remove_app = true;
        Ok(())
    }

    fn remove_empty(&self, path: &str) {
        if self
            .root
            .open_subkey(path)
            .and_then(|k| k.query_info())
            .is_ok_and(|info| info.values == 0 && info.sub_keys == 0)
        {
            let _ = self.root.delete_subkey(path);
        }
    }
    pub fn commit(mut self) {
        self.undo.clear();
        self.created.clear();
        if self.remove_app {
            self.remove_empty(PRODUCT);
            self.remove_empty(UNINSTALL);
        }
        if self.clean_association {
            for path in [
                COMMAND,
                r"Software\Classes\roblox\shell\open",
                r"Software\Classes\roblox\shell",
                PROTOCOL,
            ] {
                self.remove_empty(path);
            }
        }
    }
}

impl Drop for Changes<'_> {
    fn drop(&mut self) {
        for undo in self.undo.iter().rev() {
            if let Ok(key) = self
                .root
                .open_subkey_with_flags(undo.key, winreg::enums::KEY_SET_VALUE)
            {
                if let Some(value) = &undo.old {
                    let _ = key.set_raw_value(undo.name, value);
                } else {
                    let _ = key.delete_value(undo.name);
                }
            }
        }
        for path in self.created.iter().rev() {
            self.remove_empty(path);
        }
    }
}
