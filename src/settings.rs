//! Runtime server settings (v0.11, Settings page): a small JSON file next to
//! schedules.json holding the knobs that are safe to change without a restart.
//! Same secret-safe write pattern as sched::save (tmp file created 0600, rename
//! carries the mode), so a future secret-bearing knob cannot leak by accident.
//!
//! Knobs today: `runs_keep` (in-memory run history cap) and `log_keep` (server
//! event ring cap). Auth modes stay flag-driven on purpose - changing them at
//! runtime would mean changing the security posture mid-session.

use serde_json::{json, Value};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub runs_keep: usize,
    pub log_keep: usize,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            runs_keep: 50,
            log_keep: 300,
        }
    }
}

impl Settings {
    pub const RUNS_RANGE: std::ops::RangeInclusive<usize> = 10..=1000;
    pub const LOG_RANGE: std::ops::RangeInclusive<usize> = 10..=5000;

    pub fn validate(&self) -> Result<(), String> {
        if !Self::RUNS_RANGE.contains(&self.runs_keep) {
            return Err(format!(
                "runs_keep must be {}..={}",
                Self::RUNS_RANGE.start(),
                Self::RUNS_RANGE.end()
            ));
        }
        if !Self::LOG_RANGE.contains(&self.log_keep) {
            return Err(format!(
                "log_keep must be {}..={}",
                Self::LOG_RANGE.start(),
                Self::LOG_RANGE.end()
            ));
        }
        Ok(())
    }

    /// by value (the struct is Copy - clippy wrong_self_convention)
    pub fn to_json(self) -> Value {
        json!({ "runs_keep": self.runs_keep, "log_keep": self.log_keep })
    }

    /// unknown keys are ignored (forward compat); missing keys keep defaults
    pub fn from_value(v: &Value) -> Result<Settings, String> {
        let mut s = Settings::default();
        if let Some(o) = v.as_object() {
            // unknown keys are ignored (forward compat); a body with no known
            // key at all - including {} - is a no-op the UI never sends
            if !o.contains_key("runs_keep") && !o.contains_key("log_keep") {
                return Err("no known setting in body".into());
            }
            if let Some(n) = o.get("runs_keep").and_then(Value::as_u64) {
                s.runs_keep = n as usize;
            }
            if let Some(n) = o.get("log_keep").and_then(Value::as_u64) {
                s.log_keep = n as usize;
            }
        } else {
            return Err("body must be a JSON object".into());
        }
        s.validate()?;
        Ok(s)
    }
}

pub fn load(path: &str) -> Settings {
    match std::fs::read_to_string(path) {
        Ok(s) => match serde_json::from_str::<Value>(&s) {
            Ok(v) => Settings::from_value(&v).unwrap_or_default(),
            Err(_) => Settings::default(),
        },
        Err(_) => Settings::default(),
    }
}

pub fn save(path: &str, s: &Settings) -> std::io::Result<()> {
    let tmp = format!("{path}.tmp");
    let _ = std::fs::remove_file(&tmp);
    let mut opts = std::fs::OpenOptions::new();
    opts.create(true).write(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
    let mut f = opts.open(&tmp)?;
    std::io::Write::write_all(
        &mut f,
        serde_json::to_string_pretty(&s.to_json())
            .unwrap()
            .as_bytes(),
    )?;
    std::io::Write::flush(&mut f)?;
    drop(f);
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_validation() {
        let d = Settings::default();
        assert_eq!((d.runs_keep, d.log_keep), (50, 300));
        assert!(d.validate().is_ok());
        assert!(Settings {
            runs_keep: 9,
            log_keep: 300
        }
        .validate()
        .is_err());
        assert!(Settings {
            runs_keep: 50,
            log_keep: 5001
        }
        .validate()
        .is_err());
    }

    #[test]
    fn from_value_tolerates_unknown_keys_and_rejects_empty() {
        let v = json!({ "runs_keep": 80, "future": true });
        assert_eq!(Settings::from_value(&v).unwrap().runs_keep, 80);
        assert!(Settings::from_value(&json!({})).is_err());
        assert!(Settings::from_value(&json!("x")).is_err());
    }

    #[test]
    fn roundtrip_and_missing_file() {
        let dir = std::env::temp_dir().join(format!("ismail-settings-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("settings.json").to_str().unwrap().to_string();
        assert_eq!(load(&p), Settings::default()); // missing -> defaults
        let s = Settings {
            runs_keep: 77,
            log_keep: 400,
        };
        save(&p, &s).unwrap();
        assert_eq!(load(&p), s);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        std::fs::remove_dir_all(&dir).ok();
    }
}
