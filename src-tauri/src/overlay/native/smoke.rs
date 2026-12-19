//! Opt-in desktop tests. Only the test process's blank fixture is targeted. No
//! Player, keyboard injection, launcher settings writes or display capture.
use super::*;
use std::{
    sync::atomic::AtomicUsize,
    thread,
    time::{Duration, Instant},
};
static FIXTURE: AtomicUsize = AtomicUsize::new(0);
pub(super) fn is_fixture(hwnd: HWND) -> bool {
    FIXTURE.load(Ordering::Acquire) == hwnd as usize
}

fn until(label: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while !check() {
        assert!(Instant::now() < deadline, "timeout: {label}");
        thread::sleep(Duration::from_millis(12));
    }
}

#[test]
#[ignore = "uses WGC on a non-activating test window, process loopback and GPU encoding"]
fn auto_replay_without_menu() {
    let mut context = tauri::generate_context!();
    context.config_mut().identifier = "com.vstarstrap.replaytest".into();
    let main = &mut context.config_mut().app.windows[0];
    main.url = tauri::WebviewUrl::External("about:blank".parse().unwrap());
    main.title = "VStarStrap replay test".into();
    main.focus = false;
    main.transparent = false;
    main.center = false;
    main.min_width = None;
    main.min_height = None;
    main.width = 320.;
    main.height = 180.;
    let output = tempfile::tempdir().unwrap();
    let app = tauri::Builder::default()
        .any_thread()
        .manage(Overlay::default())
        .manage(output.path().to_owned())
        .setup(|app| {
            let main = app.get_webview_window("main").unwrap();
            let hwnd = main.hwnd()?.0 as usize;
            FIXTURE.store(hwnd, Ordering::Release);
            let handle = app.handle().clone();
            thread::spawn(move || {
                let state = handle.state::<Overlay>();
                let player = Player {
                    hwnd,
                    pid: std::process::id(),
                };
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    until("visible fixture", || player.valid());
                    let mut prefs = Preferences::default();
                    let recorder = &state.capture;
                    let dir = handle.state::<std::path::PathBuf>();
                    let files = || {
                        std::fs::read_dir(dir.inner())
                            .unwrap()
                            .map(|e| e.unwrap().path())
                            .collect::<Vec<_>>()
                    };
                    // Simulate foreground events without taking focus or registering actual hotkeys.
                    recorder.sync(&handle, Some(player), false, &prefs);
                    assert!(!recorder.status().replay);
                    prefs.enabled = false;
                    recorder.sync(&handle, Some(player), true, &prefs);
                    assert!(!recorder.status().replay);
                    prefs.enabled = true;
                    prefs.auto_replay = false;
                    recorder.sync(&handle, Some(player), true, &prefs);
                    assert!(!recorder.status().replay);
                    prefs.auto_replay = true;
                    recorder.sync(&handle, Some(player), true, &prefs);
                    until("first complete GOP", || recorder.status().seconds > 0);
                    assert!(files().is_empty(), "replay wrote to disk before save");
                    let mut saved = None;
                    for count in 1..=2 {
                        if count == 2 {
                            recorder.sync(&handle, Some(player), false, &prefs);
                            recorder.sync(&handle, Some(player), true, &prefs);
                            thread::sleep(Duration::from_secs(30));
                            assert!((28..=30).contains(&recorder.status().seconds));
                        }
                        assert!(handle.get_webview_window("overlay").is_none());
                        recorder.command(&handle, player, "save", &prefs).unwrap();
                        until("saved highlight", || recorder.status().highlight != saved);
                        let status = recorder.status();
                        saved = status.highlight;
                        assert!(status.replay && !status.recording && !status.saving);
                        let clips = files();
                        assert_eq!(clips.len(), count);
                        assert!(clips.iter().all(|p| p.extension().unwrap() == "mp4"
                            && p.metadata().unwrap().len() > 1024));
                        eprintln!(
                            "save {count}: {} seconds buffered; MP4 files: {clips:?}",
                            status.seconds
                        );
                    }
                    recorder.command(&handle, player, "record", &prefs).unwrap();
                    until("manual recording alongside replay", || {
                        recorder.status().recording
                    });
                    prefs.auto_replay = false;
                    recorder.sync(&handle, Some(player), true, &prefs);
                    until("opt out without stopping recording", || {
                        !recorder.status().replay
                    });
                    assert!(recorder.status().recording);
                    prefs.auto_replay = true;
                    recorder.sync(&handle, Some(player), true, &prefs);
                    until("replay re-armed", || recorder.status().seconds > 0);
                    recorder.command(&handle, player, "record", &prefs).unwrap();
                    until("manual recording finished", || !recorder.status().recording);
                    assert!(recorder.status().replay);
                    recorder.pause();
                    until("manual stop", || !recorder.status().replay);
                    recorder.sync(&handle, Some(player), true, &prefs);
                    assert!(!recorder.status().replay);
                }));
                state.capture.shutdown();
                handle.exit(i32::from(result.is_err()));
            });
            Ok(())
        })
        .build(context)
        .unwrap();
    assert_eq!(app.run_return(|_, _| {}), 0);
}

#[test]
#[ignore = "interactive Windows, production frontend, no active Roblox instance"]
fn real_webview_lifetime() {
    let mut context = tauri::generate_context!();
    assert_eq!(context.config().identifier, "com.vstarstrap.launcher");
    // Never override TAURI_CONFIG or build a second launcher in target/release.
    context.config_mut().identifier = "com.vstarstrap.drawertest".into();
    let main = &mut context.config_mut().app.windows[0];
    main.url = tauri::WebviewUrl::External("about:blank".parse().unwrap());
    main.title = "VStarStrap drawer test".into();
    main.transparent = false;
    main.width = 960.;
    main.height = 720.;
    let app = tauri::Builder::default()
        .any_thread()
        .manage(Overlay::default())
        .invoke_handler(tauri::generate_handler![
            crate::overlay::island_signal,
            crate::overlay::layout::save_overlay_layout,
            crate::overlay::overlay_action,
            crate::overlay::overlay_snapshot,
            crate::overlay::overlay_room_icon,
            crate::overlay::overlay_audio
        ])
        .setup(|app| {
            // Refuse to touch an existing file or the launcher's profile.
            let dir = app.path().app_config_dir()?;
            assert!(dir.ends_with("com.vstarstrap.drawertest"));
            let path = dir.join("overlay-layout.json");
            crate::guard_path(&path).unwrap();
            assert!(!path.try_exists()?);
            let test_layout = tempfile::TempPath::try_from_path(path)?;
            let main = app.get_webview_window("main").unwrap();
            let game = main.hwnd()?.0 as usize;
            FIXTURE.store(game, Ordering::Release);
            let state = app.state::<Overlay>();
            state.ready.store(true, Ordering::Release);
            let mut settings = lock(&state.settings);
            settings.theme = crate::default_config()["theme"].clone();
            settings.prefs.shortcut = "Ctrl+Shift+Y".into();
            // This fixture checks the UI and never captures the desktop.
            settings.prefs.auto_replay = false;
            drop(settings);
            crate::overlay::setup(app)?;
            let handle = app.handle().clone();
            thread::spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    check_window(&handle, game)
                }));
                drop(test_layout);
                handle.exit(i32::from(result.is_err()));
            });
            Ok(())
        })
        .build(context)
        .unwrap();
    assert_eq!(app.run_return(|_, _| {}), 0);
}
// Inspect the mask and child together on their owning thread, never a screen
// capture (the live overlay is excluded from capture by design).
fn mask_position(w: &WebviewWindow) -> Option<i32> {
    let (tx, rx) = std::sync::mpsc::channel();
    let id = w.hwnd().ok()?.0 as usize;
    w.run_on_main_thread(move || unsafe {
        let hwnd = id as HWND;
        if IsWindowVisible(hwnd) == 0 {
            return;
        }
        let mut frame = RECT::default();
        let mut clip = RECT::default();
        let mut child = RECT::default();
        let region = CreateRectRgn(0, 0, 0, 0);
        let kind = GetWindowRgn(hwnd, region);
        GetRgnBox(region, &mut clip);
        let corners = [
            PtInRegion(region, clip.left, 0),
            PtInRegion(region, clip.left, clip.bottom - 1),
        ];
        DeleteObject(region);
        GetWindowRect(hwnd, &mut frame);
        let webview = FindWindowExW(
            hwnd,
            null_mut(),
            windows_sys::core::w!("WRY_WEBVIEW"),
            std::ptr::null(),
        );
        GetWindowRect(webview, &mut child);
        let _ = tx.send((kind, clip, frame, child, corners));
    })
    .ok()?;
    let (kind, clip, frame, child, corners) = rx.recv_timeout(Duration::from_secs(1)).ok()?;
    assert_ne!(kind, RGN_ERROR, "unclipped rectangular window");
    if kind == NULLREGION {
        return Some(frame.right - frame.left);
    }
    assert_eq!(
        corners,
        [0, 0],
        "square background visible in a rounded corner"
    );
    assert_eq!(clip.right, frame.right - frame.left);
    assert_eq!(
        clip.left,
        child.left - frame.left,
        "native clip and WebView must move together"
    );
    assert!(
        child.top <= frame.top && child.right >= frame.right && child.bottom >= frame.bottom,
        "backing surface exposed"
    );
    Some(clip.left)
}
fn check_window(app: &AppHandle, game: usize) {
    let state = app.state::<Overlay>();
    let focused = || unsafe { GetForegroundWindow() as usize == game };
    // Let Tauri finish showing the fixture before requesting foreground once.
    // A desktop that denies focus is distinct from a failed hotkey binding.
    until("show the blank test window", || unsafe {
        IsWindowVisible(game as HWND) != 0
    });
    if !focused() {
        app.run_on_main_thread(move || unsafe {
            if SetForegroundWindow(game as HWND) == 0 {
                eprintln!("Windows declined foreground activation of the blank fixture");
            }
        })
        .unwrap();
    }
    until("activate the blank test window", focused);
    until("bind the test shortcut", || {
        lock(&state.active_key).is_some()
    });
    check_island(app, game);
    let toggle = || unsafe {
        assert_ne!(
            PostThreadMessageW(
                state.thread.load(Ordering::Acquire),
                WM_HOTKEY,
                MENU as usize,
                0
            ),
            0
        );
    };
    let window = || app.get_webview_window("overlay");
    assert!(window().is_none());
    // Cancel a request immediately, before the WebView can send ready.
    toggle();
    toggle();
    thread::sleep(Duration::from_millis(900));
    assert!(
        window().is_none() && focused(),
        "late show after cancellation"
    );
    for i in 0..4 {
        let t = Instant::now();
        toggle();
        until("WebView2 ready", || {
            window().is_some_and(|w| {
                w.hwnd().is_ok_and(|h| unsafe {
                    assert_eq!(GetWindowTextLengthW(h.0), 0, "native title during creation");
                    if IsWindowVisible(h.0) == 0 {
                        return false;
                    }
                    assert_eq!(
                        GetWindowLongW(h.0, GWL_STYLE) as u32 & WS_OVERLAPPEDWINDOW,
                        0
                    );
                    GetForegroundWindow() == h.0
                })
            })
        });
        let w = window().unwrap();
        let hwnd = w.hwnd().unwrap().0;
        let load = t.elapsed();
        let mut samples = Vec::new();
        let entered = Instant::now();
        while entered.elapsed() < Duration::from_millis(410) {
            samples.push(mask_position(&w).expect("drawer unexpectedly closed"));
            thread::sleep(Duration::from_millis(22));
        }
        eprintln!("entry offsets: {samples:?}");
        assert!(samples.windows(2).all(|pair| pair[0] >= pair[1]));
        assert_eq!(samples.last(), Some(&0));
        unsafe {
            let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
            let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            let title = GetWindowTextLengthW(hwnd);
            eprintln!(
                "opened {hwnd:?} after {load:?}, style={style:x}, ex={ex:x}, title length={title}"
            );
            assert_eq!(title, 0, "native title after opening");
            assert_eq!(style & WS_OVERLAPPEDWINDOW, 0);
            assert_ne!(style & WS_POPUP, 0);
            assert_eq!(
                ex & (WS_EX_APPWINDOW | WS_EX_WINDOWEDGE | WS_EX_CLIENTEDGE),
                0
            );
            assert_ne!(ex & WS_EX_TOOLWINDOW, 0);
            let mut bounds = RECT::default();
            GetWindowRect(hwnd, &mut bounds);
            let mut origin = POINT::default();
            assert_ne!(ClientToScreen(hwnd, &mut origin), 0);
            assert_eq!(
                (origin.x, origin.y),
                (bounds.left, bounds.top),
                "non-client title strip"
            );
            assert_eq!(
                bounds.right,
                lock(&state.target).unwrap().client_rect().unwrap().right
            );
            let mut affinity = 0;
            assert_ne!(GetWindowDisplayAffinity(hwnd, &mut affinity), 0);
            assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE);
        }
        if i >= 2 {
            assert_eq!(*lock(&state.layout), layout::Layout::default());
            w.eval(
                "document.getElementById('openLayout').click();
                 document.querySelector('#layoutParts [value=menu]').click();
                 document.querySelector('#layoutGrid button').click();",
            )
            .unwrap();
        }
        if i == 3 {
            w.eval("document.getElementById('layoutSave').click()")
                .unwrap();
            until("save through the drawer", || {
                lock(&state.layout).menu == (layout::Position { x: 0, y: 0 })
            });
            let mut r = RECT::default();
            unsafe { GetWindowRect(hwnd, &mut r) };
            let client = lock(&state.target).unwrap().client_rect().unwrap();
            assert_eq!(r.right, client.right, "drawer moved while saving");
        }
        let closing = Instant::now();
        match i {
            0 => toggle(),
            1 => w.eval("document.getElementById('close').click()").unwrap(),
            2 => w
                .eval("document.getElementById('drawer').requestClose()")
                .unwrap(),
            _ => {
                toggle();
                until("return while closing", focused);
                toggle();
                until("queued reopen", || {
                    window().is_some_and(|new| {
                        new.hwnd().is_ok_and(|h| unsafe {
                            h.0 != hwnd && IsWindow(hwnd) == 0 && GetForegroundWindow() == h.0
                        })
                    })
                });
                let again = window().unwrap().hwnd().unwrap().0;
                let mut r = RECT::default();
                unsafe { GetWindowRect(again, &mut r) };
                let client = lock(&state.target).unwrap().client_rect().unwrap();
                assert_eq!((r.left, r.top), (client.left, client.top));
                eprintln!("drawer: cancel, explicit save, reopen at upper left verified");
                toggle();
                until("return after interrupted entrance", || {
                    window().is_none() && unsafe { IsWindow(again) == 0 }
                });
            }
        }
        if i < 3 && slide::enabled() {
            let mut exit = Vec::new();
            while closing.elapsed() < Duration::from_millis(300) {
                let Some(x) = mask_position(&w) else { break };
                exit.push(x);
                thread::sleep(Duration::from_millis(22));
            }
            eprintln!("exit offsets: {exit:?}");
            assert!(exit.windows(2).all(|pair| pair[0] <= pair[1]));
            assert!(exit.iter().any(|x| *x > 0));
        }
        until("native and Tauri destruction", || {
            window().is_none() && unsafe { IsWindow(hwnd) == 0 }
        });
        eprintln!("destroyed {hwnd:?} in {:?}", closing.elapsed());
        until("focus restored", focused);
    }
}

// Exercise the real packaged page + native messages with a synthetic burst.
// This never starts an engine, uses a login, or drives the physical keyboard.
fn check_island(app: &AppHandle, game: usize) {
    use rb_linker::models::LinkerEvent;
    let state = app.state::<Overlay>();
    let visible = || {
        app.get_webview_window("island")
            .and_then(|w| w.hwnd().ok())
            .map(|w| w.0)
            .filter(|hwnd| unsafe { IsWindowVisible(*hwnd) != 0 })
    };
    until("island on first successful registration", || {
        visible().is_some()
    });
    let hwnd = visible().unwrap();
    let hud_window =
        || unsafe { FindWindowW(windows_sys::core::w!("VStarStrapStatus"), std::ptr::null()) };
    until("clock HUD", || unsafe {
        let hud = hud_window();
        !hud.is_null() && IsWindowVisible(hud) != 0
    });
    unsafe {
        let hud = hud_window();
        let bits = WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
        assert_eq!(GetWindowLongW(hud, GWL_EXSTYLE) as u32 & bits, bits);
        let mut pill = RECT::default();
        assert_ne!(GetWindowRect(hud, &mut pill), 0);
        let hit = WindowFromPoint(POINT {
            x: (pill.left + pill.right) / 2,
            y: (pill.top + pill.bottom) / 2,
        });
        assert_eq!(
            GetAncestor(hit, GA_ROOT) as usize,
            game,
            "HUD intercepted input"
        );
        let flags = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        let expected = WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
        assert_eq!(flags & expected, expected);
        assert_eq!(GetWindowTextLengthW(hwnd), 0);
        assert_eq!(
            GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_OVERLAPPEDWINDOW,
            0
        );
        let mut affinity = 0;
        assert_ne!(GetWindowDisplayAffinity(hwnd, &mut affinity), 0);
        assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE);
        let mut r = RECT::default();
        GetWindowRect(hwnd, &mut r);
        let client = lock(&state.target).unwrap().client_rect().unwrap();
        assert!((r.left + r.right - client.left - client.right).abs() <= 1);
        assert_eq!(r.top, client.top);
        assert!(r.bottom < client.bottom);
        assert_eq!(GetForegroundWindow() as usize, game);
        let hit = WindowFromPoint(POINT {
            x: (r.left + r.right) / 2,
            y: (r.top + r.bottom) / 2,
        });
        assert_eq!(
            GetAncestor(hit, GA_ROOT) as usize,
            game,
            "click intercepted"
        );
    }
    let first = LinkerEvent::FriendRequestSent {
        roblox_id: 1,
        roblox_username: "First".into(),
        bili_uid: None,
        bili_username: String::new(),
        created_at: String::new(),
    };
    let second = LinkerEvent::FriendRequestAccepted {
        roblox_id: 2,
        roblox_username: "Second".into(),
        created_at: String::new(),
    };
    crate::overlay::linker_event(app, &first);
    crate::overlay::linker_event(app, &second);
    assert_eq!(lock(&state.notices).len(), 2);
    let start = Instant::now();
    until("first notification follows ready", || {
        assert_eq!(
            unsafe { GetForegroundWindow() as usize },
            game,
            "test fixture lost foreground"
        );
        assert_eq!(
            visible(),
            Some(hwnd),
            "island closed before acknowledging ready"
        );
        lock(&state.notices).len() == 1
    });
    eprintln!("island: ready acknowledged after {:?}", start.elapsed());
    assert_eq!(visible(), Some(hwnd));
    assert!(matches!(
        lock(&state.notices).front(),
        Some(island::Notice::FriendRequestAccepted { .. })
    ));
    until("second notification follows first", || {
        lock(&state.notices).is_empty()
    });
    assert_eq!(visible(), Some(hwnd));
    let end = Instant::now();
    // Tauri removes the label slightly before USER32 retires the handle.
    until("no idle island", || {
        app.get_webview_window("island").is_none() && unsafe { IsWindow(hwnd) == 0 }
    });
    assert!(
        end.elapsed() < Duration::from_secs(8),
        "expected page acknowledgement, not watchdog"
    );
    assert_eq!(unsafe { IsWindow(hwnd) }, 0);
    assert_eq!(unsafe { GetForegroundWindow() as usize }, game);
    notify(app, UPDATE);
    thread::sleep(Duration::from_millis(150));
    assert!(
        app.get_webview_window("island").is_none(),
        "ready replayed on update"
    );
    eprintln!("island: ready -> sent -> accepted, native hit-test, focus and destruction verified");
}
