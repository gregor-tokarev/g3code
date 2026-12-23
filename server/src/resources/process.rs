//! Follow parent-child links from this process, never enumerate unrelated PIDs.
use crate::{ProcessCounters, ProcessSnapshot};
use std::time::Instant;

const LIMIT: usize = 64;

// Some providers give every shell its own process group. Capture the tree
// *before* asking the provider to interrupt, while parent links still exist.
// Check birth times again before signalling a possibly reparented process.
#[cfg(unix)]
#[derive(Default)]
pub(crate) struct Descendants(std::collections::HashMap<u32, u64>);

#[cfg(unix)]
impl Descendants {
    pub fn capture(&mut self, root: u32) {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        {
            let mut sample = ProcessSnapshot::default();
            let Some(mut reader) = platform::Reader::open(&mut sample) else {
                return;
            };
            // Previously captured shells may have been reparented while
            // interrupting the provider. Follow their children too, but only
            // if this is still the same process.
            let mut queue = vec![root];
            queue.extend(self.0.iter().filter_map(|(&pid, &birth)| {
                reader
                    .read(pid, None)
                    .filter(|p| p.start_ticks == birth)
                    .map(|_| pid)
            }));
            let mut visited = std::collections::HashSet::new();
            while let Some(parent) = queue.pop() {
                if !visited.insert(parent) {
                    continue;
                }
                for pid in reader.children(parent, false) {
                    if pid > 1
                        && let Some(child) = reader.read(pid, Some(parent))
                    {
                        self.0.insert(pid, child.start_ticks);
                        queue.push(pid);
                    }
                }
            }
        }
    }

    pub fn signal(&self, signal: nix::sys::signal::Signal) {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        {
            use nix::{sys::signal::kill, unistd::Pid};
            let mut sample = ProcessSnapshot::default();
            let Some(mut reader) = platform::Reader::open(&mut sample) else {
                return;
            };
            for (&pid, &start) in &self.0 {
                if reader
                    .read(pid, None)
                    .is_some_and(|p| p.start_ticks == start)
                {
                    let _ = kill(Pid::from_raw(pid as i32), signal);
                }
            }
        }
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(super) fn collect() -> Option<ProcessSnapshot> {
    let started = Instant::now();
    let mut sample = ProcessSnapshot::default();
    let mut reader = platform::Reader::open(&mut sample)?;
    let mut queue = vec![(std::process::id(), None)];
    let mut index = 0;
    while let Some(&(pid, parent)) = queue.get(index) {
        index += 1;
        let Some(mut row) = reader.read(pid, parent) else {
            parent?;
            reader.sample.skipped += 1;
            continue;
        };
        row.name
            .retain(|c| !c.is_control() && c != '/' && c != '\\');
        reader.sample.rows.push(row);
        for child in reader.children(pid, true) {
            if queue.len() == LIMIT {
                reader.sample.limited = true;
                break;
            }
            if !queue.iter().any(|(p, _)| *p == child) {
                queue.push((child, Some(pid)));
            }
        }
    }
    sample.at_ms = chrono::Utc::now().timestamp_millis();
    sample.elapsed_us = started.elapsed().as_micros() as u64;
    Some(sample)
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub(super) fn collect() -> Option<ProcessSnapshot> {
    None
}

#[cfg(target_os = "linux")]
mod platform {
    use super::*;
    use nix::libc;
    use std::{fs, path::Path};

    pub(super) struct Reader<'a> {
        pub sample: &'a mut ProcessSnapshot,
        hz: u64,
        tasks: usize,
    }

    impl<'a> Reader<'a> {
        pub fn open(sample: &'a mut ProcessSnapshot) -> Option<Self> {
            // SAFETY: sysconf takes a scalar selector and no pointers.
            let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
            sample.on_battery = fs::read_dir("/sys/class/power_supply")
                .ok()
                .into_iter()
                .flatten()
                .flatten()
                .take(16)
                .find_map(
                    |s| match fs::read_to_string(s.path().join("status")).ok()?.trim() {
                        "Discharging" => Some(true),
                        "Charging" | "Full" => Some(false),
                        _ => None,
                    },
                );
            (hz > 0).then_some(Self {
                sample,
                hz: hz as u64,
                tasks: 512,
            })
        }

        fn proc_file(&mut self, path: impl AsRef<Path>) -> Option<String> {
            let start = Instant::now();
            let bytes = fs::read(path).ok()?;
            self.sample.proc_read_us += start.elapsed().as_micros() as u64;
            self.sample.proc_reads += 1;
            self.sample.proc_bytes += bytes.len() as u64;
            Some(String::from_utf8_lossy(&bytes).into_owned())
        }

        pub fn read(&mut self, pid: u32, parent: Option<u32>) -> Option<ProcessCounters> {
            let stat = self.proc_file(format!("/proc/{pid}/stat"))?;
            // comm can itself contain spaces and parentheses. Index from field 3 (state).
            let (name, fields) = stat.split_once('(')?.1.rsplit_once(')')?;
            let fields = fields.split_whitespace().collect::<Vec<_>>();
            let number = |index: usize| fields.get(index)?.parse::<u64>().ok();
            if parent.is_some_and(|p| number(1) != Some(u64::from(p))) {
                return None;
            }
            let status = self.proc_file(format!("/proc/{pid}/status"))?;
            let io = self
                .proc_file(format!("/proc/{pid}/io"))
                .unwrap_or_default();
            let field = |data: &str, key: &str| {
                data.lines()
                    .find_map(|s| s.strip_prefix(key))?
                    .split_whitespace()
                    .next()?
                    .parse::<u64>()
                    .ok()
            };
            Some(ProcessCounters {
                pid,
                parent,
                name: name.to_owned(),
                start_ticks: number(19)?,
                cpu_us: (number(11)? + number(12)?) * 1_000_000 / self.hz,
                resident: field(&status, "VmRSS:").map(|v| v * 1024),
                peak: field(&status, "VmHWM:").map(|v| v * 1024),
                read_bytes: field(&io, "read_bytes:"),
                write_bytes: field(&io, "write_bytes:"),
            })
        }

        pub fn children(&mut self, pid: u32, sampling: bool) -> Vec<u32> {
            let mut ids = Vec::new();
            let Ok(tasks) = fs::read_dir(format!("/proc/{pid}/task")) else {
                self.sample.skipped += 1;
                return ids;
            };
            // Only telemetry has a probe budget. Stop must visit the shells
            // of every worker, including large build pools.
            for task in tasks.flatten() {
                if sampling && self.tasks == 0 {
                    self.sample.limited = true;
                    break;
                }
                if sampling {
                    self.tasks -= 1;
                }
                if let Some(data) = self.proc_file(task.path().join("children")) {
                    ids.extend(
                        data.split_whitespace()
                            .filter_map(|id| id.parse::<u32>().ok())
                            .take(if sampling { LIMIT } else { usize::MAX }),
                    );
                    if sampling && ids.len() >= LIMIT {
                        break;
                    }
                } else {
                    self.sample.skipped += 1;
                }
            }
            ids.sort_unstable();
            ids
        }
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use nix::libc;
    use std::mem::MaybeUninit;

    pub(super) struct Reader<'a> {
        pub sample: &'a mut ProcessSnapshot,
        timebase: (u32, u32),
    }

    impl<'a> Reader<'a> {
        #[allow(
            deprecated,
            reason = "Use the Mach timebase ABI already provided by libc"
        )]
        pub fn open(sample: &'a mut ProcessSnapshot) -> Option<Self> {
            let mut timebase = libc::mach_timebase_info { numer: 0, denom: 0 };
            // SAFETY: the output pointer points to a writable timebase struct.
            let result = unsafe { libc::mach_timebase_info(&mut timebase) };
            (result == 0 && timebase.denom > 0).then_some(Self {
                sample,
                timebase: (timebase.numer, timebase.denom),
            })
        }

        pub fn read(&mut self, pid: u32, parent: Option<u32>) -> Option<ProcessCounters> {
            let mut info = MaybeUninit::<libc::proc_bsdinfo>::uninit();
            let size = size_of::<libc::proc_bsdinfo>() as i32;
            // SAFETY: both calls provide the structure selected by their flavor
            // and only read the initialized output after a successful call.
            let info = unsafe {
                if libc::proc_pidinfo(
                    pid as i32,
                    libc::PROC_PIDTBSDINFO,
                    0,
                    info.as_mut_ptr().cast(),
                    size,
                ) != size
                {
                    return None;
                }
                info.assume_init()
            };
            if parent.is_some_and(|p| info.pbi_ppid != p) {
                return None;
            }
            let mut usage = MaybeUninit::<libc::rusage_info_v2>::uninit();
            let usage = unsafe {
                if libc::proc_pid_rusage(
                    pid as i32,
                    libc::RUSAGE_INFO_V2,
                    usage.as_mut_ptr().cast(),
                ) != 0
                {
                    return None;
                }
                usage.assume_init()
            };
            let name: Vec<u8> = info
                .pbi_comm
                .into_iter()
                .take_while(|x| *x != 0)
                .map(|c| c as u8)
                .collect();
            let ticks = u128::from(usage.ri_user_time) + u128::from(usage.ri_system_time);
            let nanos = ticks * u128::from(self.timebase.0) / u128::from(self.timebase.1);
            Some(ProcessCounters {
                pid,
                parent,
                name: String::from_utf8_lossy(&name).into_owned(),
                start_ticks: usage.ri_proc_start_abstime,
                cpu_us: (nanos / 1000) as u64,
                resident: Some(usage.ri_resident_size),
                peak: None,
                read_bytes: Some(usage.ri_diskio_bytesread),
                write_bytes: Some(usage.ri_diskio_byteswritten),
            })
        }

        pub fn children(&mut self, pid: u32, sampling: bool) -> Vec<u32> {
            let mut ids = vec![0u32; LIMIT];
            loop {
                // SAFETY: the buffer size is in bytes, the return value is a PID count.
                let count = unsafe {
                    libc::proc_listchildpids(
                        pid as i32,
                        ids.as_mut_ptr().cast(),
                        size_of_val(ids.as_slice()) as i32,
                    )
                };
                if count < 0 {
                    self.sample.skipped += 1;
                    return Vec::new();
                }
                if sampling || (count as usize) < ids.len() {
                    ids.truncate(count as usize);
                    return ids;
                }
                ids.resize(ids.len() * 2, 0);
            }
        }
    }
}
