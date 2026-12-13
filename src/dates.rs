//! Dates in the list: short text, and a brightness that falls with age.
use chrono::{DateTime, Local};
use std::time::SystemTime;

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

/// How long ago, roughly: `now`, `5m ago`, `3h ago`, `2d ago`, `3w ago`, `4mo ago`,
/// `2y ago`.
pub fn ago(t: SystemTime, now: SystemTime) -> String {
    let s = now.duration_since(t).map(|d| d.as_secs()).unwrap_or(0);
    let (m, h, d) = (60, 3600, 86400);
    match s {
        _ if s < m => "now".into(),
        _ if s < h => format!("{}m ago", s / m),
        _ if s < d => format!("{}h ago", s / h),
        _ if s < 14 * d => format!("{}d ago", s / d),
        _ if s < 60 * d => format!("{}w ago", s / (7 * d)),
        _ if s < 365 * d => format!("{}mo ago", s / (30 * d)),
        _ => format!("{}y ago", s / (365 * d)),
    }
}

/// Age on a log scale (hours, an hour or less counts as an hour): for shading dates
/// relative to each other.
pub fn log_age(t: SystemTime, now: SystemTime) -> f64 {
    now.duration_since(t).map(|d| d.as_secs_f64() / 3600.0).unwrap_or(0.0).max(1.0).ln()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn short_forms() {
        let now = SystemTime::now();
        assert_eq!(list(now, now), "now");
        assert_eq!(list(now + Duration::from_secs(5), now), "now");
        let old = now - Duration::from_secs(3 * 365 * 24 * 3600);
        assert_eq!(list(old, now).len(), 16);
        assert_eq!(list(now - Duration::from_secs(185), now), "3m ago");
    }

    #[test]
    fn ages() {
        let now = SystemTime::now();
        let ago_s = |s: u64| ago(now - Duration::from_secs(s), now);
        assert_eq!(ago_s(5), "now");
        assert_eq!(ago_s(20 * 3600), "20h ago");
        assert_eq!(ago_s(3 * 86400), "3d ago");
        assert_eq!(ago_s(30 * 86400), "4w ago");
        assert_eq!(ago_s(800 * 86400), "2y ago");
    }

    #[test]
    fn log_ages_order() {
        let now = SystemTime::now();
        let h = |n: u64| now - Duration::from_secs(n * 3600);
        assert_eq!(log_age(now, now), 0.0);
        assert!(log_age(h(24), now) < log_age(h(24 * 30), now));
    }
}
