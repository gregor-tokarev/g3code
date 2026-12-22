//! Best-effort detection at server startup. The desktop can override this
//! with its existing machine icon preference, including on remote hosts.
use crate::protocol::MachineKind::{self, *};

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn apple(name: &str) -> Option<MachineKind> {
    let name = name
        .split_whitespace()
        .collect::<String>()
        .to_ascii_lowercase();
    if name.starts_with("macmini") {
        Some(MacMini)
    } else if name.starts_with("macstudio") {
        Some(MacStudio)
    } else if name.starts_with("macbook") {
        Some(Laptop)
    } else if name.starts_with("imac") || name.starts_with("macpro") {
        Some(Desktop)
    } else {
        None
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn detect() -> MachineKind {
    fn probe(executable: &str, args: &[&str]) -> Option<String> {
        let result = std::process::Command::new(executable)
            .args(args)
            .output()
            .ok()?;
        result
            .status
            .success()
            .then(|| String::from_utf8_lossy(&result.stdout).into_owned())
    }

    // Apple silicon model numbers can be opaque (e.g. Mac16,10).
    probe("/usr/sbin/ioreg", &["-rd1", "-n", "product"])
        .and_then(|s| {
            let (_, name) = s.split_once("\"product-name\"")?;
            apple(name.split('"').nth(1)?)
        })
        .or_else(|| apple(&probe("/usr/sbin/sysctl", &["-n", "hw.model"])?))
        .unwrap_or(Unknown)
}

#[cfg(target_os = "linux")]
pub(crate) fn detect() -> MachineKind {
    use std::fs::read_to_string;
    // WSL2 exposes a virtual chassis as well.
    if read_to_string("/proc/sys/kernel/osrelease")
        .is_ok_and(|s| s.to_ascii_lowercase().contains("microsoft"))
    {
        return Linux;
    }
    let dmi = |name: &str| read_to_string(format!("/sys/class/dmi/id/{name}")).unwrap_or_default();
    let product = dmi("product_name");
    let identity = format!("{} {product}", dmi("sys_vendor")).to_ascii_lowercase();
    if [
        "qemu",
        "kvm",
        "bochs",
        "vmware",
        "virtualbox",
        "innotek",
        "xen",
        "parallels",
        "amazon ec2",
        "google compute engine",
        "digitalocean",
        "hetzner",
        "linode",
        "vultr",
        "scaleway",
        "openstack",
        "cloud",
        "virtual machine",
    ]
    .iter()
    .any(|&marker| identity.contains(marker))
    {
        return Cloud;
    }
    apple(&product).unwrap_or_else(|| match dmi("chassis_type").trim().parse::<u8>() {
        Ok(3..=7 | 13 | 15 | 16 | 35) => Desktop,
        Ok(8..=10 | 14 | 31 | 32) => Laptop,
        Ok(17..=24 | 28) => Server,
        _ => Unknown,
    })
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub(crate) fn detect() -> MachineKind {
    Unknown
}
