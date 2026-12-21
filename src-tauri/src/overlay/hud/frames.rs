//! Read the Player's presentation rate from the WDDM counters, not the desktop
//! refresh rate, the replay encoder's frame rate or the user's frame cap.
//!
//! Blt-model swap chains advance the display-source frame counter. Flip-model
//! swap chains are composited by DWM, so that counter stays at zero; each of
//! their presents instead submits one software command buffer on a GPU node.
use super::{dxgi::PresentTrace, Player};
use std::{
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    time::{Duration, Instant},
};
use windows_sys::{
    Wdk::Graphics::Direct3D::*,
    Win32::{Graphics::Gdi::*, System::Threading::*},
};

/// `D3DKMT_QUERYSTATISTICS_QUEUE_PACKET_TYPE` 7: software command buffer.
const SOFTWARE_QUEUE: usize = 7;
const MAX_NODES: u32 = 8;

struct Adapter(D3DKMT_OPENADAPTERFROMGDIDISPLAYNAME);

impl Adapter {
    fn open(monitor: usize) -> Option<Self> {
        unsafe {
            let mut info = MONITORINFOEXW::default();
            info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
            if GetMonitorInfoW(monitor as HMONITOR, &mut info.monitorInfo) == 0 {
                return None;
            }
            let mut display = D3DKMT_OPENADAPTERFROMGDIDISPLAYNAME {
                DeviceName: info.szDevice,
                ..Default::default()
            };
            (D3DKMTOpenAdapterFromGdiDisplayName(&mut display) == 0).then_some(Self(display))
        }
    }
}

impl Drop for Adapter {
    fn drop(&mut self) {
        unsafe {
            D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER {
                hAdapter: self.0.hAdapter,
            });
        }
    }
}

fn process(player: Player) -> Option<OwnedHandle> {
    // QueryStatistics requires QUERY_INFORMATION, not VM_READ or write access.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_INFORMATION, 0, player.pid) };
    (!handle.is_null()).then(|| unsafe { OwnedHandle::from_raw_handle(handle) })
}

fn frame_count(adapter: &Adapter, process: &OwnedHandle) -> Option<u32> {
    let mut query = D3DKMT_QUERYSTATISTICS {
        Type: D3DKMT_QUERYSTATISTICS_PROCESS_VIDPNSOURCE,
        AdapterLuid: adapter.0.AdapterLuid,
        hProcess: process.as_raw_handle(),
        ..Default::default()
    };
    query.Anonymous.QueryProcessVidPnSource.VidPnSourceId = adapter.0.VidPnSourceId;
    let result = unsafe { D3DKMTQueryStatistics(&query) };
    (result == 0).then(|| unsafe { query.QueryResult.ProcessVidPnSourceInformation.Frame })
}

/// Sum the software command buffers (flip-model presents) of every GPU node.
fn queue_count(adapter: &Adapter, process: &OwnedHandle) -> Option<u32> {
    let mut total: Option<u32> = None;
    for node in 0..MAX_NODES {
        let mut query = D3DKMT_QUERYSTATISTICS {
            Type: D3DKMT_QUERYSTATISTICS_PROCESS_NODE,
            AdapterLuid: adapter.0.AdapterLuid,
            hProcess: process.as_raw_handle(),
            ..Default::default()
        };
        query.Anonymous.QueryProcessNode.NodeId = node;
        if unsafe { D3DKMTQueryStatistics(&query) } == 0 {
            let packets = unsafe { &query.QueryResult.ProcessNodeInformation.PacketStatistics.QueuePacket };
            total = Some(total.unwrap_or(0).wrapping_add(packets[SOFTWARE_QUEUE].PacketSubmited));
        }
    }
    total
}

fn counts(player: Player, monitor: usize) -> (Option<u32>, Option<u32>) {
    let Some(adapter) = Adapter::open(monitor) else {
        return (None, None);
    };
    let Some(process) = process(player) else {
        return (None, None);
    };
    (
        frame_count(&adapter, &process),
        queue_count(&adapter, &process),
    )
}

#[derive(Clone, Copy, Default)]
struct Counts {
    display: Option<u32>,
    queue: Option<u32>,
}

impl Counts {
    fn any(self) -> bool {
        self.display.unwrap_or(0) != 0 || self.queue.unwrap_or(0) != 0
    }
}

#[derive(Default)]
pub(in crate::overlay) struct Frames {
    previous: Option<(Player, usize, Instant, Counts)>,
    fps: Option<u16>,
    fallback: Option<PresentTrace>,
    attempted: bool,
}

impl Frames {
    pub(in crate::overlay) fn sample(&mut self, player: Player) -> Option<u16> {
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
        let (display, queue) = counts(player, monitor);
        let current = Counts { display, queue };
        let first = self.previous.is_none();
        let fps = self.observe(player, monitor, now, current);
        if fps.is_some() {
            self.fallback = None;
            self.attempted = false;
            return fps;
        }
        // Only try ETW once per activation when neither counter advances.
        if !self.attempted && (!first || !current.any()) {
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
        counts: Counts,
    ) -> Option<u16> {
        let previous = self.previous.replace((player, monitor, now, counts));
        self.fps = previous.and_then(|(p, m, at, old)| {
            if player != p || monitor != m {
                return None;
            }
            let elapsed = now.duration_since(at).as_secs_f64();
            if !(0.5..=3.0).contains(&elapsed) {
                return None;
            }
            let rate = |old: Option<u32>, new: Option<u32>| {
                let rate = (f64::from(new?.wrapping_sub(old?)) / elapsed).round();
                (1.0..=2000.0).contains(&rate).then_some(rate as u16)
            };
            // Flip-model presents leave the display counter at zero; use the
            // software queue packets in that case.
            rate(old.display, counts.display).or_else(|| rate(old.queue, counts.queue))
        });
        self.fps
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn display(count: u32) -> Counts {
        Counts {
            display: Some(count),
            queue: None,
        }
    }

    #[test]
    fn frame_rate_uses_elapsed_time_and_never_crosses_players_or_displays() {
        let t = Instant::now();
        let player = Player { pid: 1, hwnd: 2 };
        let mut f = Frames::default();
        let mut sample =
            |millis, p, m, n| f.observe(p, m, t + Duration::from_millis(millis), display(n));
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
    fn flip_model_presents_use_the_software_queue_when_the_display_counter_stays_zero() {
        let t = Instant::now();
        let player = Player { pid: 1, hwnd: 2 };
        let mut f = Frames::default();
        let mut sample = |millis, display, queue| {
            let counts = Counts {
                display: Some(display),
                queue: Some(queue),
            };
            f.observe(player, 3, t + Duration::from_millis(millis), counts)
        };
        assert_eq!(sample(0, 0, 100), None);
        assert_eq!(sample(1250, 0, 350), Some(200));
        assert_eq!(sample(2250, 0, 350), None);
        assert_eq!(sample(3250, 0, 550), Some(200));
        assert_eq!(sample(4250, 100, 550), Some(100));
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
            let (display, queue) = counts(player, player.monitor());
            println!("Frame counter: {display:?}, software queue: {queue:?}");
            samples.extend(frames.sample(player));
            std::thread::sleep(Duration::from_secs(1));
        }
        println!("Player presentation FPS: {samples:?}");
        assert!(!samples.is_empty());
    }
}