use super::{
    duration,
    settings::User,
    timesheets::{Connection, Timesheet, get_activities, get_historical_seconds},
};
use chrono::{DateTime, Datelike, Days, Local, NaiveDate};
use std::path::Path;

pub struct Statistics {
    pub date: NaiveDate,
    today: Vec<Timesheet>,
    week: Vec<Timesheet>,
    month: Vec<Timesheet>,
    start: NaiveDate,
    history: i64,
    daily_hours: f64,
    weekdays: Vec<String>,
}

impl Statistics {
    pub fn load(user: &User, now: DateTime<Local>, cache: &Path) -> Result<Self, String> {
        let start = NaiveDate::parse_from_str(&user.calculation_start(), "%Y-%m-%d")
            .map_err(|_| "Please configure a valid calculation start date.")?;
        if user.work_days.is_empty() || !user.week_hours.is_finite() || user.week_hours <= 0. {
            return Err("Please configure weekly hours and work days in Settings.".into());
        }

        let date = now.date_naive();
        let month_start = date.with_day(1).unwrap();
        let week_start = date - Days::new(date.weekday().num_days_from_monday().into());
        let end = format!("{date}T23:59:59");
        let connection = Connection::from(user);
        let entries = get_activities(
            &connection,
            &format!("{}T00:00:00", week_start.min(month_start)),
            &end,
        )?;
        let mut today = Vec::new();
        let mut week = Vec::new();
        let mut month = Vec::new();
        for entry in entries {
            let begin = entry.local_begin()?.date_naive();
            if begin == date {
                today.push(entry.clone());
            }
            if (week_start..=date).contains(&begin) {
                week.push(entry.clone());
            }
            if (month_start..=date).contains(&begin) {
                month.push(entry);
            }
        }

        Ok(Self {
            date,
            today,
            week,
            month,
            start,
            history: get_historical_seconds(&connection, user, cache, date, false)?,
            daily_hours: user.week_hours / user.work_days.len() as f64,
            weekdays: user.work_days.clone(),
        })
    }

    fn target_hours(&self, from: NaiveDate, to: NaiveDate) -> f64 {
        const DAYS: [&str; 7] = ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"];
        let days = (to - from).num_days().max(0);
        let weekday = from.weekday().num_days_from_monday() as usize;
        let work_days = self.weekdays.len() as i64 * (days / 7)
            + (0..days % 7)
                .filter(|offset| {
                    self.weekdays
                        .iter()
                        .any(|d| d == DAYS[(weekday + *offset as usize) % 7])
                })
                .count() as i64;
        work_days as f64 * self.daily_hours
    }

    pub fn rows(&self, now: DateTime<Local>) -> [(&'static str, String); 6] {
        let month_start = self.date.with_day(1).unwrap();
        let next_month = month_start
            .checked_add_months(chrono::Months::new(1))
            .unwrap();
        let target = self.target_hours(self.start.max(month_start), next_month);
        let target_today = self.target_hours(self.start, self.date + Days::new(1));
        let total =
            |list: &[Timesheet]| list.iter().map(|entry| entry.seconds_at(now)).sum::<i64>();
        let month = total(&self.month);
        let month_towards_overtime: i64 = self
            .month
            .iter()
            .filter(|entry| {
                entry
                    .local_begin()
                    .is_ok_and(|begin| begin.date_naive() >= self.start)
            })
            .map(|entry| entry.seconds_at(now))
            .sum();
        let overtime =
            self.history + month_towards_overtime - (target_today * 3600.).round() as i64;
        [
            ("Today", duration::sec_to_hms(total(&self.today))),
            ("Week", duration::sec_to_hm(total(&self.week))),
            ("Month", duration::sec_to_hm(month)),
            ("Target", format!("{target:.2} h")),
            (
                "Left",
                duration::sec_to_hm((target * 3600.).round() as i64 - month),
            ),
            ("Overtime", duration::sec_to_hm(overtime)),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statistics_use_calculation_start_and_include_a_week_crossing_months() {
        let date = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
        let now = date
            .and_hms_opt(12, 0, 0)
            .unwrap()
            .and_local_timezone(Local)
            .unwrap();
        let finished = Timesheet {
            id: 1,
            begin: "2026-11-30T09:00:00".into(),
            end: Some("2026-11-30T17:00:00".into()),
            duration: 8 * 3600,
        };
        let running = Timesheet {
            id: 2,
            begin: "2026-12-01T10:00:00".into(),
            end: None,
            duration: 0,
        };
        let stats = Statistics {
            date,
            today: vec![running.clone()],
            week: vec![finished, running.clone()],
            month: vec![running],
            start: date,
            history: 0,
            daily_hours: 8.,
            weekdays: ["Mo", "Tu", "We", "Th", "Fr"].map(str::to_owned).to_vec(),
        };

        assert_eq!(
            stats.rows(now).map(|(_, value)| value),
            ["02:00:00", "10:00", "02:00", "184.00 h", "182:00", "-06:00"]
        );
    }
}
