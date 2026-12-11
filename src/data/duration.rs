/// Formats a duration in seconds as `HH:MM:SS`, mirroring `helper.secToHMS`.
pub fn sec_to_hms(mut seconds: i64) -> String {
    let hours = (seconds / 3600).max(0) as u32;
    seconds %= 3600;
    let minutes = (seconds / 60).max(0) as u32;
    let secs = (seconds % 60).max(0) as u32;
    format!("{hours:02}:{minutes:02}:{secs:02}")
}

/// Formats a duration in seconds as a signed `HH:MM`, mirroring `helper.secToHM`.
pub fn sec_to_hm(seconds: i64) -> String {
    let sign = if seconds < 0 { -1 } else { 0 };
    let mut abs = seconds.abs();
    let hours = (abs / 3600) as u32;
    abs %= 3600;
    let minutes = (abs / 60) as u32;
    let sign_str = if sign < 0 { "-" } else { "" };
    format!("{sign_str}{hours:02}:{minutes:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duration_formatting() {
        assert_eq!(sec_to_hms(3661), "01:01:01");
        assert_eq!(sec_to_hms(0), "00:00:00");
        assert_eq!(sec_to_hms(59), "00:00:59");
        assert_eq!(sec_to_hm(0), "00:00");
        assert_eq!(sec_to_hm(-3661), "-01:01");
        assert_eq!(sec_to_hm(3600), "01:00");
    }
}
