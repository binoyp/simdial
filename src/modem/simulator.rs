//! A pretend modem for `--demo`: it answers the AT commands the driver uses
//! and walks calls through realistic states, so the app can be tried without hardware.
//!
//! Extra console commands in demo mode:
//!   AT+SIMRING       an incoming call starts
//!   AT+SIMDROP       the far end hangs up

use super::link::Link;
use super::DeviceKind;
use std::collections::VecDeque;
use std::io;
use std::time::{Duration, Instant};

const DEMO_CALLER: &str = "+15550100";

#[derive(Clone, Copy, PartialEq)]
enum Call {
    None,
    Outgoing { since: Instant },
    Incoming { since: Instant },
    Active,
}

pub struct Simulator {
    kind: DeviceKind,
    out: VecDeque<u8>,
    call: Call,
    number: String,
    last_ring: Instant,
    ring_at: Option<Instant>,
    tick: u32,
}

impl Simulator {
    pub fn new(kind: DeviceKind) -> Self {
        // SIMDIAL_DEMO_RING=<seconds> makes the first device ring after a delay.
        let ring_at = std::env::var("SIMDIAL_DEMO_RING")
            .ok()
            .and_then(|v| v.parse::<f32>().ok())
            .filter(|_| kind == DeviceKind::Sim7600)
            .map(|secs| Instant::now() + Duration::from_secs_f32(secs));
        Self { kind, out: VecDeque::new(), call: Call::None, number: String::new(), last_ring: Instant::now(), ring_at, tick: 0 }
    }

    fn say(&mut self, line: &str) {
        self.out.extend(b"\r\n");
        self.out.extend(line.as_bytes());
        self.out.extend(b"\r\n");
    }

    fn end_call(&mut self) {
        if self.call != Call::None {
            self.call = Call::None;
            self.say("NO CARRIER");
        }
    }

    /// Time-driven behaviour: ringing and the far end picking up.
    fn advance(&mut self) {
        if let Some(at) = self.ring_at {
            if Instant::now() >= at && self.call == Call::None {
                self.ring_at = None;
                self.start_incoming();
            }
        }
        if let Call::Incoming { .. } = self.call {
            if self.last_ring.elapsed() > Duration::from_secs(3) {
                self.last_ring = Instant::now();
                self.say("RING");
                self.say(&format!("+CLIP: \"{DEMO_CALLER}\",145"));
            }
        }
        if let Call::Outgoing { since } = self.call {
            if since.elapsed() > Duration::from_millis(5200) {
                self.call = Call::Active;
                if self.kind == DeviceKind::Sim7600 {
                    self.say("VOICE CALL: BEGIN");
                }
            }
        }
    }

    fn start_incoming(&mut self) {
        self.call = Call::Incoming { since: Instant::now() };
        self.number = DEMO_CALLER.into();
        self.last_ring = Instant::now();
        self.say("RING");
        self.say(&format!("+CLIP: \"{DEMO_CALLER}\",145"));
    }

    fn handle(&mut self, raw: &str) {
        let cmd = raw.trim().to_uppercase();
        self.tick = self.tick.wrapping_add(1);
        match cmd.as_str() {
            "" => return,
            "AT+CGMM" => self.say(if self.kind == DeviceKind::Sim7600 { "SIMCOM_SIM7600G-H" } else { "A6" }),
            "AT+CGMR" => {
                self.say(if self.kind == DeviceKind::Sim7600 { "+CGMR: LE20B04SIM7600G22" } else { "V03.03.20160830011H03" })
            }
            "AT+CPIN?" => self.say("+CPIN: READY"),
            "AT+CSQ" => {
                let base = if self.kind == DeviceKind::Sim7600 { 24 } else { 17 };
                let wobble = (self.tick / 3) % 3;
                self.say(&format!("+CSQ: {},99", base + wobble));
            }
            "AT+CREG?" | "AT+CEREG?" => self.say(&format!("{}: 0,1", &cmd[2..cmd.len() - 1])),
            "AT+COPS?" => self.say(if self.kind == DeviceKind::Sim7600 {
                "+COPS: 0,0,\"Demo Mobile\",7"
            } else {
                "+COPS: 0,0,\"Demo Mobile\""
            }),
            "AT+CPSI?" => self.say("+CPSI: LTE,Online,001-01,0x0001,1,1,EUTRAN-BAND3,1300,5,5,-90,-900,-600,15"),
            "AT+CPCMFRM?" => self.say("+CPCMFRM: 1"),
            "AT+CLCC" => match self.call {
                Call::None => {}
                Call::Outgoing { since } => {
                    let stat = if since.elapsed() > Duration::from_millis(1400) { 3 } else { 2 };
                    let line = format!("+CLCC: 1,0,{stat},0,0,\"{}\",129", self.number);
                    self.say(&line);
                }
                Call::Incoming { .. } => {
                    let line = format!("+CLCC: 1,1,4,0,0,\"{}\",145", self.number);
                    self.say(&line);
                }
                Call::Active => {
                    let line = format!("+CLCC: 1,0,0,0,0,\"{}\",129", self.number);
                    self.say(&line);
                }
            },
            "ATA" => {
                if let Call::Incoming { .. } = self.call {
                    self.call = Call::Active;
                }
            }
            "ATH" | "AT+CHUP" => {
                self.call = Call::None;
            }
            "AT+SIMRING" => {
                if self.call == Call::None {
                    self.start_incoming();
                }
            }
            "AT+SIMDROP" => {
                self.say("OK");
                self.end_call();
                return;
            }
            _ if cmd.starts_with("ATD") => {
                self.number = cmd[3..].trim_end_matches(';').to_string();
                self.call = Call::Outgoing { since: Instant::now() };
            }
            _ if !cmd.starts_with("AT") => {
                self.say("ERROR");
                return;
            }
            _ => {}
        }
        self.say("OK");
    }
}

impl Link for Simulator {
    fn write_all(&mut self, data: &[u8]) -> io::Result<()> {
        for line in String::from_utf8_lossy(data).split('\r') {
            self.handle(line);
        }
        Ok(())
    }

    fn read(&mut self, buf: &mut [u8], timeout: Duration) -> io::Result<usize> {
        self.advance();
        if self.out.is_empty() {
            std::thread::sleep(timeout.min(Duration::from_millis(40)));
            self.advance();
        }
        let n = buf.len().min(self.out.len());
        for slot in buf.iter_mut().take(n) {
            *slot = self.out.pop_front().unwrap_or(0);
        }
        Ok(n)
    }
}
