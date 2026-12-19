//! Reversible staging for files and links. Installation is per-user and never
//! recursively deletes a user-selected folder, including on rollback.
use super::{registry, shell::Apartment, Job, Progress, Request, Setup};
use crate::{guard_path, io_error};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Component, Path, PathBuf, Prefix},
};
use tempfile::TempDir;
use winreg::RegKey;

const PROGRAM: &str = "vstarstrap.exe";
const FFMPEG: &str = "ffmpeg.exe";
const UNINSTALLER: &str = "uninstall.exe";
const LICENSE: &str = r"licenses\rb-linker-rs.txt";
const FFMPEG_LICENSE: &str = r"licenses\ffmpeg.txt";
const LOADER: &str = "WebView2Loader.dll";

pub(super) fn check_directory(dir: &Path) -> Result<(), String> {
    let mut parts = dir.components();
    let local =
        matches!(parts.next(), Some(Component::Prefix(p)) if matches!(p.kind(),Prefix::Disk(_)));
    let text = dir.to_str().ok_or("目录名称无效")?;
    let tail = text.get(3..).unwrap_or("").trim_end_matches(['\\', '/']);
    if !local
        || parts.next() != Some(Component::RootDir)
        || tail.is_empty()
        || text.encode_utf16().count() > 220
        || tail.split(['\\', '/']).any(|s| {
            s.is_empty()
                || s.contains(['<', '>', '"', '|', '?', '*'])
                || s.chars().any(char::is_control)
                || !crate::normal_path(Path::new(s))
        })
    {
        return Err(r"请选择本地磁盘上的独立目录，例如 D:\Games\VStarstrap".into());
    }
    guard_path(dir)
}

fn destination(path: &Path, local: &Path) -> Result<PathBuf, String> {
    let mut dir = path.to_owned();
    if let Ok(tail) = path.strip_prefix("%LocalAppData%") {
        dir = local.join(tail);
    }
    check_directory(&dir)?;
    // Use a stable, native path for the uninstall command and Shell links.
    Ok(dir.components().collect())
}

struct Edit {
    path: PathBuf,
    staging: TempDir,
    replaced: bool,
    added: bool,
}
#[derive(Default)]
struct Changes {
    edits: Vec<Edit>,
    created: Vec<PathBuf>,
    committed: bool,
}

impl Changes {
    fn ensure_dir(&mut self, dir: &Path) -> Result<(), String> {
        guard_path(dir)?;
        if dir.is_dir() {
            return Ok(());
        }
        self.ensure_dir(dir.parent().ok_or("找不到指定的磁盘")?)?;
        fs::create_dir(dir).map_err(|e| format!("无法创建 {}：{e}", dir.display()))?;
        self.created.push(dir.to_owned());
        Ok(())
    }

    // Stage on the target volume so the swap and undo are renames, not copies.
    fn change(
        &mut self,
        path: &Path,
        create: Option<&dyn Fn(&Path) -> Result<(), String>>,
    ) -> Result<(), String> {
        guard_path(path)?;
        let existing = path.try_exists().map_err(io_error)?;
        if existing && !path.is_file() {
            return Err(format!("不是普通文件：{}", path.display()));
        }
        if !existing && create.is_none() {
            return Ok(());
        }
        let parent = path.parent().ok_or("无效的目标文件")?;
        self.ensure_dir(parent)?;
        let staging = tempfile::Builder::new()
            .prefix(".vstarstrap-")
            .tempdir_in(parent)
            .map_err(io_error)?;
        let pending = staging.path().join(path.file_name().unwrap());
        if let Some(write) = create {
            write(&pending)?;
        }
        if existing {
            fs::rename(path, staging.path().join("previous"))
                .map_err(|e| format!("无法替换 {}，请关闭使用此文件的程序：{e}", path.display()))?;
        }
        self.edits.push(Edit {
            path: path.to_owned(),
            staging,
            replaced: existing,
            added: false,
        });
        if create.is_some() {
            fs::rename(pending, path).map_err(io_error)?;
            self.edits.last_mut().unwrap().added = true;
        }
        Ok(())
    }

    fn shortcut(
        &mut self,
        com: &Apartment,
        link: &Path,
        exe: &Path,
        wanted: bool,
    ) -> Result<(), String> {
        guard_path(link)?;
        if link.try_exists().map_err(io_error)? && !com.targets(link, exe).unwrap_or(false) {
            if wanted {
                return Err(format!(
                    "已有同名快捷方式指向其他程序，请取消勾选或移走 {}",
                    link.display()
                ));
            }
            return Ok(());
        }
        if wanted {
            self.change(
                link,
                Some(&|file| {
                    com.create(file, exe)
                        .map_err(|e| format!("创建快捷方式失败：{e}"))
                }),
            )
        } else {
            self.change(link, None)
        }
    }
}

impl Drop for Changes {
    fn drop(&mut self) {
        if self.committed {
            return;
        }
        for edit in self.edits.drain(..).rev() {
            if edit.added {
                let _ = fs::remove_file(&edit.path);
            }
            if edit.replaced
                && fs::rename(edit.staging.path().join("previous"), &edit.path).is_err()
            {
                // Keep the backup even if another process blocked the rollback.
                let _ = edit.staging.keep();
            }
        }
        for dir in self.created.iter().rev() {
            let _ = fs::remove_dir(dir);
        }
    }
}

impl Setup {
    pub(super) fn apply(
        &self,
        root: &RegKey,
        request: Request,
        job: &Job,
        send: impl Fn(Progress),
    ) -> Result<PathBuf, String> {
        let report = |percent, step_index| {
            send(Progress {
                percent,
                step_index,
                cancellable: true,
            });
            job.check(false)
        };
        report(0, 0)?;
        let dir = match &request {
            Request::Install { options } => {
                let dir = destination(&options.install_path, &self.paths.local)?;
                if let Some(old) = &self.original {
                    if !old
                        .to_string_lossy()
                        .eq_ignore_ascii_case(&dir.to_string_lossy())
                    {
                        return Err(format!(
                            "已安装在 {}。更改目录前请先卸载，并保留配置。",
                            old.display()
                        ));
                    }
                } else if dir.try_exists().map_err(io_error)?
                    && fs::read_dir(&dir).map_err(io_error)?.next().is_some()
                {
                    return Err("首次安装请选择空文件夹，或在所选路径末尾添加 \\VStarstrap".into());
                }
                dir
            }
            Request::Uninstall { .. } => self.original.clone().ok_or("未找到已安装的 VStarstrap")?,
        };
        check_directory(&dir)?;
        let exe = dir.join(PROGRAM);
        let com = Apartment::enter()?;
        let mut files = Changes::default();
        let mut registry = registry::Changes::new(root);
        let mut payload = vec![PROGRAM, FFMPEG, UNINSTALLER, LICENSE, FFMPEG_LICENSE];
        if cfg!(target_env = "gnu") {
            payload.push(LOADER);
        }
        let uninstall = matches!(request, Request::Uninstall { .. });
        match request {
            Request::Install { options } => {
                let mut staged = Vec::with_capacity(payload.len());
                let mut size = 0u64;
                for name in payload {
                    let src = if name == PROGRAM {
                        self.source.clone()
                    } else {
                        self.source.with_file_name(name)
                    };
                    guard_path(&src)?;
                    let len = src
                        .metadata()
                        .map_err(|_| format!("安装包缺少 {name}，请重新下载完整安装包"))?
                        .len();
                    if len == 0 {
                        return Err(format!("安装包中的 {name} 为空"));
                    }
                    size += len;
                    staged.push((name, src, len));
                }
                let mut copied_total = 0u64;
                for (name, src, len) in staged {
                    let base = copied_total;
                    files.change(
                        &dir.join(name),
                        Some(&|pending| {
                            let mut input = File::open(&src).map_err(io_error)?;
                            let mut output = File::create_new(pending).map_err(io_error)?;
                            let mut buf = vec![0u8; 512 * 1024];
                            let mut copied = 0u64;
                            while copied < len {
                                job.check(false)?;
                                let n = input.read(&mut buf).map_err(io_error)?;
                                if n == 0 {
                                    return Err(format!("安装文件不完整：{name}"));
                                }
                                output.write_all(&buf[..n]).map_err(io_error)?;
                                copied += n as u64;
                                report(5 + ((base + copied) * 70 / size) as u8, 1)?;
                            }
                            output.sync_all().map_err(io_error)
                        }),
                    )?;
                    copied_total += len;
                }
                report(80, 2)?;
                files.shortcut(&com, &self.paths.desktop, &exe, options.desktop_shortcut)?;
                files.shortcut(&com, &self.paths.menu, &exe, options.start_menu_shortcut)?;
                report(92, 2)?;
                registry
                    .install(
                        &dir,
                        &self.version,
                        size.div_ceil(1024) as u32,
                        options.register_protocol,
                    )
                    .map_err(|e| format!("无法登记 VStarstrap：{e}"))?;
            }
            Request::Uninstall { uninstall_options } => {
                report(15, 1)?;
                files.shortcut(&com, &self.paths.desktop, &exe, false)?;
                files.shortcut(&com, &self.paths.menu, &exe, false)?;
                registry
                    .uninstall(&dir, uninstall_options.restore_protocol)
                    .map_err(|e| format!("无法移除安装记录：{e}"))?;
                for (n, name) in payload.iter().enumerate() {
                    report(45 + (n * 45 / payload.len()) as u8, 2)?;
                    files.change(&dir.join(name), None)?;
                }
                if !uninstall_options.keep_config {
                    for path in [
                        self.paths.config.join("config.json"),
                        self.paths.config.join("overlay-layout.json"),
                        self.paths.data.join("rb-linker/settings.dat"),
                        self.paths.data.join("rb-linker/bilibili.dat"),
                    ] {
                        files.change(&path, None)?;
                    }
                }
            }
        }
        job.check(true)?;
        send(Progress {
            percent: 98,
            step_index: 2,
            cancellable: false,
        });
        registry.commit();
        files.committed = true;
        drop(files);
        if uninstall {
            let _ = fs::remove_dir(dir.join("licenses"));
            let _ = fs::remove_dir(&dir);
        }
        Ok(dir)
    }
}
