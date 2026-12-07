//! Fan/power state, read through the in-kernel alienware-wmi driver's sysfs nodes.
//!
//! Read-only on purpose. 0.4.0 also wrote the power mode and fan boost through
//! these nodes, and within two days the EC wedged: GPU fan stuck off and the
//! AW-ELC keyboard controller in echo mode, both surviving into Windows until
//! a full power drain (2026-12-04, see protocol.md). The old acpi_call path
//! cannot load under Secure Boot, so there is no write path left that is known
//! to be safe; the EC's own automatic fan control is what runs on Linux.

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

/// Why every write is refused: the message `g15 power` / `fan boost` print.
pub const WRITES_DISABLED: &str = "power mode and fan boost control is disabled: writing them \
through alienware_wmi wedged the EC (GPU fan stuck off, keyboard LEDs dead until a full power \
drain). The EC controls the fans on its own; use AWCC in Windows for G-Mode. See protocol.md";

pub fn set_power_mode(_mode: u8) -> io::Result<()> {
    Err(io::Error::other(WRITES_DISABLED))
}

/// Raw WMAX boost value (0-100 on this model): the driver passes it through as-is.
pub fn fan_boost(fan: u8) -> io::Result<u32> {
    read_u32(&hwmon_file(&format!("fan{}_boost", fan + 1))?)
}

pub fn set_fan_boost(_fan: u8, _boost: u8) -> io::Result<()> {
    Err(io::Error::other(WRITES_DISABLED))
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
    fn writes_never_reach_the_ec() {
        for (_, mode) in POWER_MODES {
            assert!(set_power_mode(mode).is_err());
        }
        assert!(set_fan_boost(0, 0).is_err());
        assert!(set_fan_boost(1, 100).is_err());
    }
}
