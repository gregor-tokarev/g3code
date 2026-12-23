//! On-demand telemetry for the server host. One shared sample for all connected clients.
pub(crate) mod machine;
mod process;
use crate::{CleanupReport, HostResources, Pressure, ResourceBytes};
#[cfg(unix)]
pub(crate) use process::Descendants;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::Mutex;

#[derive(Clone)]
pub(crate) struct Sampler {
    root: Arc<PathBuf>,
    cache: Arc<Mutex<Cache>>,
    cleanup: Arc<std::sync::Mutex<Option<CleanupReport>>>,
}

#[derive(Default)]
struct Cache {
    host_at: Option<Instant>,
    latest: Option<(Instant, HostResources)>,
    prev_cpu: Option<platform::CpuSnapshot>,
}

impl Sampler {
    pub fn new(root: PathBuf) -> Self {
        let cache = Cache {
            prev_cpu: platform::snapshot(),
            ..Default::default()
        };
        Self {
            root: Arc::new(root),
            cache: Arc::new(Mutex::new(cache)),
            cleanup: Default::default(),
        }
    }

    pub fn record_cleanup(&self, report: CleanupReport) {
        *self.cleanup.lock().unwrap() = Some(report);
    }

    pub async fn read(&self) -> anyhow::Result<HostResources> {
        tokio::time::timeout(Duration::from_secs(5), async {
            let mut cache = self.cache.clone().lock_owned().await;
            if let Some((when, sample)) = &cache.latest
                && when.elapsed() < Duration::from_millis(800)
            {
                return Ok(sample.clone());
            }
            let root = self.root.clone();
            let cleanup = *self.cleanup.lock().unwrap();
            // The sampler owns a separate lock. Even a stalled statfs cannot
            // queue additional filesystem probes or hold the engine lock.
            tokio::task::spawn_blocking(move || {
                let previous = cache
                    .latest
                    .take()
                    .filter(|(t, _)| t.elapsed() < Duration::from_secs(120))
                    .map(|(_, s)| s)
                    .unwrap_or_default();
                // Pressure probes compute CPU deltas from cached kernel counters
                // plus statfs. Only process counters need the faster Diagnostics cadence.
                let mut sample = if cache
                    .host_at
                    .is_none_or(|t| t.elapsed() >= Duration::from_millis(4750))
                {
                    let mut sample = platform::sample(&previous, &mut cache.prev_cpu);
                    sample.disk = storage(&root);
                    if let Some(disk) = sample.disk {
                        let below = |level, gib: f64, share: f64| {
                            let limit = (gib * 1_073_741_824.).min(disk.total as f64 * share);
                            (disk.available as f64)
                                < limit
                                    * if previous.disk_pressure >= level {
                                        1.25
                                    } else {
                                        1.
                                    }
                        };
                        sample.disk_pressure = if below(Pressure::Severe, 5., 0.05) {
                            Pressure::Severe
                        } else if below(Pressure::Elevated, 20., 0.15) {
                            Pressure::Elevated
                        } else {
                            Pressure::Normal
                        };
                    }
                    let start = chrono::Utc::now().timestamp_millis();
                    let since = previous.severe_since.unwrap_or_default();
                    let levels = sample.pressure_levels();
                    sample.severe_since = Some(std::array::from_fn(|i| {
                        (levels[i] == Pressure::Severe).then_some(since[i].unwrap_or(start))
                    }));
                    cache.host_at = Some(Instant::now());
                    sample
                } else {
                    previous
                };
                sample.processes = process::collect().map(Box::new);
                sample.cleanup = cleanup;
                cache.latest = Some((Instant::now(), sample.clone()));
                sample
            })
            .await
        })
        .await?
        .map_err(Into::into)
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn storage(path: &Path) -> Option<ResourceBytes> {
    let disk = nix::sys::statfs::statfs(path).ok()?;
    let size = disk.block_size() as u64;
    let total = disk.blocks().checked_mul(size)?;
    (total > 0).then(|| ResourceBytes {
        total,
        available: disk.blocks_available().saturating_mul(size).min(total),
    })
}
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn storage(_: &Path) -> Option<ResourceBytes> {
    None
}

// Use upstream's lower exit thresholds so gauges do not flicker near a limit.
fn grade(previous: Pressure, value: f64, warning: f64, severe: f64) -> Pressure {
    let threshold = |level, limit| {
        if previous >= level {
            limit * 0.4
        } else {
            limit
        }
    };
    if value >= threshold(Pressure::Severe, severe) {
        Pressure::Severe
    } else if value >= threshold(Pressure::Elevated, warning) {
        Pressure::Elevated
    } else {
        Pressure::Normal
    }
}

fn cpu_pressure(
    previous: Pressure,
    used: Option<f64>,
    psi: Option<f64>,
    load: Option<f64>,
) -> Pressure {
    let level = if let Some(psi) = psi {
        grade(previous, psi, 25., 60.)
    } else if let Some(load) = load {
        grade(previous, load, 1.5, 3.)
    } else {
        return previous;
    };
    let busy = |at| used.is_none_or(|n| n > if previous >= at { 0.75 } else { 0.9 });
    if level == Pressure::Severe && busy(Pressure::Severe) {
        Pressure::Severe
    } else if level >= Pressure::Elevated && busy(Pressure::Elevated) {
        Pressure::Elevated
    } else {
        Pressure::Normal
    }
}

fn percent(fraction: f64) -> u8 {
    (fraction.clamp(0., 1.) * 100.).round() as u8
}

#[cfg(target_os = "linux")]
mod platform {
    use super::*;
    use std::fs::read_to_string;

    fn field(text: &str, key: &str) -> Option<u64> {
        text.lines()
            .find_map(|line| line.strip_prefix(key))?
            .split_whitespace()
            .next()?
            .parse()
            .ok()
    }

    fn cgroup() -> Option<PathBuf> {
        let text = read_to_string("/proc/self/cgroup").ok()?;
        let relative = text.lines().find_map(|s| s.strip_prefix("0::/"))?;
        let path = Path::new(relative);
        if path
            .components()
            .any(|part| !matches!(part, std::path::Component::Normal(_)))
        {
            return None;
        }
        Some(Path::new("/sys/fs/cgroup").join(path))
    }

    fn memory(group: Option<&Path>) -> Option<ResourceBytes> {
        let info = read_to_string("/proc/meminfo").ok()?;
        let mut total = field(&info, "MemTotal:")? * 1024;
        let mut available = field(&info, "MemAvailable:")? * 1024;
        if let Some(group) = group {
            let number = |file| {
                read_to_string(group.join(file))
                    .ok()?
                    .trim()
                    .parse::<u64>()
                    .ok()
            };
            if let (Some(limit), Some(current)) = (number("memory.max"), number("memory.current")) {
                let reclaimable = read_to_string(group.join("memory.stat"))
                    .ok()
                    .and_then(|s| field(&s, "inactive_file "))
                    .unwrap_or(0);
                total = total.min(limit);
                available =
                    available.min(limit.saturating_sub(current.saturating_sub(reclaimable)));
            }
        }
        (total > 0).then_some(ResourceBytes {
            total,
            available: available.min(total),
        })
    }

    fn psi(text: &str, kind: &str, window: &str) -> Option<f64> {
        text.lines()
            .find(|s| s.starts_with(kind))?
            .split_whitespace()
            .find_map(|s| s.strip_prefix(window))?
            .parse()
            .ok()
    }

    // Use the CPUs allowed to this server. Guest times already count as user/nice.
    fn cpu() -> Option<(usize, u64, u64)> {
        let status = read_to_string("/proc/self/status").unwrap_or_default();
        let allowed = status
            .lines()
            .find_map(|s| s.strip_prefix("Cpus_allowed_list:"));
        let ranges: Vec<_> = allowed
            .unwrap_or("")
            .trim()
            .split(',')
            .filter_map(|part| {
                let (a, b) = part.split_once('-').unwrap_or((part, part));
                Some(a.parse::<usize>().ok()?..=b.parse::<usize>().ok()?)
            })
            .collect();
        let mut count = 0;
        let (mut total, mut idle) = (0, 0);
        for line in read_to_string("/proc/stat")
            .ok()?
            .lines()
            .skip(1)
            .take_while(|s| s.starts_with("cpu"))
        {
            let mut fields = line.split_whitespace();
            let id = fields.next()?.strip_prefix("cpu")?.parse().ok()?;
            if !ranges.is_empty() && !ranges.iter().any(|range| range.contains(&id)) {
                continue;
            }
            for (i, field) in fields.take(8).enumerate() {
                let ticks: u64 = field.parse().ok()?;
                total += ticks;
                if matches!(i, 3 | 4) {
                    idle += ticks;
                }
            }
            count += 1;
        }
        (count > 0).then_some((count, total, idle))
    }

    pub struct CpuSnapshot {
        at: Instant,
        cpu: Option<(usize, u64, u64)>,
        usage_usec: Option<u64>,
    }

    fn cpu_quota(group: Option<&Path>) -> Option<f64> {
        let text = read_to_string(group?.join("cpu.max")).ok()?;
        let mut values = text.split_whitespace();
        let cap = values.next()?.parse::<f64>().ok()? / values.next()?.parse::<f64>().ok()?;
        (cap > 0. && cap.is_finite()).then_some(cap)
    }

    fn cgroup_usage_usec(group: Option<&Path>, quota: Option<f64>) -> Option<u64> {
        quota?;
        field(
            &read_to_string(group?.join("cpu.stat")).ok()?,
            "usage_usec ",
        )
    }

    pub fn snapshot() -> Option<CpuSnapshot> {
        let group = cgroup();
        let quota = cpu_quota(group.as_deref());
        let usage_usec = cgroup_usage_usec(group.as_deref(), quota);
        let cpu = cpu();
        (cpu.is_some() || usage_usec.is_some()).then(|| CpuSnapshot {
            at: Instant::now(),
            cpu,
            usage_usec,
        })
    }

    pub fn sample(previous: &HostResources, prev_cpu: &mut Option<CpuSnapshot>) -> HostResources {
        let group = cgroup();
        let quota = cpu_quota(group.as_deref());
        // If no recent snapshot exists (first open, after idle, or after sleep),
        // take a brief live delta so CPU% does not average across multi-hour idle gaps.
        if prev_cpu
            .as_ref()
            .is_none_or(|p| p.at.elapsed() > Duration::from_secs(15))
        {
            *prev_cpu = snapshot();
            if prev_cpu.is_some() {
                std::thread::sleep(Duration::from_millis(150));
            }
        }
        let now_usage = cgroup_usage_usec(group.as_deref(), quota);
        let now_cpu = cpu();
        let now_at = Instant::now();
        let (count, _, _) = now_cpu.unwrap_or_default();
        let capacity = quota.unwrap_or(count as f64).min(count as f64);
        let host_idle = prev_cpu.as_ref().and_then(|p| p.cpu).zip(now_cpu).and_then(
            |((n, t, i), (count, total, idle))| {
                (count == n && total > t && idle >= i)
                    .then(|| count as f64 * (idle - i) as f64 / (total - t) as f64)
            },
        );
        let group_idle = prev_cpu.as_ref().and_then(|p| {
            let elapsed_us = now_at.saturating_duration_since(p.at).as_micros();
            if elapsed_us == 0 {
                return None;
            }
            Some(capacity - now_usage?.checked_sub(p.usage_usec?)? as f64 / elapsed_us as f64)
        });
        if now_cpu.is_some() || now_usage.is_some() {
            *prev_cpu = Some(CpuSnapshot {
                at: now_at,
                cpu: now_cpu,
                usage_usec: now_usage,
            });
        }
        let used = host_idle
            .into_iter()
            .chain(group_idle)
            .reduce(f64::min)
            .filter(|_| capacity > 0.)
            .map(|idle| (1. - idle / capacity).clamp(0., 1.));
        let cpu_count = (capacity as usize).max(1);
        let pressure = |kind: &str| {
            // CPU pressure is system-wide, gated by this server's CPU budget.
            // I/O and memory stalls in unrelated constrained groups don't count.
            group
                .as_ref()
                .filter(|_| kind != "cpu")
                .and_then(|p| read_to_string(p.join(format!("{kind}.pressure"))).ok())
                .or_else(|| {
                    (kind == "io")
                        .then(|| read_to_string("/sys/fs/cgroup/io.pressure").ok())
                        .flatten()
                })
                .or_else(|| read_to_string(format!("/proc/pressure/{kind}")).ok())
                .unwrap_or_default()
        };
        let mem = pressure("memory");
        let load = read_to_string("/proc/loadavg")
            .ok()
            .and_then(|s| s.split_whitespace().next()?.parse::<f64>().ok())
            .map(|l| l / cpu_count as f64);
        HostResources {
            cpu_count,
            cpu_percent: used.map(percent),
            memory: memory(group.as_deref()),
            memory_pressure: grade(
                previous.memory_pressure,
                psi(&mem, "some", "avg10=").unwrap_or(0.),
                10.,
                f64::INFINITY,
            )
            .max(grade(
                previous.memory_pressure,
                psi(&mem, "full", "avg10=").unwrap_or(0.),
                2.,
                10.,
            )),
            cpu_pressure: cpu_pressure(
                previous.cpu_pressure,
                used,
                psi(&pressure("cpu"), "some", "avg60="),
                load,
            ),
            io_pressure: grade(
                previous.io_pressure,
                psi(&pressure("io"), "full", "avg60=").unwrap_or(0.),
                10.,
                30.,
            ),
            ..Default::default()
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
mod platform {
    pub struct CpuSnapshot;

    pub fn snapshot() -> Option<CpuSnapshot> {
        None
    }

    pub fn sample(_: &super::HostResources, _: &mut Option<CpuSnapshot>) -> super::HostResources {
        Default::default()
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use nix::libc;
    use std::{ffi::CStr, mem::MaybeUninit, sync::LazyLock};

    // mach_host_self returns a send right. Keep just one for the lifetime
    // of the server instead of acquiring one for every poll.
    #[allow(deprecated)]
    static HOST: LazyLock<libc::mach_port_t> = LazyLock::new(|| unsafe { libc::mach_host_self() });

    fn sysctl(key: &CStr) -> Option<u64> {
        let mut bytes = [0_u8; 8];
        let mut len = bytes.len();
        // SAFETY: key is NUL-terminated, oldlen covers exactly the writable buffer.
        let status = unsafe {
            libc::sysctlbyname(
                key.as_ptr(),
                bytes.as_mut_ptr().cast(),
                &mut len,
                std::ptr::null_mut(),
                0,
            )
        };
        if status != 0 {
            return None;
        }
        match len {
            4 => Some(u32::from_ne_bytes(bytes[..4].try_into().ok()?) as u64),
            8 => Some(u64::from_ne_bytes(bytes)),
            _ => None,
        }
    }
    fn ticks() -> Option<[u32; 4]> {
        let mut data = MaybeUninit::<libc::host_cpu_load_info>::uninit();
        let mut count = libc::HOST_CPU_LOAD_INFO_COUNT;
        // SAFETY: flavor, output type, and count use the same Mach ABI.
        let status = unsafe {
            libc::host_statistics(
                *HOST,
                libc::HOST_CPU_LOAD_INFO,
                data.as_mut_ptr().cast(),
                &mut count,
            )
        };
        if status != libc::KERN_SUCCESS || count != libc::HOST_CPU_LOAD_INFO_COUNT {
            return None;
        }
        Some(unsafe { data.assume_init() }.cpu_ticks)
    }
    fn memory() -> Option<ResourceBytes> {
        let total = sysctl(c"hw.memsize").filter(|&n| n > 0)?;
        let page = sysctl(c"hw.pagesize")?;
        let mut data = MaybeUninit::<libc::vm_statistics64>::uninit();
        let mut count = libc::HOST_VM_INFO64_COUNT;
        // SAFETY: only read the structure on a successful full-length response.
        let status = unsafe {
            libc::host_statistics64(
                *HOST,
                libc::HOST_VM_INFO64,
                data.as_mut_ptr().cast(),
                &mut count,
            )
        };
        if status != libc::KERN_SUCCESS || count != libc::HOST_VM_INFO64_COUNT {
            return None;
        }
        let stats = unsafe { data.assume_init() };
        // Mach free_count includes speculative pages (unlike vm_stat).
        let available = (u64::from(stats.free_count) + u64::from(stats.inactive_count)) * page;
        Some(ResourceBytes {
            total,
            available: available.min(total),
        })
    }
    pub struct CpuSnapshot {
        at: Instant,
        ticks: [u32; 4],
    }

    pub fn snapshot() -> Option<CpuSnapshot> {
        ticks().map(|ticks| CpuSnapshot {
            at: Instant::now(),
            ticks,
        })
    }

    pub fn sample(previous: &HostResources, prev_cpu: &mut Option<CpuSnapshot>) -> HostResources {
        if prev_cpu
            .as_ref()
            .is_none_or(|p| p.at.elapsed() > Duration::from_secs(15))
        {
            *prev_cpu = snapshot();
            if prev_cpu.is_some() {
                std::thread::sleep(Duration::from_millis(150));
            }
        }
        let current = ticks();
        let before = prev_cpu.as_ref().map(|s| s.ticks);
        let used = before.zip(current).and_then(|(start, end)| {
            let elapsed = |i: usize| u64::from(end[i].wrapping_sub(start[i]));
            let total: u64 = (0..4).map(elapsed).sum();
            (total > 0).then(|| 1. - elapsed(libc::CPU_STATE_IDLE as usize) as f64 / total as f64)
        });
        if let Some(now_ticks) = current {
            *prev_cpu = Some(CpuSnapshot {
                at: Instant::now(),
                ticks: now_ticks,
            });
        }
        let cpu_count = sysctl(c"hw.logicalcpu").unwrap_or(1).max(1) as usize;
        let mut avg = 0.;
        // SAFETY: getloadavg writes one double into avg.
        let load =
            (unsafe { libc::getloadavg(&mut avg, 1) } == 1).then_some(avg / cpu_count as f64);
        HostResources {
            cpu_count,
            cpu_percent: used.map(percent),
            memory: memory(),
            memory_pressure: match sysctl(c"kern.memorystatus_vm_pressure_level") {
                Some(4..) => Pressure::Severe,
                Some(2..) => Pressure::Elevated,
                _ => Pressure::Normal,
            },
            cpu_pressure: cpu_pressure(previous.cpu_pressure, used, None, load),
            ..Default::default()
        }
    }
}
