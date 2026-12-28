//! Records Fortnite's frame times with Windows event tracing, the way PresentMon does.
//! It only listens to DirectX events. It never opens or touches the game process.
use crate::{engine::{Env, Result}, ini::write_atomic, sys};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, ffi::c_void, fs, mem::size_of, path::Path, time::Duration};
use windows::{
    Win32::{
        Foundation::{ERROR_ACCESS_DENIED, ERROR_SUCCESS},
        System::Diagnostics::{
            Debug::Beep,
            Etw::*,
        },
    },
    core::{GUID, HSTRING, PWSTR},
};

pub const CAPTURE_FLAG: &str = "--record-frames";
pub const DELAY_SECS: u64 = 15;
pub const RECORD_SECS: u64 = 60;

/// One recording: the time between frames, in milliseconds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Run {
    pub frames: Vec<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stats {
    pub average: f32,
    /// Average FPS of the slowest 1% of frames.
    pub low: f32,
    pub worst_ms: f32,
}

impl Run {
    pub fn stats(&self) -> Option<Stats> {
        let total: f32 = self.frames.iter().sum();
        if self.frames.is_empty() || total <= 0.0 {
            return None;
        }
        let mut sorted = self.frames.clone();
        sorted.sort_by(|a, b| b.total_cmp(a));
        let slow = &sorted[..sorted.len().div_ceil(100)];
        Some(Stats {
            average: 1000.0 * self.frames.len() as f32 / total,
            low: 1000.0 * slow.len() as f32 / slow.iter().sum::<f32>(),
            worst_ms: sorted[0],
        })
    }

    /// Longest frame in each time slot, as (seconds, ms), so spikes stay visible.
    pub fn slots(&self, count: usize) -> Vec<[f64; 2]> {
        let total: f64 = self.frames.iter().map(|f| f64::from(*f)).sum();
        let width = (total / count as f64).max(1.0);
        let mut out: Vec<[f64; 2]> = Vec::new();
        let (mut at, mut slot) = (0.0, usize::MAX);
        for ms in self.frames.iter().map(|f| f64::from(*f)) {
            let now = (at / width) as usize;
            match out.last_mut() {
                Some(last) if now == slot => last[1] = last[1].max(ms),
                _ => out.push([now as f64 * width / 1000.0, ms]),
            }
            slot = now;
            at += ms;
        }
        out
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Runs {
    pub before: Option<Run>,
    pub after: Option<Run>,
}

impl Runs {
    pub fn load(env: &Env) -> Self {
        fs::read(env.data.join("benchmark.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn save(&self, env: &Env) -> Result<()> {
        let bytes = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        write_atomic(&env.data.join("benchmark.json"), &bytes).map_err(|e| format!("Cannot save the recording: {e}"))
    }
}

/// Asks for admin, waits for the recording, and returns it.
pub fn record(env: &Env) -> Result<Run> {
    let path = env.data.join("capture.json");
    fs::create_dir_all(&env.data).map_err(|e| e.to_string())?;
    let _ = fs::remove_file(&path);
    let result = sys::run_as_admin(&format!("{CAPTURE_FLAG} \"{}\"", env.data.display()));
    let captured: Option<std::result::Result<Run, String>> =
        fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok());
    let _ = fs::remove_file(&path);
    match (captured, result) {
        (Some(run), _) => run,
        (None, Err(e)) => Err(e),
        (None, Ok(())) => Err("The recording got lost. Try again.".into()),
    }
}

/// The elevated side: wait, record, write the result where `record` looks for it.
pub fn capture_to_disk(dir: &Path) -> bool {
    std::thread::sleep(Duration::from_secs(DELAY_SECS));
    let run = capture(sys::FORTNITE_EXE, Duration::from_secs(RECORD_SECS));
    serde_json::to_vec(&run).is_ok_and(|b| write_atomic(&dir.join("capture.json"), &b).is_ok())
}

const DXGI: GUID = GUID::from_u128(0xca11c036_0102_4a2d_a6ad_f03cfed5d3c9);
const PRESENT_START: u16 = 42;
const PRESENT_OVERLAY_START: u16 = 55;

struct Sink {
    pids: Vec<u32>,
    /// Present times in 100 ns units, per swap chain.
    presents: HashMap<u64, Vec<i64>>,
}

unsafe extern "system" fn on_event(record: *mut EVENT_RECORD) {
    unsafe {
        let r = &*record;
        let sink = &mut *r.UserContext.cast::<Sink>();
        let id = r.EventHeader.EventDescriptor.Id;
        if matches!(id, PRESENT_START | PRESENT_OVERLAY_START)
            && r.EventHeader.ProviderId == DXGI
            && sink.pids.contains(&r.EventHeader.ProcessId)
            && r.UserDataLength >= 8
        {
            let swap_chain = r.UserData.cast::<u64>().read_unaligned();
            sink.presents.entry(swap_chain).or_default().push(r.EventHeader.TimeStamp);
        }
    }
}

/// Frame times of the busiest swap chain.
fn frame_times(presents: HashMap<u64, Vec<i64>>) -> Vec<f32> {
    let mut times = presents.into_values().max_by_key(Vec::len).unwrap_or_default();
    times.sort_unstable();
    times.windows(2).map(|w| (w[1] - w[0]) as f32 / 10_000.0).collect()
}

#[repr(C)]
struct Properties {
    base: EVENT_TRACE_PROPERTIES,
    name: [u16; 64],
}

fn properties() -> Properties {
    let mut p = Properties { base: EVENT_TRACE_PROPERTIES::default(), name: [0; 64] };
    p.base.Wnode.BufferSize = size_of::<Properties>() as u32;
    p.base.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
    p.base.Wnode.ClientContext = 1; // high-resolution clock
    p.base.LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
    p.base.LoggerNameOffset = size_of::<EVENT_TRACE_PROPERTIES>() as u32;
    p
}

fn capture(exe: &str, length: Duration) -> Result<Run> {
    let pids: Vec<u32> = sys::processes().into_iter().filter(|(_, n)| n.eq_ignore_ascii_case(exe)).map(|(id, _)| id).collect();
    if pids.is_empty() {
        return Err("Fortnite was not running when the recording started".into());
    }
    let name = HSTRING::from("XenonTweaksFrames");
    unsafe {
        // A crashed earlier run would leave its session behind.
        let _ = ControlTraceW(CONTROLTRACE_HANDLE::default(), &name, &mut properties().base, EVENT_TRACE_CONTROL_STOP);
        let mut session = CONTROLTRACE_HANDLE::default();
        match StartTraceW(&mut session, &name, &mut properties().base) {
            ERROR_SUCCESS => {}
            ERROR_ACCESS_DENIED => return Err("Recording needs admin rights".into()),
            e => return Err(format!("Windows could not start recording (code {})", e.0)),
        }
        let stop = || {
            let _ = ControlTraceW(session, &name, &mut properties().base, EVENT_TRACE_CONTROL_STOP);
        };
        let enabled = EnableTraceEx2(session, &DXGI, EVENT_CONTROL_CODE_ENABLE_PROVIDER.0 as u32, 5, 0, 0, 0, None);
        if enabled != ERROR_SUCCESS {
            stop();
            return Err(format!("Windows refused DirectX events (code {})", enabled.0));
        }
        let mut sink = Box::new(Sink { pids, presents: HashMap::new() });
        let mut log = EVENT_TRACE_LOGFILEW { LoggerName: PWSTR(name.as_ptr().cast_mut()), ..Default::default() };
        log.Anonymous1.ProcessTraceMode = PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
        log.Anonymous2.EventRecordCallback = Some(on_event);
        log.Context = (&raw mut *sink).cast::<c_void>();
        let trace = OpenTraceW(&mut log);
        if trace.Value == u64::MAX {
            stop();
            return Err("Windows could not read DirectX events".into());
        }
        let _ = Beep(880, 150);
        // ProcessTrace blocks until the session stops, and only then is `sink` read.
        std::thread::scope(|s| {
            s.spawn(|| ProcessTrace(&[trace], None, None));
            std::thread::sleep(length);
            stop();
        });
        let _ = CloseTrace(trace);
        let _ = Beep(660, 250);
        let frames = frame_times(std::mem::take(&mut sink.presents));
        if frames.len() < 100 {
            return Err("Almost no frames were seen. Keep Fortnite in front while it records.".into());
        }
        Ok(Run { frames })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_of_steady_and_spiky_runs() {
        let steady = Run { frames: vec![10.0; 200] }.stats().unwrap();
        assert!((steady.average - 100.0).abs() < 0.01 && (steady.low - 100.0).abs() < 0.01);
        let mut frames = vec![10.0; 198];
        frames.extend([50.0, 50.0]);
        let spiky = Run { frames }.stats().unwrap();
        assert!((spiky.low - 20.0).abs() < 0.01, "{spiky:?}");
        assert_eq!(spiky.worst_ms, 50.0);
        assert_eq!(Run::default().stats(), None);
    }

    #[test]
    fn slots_keep_spikes() {
        let mut frames = vec![5.0; 1000];
        frames[500] = 80.0;
        let slots = Run { frames }.slots(100);
        assert!(slots.len() <= 102 && slots.iter().any(|p| p[1] == 80.0));
        assert!(slots.windows(2).all(|w| w[0][0] < w[1][0]));
    }

    #[test]
    fn frame_times_use_the_busiest_swap_chain() {
        let presents = HashMap::from([(1, vec![0, 50_000]), (2, vec![200_000, 0, 100_000])]);
        assert_eq!(frame_times(presents), [10.0, 10.0]);
    }

    #[test]
    fn capture_without_the_game_explains_itself() {
        assert!(capture("not-a-real-game.exe", Duration::ZERO).unwrap_err().contains("not running"));
    }
}
