//! Shared persistent demo state for both on-device `.appex` compilation and the localhost
//! streaming HTTP compiler server.

use std::path::Path;

/// Persistent interactive state mutated by tapping Home Screen widget buttons.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DemoState {
    pub edition: u32,
    pub refract_count: u32,
    pub metaball_count: u32,
    /// `0` = 3D Holo Pass, `1` = Live Metrics (Gauge + Progress + Sparkline)
    pub holo_tab: u8,
}

impl Default for DemoState {
    fn default() -> Self {
        Self {
            edition: 7,
            refract_count: 1,
            metaball_count: 1,
            holo_tab: 0,
        }
    }
}

impl DemoState {
    /// Applies a discrete widget tap action (`action_id`, `payload`).
    pub fn apply_action(&mut self, action_id: &str, payload: &str) {
        match action_id {
            "mint_edition" => {
                self.edition = self.edition.saturating_add(1);
            }
            "switch_tab" => {
                self.holo_tab = if payload == "metrics" {
                    1
                } else if payload == "pass" {
                    0
                } else {
                    1 - (self.holo_tab & 1)
                };
            }
            "cycle_refract" => {
                self.refract_count = self.refract_count.saturating_add(1);
            }
            "cycle_metaball" => {
                self.metaball_count = self.metaball_count.saturating_add(1);
            }
            _ => {}
        }
    }

    /// Serializes to compact key=value text (zero `serde_json` dependency).
    pub fn encode_text(&self) -> String {
        format!(
            "edition={}\nrefract={}\nmetaball={}\nholo_tab={}\n",
            self.edition, self.refract_count, self.metaball_count, self.holo_tab
        )
    }

    /// Parses compact key=value text, falling back to defaults on missing fields.
    pub fn decode_text(text: &str) -> Self {
        let mut s = Self::default();
        for line in text.lines() {
            if let Some((k, v)) = line.split_once('=') {
                let v = v.trim();
                match k.trim() {
                    "edition" => {
                        if let Ok(n) = v.parse() { s.edition = n; }
                    }
                    "refract" => {
                        if let Ok(n) = v.parse() { s.refract_count = n; }
                    }
                    "metaball" => {
                        if let Ok(n) = v.parse() { s.metaball_count = n; }
                    }
                    "holo_tab" => {
                        if let Ok(n) = v.parse() { s.holo_tab = n; }
                    }
                    _ => {}
                }
            }
        }
        s
    }

    /// Loads state from `<dir>/chrono-demo-state.txt`, returning defaults if missing.
    pub fn load_from_dir(dir: &Path) -> Self {
        let p = dir.join("chrono-demo-state.txt");
        match std::fs::read_to_string(p) {
            Ok(txt) => Self::decode_text(&txt),
            Err(_) => Self::default(),
        }
    }

    /// Atomically persists state to `<dir>/chrono-demo-state.txt`.
    pub fn save_to_dir(&self, dir: &Path) {
        let _ = std::fs::create_dir_all(dir);
        let tmp = dir.join(".chrono-demo-state.txt.tmp");
        let dst = dir.join("chrono-demo-state.txt");
        if std::fs::write(&tmp, self.encode_text()).is_ok() {
            let _ = std::fs::rename(&tmp, &dst);
        }
    }
}
