use std::process::ExitCode;

use clap::Parser;
use espflash::{
    connection::{Connection, ResetAfterOperation, ResetBeforeOperation},
    flasher::{DeviceInfo, Flasher},
    target::Chip,
};
use serialport::{FlowControl, SerialPortType, UsbPortInfo};

mod board;

/// Identify the ESP32 chip (and, best effort, the board) on a serial port.
#[derive(Parser)]
#[command(version)]
struct Args {
    /// Serial port to probe. Without this, every port that looks like an ESP32 is probed.
    #[arg(short, long)]
    port: Option<String>,
}

fn main() -> ExitCode {
    let args = Args::parse();

    let ports = match find_ports(args.port.as_deref()) {
        Ok(ports) => ports,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };

    if ports.is_empty() {
        eprintln!("No ESP32-looking USB serial ports found. Is the board plugged in?");
        return ExitCode::FAILURE;
    }

    let mut failed = false;
    for (name, usb) in ports {
        println!("{name}");
        match probe(&name, &usb) {
            Ok(probed) => print_info(&probed, &usb),
            Err(e) => {
                failed = true;
                println!("  Error:  {e}");
                println!("          (if this keeps happening, hold BOOT while it connects)");
            }
        }
        println!();
    }

    if failed { ExitCode::FAILURE } else { ExitCode::SUCCESS }
}

/// Returns (port name, USB descriptor) pairs to probe.
fn find_ports(wanted: Option<&str>) -> Result<Vec<(String, UsbPortInfo)>, serialport::Error> {
    let ports = serialport::available_ports()?
        .into_iter()
        .filter_map(|p| match p.port_type {
            SerialPortType::UsbPort(usb) => Some((p.port_name, usb)),
            _ => None,
        });

    if let Some(wanted) = wanted {
        let usb = ports
            .into_iter()
            .find(|(name, _)| name == wanted)
            .map(|(_, usb)| usb)
            .unwrap_or(UsbPortInfo {
                vid: 0,
                pid: 0,
                serial_number: None,
                manufacturer: None,
                product: None,
            });
        return Ok(vec![(wanted.to_string(), usb)]);
    }

    Ok(ports
        // macOS lists every device twice, as /dev/tty.* and /dev/cu.*; cu.* is the one to open.
        .filter(|(name, _)| !name.starts_with("/dev/tty."))
        .filter(|(_, usb)| board::is_likely_esp(usb.vid))
        .collect())
}

struct Probed {
    info: DeviceInfo,
    /// Exact part name, where the family name alone is ambiguous (original ESP32 only).
    variant: Option<&'static str>,
}

/// Resets the chip into its ROM bootloader, reads its details, then resets it back into
/// its firmware. Nothing is written to flash.
fn probe(port_name: &str, usb: &UsbPortInfo) -> Result<Probed, espflash::Error> {
    let serial = serialport::new(port_name, 115_200)
        .flow_control(FlowControl::None)
        .open_native()?;

    let connection = Connection::new(
        serial,
        usb.clone(),
        ResetAfterOperation::HardReset,
        ResetBeforeOperation::DefaultReset,
        115_200,
    );
    let mut flasher = Flasher::connect(connection, true, false, false, None, None)?;
    let info = flasher.device_info()?;

    let chip = flasher.chip();
    let variant = match chip {
        Chip::Esp32 => {
            // The package version lives in eFuse block 0, word 3 (same bits esptool reads).
            let word3 = chip.read_efuse_raw(flasher.connection(), 0, 3)?;
            let pkg_version = ((word3 >> 9) & 0x7) | (((word3 >> 2) & 0x1) << 3);
            esp32_variant(pkg_version, info.revision, &info.features)
        }
        _ => None,
    };
    flasher.connection().reset_after(true, chip)?;

    Ok(Probed { info, variant })
}

/// Maps the original ESP32's eFuse package version to the exact part name, following
/// esptool's `get_chip_description`.
fn esp32_variant(
    pkg_version: u32,
    revision: Option<(u32, u32)>,
    features: &[String],
) -> Option<&'static str> {
    let single_core = features.iter().any(|f| f == "Single Core");
    let rev3 = matches!(revision, Some((3, _)));

    Some(match pkg_version {
        0 if single_core => "ESP32-S0WDQ6",
        0 if rev3 => "ESP32-D0WDQ6-V3",
        0 => "ESP32-D0WDQ6",
        1 if single_core => "ESP32-S0WD",
        1 if rev3 => "ESP32-D0WD-V3",
        1 => "ESP32-D0WD",
        2 => "ESP32-D2WD",
        4 => "ESP32-U4WDH",
        5 if rev3 => "ESP32-PICO-V3",
        5 => "ESP32-PICO-D4",
        6 => "ESP32-PICO-V3-02",
        7 => "ESP32-D0WDR2-V3",
        _ => return None,
    })
}

fn print_info(probed: &Probed, usb: &UsbPortInfo) {
    let info = &probed.info;
    let revision = info
        .revision
        .map(|(major, minor)| format!(" (rev v{major}.{minor})"))
        .unwrap_or_default();
    match probed.variant {
        Some(variant) => println!("  Chip:     {variant}{revision}"),
        None => println!("  Chip:     {}{revision}", info.chip),
    }
    if let Some(mac) = &info.mac_address {
        println!("  MAC:      {mac}");
    }
    println!("  Flash:    {}", info.flash_size);
    println!("  Crystal:  {}", info.crystal_frequency);
    if !info.features.is_empty() {
        println!("  Features: {}", info.features.join(", "));
    }
    println!("  Board:    {}", board::guess(usb));
    println!(
        "  USB:      {:04x}:{:04x} {} {}",
        usb.vid,
        usb.pid,
        usb.manufacturer.as_deref().unwrap_or(""),
        usb.product.as_deref().unwrap_or(""),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn features(list: &[&str]) -> Vec<String> {
        list.iter().map(|f| f.to_string()).collect()
    }

    #[test]
    fn rev3_d0wd_is_the_v3_part() {
        let f = features(&["WiFi", "BT", "Dual Core"]);
        assert_eq!(esp32_variant(1, Some((3, 1)), &f), Some("ESP32-D0WD-V3"));
        assert_eq!(esp32_variant(1, Some((1, 0)), &f), Some("ESP32-D0WD"));
    }

    #[test]
    fn single_core_parts_use_s_prefix() {
        let f = features(&["WiFi", "Single Core"]);
        assert_eq!(esp32_variant(0, Some((3, 0)), &f), Some("ESP32-S0WDQ6"));
    }

    #[test]
    fn unknown_package_falls_back_to_family_name() {
        assert_eq!(esp32_variant(3, Some((3, 1)), &[]), None);
    }
}
