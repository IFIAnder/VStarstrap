//! Per-user shell integration. Never remove another launcher's shortcuts.
use super::{registry, Options};
use std::{
    fs::{self, File, OpenOptions},
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};
use windows::{
    core::{Interface, GUID, HSTRING},
    Win32::{
        System::Com::{
            CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IPersistFile,
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, STGM_READ,
        },
        UI::Shell::{
            FOLDERID_Desktop, FOLDERID_LocalAppData, FOLDERID_Programs, FOLDERID_RoamingAppData,
            IShellLinkW, SHGetKnownFolderPath, ShellLink, KF_FLAG_DEFAULT, SLGP_RAWPATH,
        },
    },
};
use winreg::RegKey;

pub(super) fn notify_associations() {
    use windows::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};
    unsafe {
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
    }
}

pub(super) fn fatal(message: &str) -> ! {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR};
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            HSTRING::from(message).as_ptr(),
            HSTRING::from(crate::i18n::pick_for(crate::i18n::system(), "VStarstrap. 安装程序", "VStarstrap. 安裝程式", "VStarstrap. Installer")).as_ptr(),
            MB_ICONERROR,
        );
    }
    std::process::exit(1)
}

fn folder(id: &GUID) -> Result<PathBuf, String> {
    unsafe {
        let dir = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).map_err(|e| e.to_string())?;
        let path = dir.to_string();
        CoTaskMemFree(Some(dir.0.cast()));
        path.map(PathBuf::from).map_err(|e| e.to_string())
    }
}

pub(super) struct Paths {
    pub local: PathBuf,
    pub config: PathBuf,
    pub data: PathBuf,
    pub desktop: PathBuf,
    pub menu: PathBuf,
}

impl Paths {
    pub fn current(identifier: &str) -> Result<Self, String> {
        let local = folder(&FOLDERID_LocalAppData)?;
        Ok(Self {
            config: folder(&FOLDERID_RoamingAppData)?.join(identifier),
            data: local.join(identifier),
            local,
            desktop: folder(&FOLDERID_Desktop)?.join("VStarstrap.lnk"),
            menu: folder(&FOLDERID_Programs)?.join("VStarstrap.lnk"),
        })
    }

    pub fn acquire_lock(&self) -> Result<File, String> {
        let lock = self
            .local
            .join("com.vstarstrap.installer")
            .join("setup.lock");
        crate::guard_path(&lock)?;
        fs::create_dir_all(lock.parent().unwrap()).map_err(crate::io_error)?;
        OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .share_mode(0)
            .open(lock)
            .map_err(|e| format!("无法锁定安装目录，请检查是否已打开其他安装程序：{e}"))
    }

    pub fn options(&self, original: Option<&Path>, root: &RegKey) -> Result<Options, String> {
        let install_path = original
            .map(Path::to_owned)
            .unwrap_or_else(|| self.local.join("VStarstrap"));
        let protocol = registry::protocol(root).map_err(crate::io_error)?;
        let register_protocol = if original.is_some() {
            protocol.as_deref() == Some(&registry::command(&install_path))
        } else {
            // Don't take over an existing per-user handler on express install.
            protocol.is_none()
        };
        Ok(Options {
            install_path,
            register_protocol,
            desktop_shortcut: original.is_none() || self.desktop.is_file(),
            start_menu_shortcut: original.is_none() || self.menu.is_file(),
        })
    }
}

pub(super) struct Apartment;
impl Apartment {
    pub fn enter() -> Result<Self, String> {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED)
                .ok()
                .map_err(|e| e.to_string())?;
        }
        Ok(Self)
    }
    pub fn targets(&self, file: &Path, exe: &Path) -> windows::core::Result<bool> {
        unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            let storage: IPersistFile = link.cast()?;
            storage.Load(&HSTRING::from(file), STGM_READ)?;
            let mut path = [0u16; 1024];
            link.GetPath(&mut path, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)?;
            let n = path.iter().position(|n| *n == 0).unwrap_or(path.len());
            let target = String::from_utf16_lossy(&path[..n]);
            Ok(same_target(Path::new(&target), exe))
        }
    }
    pub fn create(&self, file: &Path, exe: &Path) -> windows::core::Result<()> {
        unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            link.SetPath(&HSTRING::from(exe))?;
            link.SetWorkingDirectory(&HSTRING::from(exe.parent().unwrap()))?;
            let storage: IPersistFile = link.cast()?;
            storage.Save(&HSTRING::from(file), true)
        }
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

fn normalize_target(path: &Path) -> String {
    if let Ok(canon) = fs::canonicalize(path) {
        return canon.to_string_lossy().to_ascii_lowercase();
    }
    if let (Some(parent), Some(name)) = (path.parent(), path.file_name()) {
        if let Ok(canon_parent) = fs::canonicalize(parent) {
            return canon_parent.join(name).to_string_lossy().to_ascii_lowercase();
        }
    }
    path.to_string_lossy().replace('/', "\\").to_ascii_lowercase()
}

fn same_target(left: &Path, right: &Path) -> bool {
    normalize_target(left) == normalize_target(right)
}
