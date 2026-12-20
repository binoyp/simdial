//! Call log, stored as JSON in the platform data directory.

use crate::config::data_dir;
use crate::modem::{DeviceKind, Direction};
use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};

const MAX_ENTRIES: usize = 500;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CallRecord {
    pub number: String,
    pub device: DeviceKind,
    pub direction: Direction,
    pub started: DateTime<Local>,
    /// Seconds the call was connected; zero if it was never answered.
    pub duration_secs: u64,
    pub answered: bool,
}

#[derive(Default)]
pub struct History {
    pub entries: Vec<CallRecord>,
    /// When false nothing is written to disk (demo mode).
    persist: bool,
}

impl History {
    pub fn load(persist: bool) -> Self {
        let entries = if persist {
            std::fs::read_to_string(data_dir().join("history.json"))
                .ok()
                .and_then(|text| serde_json::from_str(&text).ok())
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        Self { entries, persist }
    }

    /// Adds a record at the top (newest first).
    pub fn push(&mut self, record: CallRecord) {
        self.entries.insert(0, record);
        self.entries.truncate(MAX_ENTRIES);
        self.save();
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.save();
    }

    fn save(&self) {
        if !self.persist {
            return;
        }
        let dir = data_dir();
        if std::fs::create_dir_all(&dir).is_ok() {
            if let Ok(text) = serde_json::to_string_pretty(&self.entries) {
                let _ = std::fs::write(dir.join("history.json"), text);
            }
        }
    }
}
