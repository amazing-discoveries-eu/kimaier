//! Kimai REST API client, replacing the former `src/services/timesheets.ts`
//! and the option-loading part of `src/composables/useBookingSelection.ts`.
//!
//! The client is synchronous (built on `reqwest`'s blocking client) so it can be
//! called directly from the GPUI data layer without a global async runtime. The
//! GPUI UI layer may call these functions from a worker task; the response
//! types are `Send + 'static` and hold no GPUI references, so returning them to
//! the UI is safe.
//!
//! Only finished calendar months are cached (see [`timesheet_cache`]); the
//! current month is always fetched directly from Kimai.

use super::settings::User;
use super::timesheet_cache::{self, CachedHistory};
use chrono::{DateTime, Datelike, Local, NaiveDate, NaiveDateTime, TimeZone};
use reqwest::StatusCode;
use reqwest::blocking::Client;
use serde::Deserialize;

/// Per-request timeout, mirroring the former `AbortSignal.timeout(30_000)`.
const REQUEST_TIMEOUT_SECS: u64 = 30;
/// Page size for the paginated timesheet listing.
const PAGE_SIZE: usize = 500;
/// Cache-key / range timestamp format, matching the JS cache format.
const ISO_FMT: &str = "%Y-%m-%dT%H:%M:%S";

/// A single Kimai timesheet entry. `end` is `None` while the entry is running.
#[derive(Debug, Clone, Deserialize)]
#[serde(try_from = "TimesheetResponse")]
pub struct Timesheet {
    pub id: i64,
    pub begin: String,
    pub end: Option<String>,
    pub duration: i64,
}

#[derive(Deserialize)]
struct TimesheetResponse {
    id: i64,
    begin: String,
    end: Option<String>,
    duration: Option<i64>,
}

impl TryFrom<TimesheetResponse> for Timesheet {
    type Error = &'static str;

    fn try_from(entry: TimesheetResponse) -> Result<Self, Self::Error> {
        let duration = match entry.duration {
            Some(duration) if duration >= 0 => duration,
            None if entry.end.as_deref().is_none_or(str::is_empty) => 0,
            _ => return Err("Invalid timesheet duration"),
        };
        Ok(Self {
            id: entry.id,
            begin: entry.begin,
            end: entry.end,
            duration,
        })
    }
}

impl Timesheet {
    pub fn local_begin(&self) -> Result<DateTime<Local>, String> {
        if let Ok(time) = DateTime::parse_from_rfc3339(&self.begin) {
            return Ok(time.with_timezone(&Local));
        }
        if let Ok(time) = DateTime::parse_from_str(&self.begin, "%Y-%m-%dT%H:%M:%S%z") {
            return Ok(time.with_timezone(&Local));
        }
        NaiveDateTime::parse_from_str(&self.begin, ISO_FMT)
            .ok()
            .and_then(|time| Local.from_local_datetime(&time).earliest())
            .ok_or_else(|| format!("Invalid timesheet start: {}", self.begin))
    }

    pub fn seconds_at(&self, now: DateTime<Local>) -> i64 {
        if self.end.as_deref().is_some_and(|end| !end.is_empty()) {
            self.duration
        } else {
            self.local_begin()
                .map_or(0, |begin| (now - begin).num_seconds().max(0))
        }
    }
}

/// A selectable project (from `GET projects?visible=1`).
#[derive(Debug, Clone, Deserialize)]
pub struct Project {
    pub id: i64,
    pub name: String,
    #[serde(default, rename = "parentTitle", alias = "parent_title")]
    pub parent_title: Option<String>,
    /// Whether global activities (with `project == null`) may be used for this
    /// project. `None`/absent means "not explicitly false", i.e. allowed.
    #[serde(default, rename = "globalActivities", alias = "global_activities")]
    pub global_activities: Option<bool>,
}

/// A selectable activity (from `GET activities?visible=1`).
#[derive(Debug, Clone, Deserialize)]
pub struct Activity {
    pub id: i64,
    pub name: String,
    /// The project this activity belongs to, or `null` for a global activity.
    #[serde(default)]
    pub project: Option<i64>,
}

/// The identified Kimai user (from `GET users/me`).
#[derive(Debug, Clone, Deserialize)]
struct KimaiUser {
    id: i64,
}

/// Everything needed to talk to a Kimai backend.
#[derive(Debug, Clone)]
pub struct Connection {
    pub api_url: String,
    pub api_token: String,
}

impl From<&User> for Connection {
    fn from(user: &User) -> Self {
        Self {
            api_url: user.api_url.clone(),
            api_token: user.api_token.clone(),
        }
    }
}

/// The calculation start date: `count_from` when set, otherwise `work_start`.
/// Mirrors `calculationStart()` in the former `timesheets.ts`.
pub fn calculation_start(user: &User) -> String {
    user.calculation_start()
}

impl Connection {
    fn api_base(&self) -> String {
        self.api_url.trim_end_matches('/').to_string()
    }

    fn client(&self) -> Result<Client, String> {
        Client::builder()
            .timeout(std::time::Duration::from_secs(REQUEST_TIMEOUT_SECS))
            .build()
            .map_err(|e| e.to_string())
    }

    fn get_json<T: for<'de> Deserialize<'de>>(&self, path: &str) -> Result<T, String> {
        let url = format!("{}/api/{}", self.api_base(), path);
        let response = self
            .client()?
            .get(&url)
            .header("Authorization", format!("Bearer {}", self.api_token))
            .header("Accept", "application/json")
            .send()
            .map_err(|e| e.to_string())?;

        let status = response.status();
        let text = response.text().map_err(|e| e.to_string())?;
        if !status.is_success() {
            return Err(format!(
                "Kimai request to {path} failed (HTTP {status}): {}",
                text.trim()
            ));
        }
        serde_json::from_str(&text).map_err(|e| format!("invalid JSON from {path}: {e}"))
    }
}

/// Fetches the currently running timesheet(s), mirroring `getActiveActivity()`
/// in the former store.
pub fn get_active_timesheets(conn: &Connection) -> Result<Vec<Timesheet>, String> {
    conn.get_json("timesheets/active")
}

/// Starts a new timesheet, mirroring the `POST timesheets` branch of
/// `changeState()` in `Control.vue`.
pub fn start_timesheet(
    conn: &Connection,
    begin: &str,
    project: i64,
    activity: i64,
) -> Result<Timesheet, String> {
    let client = conn.client()?;
    let url = format!("{}/api/timesheets", conn.api_base());
    let body = serde_json::json!({
        "begin": begin,
        "end": "",
        "project": project,
        "activity": activity,
        "description": "",
        "tags": "",
    });
    let response = client
        .post(&url)
        .header("Authorization", format!("Bearer {}", conn.api_token))
        .header("Content-Type", "application/json")
        .json(&body)
        .send()
        .map_err(|e| e.to_string())?;
    let status = response.status();
    let text = response.text().map_err(|e| e.to_string())?;
    if !status.is_success() {
        return Err(format!("Failed to start timesheet (HTTP {status})."));
    }
    serde_json::from_str(&text).map_err(|e| format!("invalid timesheet response: {e}"))
}

/// Stops a running timesheet by id, mirroring the `PATCH timesheets/{id}/stop`
/// branch of `changeState()`.
pub fn stop_timesheet(conn: &Connection, id: i64) -> Result<(), String> {
    let client = conn.client()?;
    let url = format!("{}/api/timesheets/{}/stop", conn.api_base(), id);
    let response = client
        .patch(&url)
        .header("Authorization", format!("Bearer {}", conn.api_token))
        .send()
        .map_err(|e| e.to_string())?;
    let status = response.status();
    if !status.is_success() {
        let text = response.text().unwrap_or_default();
        return Err(format!(
            "Failed to stop timesheet (HTTP {status}). {}",
            text.trim()
        ));
    }
    Ok(())
}

/// Loads the project and activity options, mirroring `loadOptions()` in
/// `useBookingSelection.ts`.
pub fn load_options(conn: &Connection) -> Result<(Vec<Project>, Vec<Activity>), String> {
    if conn.api_url.is_empty() || conn.api_token.is_empty() {
        return Err("Please configure the Kimai URL and API token in Settings.".into());
    }
    let projects: Vec<Project> = conn.get_json("projects?visible=1")?;
    let activities: Vec<Activity> = conn.get_json("activities?visible=1")?;
    Ok((projects, activities))
}

/// Paginated timesheet fetch for a `[begin, end]` range, mirroring
/// `getActivities()` in `timesheets.ts`.
pub fn get_activities(conn: &Connection, begin: &str, end: &str) -> Result<Vec<Timesheet>, String> {
    let mut list: Vec<Timesheet> = Vec::new();
    let client = conn.client()?;
    let url = format!("{}/api/timesheets", conn.api_base());

    let mut total_pages: Option<u64> = None;
    let mut page = 1u64;
    loop {
        let query = [
            ("begin", begin),
            ("end", end),
            ("page", &page.to_string()),
            ("size", &PAGE_SIZE.to_string()),
            ("order", "ASC"),
        ];
        let response = client
            .get(&url)
            .header("Authorization", format!("Bearer {}", conn.api_token))
            .header("Accept", "application/json")
            .query(&query)
            .send()
            .map_err(|e| e.to_string())?;

        let status = response.status();
        // A 404 on a later page (when pagination headers were unavailable) marks
        // the end of the data, exactly as the former JS did.
        if page > 1 && total_pages.is_none() && status == StatusCode::NOT_FOUND {
            break;
        }
        if !status.is_success() {
            return Err(format!("Failed to load timesheets (HTTP {status})."));
        }

        let total = response
            .headers()
            .get("X-Total-Pages")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.trim().parse::<u64>().ok());
        if let Some(t) = total {
            total_pages = Some(t);
        }

        let text = response.text().map_err(|e| e.to_string())?;
        let page_items: Vec<Timesheet> =
            serde_json::from_str(&text).map_err(|_| "Invalid timesheets response.".to_string())?;

        // Validate shape the way the former JS did, guarding against corrupt data.
        for item in &page_items {
            if item.begin.is_empty() {
                return Err("Invalid timesheets response.".into());
            }
        }

        let last_page_items = page_items.len();
        list.extend(page_items);
        if last_page_items == 0 {
            break;
        }
        if let Some(total) = total_pages {
            if page >= total {
                break;
            }
        } else if last_page_items < PAGE_SIZE {
            break;
        }
        page += 1;
    }
    Ok(list)
}

/// Returns the total billed seconds in finished months before the current month,
/// mirroring `getHistoricalSeconds()` in `timesheets.ts`.
///
/// Finished months are cached in SQLite; the current month is excluded and read
/// live elsewhere.
pub fn get_historical_seconds(
    conn: &Connection,
    user: &User,
    cache_dir: &std::path::Path,
    as_of: NaiveDate,
    rebuild: bool,
) -> Result<i64, String> {
    let start_date = calculation_start(user);
    let start = match NaiveDate::parse_from_str(&start_date, "%Y-%m-%d") {
        Ok(date) => date
            .and_hms_opt(0, 0, 0)
            .ok_or_else(|| "Please configure a valid calculation start date.".to_string())?,
        Err(_) => return Err("Please configure a valid calculation start date.".into()),
    };
    let first_of_month = as_of
        .with_day(1)
        .and_then(|date| date.and_hms_opt(0, 0, 0))
        .ok_or("Invalid history boundary.")?;

    if start >= first_of_month {
        return Ok(0);
    }

    let kimai_user: KimaiUser = conn.get_json("users/me")?;
    let scope = serde_json::json!([conn.api_base(), kimai_user.id, start_date]).to_string();

    let connection = timesheet_cache::open(cache_dir)?;
    let cached: Option<CachedHistory> = if rebuild {
        None
    } else {
        timesheet_cache::read(&connection, &scope)?
    };

    let covered_until: NaiveDateTime = match &cached {
        Some(cached) if cached.total_seconds < 0 => {
            return Err("Invalid history cache. Please rebuild it in Settings.".into());
        }
        Some(cached) => NaiveDateTime::parse_from_str(&cached.covered_until, ISO_FMT)
            .or_else(|_| {
                chrono::DateTime::parse_from_rfc3339(&cached.covered_until).map(|dt| dt.naive_utc())
            })
            .map_err(|_| "Invalid history cache. Please rebuild it in Settings.".to_string())?,
        None => start,
    };
    if covered_until > first_of_month || covered_until < start {
        return Err("Invalid history cache. Please rebuild it in Settings.".into());
    }
    if covered_until == first_of_month {
        return Ok(cached.as_ref().map_or(0, |c| c.total_seconds));
    }

    let covered_str = covered_until.format(ISO_FMT).to_string();
    let boundary_minus_1 = (first_of_month - chrono::Duration::seconds(1))
        .format(ISO_FMT)
        .to_string();
    let activities = get_activities(conn, &covered_str, &boundary_minus_1)?;
    if activities
        .iter()
        .any(|a| a.end.as_deref().is_none_or(str::is_empty))
    {
        return Err(
            "Please stop the running timesheet from a previous month before loading history."
                .into(),
        );
    }
    let total: i64 = cached.as_ref().map_or(0, |c| c.total_seconds)
        + activities.iter().map(|a| a.duration).sum::<i64>();

    timesheet_cache::write(
        &connection,
        &scope,
        &CachedHistory {
            covered_until: first_of_month.format(ISO_FMT).to_string(),
            total_seconds: total,
        },
    )?;
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calculation_start_prefers_count_from_then_work_start() {
        let user = User {
            count_from: Some("2025-03-01".into()),
            work_start: "2024-01-01".into(),
            ..Default::default()
        };
        assert_eq!(calculation_start(&user), "2025-03-01");

        let user = User {
            count_from: None,
            work_start: "2024-01-01".into(),
            ..Default::default()
        };
        assert_eq!(calculation_start(&user), "2024-01-01");

        let user = User {
            count_from: Some("".into()),
            work_start: "2024-01-01".into(),
            ..Default::default()
        };
        assert_eq!(calculation_start(&user), "2024-01-01");
    }

    #[test]
    fn history_uses_the_caller_date_even_if_the_current_month_has_changed() {
        let as_of = NaiveDate::from_ymd_opt(2024, 12, 31).unwrap();
        let user = User {
            work_start: "2024-12-01".into(),
            ..Default::default()
        };
        let conn = Connection {
            api_url: String::new(),
            api_token: String::new(),
        };
        let dir = tempfile::tempdir().unwrap();
        // On this date December is still live. The history path must return before using the URL.
        assert_eq!(
            get_historical_seconds(&conn, &user, dir.path(), as_of, false).unwrap(),
            0
        );
        assert!(!dir.path().join("timesheets.sqlite").exists());
    }

    #[test]
    fn only_running_entries_can_omit_their_duration() {
        for duration in [serde_json::Value::Null, serde_json::json!(-1)] {
            let finished = serde_json::json!({
                "id": 1, "begin": "2024-12-10T09:00:00", "end": "2024-12-10T10:00:00",
                "duration": duration,
            });
            assert!(serde_json::from_value::<Timesheet>(finished.clone()).is_err());
            let mut missing = finished;
            missing.as_object_mut().unwrap().remove("duration");
            assert!(serde_json::from_value::<Timesheet>(missing).is_err());
        }
        let running = serde_json::json!({
            "id": 1, "begin": "2024-12-10T09:00:00", "end": null, "duration": null,
        });
        assert_eq!(
            serde_json::from_value::<Timesheet>(running)
                .unwrap()
                .duration,
            0
        );
    }

    #[test]
    fn invalid_calculation_start_is_an_error() {
        let user = User {
            count_from: None,
            work_start: "not-a-date".into(),
            ..Default::default()
        };
        let conn = Connection {
            api_url: "https://example.com".into(),
            api_token: "t".into(),
        };
        let dir = tempfile::tempdir().unwrap();
        assert!(
            get_historical_seconds(
                &conn,
                &user,
                dir.path(),
                chrono::Local::now().date_naive(),
                false
            )
            .is_err()
        );
        assert!(!dir.path().join("timesheets.sqlite").exists());
    }
}
