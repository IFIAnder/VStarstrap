//! One short ICMP RTT measurement to the confirmed game endpoint when the
//! Player log has no ping. The target and pending reply die with the room.
use super::{activity, lock, AppHandle, Manager, Metrics, Overlay, Target};
use std::{
    net::Ipv4Addr,
    sync::mpsc::{self, Receiver, TryRecvError},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::INVALID_HANDLE_VALUE, NetworkManagement::IpHelper::*,
    UI::WindowsAndMessaging::GetForegroundWindow,
};

fn public(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_documentation()
        || a == 0
        || a >= 224
        || matches!(
            (a, b, c),
            (100, 64..=127, _) | (192, 0, 0) | (192, 88, 99) | (198, 18..=19, _)
        ))
}

fn echo(ip: Ipv4Addr) -> Option<u16> {
    let address = u32::from_ne_bytes(ip.octets());
    let request = b"VStarstrap";
    // Aligned storage for the reply, payload and possible ICMP error header.
    let mut buffer = [0u64; 16];
    unsafe {
        let handle = IcmpCreateFile();
        if handle == INVALID_HANDLE_VALUE || handle.is_null() {
            return None;
        }
        let count = IcmpSendEcho(
            handle,
            address,
            request.as_ptr().cast(),
            request.len() as u16,
            std::ptr::null(),
            buffer.as_mut_ptr().cast(),
            size_of_val(&buffer) as u32,
            1_500,
        );
        IcmpCloseHandle(handle);
        if count == 0 {
            return None;
        }
        let reply = &*buffer.as_ptr().cast::<ICMP_ECHO_REPLY>();
        if reply.Status != IP_SUCCESS || reply.Address != address {
            return None;
        }
        // A sub-millisecond response is still a reply, not a timeout.
        reply.RoundTripTime.max(1).try_into().ok()
    }
}

pub(crate) struct ServerPing {
    ip: Ipv4Addr,
    sent: Option<Instant>,
    pending: Option<Receiver<Option<(i64, u16)>>>,
    last: Option<(i64, u16)>,
    misses: u8,
}

impl ServerPing {
    pub fn new(ip: Ipv4Addr) -> Self {
        Self {
            ip,
            sent: None,
            pending: None,
            last: None,
            misses: 0,
        }
    }

    fn enabled(app: &AppHandle, pid: Option<u32>) -> bool {
        let state = app.state::<Overlay>();
        let (tracking, mut prefs) = {
            let settings = lock(&state.settings);
            (settings.tracking, settings.prefs.clone())
        };
        state.mask_temporary(&mut prefs);
        if !tracking || !prefs.enabled || !prefs.hud || !prefs.hud_performance {
            return false;
        }
        let Some(player) = *lock(&state.target) else {
            return false;
        };
        Some(player.pid) == pid
            && player.window() == unsafe { GetForegroundWindow() }
            && player.valid()
            && activity::running(Target::Player.exe()).is_ok_and(|ids| ids == [player.pid])
    }

    fn collect(&mut self) {
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(Some(reading)) => {
                    self.last = Some(reading);
                    self.misses = 0;
                    self.pending = None;
                }
                Ok(None) | Err(TryRecvError::Disconnected) => {
                    // A single lost reply must not erase a still-fresh sample.
                    self.misses = self.misses.saturating_add(1);
                    self.pending = None;
                }
                Err(TryRecvError::Empty) => (),
            }
        }
    }

    pub fn sample(&mut self, app: &AppHandle, pid: Option<u32>, mut logs: Metrics) -> Metrics {
        if logs.ping.is_some() || !public(self.ip) || !Self::enabled(app, pid) {
            *self = Self::new(self.ip);
            return logs;
        }
        self.collect();
        // Two 900 ms log ticks normally. Back off when the relay drops ICMP.
        let interval = if self.misses >= 3 {
            Duration::from_secs(15)
        } else {
            Duration::from_millis(1_800)
        };
        if self.pending.is_none() && self.sent.is_none_or(|t| t.elapsed() >= interval) {
            self.sent = Some(Instant::now());
            let ip = self.ip;
            let (tx, rx) = mpsc::channel();
            // Never wait on the HUD message loop, log tail or input handling.
            if std::thread::Builder::new()
                .spawn(move || {
                    let _ = tx.send(echo(ip).map(|ms| (chrono::Utc::now().timestamp_millis(), ms)));
                })
                .is_ok()
            {
                self.pending = Some(rx);
            }
        }
        logs.ping = self.last;
        logs.expire(chrono::Utc::now().timestamp_millis());
        logs
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropped_echo_does_not_clear_a_fresh_sample_or_extend_its_lifetime() {
        let mut ping = ServerPing::new(Ipv4Addr::LOCALHOST);
        for reply in [Some((1000, 57)), None] {
            let (tx, rx) = mpsc::channel();
            ping.pending = Some(rx);
            tx.send(reply).unwrap();
            ping.collect();
        }
        let mut logs = Metrics::default();
        logs.ping = ping.last;
        assert_eq!(logs.values(5000).1, Some(57));
        assert_eq!(logs.values(6001).1, None);
        assert_eq!(ping.misses, 1);
    }

    #[test]
    fn no_probes_to_local_reserved_or_multicast_targets() {
        for ip in [
            "0.0.0.0",
            "10.1.2.3",
            "100.64.1.1",
            "127.0.0.1",
            "169.254.1.1",
            "172.16.0.2",
            "192.168.0.1",
            "198.19.1.1",
            "203.0.113.1",
            "224.0.0.1",
            "255.255.255.255",
        ] {
            assert!(!public(ip.parse().unwrap()), "{ip}");
        }
        assert!(public("128.116.0.1".parse().unwrap()));
    }

    #[test]
    #[ignore = "requires Windows ICMP loopback"]
    fn windows_echo_returns_a_measured_rtt() {
        assert!(echo(Ipv4Addr::LOCALHOST).is_some());
    }
}
