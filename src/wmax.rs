//! Fan/power control through the in-kernel alienware-wmi driver's sysfs nodes.
//! The driver issues the same WMAX calls this module used to send through
//! /proc/acpi/call, but it ships signed with the kernel, so it loads under
//! Secure Boot where the out-of-tree acpi_call module is refused.
//! Reads need no privileges; writes need root (the nodes are 0644).

use crate::hwmon;
use std::fs;
use std::io;
use std::path::Path;

/// g15 mode names with their WMAX codes, kept so `g15 power` / `info` print
/// the same values as before.
pub const POWER_MODES: [(&str, u8); 5] = [
    ("balanced", 0xA0),
    ("performance", 0xA1),
    ("quiet", 0xA3),
    ("battery", 0xA5),
    ("gmode", 0xAB),
];

// Inverse of hwmon::mode_for_profile. The driver's G-series quirk makes its
// `performance` profile G-Mode (0xAB) and plain performance `balanced-performance`.
const PROFILES: [&str; 5] = ["quiet", "balanced", "balanced-performance", "performance", "low-power"];

fn write(path: &Path, value: &str) -> io::Result<()> {
    fs::write(path, value).map_err(|e| match e.kind() {
        io::ErrorKind::PermissionDenied => io::Error::other("needs root (sudo)"),
        io::ErrorKind::NotFound => io::Error::other(format!(
            "{} missing — is the alienware_wmi driver loaded?",
            path.display()
        )),
        _ => e,
    })
}

fn read_u32(path: &Path) -> io::Result<u32> {
    let text = fs::read_to_string(path)?;
    text.trim()
        .parse()
        .map_err(|_| io::Error::other(format!("unparseable {}: {text}", path.display())))
}

fn profile_node() -> io::Result<std::path::PathBuf> {
    hwmon::profile_node().ok_or_else(|| {
        io::Error::other("no alienware-wmi platform profile — is the alienware_wmi driver loaded?")
    })
}

fn hwmon_file(name: &str) -> io::Result<std::path::PathBuf> {
    Ok(hwmon::find()?.join(name))
}

pub fn get_power_mode() -> io::Result<u32> {
    let profile = fs::read_to_string(profile_node()?)?;
    let profile = profile.trim();
    hwmon::mode_for_profile(profile)
        .and_then(|name| POWER_MODES.iter().find(|(n, _)| *n == name))
        .map(|(_, code)| *code as u32)
        .ok_or_else(|| io::Error::other(format!("profile '{profile}' has no g15 mode")))
}

pub fn set_power_mode(mode: u8) -> io::Result<()> {
    let name = POWER_MODES
        .iter()
        .find(|(_, c)| *c == mode)
        .map(|(n, _)| *n)
        .ok_or_else(|| io::Error::other(format!("unknown mode {mode:#x}")))?;
    let profile = PROFILES
        .iter()
        .find(|p| hwmon::mode_for_profile(p) == Some(name))
        .expect("every POWER_MODES name has a profile");
    write(&profile_node()?, profile)
}

/// Raw WMAX boost value (0-100 on this model): the driver passes it through as-is.
pub fn fan_boost(fan: u8) -> io::Result<u32> {
    read_u32(&hwmon_file(&format!("fan{}_boost", fan + 1))?)
}

pub fn set_fan_boost(fan: u8, boost: u8) -> io::Result<()> {
    write(&hwmon_file(&format!("fan{}_boost", fan + 1))?, &boost.to_string())
}

pub fn fan_rpm(fan: u8) -> io::Result<u32> {
    read_u32(&hwmon_file(&format!("fan{}_input", fan + 1))?)
}

pub fn cpu_temp() -> io::Result<u32> {
    Ok(read_u32(&hwmon_file("temp1_input")?)? / 1000)
}

pub fn gpu_temp() -> io::Result<u32> {
    Ok(read_u32(&hwmon_file("temp2_input")?)? / 1000)
}

pub fn laptop_model() -> io::Result<String> {
    Ok(fs::read_to_string("/sys/class/dmi/id/product_name")?.trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_mode_round_trips_through_a_profile() {
        for (name, _) in POWER_MODES {
            let profile = PROFILES.iter().find(|p| hwmon::mode_for_profile(p) == Some(name));
            assert!(profile.is_some(), "{name} has no profile");
        }
    }
}
