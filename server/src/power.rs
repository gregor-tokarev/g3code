//! Host power information shared by the desktop and unattended repository refreshes.
use std::{
    process::Stdio,
    sync::LazyLock,
    time::{Duration, Instant},
};

#[derive(Default, Clone, Copy)]
pub struct Power {
    pub locked: bool,
    pub low: bool,
    pub battery: bool,
}

const CACHE_TTL: Duration = Duration::from_secs(5);
static CACHE: LazyLock<tokio::sync::Mutex<Option<(Instant, Power)>>> =
    LazyLock::new(|| tokio::sync::Mutex::new(None));

async fn read_status(cmd: &str, args: &[&str]) -> String {
    let command = tokio::process::Command::new(cmd)
        .args(args)
        .env_remove("G3_TOKEN")
        .env_remove("G3_READ_TOKEN")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .output();
    match tokio::time::timeout(Duration::from_secs(2), command).await {
        Ok(Ok(status)) if status.status.success() => {
            String::from_utf8_lossy(&status.stdout).trim().to_owned()
        }
        _ => String::new(),
    }
}

pub async fn read_power() -> Power {
    let mut cache = CACHE.lock().await;
    if let Some((at, power)) = *cache
        && at.elapsed() < CACHE_TTL
    {
        return power;
    }
    let power = read_power_uncached().await;
    *cache = Some((Instant::now(), power));
    power
}

#[cfg(not(target_os = "macos"))]
async fn read_power_uncached() -> Power {
    let session = std::env::var("XDG_SESSION_ID").unwrap_or_else(|_| "auto".into());
    let session_args = ["show-session", &session, "-p", "LockedHint", "--value"];
    let (locked_out, low_out, battery) = tokio::join!(
        read_status("/usr/bin/loginctl", &session_args),
        read_status("/usr/bin/powerprofilesctl", &["get"]),
        async {
            tokio::task::spawn_blocking(|| {
                std::fs::read_dir("/sys/class/power_supply")
                    .into_iter()
                    .flatten()
                    .flatten()
                    .any(|d| {
                        std::fs::read_to_string(d.path().join("status"))
                            .is_ok_and(|v| v.trim() == "Discharging")
                    })
            })
            .await
            .unwrap_or(false)
        },
    );
    Power {
        locked: locked_out == "yes",
        low: low_out == "power-saver",
        battery,
    }
}

#[cfg(target_os = "macos")]
async fn read_power_uncached() -> Power {
    let (batt, settings, root) = tokio::join!(
        read_status("/usr/bin/pmset", &["-g", "batt"]),
        read_status("/usr/bin/pmset", &["-g"]),
        read_status("/usr/sbin/ioreg", &["-n", "Root", "-d1"]),
    );
    let battery = batt.contains("Battery Power");
    let low = settings
        .lines()
        .any(|l| l.trim().starts_with("lowpowermode") && l.trim().ends_with('1'));
    let locked = root.contains("\"CGSSessionScreenIsLocked\"=Yes");
    Power {
        locked,
        low,
        battery,
    }
}
