//! Best-effort board identification from the USB descriptor the board presents.
//!
//! The chip itself has no idea what board it is soldered to, so this can only go on what
//! the USB side reports. Boards that use a generic USB-serial bridge are reported as such
//! rather than guessed at.

use serialport::UsbPortInfo;

const ESPRESSIF: u16 = 0x303a;
const SILICON_LABS: u16 = 0x10c4;
const WCH: u16 = 0x1a86;
const FTDI: u16 = 0x0403;
const ADAFRUIT: u16 = 0x239a;
const SEEED: u16 = 0x2886;

/// Vendors whose USB IDs show up on ESP32 boards, either as the board maker or the
/// USB-serial bridge chip.
pub fn is_likely_esp(vid: u16) -> bool {
    matches!(vid, ESPRESSIF | SILICON_LABS | WCH | FTDI | ADAFRUIT | SEEED)
}

pub fn guess(usb: &UsbPortInfo) -> String {
    let product = usb.product.as_deref().unwrap_or("").trim();

    match (usb.vid, usb.pid) {
        // Board makers with their own USB IDs: the product string usually names the board.
        (ADAFRUIT, _) => vendor_board("Adafruit", product),
        (SEEED, _) => vendor_board("Seeed Studio", product),

        // Espressif's built-in USB-Serial/JTAG (ESP32-S3, C3, C6, H2, ...): no bridge chip.
        (ESPRESSIF, 0x1001) => {
            "board using the chip's native USB (no bridge chip; maker unknown)".to_string()
        }
        // Other Espressif-VID devices are firmware-defined (TinyUSB, Arduino, M5Stack, ...).
        (ESPRESSIF, _) if !product.is_empty() => format!("{product} (from USB product string)"),
        (ESPRESSIF, _) => "board using the chip's native USB (maker unknown)".to_string(),

        (SILICON_LABS, _) => generic("CP210x"),
        (WCH, 0x55d4) => generic("CH9102"),
        (WCH, _) => generic("CH340"),
        (FTDI, 0x6010) => "likely an ESP-WROVER-KIT or ESP-Prog (FTDI FT2232 bridge)".to_string(),
        (FTDI, _) => generic("FTDI"),

        _ => "unknown".to_string(),
    }
}

fn vendor_board(vendor: &str, product: &str) -> String {
    if product.is_empty() {
        format!("{vendor} board (model not reported)")
    } else {
        format!("{vendor} {product} (from USB product string)")
    }
}

fn generic(bridge: &str) -> String {
    format!("generic dev board, {bridge} USB-serial bridge")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usb(vid: u16, pid: u16, product: Option<&str>) -> UsbPortInfo {
        UsbPortInfo {
            vid,
            pid,
            serial_number: None,
            manufacturer: None,
            product: product.map(str::to_string),
        }
    }

    #[test]
    fn vendor_product_string_names_the_board() {
        let got = guess(&usb(SEEED, 0x0056, Some("XIAO ESP32S3")));
        assert_eq!(got, "Seeed Studio XIAO ESP32S3 (from USB product string)");
    }

    #[test]
    fn bridge_chips_are_reported_as_generic() {
        assert!(guess(&usb(SILICON_LABS, 0xea60, Some("CP2102 USB to UART"))).contains("CP210x"));
        assert!(guess(&usb(WCH, 0x7523, None)).contains("CH340"));
        assert!(guess(&usb(WCH, 0x55d4, None)).contains("CH9102"));
    }

    #[test]
    fn non_esp_vendors_are_skipped() {
        assert!(!is_likely_esp(0x05ac)); // Apple
        assert!(is_likely_esp(ESPRESSIF));
    }
}
