//! Persistence of the user configuration, replacing the former
//! `@tauri-apps/plugin-store` `LazyStore('kimaier.dat')`.
//!
//! The on-disk format is a JSON object with a single top-level `user` key,
//! matching the layout the Python `scripts/fill_missing_times.py` relies on, so
//! both readers stay in sync:
//!
//! ```json
//! {
//!   "user": {
//!     "api_url": "https://...",
//!     "api_token": "...",
//!     "work_start": "YYYY-MM-DD",
//!     "week_hours": 37.5,
//!     "work_days": ["Mo", "Tu", "We", "Th", "Fr"],
//!     "project_id": 1,
//!     "activity_id": 2,
//!     "count_from": "YYYY-MM-DD"
//!   }
//! }
//! ```
//!
//! UI-only fields (`project`, `activity`, `state`) and the legacy `api_pass`
//! fallback are also honored: a token is read as `api_token` first, then
//! `api_pass`.

use serde::{Deserialize, Deserializer, Serialize};
use std::{io::Write, path::Path};

/// The persisted user configuration.
///
/// Serialization uses `None` skipping so UI-only and optional fields stay out of
/// the file when unset, while deserialization tolerates their absence.
#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
pub struct User {
    /// Base URL of the Kimai backend (without the `/api` suffix).
    #[serde(default)]
    pub api_url: String,
    /// Bearer token. Legacy installations used `api_pass`, which is read as a
    /// fallback via the deserializer and normalized onto `api_token`.
    #[serde(default, deserialize_with = "null_as_default")]
    pub api_token: String,
    /// First day the timer counts work from (calendar day, `YYYY-MM-DD`).
    #[serde(default)]
    pub work_start: String,
    /// Target hours per week (may be fractional, e.g. `37.5`).
    #[serde(default)]
    pub week_hours: f64,
    /// Which days of the week count as work days.
    #[serde(default, deserialize_with = "null_as_default")]
    pub work_days: Vec<String>,
    /// Selected project id.
    #[serde(default)]
    pub project_id: i64,
    /// Selected activity id.
    #[serde(default)]
    pub activity_id: i64,
    /// Optional override of the calculation start date. When absent, the
    /// calculation start falls back to `work_start`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count_from: Option<String>,
    /// Display name of the selected project (UI only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// Display name of the selected activity (UI only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity: Option<String>,
    /// Last control state (UI only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
}

fn null_as_default<'de, T: Default + Deserialize<'de>, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<T, D::Error> {
    Option::<T>::deserialize(deserializer).map(Option::unwrap_or_default)
}

impl User {
    /// The calculation start date: `count_from` when set, otherwise `work_start`.
    /// Mirrors `calculationStart()` in the former `timesheets.ts`.
    pub fn calculation_start(&self) -> String {
        self.count_from
            .clone()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| self.work_start.clone())
    }
}

/// The top-level `kimaier.dat` document.
#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
pub struct Config {
    #[serde(default)]
    pub user: User,
}

impl Config {
    /// Returns `true` when the configuration is usable (a URL and token are set),
    /// mirroring the `getStore()` branch that routes to the Control page.
    pub fn is_configured(&self) -> bool {
        !self.user.api_url.is_empty() && !self.user.api_token.is_empty()
    }
}

/// Legacy `api_pass` fallback. A `kimaier.dat` written by an old build may store
/// the token under `api_pass` instead of `api_token`.
#[derive(Deserialize)]
struct LegacyUser {
    #[serde(default)]
    api_pass: Option<String>,
}

/// Loads and normalizes the configuration from `path`.
///
/// A missing or unreadable file yields a default, unconfigured `Config` (the
/// caller then routes to the Settings page). A malformed file yields an error so
/// the user is not silently reset.
pub fn load(path: &Path) -> Result<Config, String> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Config::default()),
        Err(e) => return Err(e.to_string()),
    };

    let raw: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    let user_raw = raw.get("user");

    // Normalize the legacy `api_pass` field onto `api_token`.
    let user: User = match user_raw {
        Some(value) => {
            let legacy: LegacyUser = serde_json::from_value(value.clone())
                .map_err(|e| format!("invalid user config: {e}"))?;
            let mut user: User = serde_json::from_value(value.clone())
                .map_err(|e| format!("invalid user config: {e}"))?;
            if user.api_token.is_empty() {
                user.api_token = legacy.api_pass.unwrap_or_default();
            }
            user
        }
        None => User::default(),
    };

    let config = Config { user };
    Ok(config)
}

/// Writes the configuration to `path`, atomically (write to a temp file then
/// rename) so a crash mid-write cannot corrupt the existing file.
pub fn save(path: &Path, config: &Config) -> Result<(), String> {
    let directory = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(directory).map_err(|e| e.to_string())?;

    let mut serialized = serde_json::to_vec_pretty(config).map_err(|e| e.to_string())?;
    serialized.push(b'\n');

    let mut tmp = tempfile::NamedTempFile::new_in(directory).map_err(|e| e.to_string())?;
    tmp.write_all(&serialized).map_err(|e| e.to_string())?;
    tmp.as_file().sync_all().map_err(|e| e.to_string())?;
    tmp.persist(path).map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Config {
        Config {
            user: User {
                api_url: "https://kimai.example.com".into(),
                api_token: "secret-token".into(),
                work_start: "2025-01-01".into(),
                week_hours: 37.5,
                work_days: vec![
                    "Mo".into(),
                    "Tu".into(),
                    "We".into(),
                    "Th".into(),
                    "Fr".into(),
                ],
                project_id: 1,
                activity_id: 2,
                count_from: None,
                project: Some("Acme".into()),
                activity: Some("Development".into()),
                state: None,
            },
        }
    }

    #[test]
    fn round_trips_preserving_the_user_wrapper() {
        let path = std::env::temp_dir().join(format!(
            "kimaier-config-test-{}-{}.dat",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
        ));
        {
            let config = sample();
            save(&path, &config).unwrap();

            // The on-disk shape must keep the top-level `user` key so the Python
            // script keeps reading it.
            let raw: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            assert!(raw.get("user").is_some());
            assert_eq!(raw["user"]["api_url"], "https://kimai.example.com");
            assert_eq!(raw["user"]["week_hours"], 37.5);
            assert_eq!(raw["user"]["work_days"].as_array().unwrap().len(), 5);
            // UI-only and optional fields that are `None` must be skipped.
            assert!(raw["user"].get("state").is_none());
        }
        let reloaded = load(&path).unwrap();
        assert_eq!(reloaded.user, sample().user);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn missing_file_yields_default_unconfigured() {
        let path = std::env::temp_dir().join("kimaier-config-does-not-exist.dat");
        if path.exists() {
            std::fs::remove_file(&path).unwrap();
        }
        let config = load(&path).unwrap();
        assert!(!config.is_configured());
        assert!(config.user.api_token.is_empty());
    }

    #[test]
    fn legacy_api_pass_falls_back_to_api_token() {
        let path = std::env::temp_dir().join(format!(
            "kimaier-config-legacy-{}-{}.dat",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
        ));
        let legacy =
            r#"{ "user": { "api_url": "https://x", "api_pass": "old-token", "work_days": [] } }"#;
        std::fs::write(&path, legacy).unwrap();
        let config = load(&path).unwrap();
        assert_eq!(config.user.api_token, "old-token");
        assert!(config.is_configured());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn malformed_file_is_an_error() {
        let path = std::env::temp_dir().join("kimaier-config-bad.dat");
        std::fs::write(&path, b"not json").unwrap();
        assert!(load(&path).is_err());
        std::fs::remove_file(path).unwrap();
    }
}
