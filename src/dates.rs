//! Dates in the list: short text, and a brightness that falls with age.
use chrono::{DateTime, Datelike, Local};
use std::time::SystemTime;

/// Short form, at most 10 columns:
/// `now`, `3m ago` (under 10 minutes), `14:02` (today), `Mon 14:02` (last 6 days),
/// `12 Mar` (this year), `2024-03-12` (older).
pub fn short(t: SystemTime, now: SystemTime) -> String {
    let secs = now.duration_since(t).map(|d| d.as_secs()).unwrap_or(0);
    if secs < 60 {
        return "now".into();
    }
    if secs < 600 {
        return format!("{}m ago", secs / 60);
    }
    let lt: DateTime<Local> = t.into();
    let ln: DateTime<Local> = now.into();
    let days = ln.date_naive().signed_duration_since(lt.date_naive()).num_days();
    if days == 0 {
        lt.format("%H:%M").to_string()
    } else if (1..7).contains(&days) {
        lt.format("%a %H:%M").to_string()
    } else if lt.year() == ln.year() {
        lt.format("%e %b").to_string().trim_start().to_string()
    } else {
        lt.format("%Y-%m-%d").to_string()
    }
}

/// The list's form: `2026-12-30 12:12`, or `3m ago` for the last ten minutes (16 columns).
pub fn list(t: SystemTime, now: SystemTime) -> String {
    let secs = now.duration_since(t).map(|d| d.as_secs()).unwrap_or(0);
    if secs < 60 {
        return "now".into();
    }
    if secs < 600 {
        return format!("{}m ago", secs / 60);
    }
    let lt: DateTime<Local> = t.into();
    lt.format("%Y-%m-%d %H:%M").to_string()
}

/// Full form for the preview panel.
pub fn long(t: SystemTime) -> String {
    let lt: DateTime<Local> = t.into();
    lt.format("%Y-%m-%d %H:%M:%S").to_string()
}

/// Brightness 1.0 (this hour) … 0.3 (two years or older), on a log scale of the age:
/// a day old ≈ 0.78, a month ≈ 0.53, a year ≈ 0.35.
pub fn freshness(t: SystemTime, now: SystemTime) -> f32 {
    let hours = now.duration_since(t).map(|d| d.as_secs_f64() / 3600.0).unwrap_or(0.0);
    if hours <= 1.0 {
        return 1.0;
    }
    let two_years = 2.0 * 365.0 * 24.0;
    let k = (hours.ln() / f64::ln(two_years)).clamp(0.0, 1.0);
    (1.0 - 0.7 * k) as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn short_forms() {
        let now = SystemTime::now();
        assert_eq!(short(now, now), "now");
        assert_eq!(short(now - Duration::from_secs(185), now), "3m ago");
        assert_eq!(short(now + Duration::from_secs(5), now), "now");
        let old = now - Duration::from_secs(3 * 365 * 24 * 3600);
        assert_eq!(short(old, now).len(), 10);
        assert_eq!(list(old, now).len(), 16);
        assert_eq!(list(now - Duration::from_secs(185), now), "3m ago");
    }

    #[test]
    fn fading() {
        let now = SystemTime::now();
        let h = |n: u64| now - Duration::from_secs(n * 3600);
        assert_eq!(freshness(now, now), 1.0);
        let day = freshness(h(24), now);
        let month = freshness(h(24 * 30), now);
        let year = freshness(h(24 * 365), now);
        assert!(day > month && month > year);
        assert!((0.7..0.85).contains(&day), "{day}");
        assert!((freshness(h(24 * 365 * 5), now) - 0.3).abs() < 1e-6);
    }
}
