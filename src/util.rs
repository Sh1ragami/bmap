use anyhow::Result;
use chrono::{DateTime, Local, TimeZone, Utc};
use chrono::Duration;

pub fn parse_since(s: &str) -> Result<DateTime<Utc>> {
    // Accept formats: RFC3339, YYYY-MM-DD, or relative like "90d", "3 months ago", "2w", "1y"
    // Try RFC3339
    if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
        return Ok(dt.with_timezone(&Utc));
    }
    // Try YYYY-MM-DD
    if let Ok(date) = chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d") {
        let dt = Local
            .from_local_datetime(&date.and_hms_opt(0, 0, 0).unwrap())
            .unwrap()
            .with_timezone(&Utc);
        return Ok(dt);
    }
    // Try relative
    let lower = s.trim().to_ascii_lowercase();
    if lower.ends_with("ago") {
        // e.g., "3 months ago", "10 d ago"
        let t = lower.trim_end_matches("ago").trim();
        let (num, unit) = split_num_unit(t)?;
        let dur_days = match unit.as_str() {
            "d" | "day" | "days" => num,
            "w" | "week" | "weeks" => num * 7,
            "m" | "mon" | "month" | "months" => num * 30,
            "y" | "year" | "years" => num * 365,
            _ => anyhow::bail!("unsupported unit: {}", unit),
        } as i64;
        return Ok(Utc::now() - chrono::Duration::days(dur_days));
    }
    // Try compact relative like 90d, 2w, 1y
    if let Ok((num, unit)) = split_num_unit(&lower) {
        let dur_days = match unit.as_str() {
            "d" | "day" | "days" => num,
            "w" | "week" | "weeks" => num * 7,
            "m" | "mon" | "month" | "months" => num * 30,
            "y" | "year" | "years" => num * 365,
            _ => anyhow::bail!("unsupported unit: {}", unit),
        } as i64;
        return Ok(Utc::now() - chrono::Duration::days(dur_days));
    }
    anyhow::bail!("unrecognized date/time: {}", s)
}

pub fn expand_tilde(path: &str) -> String {
    if let Some(stripped) = path.strip_prefix("~/") {
        if let Some(home) = std::env::var_os("HOME") {
            let mut s = String::from(home.to_string_lossy());
            if !s.ends_with('/') { s.push('/'); }
            s.push_str(stripped);
            return s;
        }
    }
    path.to_string()
}

pub fn humanize_ago(dt: DateTime<Utc>) -> String {
    let now = Utc::now();
    let d = now.signed_duration_since(dt);
    if d < Duration::minutes(1) {
        return format!("{}s", d.num_seconds());
    }
    if d < Duration::hours(1) {
        return format!("{}m", d.num_minutes());
    }
    if d < Duration::days(1) {
        return format!("{}h", d.num_hours());
    }
    if d < Duration::days(7) {
        return format!("{}d", d.num_days());
    }
    if d < Duration::days(30) {
        return format!("{}w", d.num_days() / 7);
    }
    if d < Duration::days(365) {
        return format!("{}M", d.num_days() / 30);
    }
    format!("{}y", d.num_days() / 365)
}


fn split_num_unit(s: &str) -> Result<(u32, String)> {
    let mut num = String::new();
    let mut unit = String::new();
    for ch in s.chars() {
        if ch.is_ascii_digit() {
            if unit.is_empty() {
                num.push(ch)
            } else {
                // digits after unit -> invalid
                anyhow::bail!("invalid relative time: {}", s);
            }
        } else if !ch.is_whitespace() {
            unit.push(ch)
        }
    }
    let n: u32 = num.parse()?;
    Ok((n, unit))
}
