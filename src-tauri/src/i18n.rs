//! Native-language strings drawn by Rust (tray menu, window titles, HUD and
//! native message boxes).
//!
//! Web pages translate themselves in `scripts/i18n.js`; this module only covers
//! text that never reaches the DOM.

use std::sync::atomic::{AtomicU8, Ordering};
use tauri::AppHandle;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Language {
    Simplified,
    Traditional,
    English,
}

static CURRENT: AtomicU8 = AtomicU8::new(0);

pub(crate) fn set(language: &str) {
    let value = match language {
        "zh-TW" => 1,
        "en" => 2,
        _ => 0,
    };
    CURRENT.store(value, Ordering::Relaxed);
}

pub(crate) fn current() -> Language {
    match CURRENT.load(Ordering::Relaxed) {
        1 => Language::Traditional,
        2 => Language::English,
        _ => Language::Simplified,
    }
}

/// Reloads the active language from the stored configuration.
pub(crate) fn load(app: &AppHandle) {
    let language = crate::read_config(app)
        .ok()
        .and_then(|config| config["language"].as_str().map(str::to_owned))
        .unwrap_or_default();
    set(&language);
}

/// Picks the text for the active language.
pub(crate) fn pick(simplified: &'static str, traditional: &'static str, english: &'static str) -> &'static str {
    pick_for(current(), simplified, traditional, english)
}

/// Picks the text for an explicit language.
pub(crate) fn pick_for(language: Language, simplified: &'static str, traditional: &'static str, english: &'static str) -> &'static str {
    match language {
        Language::Simplified => simplified,
        Language::Traditional => traditional,
        Language::English => english,
    }
}

/// The Windows display language, used before a config file is available
/// (installer fatal errors, WebView2 startup failures).
pub(crate) fn system() -> Language {
    #[cfg(windows)]
    {
        let id = unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() };
        return match id {
            0x0404 | 0x0C04 | 0x1404 => Language::Traditional,
            0x0804 | 0x1004 => Language::Simplified,
            _ => Language::English,
        };
    }
    #[allow(unreachable_code)]
    Language::Simplified
}
