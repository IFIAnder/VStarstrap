//! Ephemeral readings from the existing opt-in Player log tail and from the
//! Player process's WDDM counters. Never use the frame cap, replay capture rate,
//! HTTP timings, or scripts' [FLog::Output] messages.
use regex::Regex;
use std::sync::LazyLock;

const MAX_AGE_MS: i64 = 5_000;
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Metrics {
    fps: Option<(i64, u16)>,
    pub(super) ping: Option<(i64, u16)>,
    // Historical per-join measurement. Never returned as a live ping by values().
    pub(crate) connect_ms: Option<u16>,
}

fn fresh(now: i64, stamp: i64) -> bool {
    (0..=MAX_AGE_MS).contains(&now.saturating_sub(stamp))
}

impl Metrics {
    pub(crate) fn observe(&mut self, line: &str, started: i64, now: i64) -> bool {
        static FPS: LazyLock<Regex> = LazyLock::new(|| {
            // Token boundaries deliberately exclude "Target FPS", "Max FPS"
            // and "FPS cap", even when a space separates the two words.
            Regex::new(concat!(
                r"(?i)(?:^|[,;|])\s*(?:render\s+)?fps\s*[:=]\s*",
                r"([0-9]{1,4}(?:\.[0-9]+)?)(?:\s|[,;|]|$)"
            ))
            .unwrap()
        });
        static PING: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(concat!(
                r#"(?i)(?:^|[,;|{])\s*"?(?:(?:network|data)[ _]?)?(?:ping|rtt)"#,
                r#"(?:"?\s*[:=]\s*([0-9]{1,4}(?:\.[0-9]+)?)\s*ms\b"#,
                r#"|(?:[ _]?ms|\s*\(ms\))"?\s*[:=]\s*([0-9]{1,4}(?:\.[0-9]+)?)(?:\s|[,;|}]|$))"#
            ))
            .unwrap()
        });
        let Some((timestamp, rest)) = line.split_once(',') else {
            return false;
        };
        let Some((_, channel)) = rest.split_once('[') else {
            return false;
        };
        // Inspect only the first channel, never a nested prefix printed by a
        // game script. Voice chat and HTTP RTT are not server ping.
        let Some((source, body)) = channel.split_once(']') else {
            return false;
        };
        let Some(name) = source
            .strip_prefix("FLog::")
            .or_else(|| source.strip_prefix("DFLog::"))
        else {
            return false;
        };
        let performance = matches!(name, "PerformanceStats" | "Performance" | "Stats");
        let render = performance || matches!(name, "Render" | "Graphics");
        let network = performance
            || matches!(
                name,
                "Network" | "NetworkStats" | "NetworkClient" | "RakNet" | "RbxTransport"
            );
        if !render && !network {
            return false;
        }
        let body = body.trim();
        let fps = render.then(|| FPS.captures(body)).flatten();
        let ping = network.then(|| PING.captures(body)).flatten();
        if fps.is_none() && ping.is_none() {
            return false;
        }
        let Ok(time) = chrono::DateTime::parse_from_rfc3339(timestamp) else {
            return false;
        };
        let at = time.timestamp_millis();
        if time.timestamp() < started || !fresh(now, at) {
            return false;
        }
        let read =
            |reading: Option<regex::Captures<'_>>, slot: &mut Option<(i64, u16)>, maximum| {
                let Some(value) = reading
                    .and_then(|m| m.get(1).or_else(|| m.get(2)))
                    .and_then(|m| m.as_str().parse::<f32>().ok())
                else {
                    return false;
                };
                if value < 0.5 || value > maximum || slot.is_some_and(|(prev, _)| prev > at) {
                    return false;
                }
                *slot = Some((at, value.round() as u16));
                true
            };
        let got_fps = read(fps, &mut self.fps, 2000.);
        read(ping, &mut self.ping, 9999.) || got_fps
    }
    pub(crate) fn expire(&mut self, now: i64) -> bool {
        let old = *self;
        for slot in [&mut self.fps, &mut self.ping] {
            if slot.is_some_and(|(time, _)| !fresh(now, time)) {
                *slot = None;
            }
        }
        old != *self
    }
    pub(crate) fn values(mut self, now: i64) -> (Option<u16>, Option<u16>) {
        self.expire(now);
        (self.fps.map(|v| v.1), self.ping.map(|v| v.1))
    }
    /// Records a locally measured presentation rate (WDDM counters). Like a
    /// log reading it expires; callers overwrite it on every tick.
    pub(crate) fn measured(&mut self, now: i64, fps: u16) {
        if (1..=2000).contains(&fps) {
            self.fps = Some((now, fps));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn client_network_channels_require_units_and_reject_voice_and_script_output() {
        let at = 1_735_689_600_000;
        for (msg, expected) in [
            ("NetworkClient] Network Ping: 68.3 ms", Some(68)),
            ("NetworkClient] {\"rttMs\":81.7}", Some(82)),
            ("RbxTransport] rtt_ms: 43.1", Some(43)),
            ("NetworkStats] Ping (ms) = 51", Some(51)),
            ("RealtimeMedia] rttMs: 54", None),
            ("Output] [DFLog::NetworkClient] Ping: 30 ms", None),
            ("Network] HTTP ping: 38 ms", None),
            ("NetworkClient] RTT=55", None),
        ] {
            let mut m = Metrics::default();
            m.observe(&format!("2025-01-01T00:00:00Z,0,6 [DFLog::{msg}"), 0, at);
            assert_eq!(m.values(at).1, expected, "{msg}");
        }
    }

    #[test]
    fn readings_are_independent_fresh_and_not_configuration_or_game_output() {
        let at = 1_735_689_600_000;
        let mut m = Metrics::default();
        let line = |s: &str| format!("2025-01-01T00:00:00Z,0.123,1,6 [FLog::{s}");
        for bad in [
            "Output] FPS: 144",
            "Output] [FLog::PerformanceStats] FPS: 144, Ping: 16ms",
            "Graphics] TargetFPS=80",
            "Graphics] Target FPS = 144",
            "Render] Max FPS: 240",
            "Network] FPS: 60",
            "RealtimeMedia] rttMs: 35",
            "Stats] Ping: 15 s",
            "Stats] FPS: 0",
            "Network] Ping: 60",
        ] {
            assert!(!m.observe(&line(bad), 0, at));
        }
        assert!(!m.observe(&line("Stats] FPS: 120"), 0, at + 5001));
        assert!(!m.observe(&line("Stats] FPS: 120"), at / 1000 + 1, at));
        assert!(m.observe(&line("PerformanceStats] FPS: 119.98, Ping: 32 ms"), 0, at));
        assert_eq!(m.values(at + 2_000), (Some(120), Some(32)));
        assert!(m.observe(
            "2025-01-01T00:00:04Z,0,6 [FLog::Network] RTT=42ms",
            0,
            at + 4_000
        ));
        assert_eq!(m.values(at + 6_000), (None, Some(42)));
        assert!(m.observe(
            "2025-01-01T00:00:06Z,0,6 [DFLog::NetworkStats] rttMs=58.8",
            0,
            at + 6_000
        ));
        assert_eq!(m.values(at + 6_001), (None, Some(59)));
        assert!(m.expire(at + 12_000));
        assert_eq!(m, Metrics::default());
    }
}
