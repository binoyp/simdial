//! Serial port discovery and automatic detection of the supported boards.

use serialport::{SerialPortInfo, SerialPortType};
use std::path::Path;

/// SIMCom SIM7600 family in its default USB composition.
const SIM7600_VID: u16 = 0x1e0e;
const SIM7600_PID: u16 = 0x9001;
const SIM7600_AT_INTERFACE: u8 = 3;
const SIM7600_AUDIO_INTERFACE: u8 = 4;

/// Stable names created by the udev rule described in the README.
const SIM7600_AT_LINK: &str = "/dev/sim7600-at";
const SIM7600_AUDIO_LINK: &str = "/dev/sim7600-audio";

/// USB-UART bridges the A6 is commonly wired to: (vendor, product, interface).
/// `None` for the interface means any.
const UART_BRIDGES: [(u16, u16, Option<u8>); 5] = [
    (0x2e8a, 0x10b6, Some(2)), // Waveshare RP2350-GEEK running a CircuitPython bridge (data port)
    (0x2e8a, 0x000c, Some(1)), // Raspberry Pi Debug Probe (CMSIS-DAP + UART)
    (0x10c4, 0xea60, None),    // Silicon Labs CP210x
    (0x1a86, 0x7523, None),    // WCH CH340
    (0x0403, 0x6001, None),    // FTDI FT232R
];

#[derive(Clone, Debug, PartialEq)]
pub struct PortChoice {
    pub path: String,
    pub label: String,
}

fn usb(info: &SerialPortInfo) -> Option<(u16, u16, Option<u8>, Option<String>)> {
    match &info.port_type {
        SerialPortType::UsbPort(u) => Some((u.vid, u.pid, u.interface, u.product.clone())),
        _ => None,
    }
}

fn find(vid: u16, pid: u16, interface: Option<u8>) -> Option<String> {
    let mut ports = serialport::available_ports().unwrap_or_default();
    ports.sort_by(|a, b| a.port_name.cmp(&b.port_name));
    ports.into_iter().find_map(|p| {
        let (v, d, i, _) = usb(&p)?;
        (v == vid && d == pid && (interface.is_none() || i == interface)).then_some(p.port_name)
    })
}

pub fn sim7600_at() -> Option<String> {
    if Path::new(SIM7600_AT_LINK).exists() {
        return Some(SIM7600_AT_LINK.into());
    }
    find(SIM7600_VID, SIM7600_PID, Some(SIM7600_AT_INTERFACE))
}

pub fn sim7600_audio() -> Option<String> {
    if Path::new(SIM7600_AUDIO_LINK).exists() {
        return Some(SIM7600_AUDIO_LINK.into());
    }
    find(SIM7600_VID, SIM7600_PID, Some(SIM7600_AUDIO_INTERFACE))
}

pub fn a6() -> Option<String> {
    UART_BRIDGES.iter().find_map(|&(vid, pid, interface)| find(vid, pid, interface))
}

/// Linux lists dozens of legacy `ttyS` slots whether or not a UART exists
/// behind them. Sysfs reports type 0 for the empty ones.
fn is_phantom(path: &str) -> bool {
    let Some(name) = path.strip_prefix("/dev/").filter(|n| n.starts_with("ttyS")) else { return false };
    std::fs::read_to_string(format!("/sys/class/tty/{name}/type")).map(|t| t.trim() == "0").unwrap_or(false)
}

/// Every usable serial port on the system, with a short human-readable description.
pub fn list() -> Vec<PortChoice> {
    let mut ports = serialport::available_ports().unwrap_or_default();
    ports.sort_by(|a, b| a.port_name.cmp(&b.port_name));
    ports
        .into_iter()
        .filter(|p| !is_phantom(&p.port_name))
        .map(|p| {
            let label = match usb(&p) {
                Some((vid, pid, interface, product)) => {
                    let name = product.unwrap_or_else(|| format!("USB {vid:04x}:{pid:04x}"));
                    match interface {
                        Some(i) => format!("{name} · interface {i}"),
                        None => name,
                    }
                }
                None => "Serial port".to_string(),
            };
            PortChoice { path: p.port_name, label }
        })
        .collect()
}
