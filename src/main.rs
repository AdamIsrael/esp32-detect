use std::process::ExitCode;

use clap::Parser;
use espflash::{
    connection::{Connection, ResetAfterOperation, ResetBeforeOperation},
    flasher::{DeviceInfo, Flasher},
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
            Ok(info) => print_info(&info, &usb),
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

/// Resets the chip into its ROM bootloader, reads its details, then resets it back into
/// its firmware. Nothing is written to flash.
fn probe(port_name: &str, usb: &UsbPortInfo) -> Result<DeviceInfo, espflash::Error> {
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
    flasher.connection().reset_after(true, chip)?;

    Ok(info)
}

fn print_info(info: &DeviceInfo, usb: &UsbPortInfo) {
    let revision = info
        .revision
        .map(|(major, minor)| format!(" (rev v{major}.{minor})"))
        .unwrap_or_default();
    println!("  Chip:     {}{revision}", info.chip);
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
