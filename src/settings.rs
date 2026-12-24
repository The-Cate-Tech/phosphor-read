// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! Small JSON settings file. Every privacy-relevant switch defaults to off.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Phosphor Modern ("modern") or the desktop's own colours ("system").
    pub look: String,
    pub night_page: bool,
    /// Autofill profiles: off until the user turns them on.
    pub autofill: bool,
    pub active_profile: Option<String>,
    /// The Phosphor bus socket: off until the user turns it on.
    pub bus: bool,
    pub sidebar: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            look: "modern".into(),
            night_page: false,
            autofill: false,
            active_profile: None,
            bus: false,
            sidebar: true,
        }
    }
}

fn path() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from(".config"))
        .join("phosphor-read/settings.json")
}

impl Settings {
    pub fn load() -> Settings {
        std::fs::read(path())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let p = path();
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Ok(b) = serde_json::to_vec_pretty(self) {
            // Whole or not at all: a crash can't leave a half-written file.
            let tmp = p.with_extension("json.tmp");
            if std::fs::write(&tmp, b).is_ok() {
                let _ = std::fs::rename(&tmp, &p);
            }
        }
    }
}

/// Folder for app data (saved signature, journal).
pub fn data_dir() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from(".local/share"))
        .join("phosphor-read")
}

pub fn state_dir() -> PathBuf {
    dirs::state_dir()
        .or_else(dirs::data_dir)
        .unwrap_or_else(|| PathBuf::from(".local/state"))
        .join("phosphor-read")
}

#[cfg(test)]
mod tests {
    #[test]
    fn privacy_switches_default_off() {
        let s = super::Settings::default();
        assert!(!s.autofill);
        assert!(!s.bus);
        let parsed: super::Settings = serde_json::from_str("{}").unwrap();
        assert!(!parsed.autofill && !parsed.bus);
    }
}
