//! User settings, stored as TOML in the platform config directory.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Port value meaning "find the device by its USB identity".
pub const AUTO: &str = "auto";

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    pub sim7600: Sim7600Settings,
    pub a6: A6Settings,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SampleRate {
    /// Use whatever the modem currently reports.
    Auto,
    Narrow,
    Wide,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Sim7600Settings {
    pub enabled: bool,
    /// AT command port, or "auto".
    pub at_port: String,
    /// USB PCM audio port, or "auto".
    pub audio_port: String,
    /// PulseAudio/PipeWire sink name; empty for the system default.
    pub output_device: String,
    /// PulseAudio/PipeWire source name; empty for the system default.
    pub input_device: String,
    pub sample_rate: SampleRate,
    /// Software gain applied to the caller's voice, in dB.
    pub rx_gain_db: i32,
    /// Software gain applied to the microphone, in dB.
    pub tx_gain_db: i32,
    /// Modem speaker volume, AT+CLVL (0-5).
    pub speaker_volume: u8,
    /// Modem microphone gain, AT+CMICGAIN (0-8).
    pub mic_gain: u8,
}

impl Default for Sim7600Settings {
    fn default() -> Self {
        Self {
            enabled: true,
            at_port: AUTO.into(),
            audio_port: AUTO.into(),
            output_device: String::new(),
            input_device: String::new(),
            sample_rate: SampleRate::Auto,
            rx_gain_db: 8,
            tx_gain_db: 0,
            speaker_volume: 4,
            mic_gain: 3,
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum AudioRoute {
    Earphone,
    Loudspeaker,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct A6Settings {
    pub enabled: bool,
    /// Serial port, or "auto" to look for a known USB-UART bridge.
    pub port: String,
    pub baud: u32,
    /// Which analog output the module drives, AT+SNFS.
    pub route: AudioRoute,
    /// Speaker volume, AT+CLVL (0-8).
    pub speaker_volume: u8,
    /// Receive gain, AT+VGR (0-8).
    pub receive_gain: u8,
}

impl Default for A6Settings {
    fn default() -> Self {
        Self { enabled: true, port: AUTO.into(), baud: 115_200, route: AudioRoute::Earphone, speaker_volume: 6, receive_gain: 6 }
    }
}

pub const A6_BAUD_RATES: [u32; 6] = [9_600, 19_200, 38_400, 57_600, 115_200, 230_400];

fn config_dir() -> PathBuf {
    dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("simdial")
}

pub fn data_dir() -> PathBuf {
    dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("simdial")
}

pub fn config_path() -> PathBuf {
    config_dir().join("config.toml")
}

impl Config {
    pub fn load() -> Self {
        std::fs::read_to_string(config_path()).ok().and_then(|text| toml::from_str(&text).ok()).unwrap_or_default()
    }

    pub fn save(&self) -> anyhow::Result<()> {
        std::fs::create_dir_all(config_dir())?;
        std::fs::write(config_path(), toml::to_string_pretty(self)?)?;
        Ok(())
    }
}
