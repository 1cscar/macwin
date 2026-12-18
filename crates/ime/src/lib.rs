//! MacWin IME bridge — IMCC/TSF Chinese-English toggle + per-app state.
//!
//! M0 scaffold: state model. M1 wires IMCC (GIMF layouts, Microsoft Binyin)
//! and TSF (ITfTextInputContext) for third-party IMEs.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImeLanguage {
    Chinese,
    English,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImeConfig {
    /// Remember Chinese/English state per application.
    pub per_app_state: bool,
    /// auto | binyin | <third-party id>
    pub prefer_ime: String,
}

impl Default for ImeConfig {
    fn default() -> Self {
        Self { per_app_state: false, prefer_ime: "auto".into() }
    }
}

pub struct ImeBridge {
    pub config: ImeConfig,
    per_app: HashMap<String, ImeLanguage>,
}

impl ImeBridge {
    pub fn new() -> Self {
        Self { config: ImeConfig::default(), per_app: HashMap::new() }
    }

    /// Toggle the language for `app`; returns the new state.
    pub fn toggle(&mut self, app: &str) -> ImeLanguage {
        let cur = self.state(app);
        let next = match cur {
            ImeLanguage::Chinese => ImeLanguage::English,
            ImeLanguage::English => ImeLanguage::Chinese,
        };
        self.per_app.insert(app.to_string(), next);
        next
    }

    pub fn state(&self, app: &str) -> ImeLanguage {
        self.per_app.get(app).copied().unwrap_or(ImeLanguage::English)
    }

    pub fn set(&mut self, app: &str, lang: ImeLanguage) {
        self.per_app.insert(app.to_string(), lang);
    }
}