//! FFmpeg writes H.264 + AAC as an MPEG-TS pipe, with PID 0x100 for video
//! and 0x1000 for the program map. Split at random-access video packets, not
//! arbitrary byte/time offsets. PTS is independent of the render frame rate.
use std::{collections::VecDeque, sync::Arc};

pub const TS: usize = 188;
const CLOCK: u64 = 90_000;
const CAP: usize = 96 * 1024 * 1024;
/// Budget for the replay ring: 12 Mbps video + 160 kbps audio with TS
/// overhead, rounded up to cover the encoder's 18 Mbps peak.
const BYTES_PER_SECOND: usize = 2_400_000;
const GROUPS_PER_SECOND: usize = 3;
const WRAP: u64 = (1 << 33) - 1;

#[derive(Default)]
pub struct Stream {
    pat: Vec<u8>,
    pmt: Vec<u8>,
    group: Vec<u8>,
    // Last complete access unit. Pipe reads can split even a single video frame.
    boundary: usize,
    started: Option<u64>,
    pts: u64,
}
#[derive(Clone)]
pub struct Group {
    start: u64,
    pub data: Arc<Vec<u8>>,
}

fn video_start(p: &[u8]) -> Option<(u64, bool)> {
    if p[1] & 0x40 == 0 || p[3] & 0x10 == 0 {
        return None;
    }
    let adaptation = p[3] & 0x20 != 0;
    let key = adaptation && p[4] > 0 && p[5] & 0x40 != 0;
    let pes = p.get(4 + if adaptation { 1 + p[4] as usize } else { 0 }..)?;
    if pes.len() < 14 || pes[..3] != [0, 0, 1] || pes[7] & 0x80 == 0 {
        return None;
    }
    let pts = ((pes[9] as u64 & 14) << 29)
        | ((pes[10] as u64) << 22)
        | ((pes[11] as u64 & 254) << 14)
        | ((pes[12] as u64) << 7)
        | ((pes[13] as u64) >> 1);
    Some((pts, key))
}
impl Stream {
    pub fn packet(&mut self, packet: &[u8]) -> Result<Option<Group>, String> {
        if packet.len() != TS || packet[0] != 0x47 {
            return Err("录制流格式错误".into());
        }
        let mut complete = None;
        let pid = u16::from_be_bytes([packet[1] & 31, packet[2]]);
        if matches!(pid, 0x100 | 0x101) && packet[1] & 0x40 != 0 {
            self.boundary = self.group.len();
        }
        match pid {
            0 => self.pat = packet.to_vec(),
            0x1000 => self.pmt = packet.to_vec(),
            0x100 => {
                if let Some((pts, key)) = video_start(packet) {
                    self.pts = pts;
                    if key && !self.pat.is_empty() && !self.pmt.is_empty() {
                        complete = self.finish();
                        self.started = Some(pts);
                        self.boundary = 0;
                        self.group.extend(&self.pat);
                        self.group.extend(&self.pmt);
                    }
                }
            }
            _ => (),
        }
        if self.started.is_some() {
            self.group.extend(packet);
        }
        if self.group.len() > CAP / 4 {
            return Err("硬件编码器未按时输出关键帧".into());
        }
        Ok(complete)
    }
    fn finish(&mut self) -> Option<Group> {
        self.started.take().map(|start| Group {
            start,
            data: Arc::new(std::mem::take(&mut self.group)),
        })
    }
    pub fn partial(&self) -> &[u8] {
        &self.group[..self.boundary]
    }
    pub fn ready(&self) -> bool {
        self.started.is_some()
    }
}

pub struct Ring {
    groups: VecDeque<Group>,
    bytes: usize,
    limit: u16,
}
impl Default for Ring {
    fn default() -> Self {
        Self::new(Self::MIN_SECONDS)
    }
}
impl Ring {
    /// The replay window in seconds, bounded by the launcher preference list.
    pub const MIN_SECONDS: u16 = 30;
    pub const MAX_SECONDS: u16 = 600;

    pub fn new(seconds: u16) -> Self {
        Self {
            groups: VecDeque::new(),
            bytes: 0,
            limit: seconds.clamp(Self::MIN_SECONDS, Self::MAX_SECONDS),
        }
    }
    fn cap(&self) -> usize {
        (usize::from(self.limit) * BYTES_PER_SECOND).max(CAP)
    }
    fn max_groups(&self) -> usize {
        (usize::from(self.limit) * GROUPS_PER_SECOND).max(90)
    }
    fn shed(&mut self) {
        while self.bytes > self.cap() || self.groups.len() > self.max_groups() {
            if let Some(old) = self.groups.pop_front() {
                self.bytes -= old.data.len();
            }
        }
    }
    /// Adjusts the replay window without discarding the buffered tail.
    pub fn set_limit(&mut self, seconds: u16) {
        self.limit = seconds.clamp(Self::MIN_SECONDS, Self::MAX_SECONDS);
        self.shed();
    }
    pub fn push(&mut self, group: Group) {
        self.bytes += group.data.len();
        self.groups.push_back(group);
        self.shed();
    }
    pub fn trim(&mut self, stream: &Stream) -> u16 {
        while let Some(first) = self.groups.front() {
            let ticks = stream.pts.wrapping_sub(first.start) & WRAP;
            if ticks <= u64::from(self.limit) * CLOCK {
                return (ticks / CLOCK).min(u64::from(u16::MAX)) as u16;
            }
            self.bytes -= self.groups.pop_front().unwrap().data.len();
        }
        0
    }
    pub fn snapshot(&self, stream: &Stream) -> Result<Vec<Arc<Vec<u8>>>, String> {
        if self.groups.is_empty() {
            return Err("回放正在缓冲，请稍后再试".into());
        }
        let mut data: Vec<_> = self.groups.iter().map(|g| g.data.clone()).collect();
        if !stream.partial().is_empty() {
            data.push(Arc::new(stream.partial().to_vec()));
        }
        Ok(data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn replay_is_bounded_across_pts_wrap_and_snapshot_is_independent() {
        let mut ring = Ring::default();
        let mut stream = Stream::default();
        for i in 0..45 {
            let start = (WRAP - 20 * CLOCK + i * CLOCK) & WRAP;
            ring.push(Group {
                start,
                data: Arc::new(vec![i as u8; TS]),
            });
            stream.pts = (start + CLOCK) & WRAP;
            assert_eq!(ring.trim(&stream), (i + 1).min(30) as u16);
        }
        let frames = ring.snapshot(&stream).unwrap();
        drop(ring);
        assert_eq!(frames.len(), 30);
        assert_eq!(frames[0][0], 15);
    }
    #[test]
    fn replay_limit_follows_configured_seconds() {
        let mut ring = Ring::new(120);
        let mut stream = Stream::default();
        for i in 0..150u64 {
            let start = (WRAP - 200 * CLOCK + i * CLOCK) & WRAP;
            ring.push(Group {
                start,
                data: Arc::new(vec![i as u8; TS]),
            });
            stream.pts = (start + CLOCK) & WRAP;
            assert_eq!(ring.trim(&stream), (i + 1).min(120) as u16);
        }
        assert_eq!(ring.snapshot(&stream).unwrap().len(), 120);
        // Shortening the window only drops the oldest part of the buffer.
        ring.set_limit(30);
        assert_eq!(ring.trim(&stream), 30);
        assert_eq!(ring.snapshot(&stream).unwrap().len(), 30);
        assert_eq!(Ring::new(600).cap() / BYTES_PER_SECOND, 600);
        assert!(Ring::new(600).cap() <= 1_440_000_000 + CAP);
        assert_eq!(Ring::new(30).cap(), CAP);
        assert_eq!(Ring::new(u16::MAX).limit, Ring::MAX_SECONDS);
    }
    #[test]
    fn only_random_access_video_opens_a_group() {
        let mut s = Stream::default();
        let mut p = [0; TS];
        p[0] = 0x47;
        s.packet(&p).unwrap();
        p[1] = 0x10;
        s.packet(&p).unwrap();
        p[1] = 0x41;
        p[3] = 0x30;
        p[4] = 1;
        p[8] = 1;
        p[13] = 128;
        s.packet(&p).unwrap();
        assert!(!s.ready());
        p[5] = 0x40;
        s.packet(&p).unwrap();
        assert!(s.ready());
        let first = s.packet(&p).unwrap().unwrap();
        assert_eq!(first.data.len(), TS * 3);
        assert!(s.partial().is_empty());
        p[5] = 0;
        s.packet(&p).unwrap();
        assert_eq!(s.partial().len(), TS * 3);
        assert!(s.packet(&[0; 4]).is_err());
    }
}
