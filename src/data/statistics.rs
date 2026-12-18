use super::{
    duration,
    settings::User,
    timesheets::{
        Connection, KimaiUser, Timesheet, get_activities, get_historical_seconds, get_user,
    },
};
use chrono::{DateTime, Datelike, Days, Local, Months, NaiveDate};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

pub const REGIONS: &[&str] = &[
    "NATIONAL", "BW", "BY", "BE", "BB", "HB", "HH", "HE", "MV", "NI", "NW", "RP", "SL", "SN", "ST",
    "SH", "TH", "NONE",
];
const DAYS: [&str; 7] = ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"];

pub struct WorkSchedule {
    pub needs_start: bool,
    pub needs_hours: bool,
    pub needs_days: bool,
    start: Option<NaiveDate>,
    end: Option<NaiveDate>,
    daily: [f64; 7],
}

impl WorkSchedule {
    pub fn from_profile(profile: &KimaiUser, user: &User) -> Self {
        let pref = |name: &str| {
            profile
                .preferences
                .iter()
                .find(|p| p.name == name)
                .map(|p| &p.value)
        };
        let date = |name: &str| pref(name).and_then(|v| parse_date(v.as_str()?));
        let number =
            |name: &str| pref(name).and_then(|v| v.as_f64().or_else(|| v.as_str()?.parse().ok()));
        let start = date("work_start_day");
        let mode = pref("work_contract_type").and_then(|v| v.as_str());
        let daily = [
            "monday",
            "tuesday",
            "wednesday",
            "thursday",
            "friday",
            "saturday",
            "sunday",
        ]
        .map(|day| number(&format!("work_{day}")).unwrap_or(0.));
        let has_daily = matches!(mode, None | Some("day")) && valid_daily(&daily);
        let hours = (mode == Some("week"))
            .then(|| number("hours_per_week"))
            .flatten()
            .filter(|seconds| seconds.is_finite() && *seconds > 0.);
        let days = (mode == Some("week"))
            .then(|| {
                pref("work_days_week")?
                    .as_str()?
                    .split(',')
                    .map(|day| {
                        day.trim()
                            .parse::<usize>()
                            .ok()
                            .filter(|n| (1..=7).contains(n))
                    })
                    .collect::<Option<HashSet<_>>>()
            })
            .flatten();
        let selected = std::array::from_fn::<_, 7, _>(|index| {
            days.as_ref().map_or_else(
                || user.work_days.iter().any(|d| d == DAYS[index]),
                |days| days.contains(&(index + 1)),
            )
        });
        let count = selected.iter().filter(|&&day| day).count();
        let daily = if has_daily {
            daily
        } else {
            selected.map(|enabled| {
                if enabled {
                    hours.unwrap_or(user.week_hours * 3600.) / count as f64
                } else {
                    0.
                }
            })
        };
        Self {
            needs_start: start.is_none(),
            needs_hours: !has_daily && hours.is_none(),
            needs_days: !has_daily && days.is_none(),
            start: start.or_else(|| parse_date(&user.work_start)),
            end: date("work_last_day"),
            daily,
        }
    }

    fn period(&self) -> Option<(NaiveDate, Option<NaiveDate>)> {
        let start = self.start?;
        (valid_daily(&self.daily) && self.end.is_none_or(|end| end >= start))
            .then_some((start, self.end))
    }
}

fn parse_date(value: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(value, "%Y-%m-%d").ok()
}

fn valid_daily(daily: &[f64; 7]) -> bool {
    daily.iter().all(|value| (0. ..=86400.).contains(value))
        && daily.iter().any(|value| *value > 0.)
}

fn profile_date(profile: &KimaiUser, now: DateTime<Local>) -> NaiveDate {
    profile
        .timezone
        .as_deref()
        .and_then(|tz| tz.parse::<chrono_tz::Tz>().ok())
        .map_or_else(
            || now.date_naive(),
            |tz| now.with_timezone(&tz).date_naive(),
        )
}

#[derive(serde::Deserialize)]
struct Holiday {
    datum: NaiveDate,
    hinweis: String,
}

type HolidayCache = HashMap<(String, i32), (Instant, HashSet<NaiveDate>)>;
static HOLIDAYS: OnceLock<Mutex<HolidayCache>> = OnceLock::new();

fn holidays(
    state: Option<&str>,
    start: NaiveDate,
    end: NaiveDate,
) -> Result<HashSet<NaiveDate>, String> {
    let region = state
        .filter(|state| REGIONS.contains(state))
        .unwrap_or("NATIONAL");
    let mut result = HashSet::new();
    if region == "NONE" || start > end {
        return Ok(result);
    }
    let cache = HOLIDAYS.get_or_init(|| Mutex::new(HashMap::new()));
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| e.to_string())?;
    for year in start.year()..=end.year() {
        let key = (region.to_owned(), year);
        if let Some((_, dates)) = cache
            .lock()
            .unwrap()
            .get(&key)
            .filter(|(loaded, _)| loaded.elapsed() < Duration::from_secs(86400))
        {
            result.extend(dates);
            continue;
        }
        let records = client
            .get("https://feiertage-api.de/api/")
            .query(&[("jahr", year.to_string()), ("nur_land", region.to_owned())])
            .send()
            .and_then(|response| response.error_for_status())
            .and_then(|response| response.json::<HashMap<String, Holiday>>())
            .map_err(|error| format!("Failed to load public holidays for {year}: {error}"))?;
        if records.is_empty() || records.values().any(|holiday| holiday.datum.year() != year) {
            return Err(format!("Invalid public holiday data for {year}."));
        }
        let dates: HashSet<_> = records
            .into_values()
            .filter(|holiday| holiday.hinweis.trim().is_empty())
            .map(|holiday| holiday.datum)
            .collect();
        result.extend(&dates);
        cache.lock().unwrap().insert(key, (Instant::now(), dates));
    }
    Ok(result)
}

pub struct Statistics {
    date: NaiveDate,
    timezone: Option<chrono_tz::Tz>,
    today: Vec<Timesheet>,
    week: Vec<Timesheet>,
    month: Vec<Timesheet>,
    balance: Option<Balance>,
}

struct Balance {
    start: NaiveDate,
    end: Option<NaiveDate>,
    history: i64,
    month_target: i64,
    target_through_today: i64,
}

fn entry_date(entry: &Timesheet) -> Result<NaiveDate, String> {
    entry
        .begin
        .get(..10)
        .and_then(parse_date)
        .ok_or_else(|| "Invalid timesheet start date.".into())
}

pub fn rebuild_history(user: &User, cache: &Path) -> Result<i64, String> {
    let connection = Connection::from(user);
    let profile = get_user(&connection)?;
    let (start, end) = WorkSchedule::from_profile(&profile, user)
        .period()
        .ok_or("Complete the missing work schedule in Settings.")?;
    get_historical_seconds(
        &connection,
        profile.id,
        cache,
        profile_date(&profile, Local::now()),
        true,
        start,
        end,
    )
}

impl Statistics {
    pub fn load(user: &User, now: DateTime<Local>, cache: &Path) -> Result<Self, String> {
        let connection = Connection::from(user);
        let profile = get_user(&connection)?;
        let schedule = WorkSchedule::from_profile(&profile, user);
        let date = profile_date(&profile, now);
        let month_start = date.with_day(1).unwrap();
        let week_start = date - Days::new(date.weekday().num_days_from_monday().into());
        let entries = get_activities(
            &connection,
            &format!("{}T00:00:00", week_start.min(month_start)),
            &format!("{date}T23:59:59"),
        )?;
        let mut stats = Self {
            date,
            timezone: profile.timezone.as_deref().and_then(|tz| tz.parse().ok()),
            today: Vec::new(),
            week: Vec::new(),
            month: Vec::new(),
            balance: None,
        };
        for entry in entries {
            let begin = entry_date(&entry)?;
            if begin == date {
                stats.today.push(entry.clone());
            }
            if (week_start..=date).contains(&begin) {
                stats.week.push(entry.clone());
            }
            if (month_start..=date).contains(&begin) {
                stats.month.push(entry);
            }
        }
        if let Some((start, end)) = schedule.period() {
            let month_end = (month_start + Months::new(1)).pred_opt().unwrap();
            let last = end.map_or(month_end, |end| end.min(month_end));
            let holidays = holidays(user.state.as_deref(), start, last)?;
            let (month_target, target_through_today) =
                targets(&schedule.daily, &holidays, start, last, date);
            let history =
                get_historical_seconds(&connection, profile.id, cache, date, false, start, end)?;
            stats.balance = Some(Balance {
                start,
                end,
                history,
                month_target,
                target_through_today,
            });
        }
        Ok(stats)
    }

    pub fn is_current_day(&self, now: DateTime<Local>) -> bool {
        let date = self.timezone.map_or_else(
            || now.date_naive(),
            |tz| now.with_timezone(&tz).date_naive(),
        );
        self.date == date
    }

    pub fn has_balance(&self) -> bool {
        self.balance.is_some()
    }

    pub fn rows(&self, now: DateTime<Local>) -> Vec<(&'static str, String)> {
        let total =
            |list: &[Timesheet]| list.iter().map(|entry| entry.seconds_at(now)).sum::<i64>();
        let mut rows = vec![
            ("Today", duration::sec_to_hms(total(&self.today))),
            ("Week", duration::sec_to_hm(total(&self.week))),
            ("Month", duration::sec_to_hm(total(&self.month))),
        ];
        if let Some(balance) = &self.balance {
            let worked = self
                .month
                .iter()
                .filter(|entry| {
                    entry_date(entry).is_ok_and(|day| {
                        day >= balance.start && balance.end.is_none_or(|end| day <= end)
                    })
                })
                .map(|entry| entry.seconds_at(now))
                .sum::<i64>();
            rows.extend([
                ("Target", duration::sec_to_hm(balance.month_target)),
                ("Left", duration::sec_to_hm(balance.month_target - worked)),
                (
                    "Overtime",
                    duration::sec_to_hm(balance.history + worked - balance.target_through_today),
                ),
            ]);
        }
        rows
    }
}

fn targets(
    daily: &[f64; 7],
    holidays: &HashSet<NaiveDate>,
    start: NaiveDate,
    end: NaiveDate,
    today: NaiveDate,
) -> (i64, i64) {
    let month_start = today.with_day(1).unwrap();
    let mut month = 0.;
    let mut through_today = 0.;
    for day in start.iter_days().take_while(|day| *day <= end) {
        if holidays.contains(&day) {
            continue;
        }
        let seconds = daily[day.weekday().num_days_from_monday() as usize];
        if day >= month_start {
            month += seconds;
        }
        if day <= today {
            through_today += seconds;
        }
    }
    (month.round() as i64, through_today.round() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn running_time_counts_towards_overtime_within_contract() {
        let date = parse_date("2026-12-01").unwrap();
        let now = date
            .and_hms_opt(12, 0, 0)
            .unwrap()
            .and_local_timezone(Local)
            .unwrap();
        let entry = Timesheet {
            id: 1,
            begin: "2026-12-01T10:00:00".into(),
            end: None,
            duration: 0,
        };
        let stats = Statistics {
            date,
            timezone: None,
            today: vec![entry.clone()],
            week: vec![entry.clone()],
            month: vec![entry],
            balance: Some(Balance {
                start: date,
                end: Some(date),
                history: 0,
                month_target: 28800,
                target_through_today: 28800,
            }),
        };
        assert_eq!(stats.rows(now).last().unwrap().1, "-06:00");
    }

    #[test]
    fn uses_kimai_hours_with_local_days_and_deducts_holidays_until_contract_end() {
        let profile: KimaiUser = serde_json::from_value(serde_json::json!({
            "id": 5,
            "preferences": [
                {"name": "work_start_day", "value": "2026-12-24"},
                {"name": "work_last_day", "value": "2026-12-25"},
                {"name": "work_contract_type", "value": "week"},
                {"name": "hours_per_week", "value": "144000"}
            ]
        }))
        .unwrap();
        let user = User {
            work_start: "2020-01-01".into(),
            week_hours: 10.,
            work_days: DAYS[..5].iter().map(|day| (*day).into()).collect(),
            ..Default::default()
        };
        let schedule = WorkSchedule::from_profile(&profile, &user);
        assert!(schedule.needs_days);
        assert!(!schedule.needs_start && !schedule.needs_hours);
        let (start, end) = schedule.period().unwrap();
        let holiday = parse_date("2026-12-25").unwrap();
        let today = parse_date("2026-12-31").unwrap();
        assert_eq!(start, parse_date("2026-12-24").unwrap());
        assert_eq!(end, Some(holiday));
        assert_eq!(
            targets(
                &schedule.daily,
                &HashSet::from([holiday]),
                start,
                end.unwrap(),
                today
            ),
            (28800, 28800)
        );
    }
}
