//! The per-board worker: connects, keeps status fresh, tracks calls and
//! carries out commands from the UI. Everything is plain AT over one link.

use super::link::{Link, SerialLink};
use super::simulator::Simulator;
use super::{
    ports, CallInfo, CallState, Command, ConnState, DeviceKind, DeviceSettings, DeviceStatus, Direction, Event, EventSender,
    LogEntry, LogKind, Registration, SimState,
};
use crate::audio::{AudioBridge, AudioShared};
use crate::config::{AudioRoute, SampleRate, AUTO};
use crate::history::CallRecord;
use chrono::{DateTime, Local};
use std::io;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};

const SHORT: Duration = Duration::from_millis(1500);
const LONG: Duration = Duration::from_secs(8);
const RETRY_EVERY: Duration = Duration::from_secs(2);
const STATUS_EVERY: Duration = Duration::from_secs(8);
const CALL_POLL_ACTIVE: Duration = Duration::from_millis(700);
const CALL_POLL_IDLE: Duration = Duration::from_secs(2);
/// After dialing, an empty call list is not trusted for this long.
const DIAL_GRACE: Duration = Duration::from_secs(6);
const MAX_TIMEOUTS: u32 = 3;

/// Unsolicited lines the modem may send at any time.
const URC_PREFIXES: [&str; 16] = [
    "RING",
    "+CLIP:",
    "+CIEV:",
    "^CINIT",
    "^STN",
    "VOICE CALL:",
    "MISSED_CALL:",
    "NO CARRIER",
    "BUSY",
    "NO ANSWER",
    "NO DIALTONE",
    "+CTZV",
    "+CMTI",
    "+CLASS0",
    "SMS DONE",
    "PB DONE",
];

struct Reply {
    ok: bool,
    timed_out: bool,
    lines: Vec<String>,
}

impl Reply {
    /// The text after `prefix` on the first line that starts with it.
    fn value(&self, prefix: &str) -> Option<&str> {
        self.lines.iter().find_map(|l| l.strip_prefix(prefix)).map(str::trim)
    }

    fn error_text(&self) -> String {
        if self.timed_out {
            "the modem did not answer".into()
        } else {
            self.lines.last().cloned().unwrap_or_else(|| "the modem refused".into())
        }
    }
}

struct Call {
    number: String,
    direction: Direction,
    state: CallState,
    started_wall: DateTime<Local>,
    connected_at: Option<Instant>,
    muted: bool,
}

pub struct Driver {
    kind: DeviceKind,
    settings: DeviceSettings,
    demo: bool,
    events: EventSender,
    commands: Receiver<Command>,
    audio_shared: Arc<AudioShared>,

    link: Option<Box<dyn Link>>,
    rx: Vec<u8>,
    urcs: Vec<String>,
    echo_off: bool,
    timeouts: u32,
    /// Set while doing routine polling, which is kept out of the console log.
    quiet: bool,

    status: DeviceStatus,
    sent_status: Option<DeviceStatus>,
    call: Option<Call>,
    audio: Option<AudioBridge>,
    clip: Option<String>,
    dial_grace: Option<Instant>,

    next_connect: Instant,
    next_status: Instant,
    next_call_poll: Instant,
    started: Instant,
    running: bool,
}

impl Driver {
    pub fn new(
        kind: DeviceKind,
        settings: DeviceSettings,
        demo: bool,
        events: EventSender,
        commands: Receiver<Command>,
        audio_shared: Arc<AudioShared>,
    ) -> Self {
        let now = Instant::now();
        Self {
            kind,
            settings,
            demo,
            events,
            commands,
            audio_shared,
            link: None,
            rx: Vec::new(),
            urcs: Vec::new(),
            echo_off: false,
            timeouts: 0,
            quiet: false,
            status: DeviceStatus::default(),
            sent_status: None,
            call: None,
            audio: None,
            clip: None,
            dial_grace: None,
            next_connect: now,
            next_status: now,
            next_call_poll: now,
            started: now,
            running: true,
        }
    }

    pub fn run(mut self) {
        self.sync_gains();
        while self.running {
            if self.link.is_none() {
                self.idle_disconnected();
                continue;
            }
            if let Err(error) = self.step() {
                self.disconnect(ConnState::Error, format!("Lost the connection: {error}"));
            }
        }
        self.stop_audio();
    }

    // ----- connection -----

    fn enabled(&self) -> bool {
        match &self.settings {
            DeviceSettings::Sim7600(s) => s.enabled,
            DeviceSettings::A6(s) => s.enabled,
        }
    }

    /// The configured port, resolving "auto" by USB identity.
    fn resolve_port(&self) -> Option<String> {
        match &self.settings {
            DeviceSettings::Sim7600(s) if s.at_port == AUTO => ports::sim7600_at(),
            DeviceSettings::Sim7600(s) => Some(s.at_port.clone()),
            DeviceSettings::A6(s) if s.port == AUTO => ports::a6(),
            DeviceSettings::A6(s) => Some(s.port.clone()),
        }
    }

    fn baud(&self) -> u32 {
        match &self.settings {
            DeviceSettings::Sim7600(_) => 115_200,
            DeviceSettings::A6(s) => s.baud,
        }
    }

    fn idle_disconnected(&mut self) {
        if !self.enabled() {
            self.set_conn(ConnState::Disabled, String::new());
        } else if Instant::now() >= self.next_connect {
            self.next_connect = Instant::now() + RETRY_EVERY;
            self.try_connect();
            if self.link.is_some() {
                return;
            }
        }
        match self.commands.recv_timeout(Duration::from_millis(250)) {
            Ok(command) => self.handle_offline(command),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => self.running = false,
        }
    }

    fn handle_offline(&mut self, command: Command) {
        match command {
            Command::Apply(settings) => {
                self.settings = settings;
                self.sync_gains();
                self.next_connect = Instant::now();
            }
            Command::Reconnect => self.next_connect = Instant::now(),
            Command::Shutdown => self.running = false,
            Command::Dial(_) | Command::Raw(_) => self.notice("The board is not connected."),
            _ => {}
        }
    }

    fn try_connect(&mut self) {
        let link: Box<dyn Link> = if self.demo {
            self.status.port = "simulated".into();
            Box::new(Simulator::new(self.kind))
        } else {
            let Some(path) = self.resolve_port() else {
                let hint = match self.kind {
                    DeviceKind::Sim7600 => "Plug in the SIM7600 modem. Its second AT port must be free; see the README.",
                    DeviceKind::A6 => "Plug in the USB-UART bridge wired to the A6, or pick its port below.",
                };
                self.status.port.clear();
                self.set_conn(ConnState::Searching, hint.into());
                return;
            };
            self.status.port = path.clone();
            match SerialLink::open(&path, self.baud()) {
                Ok(link) => Box::new(link),
                Err(message) => {
                    self.set_conn(ConnState::Error, message);
                    return;
                }
            }
        };
        self.link = Some(link);
        self.rx.clear();
        self.urcs.clear();
        self.echo_off = false;
        self.timeouts = 0;
        self.info(format!("Opened {}", self.status.port));

        match self.initialise() {
            Ok(true) => {
                self.status.conn = ConnState::Ready;
                self.status.detail.clear();
                let now = Instant::now();
                self.next_status = now;
                self.next_call_poll = now;
            }
            Ok(false) => {
                let message = match self.kind {
                    DeviceKind::Sim7600 => "The modem is not answering AT commands on this port.",
                    DeviceKind::A6 => {
                        "The module is not answering. Check power, the PWR_KEY start-up, TX/RX wiring and the baud rate."
                    }
                };
                self.disconnect(ConnState::Error, message.into());
            }
            Err(error) => self.disconnect(ConnState::Error, format!("Lost the connection: {error}")),
        }
    }

    /// Returns false if the modem never answered.
    fn initialise(&mut self) -> io::Result<bool> {
        let mut alive = false;
        for _ in 0..4 {
            if self.at("AT", Duration::from_millis(700))?.ok {
                alive = true;
                break;
            }
        }
        if !alive {
            return Ok(false);
        }
        self.timeouts = 0;
        self.at("ATE0", SHORT)?;
        self.echo_off = true;
        self.at("AT+CLIP=1", SHORT)?;
        self.at("AT+COPS=3,0", SHORT)?;

        let model = self.at("AT+CGMM", SHORT)?;
        self.status.model = model.lines.first().map(|l| l.trim_start_matches("+CGMM:").trim().to_string()).unwrap_or_default();
        let firmware = self.at("AT+CGMR", SHORT)?;
        self.status.firmware =
            firmware.lines.first().map(|l| l.trim_start_matches("+CGMR:").trim().to_string()).unwrap_or_default();

        self.apply_modem_settings()?;
        Ok(true)
    }

    /// Pushes the volume, routing and sample-rate settings to the modem.
    fn apply_modem_settings(&mut self) -> io::Result<()> {
        match self.settings.clone() {
            DeviceSettings::Sim7600(s) => {
                if self.call.is_none() {
                    // Make sure a previous session did not leave USB audio switched on.
                    self.at("AT+CPCMREG=0", SHORT)?;
                    match s.sample_rate {
                        SampleRate::Auto => {}
                        SampleRate::Narrow => drop(self.at("AT+CPCMFRM=0", SHORT)?),
                        SampleRate::Wide => drop(self.at("AT+CPCMFRM=1", SHORT)?),
                    }
                    let format = self.at("AT+CPCMFRM?", SHORT)?;
                    self.status.audio_rate = Some(if format.value("+CPCMFRM:") == Some("1") { 16_000 } else { 8_000 });
                }
                self.at(&format!("AT+CLVL={}", s.speaker_volume.min(5)), SHORT)?;
                self.at(&format!("AT+CMICGAIN={}", s.mic_gain.min(8)), SHORT)?;
            }
            DeviceSettings::A6(s) => {
                let route = match s.route {
                    AudioRoute::Earphone => 0,
                    AudioRoute::Loudspeaker => 1,
                };
                self.at(&format!("AT+SNFS={route}"), SHORT)?;
                self.at(&format!("AT+CLVL={}", s.speaker_volume.min(8)), SHORT)?;
                self.at(&format!("AT+VGR={}", s.receive_gain.min(8)), SHORT)?;
                self.status.audio_rate = None;
            }
        }
        Ok(())
    }

    fn sync_gains(&self) {
        if let DeviceSettings::Sim7600(s) = &self.settings {
            self.audio_shared.set_gains_db(s.rx_gain_db, s.tx_gain_db);
        }
    }

    fn disconnect(&mut self, conn: ConnState, detail: String) {
        self.link = None;
        self.stop_audio();
        if self.call.is_some() {
            self.finish_call();
        }
        self.status.signal = None;
        self.status.registration = Registration::Unknown;
        self.status.sim = SimState::Unknown;
        self.status.operator.clear();
        self.status.network.clear();
        self.set_conn(conn, detail);
        self.next_connect = Instant::now() + RETRY_EVERY;
    }

    fn set_conn(&mut self, conn: ConnState, detail: String) {
        self.status.conn = conn;
        self.status.detail = detail;
        self.publish_status();
    }

    // ----- the connected loop -----

    fn step(&mut self) -> io::Result<()> {
        loop {
            match self.commands.try_recv() {
                Ok(command) => self.handle(command)?,
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.running = false;
                    return Ok(());
                }
            }
            if self.link.is_none() || !self.running {
                return Ok(());
            }
        }

        for line in self.read_lines(Duration::from_millis(60))? {
            self.log(LogKind::Received, &line);
            self.urcs.push(line);
        }
        self.process_urcs();

        let now = Instant::now();
        self.quiet = true;
        let polled = (|| {
            if now >= self.next_call_poll {
                self.poll_call()?;
            }
            if now >= self.next_status {
                self.next_status = now + STATUS_EVERY;
                self.poll_status()?;
            }
            Ok::<(), io::Error>(())
        })();
        self.quiet = false;
        polled?;
        if self.demo {
            self.fake_levels();
        }
        if self.timeouts >= MAX_TIMEOUTS {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "the modem stopped answering"));
        }
        self.publish_status();
        Ok(())
    }

    fn handle(&mut self, command: Command) -> io::Result<()> {
        match command {
            Command::Dial(number) => self.dial(&number)?,
            Command::Answer => {
                let reply = self.at("ATA", LONG)?;
                if !reply.ok {
                    self.notice(format!("Could not answer: {}", reply.error_text()));
                }
                self.next_call_poll = Instant::now();
            }
            Command::Hangup => {
                let command = match self.kind {
                    DeviceKind::Sim7600 => "AT+CHUP",
                    DeviceKind::A6 => "ATH",
                };
                self.at(command, LONG)?;
                self.dial_grace = None;
                self.next_call_poll = Instant::now();
            }
            Command::Dtmf(key) => {
                if key.is_ascii_digit() || matches!(key, '*' | '#') {
                    self.at(&format!("AT+VTS={key}"), SHORT)?;
                }
            }
            Command::SetMute(muted) => self.set_mute(muted)?,
            Command::Apply(settings) => self.apply(settings)?,
            Command::Raw(text) => {
                let text = text.trim();
                if !text.is_empty() {
                    self.at(text, LONG)?;
                    self.next_call_poll = Instant::now();
                }
            }
            Command::Reconnect => {
                self.info("Reconnecting".to_string());
                self.disconnect(ConnState::Searching, String::new());
                self.next_connect = Instant::now();
            }
            Command::Shutdown => self.running = false,
        }
        Ok(())
    }

    fn apply(&mut self, settings: DeviceSettings) -> io::Result<()> {
        let needs_reconnect = match (&self.settings, &settings) {
            (DeviceSettings::Sim7600(old), DeviceSettings::Sim7600(new)) => {
                old.enabled != new.enabled || old.at_port != new.at_port
            }
            (DeviceSettings::A6(old), DeviceSettings::A6(new)) => {
                old.enabled != new.enabled || old.port != new.port || old.baud != new.baud
            }
            _ => true,
        };
        self.settings = settings;
        self.sync_gains();
        if needs_reconnect {
            self.disconnect(ConnState::Searching, String::new());
            self.next_connect = Instant::now();
        } else {
            self.apply_modem_settings()?;
        }
        Ok(())
    }

    // ----- calls -----

    fn dial(&mut self, number: &str) -> io::Result<()> {
        let number: String = number.chars().filter(|c| c.is_ascii_digit() || matches!(c, '+' | '*' | '#')).collect();
        if number.is_empty() || self.call.is_some() {
            return Ok(());
        }
        if !self.status.can_call() {
            self.notice("Not registered on a network yet.");
            return Ok(());
        }
        self.call = Some(Call {
            number: number.clone(),
            direction: Direction::Outgoing,
            state: CallState::Dialing,
            started_wall: Local::now(),
            connected_at: None,
            muted: false,
        });
        self.publish_call();

        let reply = self.at(&format!("ATD{number};"), LONG)?;
        if reply.ok {
            self.dial_grace = Some(Instant::now() + DIAL_GRACE);
            self.next_call_poll = Instant::now() + Duration::from_millis(400);
        } else {
            self.notice(format!("Could not place the call: {}", reply.error_text()));
            self.finish_call();
        }
        Ok(())
    }

    fn set_mute(&mut self, muted: bool) -> io::Result<()> {
        if self.call.is_none() {
            return Ok(());
        }
        match self.kind {
            // Audio passes through this computer, so silence the microphone here.
            DeviceKind::Sim7600 => self.audio_shared.muted.store(muted, Ordering::Relaxed),
            DeviceKind::A6 => {
                let reply = self.at(&format!("AT+CMUT={}", muted as u8), SHORT)?;
                if !reply.ok {
                    self.notice("This module did not accept the mute command.");
                    return Ok(());
                }
            }
        }
        if let Some(call) = &mut self.call {
            call.muted = muted;
        }
        self.publish_call();
        Ok(())
    }

    fn process_urcs(&mut self) {
        for line in std::mem::take(&mut self.urcs) {
            let poll_now = if line.starts_with("+CLIP:") {
                self.clip = quoted(&line).filter(|n| !n.is_empty());
                true
            } else if matches!(line.as_str(), "NO CARRIER" | "BUSY" | "NO ANSWER" | "NO DIALTONE")
                || line.starts_with("VOICE CALL: END")
                || line.starts_with("MISSED_CALL")
                || line.replace(' ', "").starts_with("+CIEV:\"CALL\",0")
            {
                self.dial_grace = None;
                true
            } else {
                // The SIM7600 also announces call state changes with unsolicited +CLCC lines.
                line == "RING" || line.starts_with("VOICE CALL:") || line.starts_with("+CIEV:") || line.starts_with("+CLCC:")
            };
            if poll_now {
                self.next_call_poll = Instant::now();
            }
            if line.starts_with("+CREG") || line.starts_with("+CPIN") {
                self.next_status = Instant::now();
            }
        }
    }

    fn poll_call(&mut self) -> io::Result<()> {
        let interval = if self.call.is_some() { CALL_POLL_ACTIVE } else { CALL_POLL_IDLE };
        self.next_call_poll = Instant::now() + interval;

        let reply = self.at("AT+CLCC", SHORT)?;
        if !reply.ok {
            return Ok(());
        }
        let listed = reply.lines.iter().find_map(|l| parse_clcc(l));
        match listed {
            Some((direction, state, number)) => {
                self.dial_grace = None;
                let number = if number.is_empty() { self.clip.clone().unwrap_or_default() } else { number };
                let mut became_active = false;
                let changed = match &mut self.call {
                    Some(call) => {
                        let mut changed = call.state != state;
                        if call.number.is_empty() && !number.is_empty() {
                            call.number = number;
                            changed = true;
                        }
                        if state == CallState::Active && call.connected_at.is_none() {
                            call.connected_at = Some(Instant::now());
                            became_active = true;
                        }
                        call.state = state;
                        changed
                    }
                    None => {
                        became_active = state == CallState::Active;
                        self.call = Some(Call {
                            number,
                            direction,
                            state,
                            started_wall: Local::now(),
                            connected_at: became_active.then(Instant::now),
                            muted: false,
                        });
                        true
                    }
                };
                if became_active {
                    self.start_audio()?;
                }
                if changed || became_active {
                    self.publish_call();
                }
            }
            None => {
                let in_grace = self.dial_grace.is_some_and(|until| Instant::now() < until);
                if self.call.is_some() && !in_grace {
                    self.finish_call();
                }
            }
        }
        Ok(())
    }

    fn finish_call(&mut self) {
        let was_audio = self.audio.is_some();
        self.stop_audio();
        if was_audio && self.link.is_some() {
            let _ = self.at("AT+CPCMREG=0", SHORT);
        }
        let Some(call) = self.call.take() else { return };
        if call.muted && self.kind == DeviceKind::A6 && self.link.is_some() {
            let _ = self.at("AT+CMUT=0", SHORT);
        }
        self.audio_shared.muted.store(false, Ordering::Relaxed);
        self.dial_grace = None;
        self.clip = None;
        let record = CallRecord {
            number: call.number,
            device: self.kind,
            direction: call.direction,
            started: call.started_wall,
            duration_secs: call.connected_at.map(|t| t.elapsed().as_secs()).unwrap_or(0),
            answered: call.connected_at.is_some(),
        };
        self.emit(Event::Ended(record));
        self.emit(Event::Call(None));
    }

    fn start_audio(&mut self) -> io::Result<()> {
        let DeviceSettings::Sim7600(settings) = self.settings.clone() else { return Ok(()) };
        if self.audio.is_some() || self.demo {
            return Ok(());
        }
        let port = if settings.audio_port == AUTO { ports::sim7600_audio() } else { Some(settings.audio_port.clone()) };
        let Some(port) = port else {
            self.notice("Call audio is unavailable: the modem's audio port was not found.");
            return Ok(());
        };
        let rate = self.status.audio_rate.unwrap_or(8_000);
        match AudioBridge::start(&port, rate, &settings.output_device, &settings.input_device, self.audio_shared.clone()) {
            Ok(bridge) => {
                self.audio = Some(bridge);
                let was_quiet = std::mem::replace(&mut self.quiet, false);
                let reply = self.at("AT+CPCMREG=1", SHORT);
                self.quiet = was_quiet;
                let reply = reply?;
                if !reply.ok {
                    self.notice("The modem refused to switch on USB audio.");
                    self.stop_audio();
                }
            }
            Err(message) => self.notice(format!("Call audio is unavailable. {message}")),
        }
        Ok(())
    }

    fn stop_audio(&mut self) {
        if let Some(bridge) = self.audio.take() {
            bridge.stop();
        }
        self.audio_shared.clear_levels();
    }

    /// Gives the demo something to show on the level meters.
    fn fake_levels(&mut self) {
        let active = self.call.as_ref().is_some_and(|c| c.state == CallState::Active);
        if !active || self.kind != DeviceKind::Sim7600 {
            return;
        }
        let t = self.started.elapsed().as_secs_f32();
        let wave = |speed: f32, phase: f32| ((t * speed + phase).sin() * 0.5 + 0.5) * ((t * speed * 0.37).sin().abs());
        self.audio_shared.rx_level.store((wave(5.1, 0.0) * 800.0) as u32, Ordering::Relaxed);
        let mic = if self.audio_shared.muted.load(Ordering::Relaxed) { 0.0 } else { wave(3.3, 1.7) * 600.0 };
        self.audio_shared.tx_level.store(mic as u32, Ordering::Relaxed);
    }

    // ----- status -----

    fn poll_status(&mut self) -> io::Result<()> {
        let signal = self.at("AT+CSQ", SHORT)?;
        self.status.signal =
            signal.value("+CSQ:").and_then(|v| v.split(',').next()?.trim().parse::<u8>().ok()).filter(|v| *v <= 31);
        // Keep the line quiet during a call; signal is enough.
        if self.call.is_some() {
            return Ok(());
        }

        let pin = self.at("AT+CPIN?", SHORT)?;
        let pin_text = pin.lines.join(" ").to_uppercase();
        self.status.sim = if pin_text.contains("READY") {
            SimState::Ready
        } else if pin_text.contains("SIM PIN") || pin_text.contains("SIM PUK") {
            SimState::Locked
        } else if pin_text.contains("ERROR") {
            SimState::Missing
        } else {
            SimState::Unknown
        };

        let mut registration = self.registration("AT+CREG?", "+CREG:")?;
        if self.kind == DeviceKind::Sim7600 && !registration.is_registered() {
            let lte = self.registration("AT+CEREG?", "+CEREG:")?;
            if lte.is_registered() {
                registration = lte;
            }
        }
        self.status.registration = registration;

        if registration.is_registered() {
            let operator = self.at("AT+COPS?", SHORT)?;
            self.status.operator = operator.lines.iter().find_map(|l| quoted(l)).map(|n| tidy_operator(&n)).unwrap_or_default();
            self.status.network = match self.kind {
                DeviceKind::A6 => "2G".into(),
                DeviceKind::Sim7600 => {
                    let system = self.at("AT+CPSI?", SHORT)?;
                    match system.value("+CPSI:").and_then(|v| v.split(',').next()).unwrap_or("") {
                        "LTE" => "LTE".into(),
                        "WCDMA" => "3G".into(),
                        "GSM" => "2G".into(),
                        _ => String::new(),
                    }
                }
            };
        } else {
            self.status.operator.clear();
            self.status.network.clear();
        }
        Ok(())
    }

    fn registration(&mut self, command: &str, prefix: &str) -> io::Result<Registration> {
        let reply = self.at(command, SHORT)?;
        let stat = reply.value(prefix).and_then(|v| v.split(',').nth(1)?.trim().parse::<u8>().ok());
        Ok(match stat {
            Some(1) => Registration::Home,
            Some(5) => Registration::Roaming,
            Some(2) => Registration::Searching,
            Some(3) => Registration::Denied,
            Some(_) => Registration::NotRegistered,
            None => Registration::Unknown,
        })
    }

    // ----- AT plumbing -----

    /// Sends one command and collects its reply. Unsolicited lines that arrive
    /// in between are set aside for `process_urcs`.
    fn at(&mut self, command: &str, timeout: Duration) -> io::Result<Reply> {
        let Some(link) = self.link.as_mut() else {
            return Err(io::Error::new(io::ErrorKind::NotConnected, "not connected"));
        };
        link.write_all(format!("{command}\r").as_bytes())?;
        self.log(LogKind::Sent, command);

        // "AT+CSQ" and "AT+CREG?" both answer with a "+CSQ:" / "+CREG:" line.
        let own_prefix = command
            .strip_prefix("AT")
            .filter(|rest| rest.starts_with('+'))
            .map(|rest| format!("{}:", rest.split(['?', '=']).next().unwrap_or(rest)));

        let mut reply = Reply { ok: false, timed_out: false, lines: Vec::new() };
        let deadline = Instant::now() + timeout;
        loop {
            for line in self.read_lines(Duration::from_millis(50))? {
                self.log(LogKind::Received, &line);
                if !self.echo_off && line == command {
                    continue;
                }
                let compact = line.replace(' ', "");
                if line == "OK" {
                    reply.ok = true;
                    self.timeouts = 0;
                    return Ok(reply);
                }
                if line == "ERROR" || compact.starts_with("+CMEERROR") || compact.starts_with("+CMSERROR") {
                    reply.lines.push(line);
                    self.timeouts = 0;
                    return Ok(reply);
                }
                let is_own = own_prefix.as_ref().is_some_and(|p| line.starts_with(p.as_str()));
                // A "+CREG: 1" with one field is a notification, two fields is our answer.
                if !is_own && URC_PREFIXES.iter().any(|p| line.starts_with(p)) {
                    self.urcs.push(line);
                } else {
                    reply.lines.push(line);
                }
            }
            if Instant::now() >= deadline {
                reply.timed_out = true;
                self.timeouts += 1;
                self.log(LogKind::Info, "(no answer)");
                return Ok(reply);
            }
        }
    }

    /// Complete lines received within `timeout`, without blank lines or stray NULs.
    fn read_lines(&mut self, timeout: Duration) -> io::Result<Vec<String>> {
        let Some(link) = self.link.as_mut() else { return Ok(Vec::new()) };
        let mut buf = [0u8; 1024];
        let n = link.read(&mut buf, timeout)?;
        self.rx.extend(buf[..n].iter().filter(|b| **b != 0));
        let mut lines = Vec::new();
        while let Some(end) = self.rx.iter().position(|b| *b == b'\n') {
            let raw: Vec<u8> = self.rx.drain(..=end).collect();
            let text = String::from_utf8_lossy(&raw).trim().to_string();
            if !text.is_empty() {
                lines.push(text);
            }
        }
        // A runaway line means garbage (wrong baud rate); do not let it grow forever.
        if self.rx.len() > 4096 {
            self.rx.clear();
        }
        Ok(lines)
    }

    // ----- events -----

    fn emit(&self, event: Event) {
        let _ = self.events.unbounded_send((self.kind, event));
    }

    fn log(&self, kind: LogKind, text: &str) {
        if !self.quiet {
            self.emit(Event::Log(LogEntry { kind, text: text.to_string() }));
        }
    }

    fn info(&self, text: String) {
        self.emit(Event::Log(LogEntry { kind: LogKind::Info, text }));
    }

    fn notice(&self, text: impl Into<String>) {
        let text = text.into();
        self.info(text.clone());
        self.emit(Event::Notice(text));
    }

    fn publish_status(&mut self) {
        if self.sent_status.as_ref() != Some(&self.status) {
            self.sent_status = Some(self.status.clone());
            self.emit(Event::Status(self.status.clone()));
        }
    }

    fn publish_call(&self) {
        let info = self.call.as_ref().map(|call| CallInfo {
            number: call.number.clone(),
            direction: call.direction,
            state: call.state,
            connected_at: call.connected_at,
            muted: call.muted,
        });
        self.emit(Event::Call(info));
    }
}

/// The first double-quoted field on a line.
fn quoted(line: &str) -> Option<String> {
    let start = line.find('"')? + 1;
    let end = line[start..].find('"')? + start;
    Some(line[start..end].to_string())
}

/// `+CLCC: <id>,<dir>,<stat>,<mode>,<mpty>[,"<number>",<type>]`
fn parse_clcc(line: &str) -> Option<(Direction, CallState, String)> {
    let body = line.strip_prefix("+CLCC:")?;
    let fields: Vec<&str> = body.split(',').map(str::trim).collect();
    let direction = match *fields.get(1)? {
        "1" => Direction::Incoming,
        _ => Direction::Outgoing,
    };
    let state = match *fields.get(2)? {
        "0" => CallState::Active,
        "1" => CallState::Held,
        "2" => CallState::Dialing,
        "3" => CallState::Ringing,
        "4" | "5" => CallState::Incoming,
        _ => return None,
    };
    // Voice calls only (mode 0); data and fax calls are not ours to show.
    if fields.get(3).is_some_and(|mode| *mode != "0") {
        return None;
    }
    Some((direction, state, quoted(body).unwrap_or_default()))
}

/// Some modems report the operator name twice ("Name Name"); show it once.
fn tidy_operator(name: &str) -> String {
    let name = name.trim();
    let words: Vec<&str> = name.split_whitespace().collect();
    if words.len() >= 2 && words.len().is_multiple_of(2) {
        let (first, second) = words.split_at(words.len() / 2);
        if first == second {
            return first.join(" ");
        }
    }
    name.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clcc_outgoing_ringing() {
        let parsed = parse_clcc("+CLCC: 1,0,3,0,0,\"+15550100\",145").unwrap();
        assert_eq!(parsed, (Direction::Outgoing, CallState::Ringing, "+15550100".to_string()));
    }

    #[test]
    fn clcc_incoming_without_number() {
        let parsed = parse_clcc("+CLCC: 1,1,4,0,0").unwrap();
        assert_eq!(parsed, (Direction::Incoming, CallState::Incoming, String::new()));
    }

    #[test]
    fn clcc_ignores_data_calls() {
        assert!(parse_clcc("+CLCC: 1,0,0,1,0,\"123\",129").is_none());
    }

    #[test]
    fn operator_name_is_deduplicated() {
        assert_eq!(tidy_operator("Vi India Vi India"), "Vi India");
        assert_eq!(tidy_operator("Demo Mobile"), "Demo Mobile");
    }

    #[test]
    fn quoted_field() {
        assert_eq!(quoted("+COPS: 0,0,\"Demo Mobile\",7").as_deref(), Some("Demo Mobile"));
        assert_eq!(quoted("+CSQ: 20,99"), None);
    }
}
