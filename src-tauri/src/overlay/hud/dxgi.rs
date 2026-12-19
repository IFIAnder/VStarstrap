//! Fallback for windowed swap chains that do not advance the VidPn counter.
//! Real-time only, PID + Present_Start filtered at the provider, never an ETL
//! file. If the current user cannot create a session we do not elevate.
use std::{
    collections::VecDeque,
    ptr::null,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use windows_sys::{core::GUID, Win32::System::Diagnostics::Etw::*};

const DXGI: GUID = GUID::from_u128(0xca11c036_0102_4a2d_a6ad_f03cfed5d3c9);
const PRESENT: u16 = 42;
const PRESENT_TEST: u32 = 1;

#[repr(C)]
struct Properties {
    props: EVENT_TRACE_PROPERTIES,
    name: [u16; 96],
}
impl Properties {
    fn new() -> Self {
        let mut props = EVENT_TRACE_PROPERTIES::default();
        props.Wnode.BufferSize = size_of::<Self>() as u32;
        props.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
        props.Wnode.ClientContext = 1; // QPC; ProcessTrace converts to 100 ns.
        props.LogFileMode = EVENT_TRACE_REAL_TIME_MODE | EVENT_TRACE_NO_PER_PROCESSOR_BUFFERING;
        props.FlushTimer = 1;
        props.BufferSize = 16;
        props.LoggerNameOffset = size_of::<EVENT_TRACE_PROPERTIES>() as u32;
        Self {
            props,
            name: [0; 96],
        }
    }
}

// Windows trace sessions outlive their controller. Both HUD dismissal and
// Tauri exit must stop our own handle; never stop another process's session.
static ACTIVE: Mutex<Option<CONTROLTRACE_HANDLE>> = Mutex::new(None);

pub(crate) fn stop_trace() {
    let mut active = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(handle) = active.take() {
        let mut properties = Properties::new();
        unsafe {
            ControlTraceW(
                handle,
                null(),
                &mut properties.props,
                EVENT_TRACE_CONTROL_STOP,
            );
        }
    }
}

#[derive(Default)]
struct Samples {
    times: VecDeque<i64>,
    last: Option<Instant>,
}
impl Samples {
    fn push(&mut self, at: i64) {
        if self.times.back().is_some_and(|&last| at < last) {
            return;
        }
        while self.times.len() >= 2048
            || self
                .times
                .front()
                .is_some_and(|&t| at.saturating_sub(t) > 10_000_000)
        {
            self.times.pop_front();
        }
        self.times.push_back(at);
        self.last = Some(Instant::now());
    }
    fn rate(&self) -> Option<u16> {
        // Events arrive in batches. Compute intervals from presentation times,
        // not how many callbacks happened between two UI timer messages.
        if self.last?.elapsed() > Duration::from_secs(2) {
            return None;
        }
        let span = self.times.back()? - self.times.front()?;
        if span < 4_000_000 {
            return None;
        }
        let rate = ((self.times.len() - 1) as f64 * 10_000_000. / span as f64).round();
        (1.0..=2000.).contains(&rate).then_some(rate as u16)
    }
}

struct Consumer {
    pid: u32,
    samples: Mutex<Samples>,
}
unsafe extern "system" fn on_event(ptr: *mut EVENT_RECORD) {
    let Some(event) = ptr.as_ref() else {
        return;
    };
    let Some(consumer) = event.UserContext.cast::<Consumer>().as_ref() else {
        return;
    };
    let h = &event.EventHeader;
    let id = h.ProviderId;
    if h.ProcessId != consumer.pid
        || h.EventDescriptor.Id != PRESENT
        || id.data1 != DXGI.data1
        || id.data2 != DXGI.data2
        || id.data3 != DXGI.data3
        || id.data4 != DXGI.data4
    {
        return;
    }
    // DXGI Present_Start: pointer-sized swap-chain ID, then the Present flags.
    let offset = if h.Flags & EVENT_HEADER_FLAG_32_BIT_HEADER as u16 != 0 {
        4
    } else {
        8
    };
    if event.UserData.is_null() || usize::from(event.UserDataLength) < offset + 4 {
        return;
    }
    let flags = event
        .UserData
        .cast::<u8>()
        .add(offset)
        .cast::<u32>()
        .read_unaligned();
    if flags & PRESENT_TEST == 0 {
        if let Ok(mut samples) = consumer.samples.lock() {
            samples.push(h.TimeStamp);
        }
    }
}

pub(super) struct PresentTrace(Arc<Consumer>);
impl Drop for PresentTrace {
    fn drop(&mut self) {
        stop_trace();
    }
}
impl PresentTrace {
    pub fn rate(&self) -> Option<u16> {
        self.0.samples.lock().ok()?.rate()
    }

    pub fn start(pid: u32) -> Option<Self> {
        let mut name: Vec<_> = format!("VStarStrap.Present.{}", std::process::id())
            .encode_utf16()
            .chain([0])
            .collect();
        let mut props = Properties::new();
        let mut handle = CONTROLTRACE_HANDLE::default();
        let mut active = ACTIVE.lock().ok()?;
        if active.is_some()
            || unsafe { StartTraceW(&mut handle, name.as_ptr(), &mut props.props) } != 0
        {
            return None;
        }
        *active = Some(handle);
        drop(active);
        let consumer = Arc::new(Consumer {
            pid,
            samples: Mutex::default(),
        });
        let trace = Self(consumer.clone()); // cleans up the session on any error below
        let event = EVENT_FILTER_EVENT_ID {
            FilterIn: true,
            Count: 1,
            Events: [PRESENT],
            ..Default::default()
        };
        let mut filters = [
            EVENT_FILTER_DESCRIPTOR {
                Type: EVENT_FILTER_TYPE_PID,
                Size: size_of_val(&pid) as u32,
                Ptr: std::ptr::from_ref(&pid) as u64,
            },
            EVENT_FILTER_DESCRIPTOR {
                Type: EVENT_FILTER_TYPE_EVENT_ID,
                Size: size_of_val(&event) as u32,
                Ptr: std::ptr::from_ref(&event) as u64,
            },
        ];
        let params = ENABLE_TRACE_PARAMETERS {
            Version: ENABLE_TRACE_PARAMETERS_VERSION_2,
            EnableFilterDesc: filters.as_mut_ptr(),
            FilterDescCount: filters.len() as u32,
            ..Default::default()
        };
        unsafe {
            if EnableTraceEx2(
                handle,
                &DXGI,
                EVENT_CONTROL_CODE_ENABLE_PROVIDER,
                TRACE_LEVEL_VERBOSE as u8,
                2,
                0,
                0,
                &params,
            ) != 0
            {
                return None;
            }
            let mut log = EVENT_TRACE_LOGFILEW {
                LoggerName: name.as_mut_ptr(),
                Context: Arc::as_ptr(&consumer).cast_mut().cast(),
                ..Default::default()
            };
            log.Anonymous1.ProcessTraceMode =
                PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
            log.Anonymous2.EventRecordCallback = Some(on_event);
            let reader = OpenTraceW(&mut log);
            if reader.Value == u64::MAX {
                return None;
            }
            if std::thread::Builder::new()
                .spawn(move || {
                    ProcessTrace(&reader, 1, null(), null());
                    CloseTrace(reader);
                    drop(consumer); // UserContext must outlive the last callback.
                })
                .is_err()
            {
                CloseTrace(reader);
                return None;
            }
        }
        Some(trace)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn delayed_batches_use_present_timestamps_and_expire() {
        let mut samples = Samples::default();
        for n in 0..=120 {
            samples.push(n * 10_000_000 / 120);
        }
        assert_eq!(samples.rate(), Some(120));
        for n in 0..=60 {
            samples.push(30_000_000 + n * 10_000_000 / 60);
        }
        assert_eq!(samples.rate(), Some(60));
        samples.last = Some(Instant::now() - Duration::from_secs(3));
        assert!(samples.rate().is_none());
    }
}
