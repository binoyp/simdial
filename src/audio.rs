//! Call audio for modems that carry voice as raw PCM over a USB serial port
//! (the SIM7600 family). Two threads shuttle 16-bit mono samples between the
//! modem's audio port and PulseAudio/PipeWire.

use libpulse_binding::def::BufferAttr;
use libpulse_binding::sample::{Format, Spec};
use libpulse_binding::stream::Direction;
use libpulse_simple_binding::Simple;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

const APP_NAME: &str = "SimDial";

/// State shared between the audio threads, the modem driver and the UI.
pub struct AudioShared {
    pub muted: AtomicBool,
    rx_gain: AtomicU32,
    tx_gain: AtomicU32,
    /// Recent peak of the caller's voice, 0-1000.
    pub rx_level: AtomicU32,
    /// Recent peak of the microphone, 0-1000.
    pub tx_level: AtomicU32,
}

impl Default for AudioShared {
    fn default() -> Self {
        Self {
            muted: AtomicBool::new(false),
            rx_gain: AtomicU32::new(1.0f32.to_bits()),
            tx_gain: AtomicU32::new(1.0f32.to_bits()),
            rx_level: AtomicU32::new(0),
            tx_level: AtomicU32::new(0),
        }
    }
}

impl AudioShared {
    pub fn set_gains_db(&self, rx_db: i32, tx_db: i32) {
        self.rx_gain.store(db_to_linear(rx_db).to_bits(), Ordering::Relaxed);
        self.tx_gain.store(db_to_linear(tx_db).to_bits(), Ordering::Relaxed);
    }

    pub fn clear_levels(&self) {
        self.rx_level.store(0, Ordering::Relaxed);
        self.tx_level.store(0, Ordering::Relaxed);
    }

    /// (caller, microphone) levels as 0.0-1.0.
    pub fn levels(&self) -> (f32, f32) {
        (self.rx_level.load(Ordering::Relaxed) as f32 / 1000.0, self.tx_level.load(Ordering::Relaxed) as f32 / 1000.0)
    }
}

fn db_to_linear(db: i32) -> f32 {
    10f32.powf(db as f32 / 20.0)
}

/// Scales samples in place and returns the peak after scaling, 0-1000.
fn process(samples: &mut [u8], gain: f32) -> u32 {
    let mut peak = 0i32;
    for pair in samples.as_chunks_mut::<2>().0 {
        let value = i16::from_le_bytes([pair[0], pair[1]]);
        let scaled = (value as f32 * gain).clamp(i16::MIN as f32, i16::MAX as f32) as i16;
        pair.copy_from_slice(&scaled.to_le_bytes());
        peak = peak.max((scaled as i32).abs());
    }
    (peak as u32 * 1000) / 32768
}

/// Meters fall back gradually so the display is readable.
fn update_level(level: &AtomicU32, peak: u32) {
    let previous = level.load(Ordering::Relaxed);
    level.store(peak.max(previous * 85 / 100), Ordering::Relaxed);
}

fn stream(direction: Direction, device: &str, description: &str, rate: u32) -> Result<Simple, String> {
    let spec = Spec { format: Format::S16le, channels: 1, rate };
    let bytes_per_ms = rate * 2 / 1000;
    let attr = BufferAttr {
        maxlength: u32::MAX,
        tlength: bytes_per_ms * 40,
        prebuf: u32::MAX,
        minreq: u32::MAX,
        fragsize: bytes_per_ms * 20,
    };
    let device = (!device.is_empty()).then_some(device);
    Simple::new(None, APP_NAME, direction, device, description, &spec, None, Some(&attr)).map_err(|e| format!("{}", e))
}

pub struct AudioBridge {
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
    shared: Arc<AudioShared>,
}

impl AudioBridge {
    /// Opens the modem's audio port and both sound streams, then starts copying.
    /// The caller still has to tell the modem to begin sending audio.
    pub fn start(port_path: &str, rate: u32, output: &str, input: &str, shared: Arc<AudioShared>) -> Result<Self, String> {
        let mut port = serialport::new(port_path, 115_200)
            .timeout(Duration::from_millis(60))
            .open()
            .map_err(|e| crate::modem::explain_port_error(port_path, &e))?;
        let _ = port.clear(serialport::ClearBuffer::All);
        let mut writer = port.try_clone().map_err(|e| format!("Could not share the audio port: {e}"))?;

        let playback = stream(Direction::Playback, output, "Caller's voice", rate)
            .map_err(|e| format!("Could not open the speaker: {e}"))?;
        let record =
            stream(Direction::Record, input, "Microphone", rate).map_err(|e| format!("Could not open the microphone: {e}"))?;

        let stop = Arc::new(AtomicBool::new(false));
        let frame = (rate as usize * 2) / 50; // 20 ms

        let from_modem = {
            let (stop, shared) = (stop.clone(), shared.clone());
            std::thread::Builder::new().name("call-audio-rx".into()).spawn(move || {
                let mut buf = vec![0u8; 4096];
                let mut carry: Option<u8> = None;
                let mut chunk = Vec::with_capacity(4100);
                while !stop.load(Ordering::Relaxed) {
                    let n = match port.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => n,
                        Err(e) if e.kind() == std::io::ErrorKind::TimedOut => continue,
                        Err(_) => break,
                    };
                    // Reads can split a sample in half; keep the odd byte for next time.
                    chunk.clear();
                    chunk.extend(carry.take());
                    chunk.extend_from_slice(&buf[..n]);
                    if chunk.len() % 2 == 1 {
                        carry = chunk.pop();
                    }
                    let gain = f32::from_bits(shared.rx_gain.load(Ordering::Relaxed));
                    let peak = process(&mut chunk, gain);
                    update_level(&shared.rx_level, peak);
                    if !chunk.is_empty() && playback.write(&chunk).is_err() {
                        break;
                    }
                }
            })
        }
        .map_err(|e| e.to_string())?;

        let to_modem = {
            let (stop, shared) = (stop.clone(), shared.clone());
            std::thread::Builder::new().name("call-audio-tx".into()).spawn(move || {
                let _ = writer.set_timeout(Duration::from_millis(100));
                let mut buf = vec![0u8; frame];
                while !stop.load(Ordering::Relaxed) {
                    if record.read(&mut buf).is_err() {
                        break;
                    }
                    if shared.muted.load(Ordering::Relaxed) {
                        buf.fill(0);
                        update_level(&shared.tx_level, 0);
                    } else {
                        let gain = f32::from_bits(shared.tx_gain.load(Ordering::Relaxed));
                        let peak = process(&mut buf, gain);
                        update_level(&shared.tx_level, peak);
                    }
                    // If the modem stalls, drop the frame rather than build up delay.
                    match writer.write_all(&buf) {
                        Ok(()) => {}
                        Err(e) if e.kind() == std::io::ErrorKind::TimedOut => {}
                        Err(_) => break,
                    }
                }
            })
        }
        .map_err(|e| e.to_string())?;

        Ok(Self { stop, threads: vec![from_modem, to_modem], shared })
    }

    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
        self.shared.clear_levels();
    }
}

impl Drop for AudioBridge {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AudioDevice {
    /// PulseAudio name, used to open the device.
    pub name: String,
    pub description: String,
}

#[derive(Clone, Debug, Default)]
pub struct AudioDevices {
    pub outputs: Vec<AudioDevice>,
    pub inputs: Vec<AudioDevice>,
}

/// Lists playback and capture devices by asking `pactl`. An empty list just
/// means only the system default can be chosen.
pub fn list_devices() -> AudioDevices {
    AudioDevices { outputs: pactl_list("sinks"), inputs: pactl_list("sources") }
}

fn pactl_list(kind: &str) -> Vec<AudioDevice> {
    let Ok(output) = std::process::Command::new("pactl").args(["--format=json", "list", kind]).output() else {
        return Vec::new();
    };
    let Ok(serde_json::Value::Array(items)) = serde_json::from_slice::<serde_json::Value>(&output.stdout) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let name = item.get("name")?.as_str()?.to_string();
            // Monitors capture what is being played, not a microphone.
            if name.ends_with(".monitor") {
                return None;
            }
            let description = item.get("description").and_then(|d| d.as_str()).unwrap_or(&name).to_string();
            Some(AudioDevice { name, description })
        })
        .collect()
}
