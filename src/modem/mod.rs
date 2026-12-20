//! Modem backends. Each board runs on its own worker thread that owns the
//! serial link, speaks AT commands and reports back to the UI through events.

mod driver;
mod link;
pub mod ports;
pub use link::explain_open_error as explain_port_error;
mod simulator;

use crate::audio::AudioShared;
use crate::config::{A6Settings, Sim7600Settings};
use crate::history::CallRecord;
use futures::channel::mpsc::UnboundedSender;
use serde::{Deserialize, Serialize};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DeviceKind {
    Sim7600,
    A6,
}

impl DeviceKind {
    pub const ALL: [DeviceKind; 2] = [DeviceKind::Sim7600, DeviceKind::A6];

    pub fn index(self) -> usize {
        match self {
            DeviceKind::Sim7600 => 0,
            DeviceKind::A6 => 1,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            DeviceKind::Sim7600 => "SIM7600G-H",
            DeviceKind::A6 => "A6",
        }
    }

    pub fn maker(self) -> &'static str {
        match self {
            DeviceKind::Sim7600 => "SIMCom · LTE",
            DeviceKind::A6 => "Ai-Thinker · GSM",
        }
    }

    /// Where the call audio is heard.
    pub fn audio_path(self) -> &'static str {
        match self {
            DeviceKind::Sim7600 => "Audio through this computer",
            DeviceKind::A6 => "Audio on the module's headset jack",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    Outgoing,
    Incoming,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallState {
    Dialing,
    /// The far end is ringing.
    Ringing,
    /// Someone is calling us.
    Incoming,
    Active,
    Held,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CallInfo {
    pub number: String,
    pub direction: Direction,
    pub state: CallState,
    pub connected_at: Option<Instant>,
    pub muted: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum ConnState {
    Disabled,
    /// No matching port is present yet.
    #[default]
    Searching,
    /// A port exists but could not be used; the detail says why.
    Error,
    Ready,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SimState {
    #[default]
    Unknown,
    Ready,
    Missing,
    Locked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Registration {
    #[default]
    Unknown,
    NotRegistered,
    Searching,
    Home,
    Roaming,
    Denied,
}

impl Registration {
    pub fn is_registered(self) -> bool {
        matches!(self, Registration::Home | Registration::Roaming)
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct DeviceStatus {
    pub conn: ConnState,
    /// Human-readable explanation when not ready.
    pub detail: String,
    pub port: String,
    pub model: String,
    pub firmware: String,
    pub sim: SimState,
    pub registration: Registration,
    pub operator: String,
    /// Raw AT+CSQ value, 0-31.
    pub signal: Option<u8>,
    /// Access technology, such as "LTE" or "2G".
    pub network: String,
    /// USB PCM sample rate in Hz (SIM7600 only).
    pub audio_rate: Option<u32>,
}

impl DeviceStatus {
    pub fn can_call(&self) -> bool {
        self.conn == ConnState::Ready && self.registration.is_registered()
    }

    /// Signal strength as 0-4 bars.
    pub fn bars(&self) -> u8 {
        match self.signal {
            None => 0,
            Some(v) if v >= 20 => 4,
            Some(v) if v >= 14 => 3,
            Some(v) if v >= 8 => 2,
            Some(v) if v >= 2 => 1,
            Some(_) => 0,
        }
    }

    /// One short line describing the state, for the sidebar.
    pub fn summary(&self) -> String {
        match self.conn {
            ConnState::Disabled => "Turned off".into(),
            ConnState::Searching => "Not connected".into(),
            ConnState::Error => "Connection problem".into(),
            ConnState::Ready => match (self.sim, self.registration) {
                (SimState::Missing, _) => "No SIM".into(),
                (SimState::Locked, _) => "SIM locked".into(),
                (_, Registration::Home | Registration::Roaming) => {
                    let mut text = if self.operator.is_empty() { "Registered".to_string() } else { self.operator.clone() };
                    if !self.network.is_empty() {
                        text.push_str(" · ");
                        text.push_str(&self.network);
                    }
                    if self.registration == Registration::Roaming {
                        text.push_str(" · roaming");
                    }
                    text
                }
                (_, Registration::Searching) => "Searching for network".into(),
                (_, Registration::Denied) => "Registration denied".into(),
                _ => "No service".into(),
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogKind {
    Sent,
    Received,
    Info,
}

#[derive(Clone, Debug)]
pub struct LogEntry {
    pub kind: LogKind,
    pub text: String,
}

#[derive(Clone, Debug)]
pub enum DeviceSettings {
    Sim7600(Sim7600Settings),
    A6(A6Settings),
}

#[derive(Debug)]
pub enum Command {
    Dial(String),
    Answer,
    Hangup,
    Dtmf(char),
    SetMute(bool),
    Apply(DeviceSettings),
    /// A raw AT command typed in the console.
    Raw(String),
    Reconnect,
    Shutdown,
}

#[derive(Clone, Debug)]
pub enum Event {
    Status(DeviceStatus),
    Call(Option<CallInfo>),
    Ended(CallRecord),
    Log(LogEntry),
    /// A problem worth showing to the user.
    Notice(String),
}

pub type EventSender = UnboundedSender<(DeviceKind, Event)>;

/// The UI's end of a modem worker.
pub struct ModemHandle {
    commands: Sender<Command>,
    /// Live audio levels and mute state (meaningful for the SIM7600 only).
    pub audio: Arc<AudioShared>,
}

impl ModemHandle {
    pub fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }
}

impl Drop for ModemHandle {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Shutdown);
    }
}

/// Starts the worker thread for one board. With `demo` set, a built-in
/// simulator stands in for the hardware.
pub fn spawn(kind: DeviceKind, settings: DeviceSettings, demo: bool, events: EventSender) -> ModemHandle {
    let (commands, receiver) = std::sync::mpsc::channel();
    let audio = Arc::new(AudioShared::default());
    let shared = audio.clone();
    std::thread::Builder::new()
        .name(format!("modem-{}", kind.name()))
        .spawn(move || driver::Driver::new(kind, settings, demo, events, receiver, shared).run())
        .expect("failed to start modem thread");
    ModemHandle { commands, audio }
}
