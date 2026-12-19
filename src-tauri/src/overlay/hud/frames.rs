//! Read the Player's WDDM presentation counter, not the desktop refresh rate,
//! the replay encoder's frame rate or the user's configured frame cap.
use super::{dxgi::PresentTrace, Player};
use std::{
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    time::{Duration, Instant},
};
use windows_sys::{
    Wdk::Graphics::Direct3D::*,
    Win32::{Graphics::Gdi::*, System::Threading::*},
};

fn frame_count(player: Player, monitor: usize) -> Option<u32> {
    unsafe {
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(monitor as HMONITOR, &mut info.monitorInfo) == 0 {
            return None;
        }
        // QueryStatistics requires QUERY_INFORMATION, not VM_READ or write access.
        let handle = OpenProcess(PROCESS_QUERY_INFORMATION, 0, player.pid);
        if handle.is_null() {
            return None;
        }
        let process = OwnedHandle::from_raw_handle(handle);
        let mut display = D3DKMT_OPENADAPTERFROMGDIDISPLAYNAME {
            DeviceName: info.szDevice,
            ..Default::default()
        };
        if D3DKMTOpenAdapterFromGdiDisplayName(&mut display) != 0 {
            return None;
        }
        let mut query = D3DKMT_QUERYSTATISTICS {
            Type: D3DKMT_QUERYSTATISTICS_PROCESS_VIDPNSOURCE,
            AdapterLuid: display.AdapterLuid,
            hProcess: process.as_raw_handle(),
            ..Default::default()
        };
        query.Anonymous.QueryProcessVidPnSource.VidPnSourceId = display.VidPnSourceId;
        let result = D3DKMTQueryStatistics(&mut query);
        D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER {
            hAdapter: display.hAdapter,
        });
        (result == 0).then(|| query.QueryResult.ProcessVidPnSourceInformation.Frame)
    }
}

#[derive(Default)]
pub(super) struct Frames {
    previous: Option<(Player, usize, Instant, Option<u32>)>,
    fps: Option<u16>,
    fallback: Option<PresentTrace>,
    attempted: bool,
}

impl Frames {
    pub fn sample(&mut self, player: Player) -> Option<u16> {
        let monitor = player.monitor();
        let now = Instant::now();
        if self
            .previous
            .is_some_and(|(p, m, _, _)| p != player || m != monitor)
        {
            *self = Self::default();
        }
        if self.previous.is_some_and(|(p, m, at, _)| {
            p == player && m == monitor && now.duration_since(at) < Duration::from_millis(650)
        }) {
            return self.fps.or_else(|| self.fallback.as_ref()?.rate());
        }
        let count = frame_count(player, monitor);
        let first = self.previous.is_none();
        let fps = self.observe(player, monitor, now, count);
        if fps.is_some() {
            self.fallback = None;
            self.attempted = false;
            return fps;
        }
        // Composited DXGI windows can present without incrementing the
        // display-source frame counter. Only try ETW once per activation.
        if !self.attempted && (!first || count.unwrap_or_default() == 0) {
            self.attempted = true;
            self.fallback = PresentTrace::start(player.pid);
        }
        self.fallback.as_ref()?.rate()
    }

    fn observe(
        &mut self,
        player: Player,
        monitor: usize,
        now: Instant,
        count: Option<u32>,
    ) -> Option<u16> {
        let previous = self.previous.replace((player, monitor, now, count));
        self.fps = previous.and_then(|(p, m, at, old)| {
            if player != p || monitor != m {
                return None;
            }
            let elapsed = now.duration_since(at).as_secs_f64();
            if !(0.5..=3.0).contains(&elapsed) {
                return None;
            }
            let rate = (f64::from(count?.wrapping_sub(old?)) / elapsed).round();
            (1.0..=2000.0).contains(&rate).then_some(rate as u16)
        });
        self.fps
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_rate_uses_elapsed_time_and_never_crosses_players_or_displays() {
        let t = Instant::now();
        let player = Player { pid: 1, hwnd: 2 };
        let mut f = Frames::default();
        let mut sample =
            |millis, p, m, n| f.observe(p, m, t + Duration::from_millis(millis), Some(n));
        assert_eq!(sample(0, player, 3, 10), None);
        assert_eq!(sample(1250, player, 3, 310), Some(240));
        assert_eq!(sample(2250, player, 3, 310), None);
        assert_eq!(sample(3250, player, 3, 12), None);
        assert_eq!(sample(4250, player, 4, 42), None);
        assert_eq!(sample(5250, Player { pid: 2, ..player }, 4, 72), None);
        assert_eq!(sample(6250, player, 4, u32::MAX - 9), None);
        assert_eq!(sample(7250, player, 4, 50), Some(60));
        assert_eq!(sample(15250, player, 4, 150), None);
    }

    #[test]
    #[ignore = "requires the HWND and PID of a running Roblox Player"]
    fn live_player_counter() {
        let player = Player {
            pid: std::env::var("VSTARSTRAP_TEST_PID")
                .unwrap()
                .parse()
                .unwrap(),
            hwnd: std::env::var("VSTARSTRAP_TEST_HWND")
                .unwrap()
                .parse()
                .unwrap(),
        };
        let mut frames = Frames::default();
        let mut samples = Vec::new();
        for _ in 0..4 {
            assert!(player.valid());
            println!("Frame counter: {:?}", frame_count(player, player.monitor()));
            samples.extend(frames.sample(player));
            std::thread::sleep(Duration::from_secs(1));
        }
        println!("Player presentation FPS: {samples:?}");
        assert!(!samples.is_empty());
    }
}
