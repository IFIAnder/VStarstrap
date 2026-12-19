//! Positions are percentages of each window's available travel in the Player
//! client, not absolute screen coordinates. A layout belongs to the drawer:
//! saving unrelated preferences in the launcher cannot overwrite it.
use super::*;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Position {
    pub x: u8,
    pub y: u8,
}

impl Position {
    pub fn offset(self, horizontal: i32, vertical: i32) -> (i32, i32) {
        let axis = |span: i32, percent: u8| (span.max(0) * i32::from(percent) + 50) / 100;
        (axis(horizontal, self.x), axis(vertical, self.y))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Layout {
    pub(super) island: Position,
    pub(super) hud: Position,
    pub(super) menu: Position,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            island: Position { x: 50, y: 0 },
            hud: Position { x: 100, y: 0 },
            menu: Position { x: 100, y: 50 },
        }
    }
}

impl Layout {
    fn validate(self) -> Result<Self, String> {
        if [self.island, self.hud, self.menu]
            .iter()
            .any(|p| p.x > 100 || p.y > 100)
        {
            return Err("叠加层位置超出游戏窗口范围".into());
        }
        Ok(self)
    }
}

fn path(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app
        .path()
        .app_config_dir()
        .map_err(|e| e.to_string())?
        .join("overlay-layout.json"))
}

fn load(path: &Path) -> Result<Layout, String> {
    crate::guard_path(path)?;
    match std::fs::read(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Layout::default()),
        result => serde_json::from_slice::<Layout>(&result.map_err(crate::io_error)?)
            .map_err(|_| "叠加层位置配置无效")?
            .validate(),
    }
}

pub(super) fn restore(app: &AppHandle) {
    match path(app).and_then(|path| load(&path)) {
        Ok(layout) => *lock(&app.state::<Overlay>().layout) = layout,
        Err(error) => eprintln!("VStarStrap: {error}，本次使用默认位置"),
    }
}

fn persist(path: &Path, current: &Mutex<Layout>, next: Layout) -> Result<(), String> {
    let next = next.validate()?;
    let mut current = lock(current);
    crate::write_json_atomic(path, &json!(next))?;
    *current = next;
    Ok(())
}

#[tauri::command]
pub(crate) async fn save_overlay_layout(
    window: WebviewWindow,
    layout: Layout,
) -> Result<(), String> {
    #[cfg(windows)]
    {
        native::menu_target(&window)?;
        let app = window.app_handle();
        persist(&path(app)?, &app.state::<Overlay>().layout, layout)?;
        native::notify(app, native::LAYOUT);
        Ok(())
    }
    #[cfg(not(windows))]
    Err("仅支持 Windows".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_is_atomic_and_independent_from_launcher_settings() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("overlay-layout.json");
        let other = dir.path().join("config.json");
        std::fs::write(&other, "unchanged").unwrap();
        let state = Mutex::new(load(&path).unwrap());
        assert_eq!(*lock(&state), Layout::default());
        let mut next = Layout {
            island: Position { x: 12, y: 89 },
            hud: Position { x: 50, y: 100 },
            menu: Position { x: 0, y: 25 },
        };
        persist(&path, &state, next).unwrap();
        let saved = load(&path).unwrap();
        assert_eq!(saved, next);
        assert_eq!(*lock(&state), saved);
        next.island.x = 101;
        assert!(persist(&path, &state, next).is_err());
        assert!(persist(dir.path(), &state, Layout::default()).is_err());
        assert_eq!(*lock(&state), saved);
        assert_eq!(load(&path).unwrap(), saved);
        assert_eq!(std::fs::read_to_string(other).unwrap(), "unchanged");
    }

    #[test]
    fn positions_fit_dynamic_width_and_small_game_windows() {
        assert_eq!(Position { x: 50, y: 100 }.offset(601, 412), (301, 412));
        assert_eq!(Position { x: 100, y: 50 }.offset(-100, 0), (0, 0));
        for p in [0, 1, 25, 50, 80, 99, 100] {
            let pos = Position { x: p, y: 100 - p };
            for w in [88, 123, 350, 720] {
                let (x, y) = pos.offset(720 - w, 320 - 40);
                assert!(x >= 0 && x + w <= 720 && y >= 0 && y + 40 <= 320);
            }
        }
    }
}
