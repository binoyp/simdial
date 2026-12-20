//! The byte transport underneath the AT driver: a real serial port or the simulator.

use std::io::{self, Read, Write};
use std::time::Duration;

pub trait Link: Send {
    fn write_all(&mut self, data: &[u8]) -> io::Result<()>;
    /// Reads whatever arrives within `timeout`. `Ok(0)` means nothing arrived.
    fn read(&mut self, buf: &mut [u8], timeout: Duration) -> io::Result<usize>;
}

pub struct SerialLink {
    port: Box<dyn serialport::SerialPort>,
}

impl SerialLink {
    pub fn open(path: &str, baud: u32) -> Result<Self, String> {
        serialport::new(path, baud)
            .timeout(Duration::from_millis(100))
            .open()
            .map(|port| Self { port })
            .map_err(|e| explain_open_error(path, &e))
    }
}

/// Turns a low-level open failure into something a person can act on.
pub fn explain_open_error(path: &str, error: &serialport::Error) -> String {
    let text = error.to_string();
    let lower = text.to_lowercase();
    if lower.contains("busy") {
        format!("{path} is in use by another program. ModemManager often holds modem ports; see the README for the udev rule that releases this one.")
    } else if lower.contains("permission") {
        format!("No permission to open {path}. Add your user to the group that owns it (uucp or dialout), then log in again.")
    } else if matches!(error.kind(), serialport::ErrorKind::NoDevice) || lower.contains("no such file") {
        format!("{path} does not exist. Check that the board is plugged in.")
    } else {
        format!("Could not open {path}: {text}")
    }
}

impl Link for SerialLink {
    fn write_all(&mut self, data: &[u8]) -> io::Result<()> {
        self.port.write_all(data)?;
        self.port.flush()
    }

    fn read(&mut self, buf: &mut [u8], timeout: Duration) -> io::Result<usize> {
        self.port.set_timeout(timeout).map_err(io::Error::other)?;
        match self.port.read(buf) {
            // A readable tty that returns nothing has been unplugged.
            Ok(0) => Err(io::Error::new(io::ErrorKind::BrokenPipe, "port closed")),
            Ok(n) => Ok(n),
            Err(e) if e.kind() == io::ErrorKind::TimedOut || e.kind() == io::ErrorKind::WouldBlock => Ok(0),
            Err(e) => Err(e),
        }
    }
}
