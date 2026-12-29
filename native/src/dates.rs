//! Absolute calendar and clock syntax used by normalizetime. Date::Manip
//! DM5 permits a clock before, inside or after an English calendar date.
use chrono::{
    DateTime, Datelike, Days, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Weekday,
};
use regex::Regex;
use std::sync::LazyLock;

fn year(s: &str) -> Option<i32> {
    let n: i32 = s.parse().ok()?;
    match s.len() {
        4 => Some(n),
        2 => {
            // DM5's YYtoYYYY=89 window starts 89 years before this year.
            let base = Local::now().year() - 89;
            Some(base + (n - base).rem_euclid(100))
        }
        _ => None,
    }
}

fn month(s: &str) -> Option<u32> {
    if s.eq_ignore_ascii_case("sept") {
        return Some(9);
    }
    s.parse::<chrono::Month>()
        .ok()
        .map(|m| m.number_from_month())
}

fn nth_weekday(parts: &[&str]) -> Option<NaiveDate> {
    let [which, day, "in" | "of", m, y] = *parts else {
        return None;
    };
    let start = NaiveDate::from_ymd_opt(year(y)?, month(m)?, 1)?;
    let ordinal = match which {
        "first" | "1" => 1,
        "second" | "2" => 2,
        "third" | "3" => 3,
        "fourth" | "4" => 4,
        "fifth" | "5" => 5,
        "last" => -1,
        _ => return None,
    };
    let end = start
        .checked_add_months(chrono::Months::new(1))?
        .pred_opt()?;
    if day == "day" {
        return if ordinal == -1 {
            Some(end)
        } else {
            start.with_day(ordinal as u32)
        };
    }
    let weekday = day.parse::<Weekday>().ok()?;
    if ordinal == -1 {
        return end.checked_sub_days(Days::new(end.weekday().days_since(weekday).into()));
    }
    let offset = weekday.days_since(start.weekday()) + 7 * (ordinal as u32 - 1);
    start
        .checked_add_days(Days::new(offset.into()))
        .filter(|d| d.month() == start.month())
}

fn calendar(s: &str, now: NaiveDate) -> Option<NaiveDate> {
    let s = s.trim();
    if s.contains("-w") || s.contains("-W") {
        return NaiveDate::parse_from_str(&s.to_ascii_uppercase(), "%G-W%V-%u").ok();
    }
    if s.bytes().all(|b| b.is_ascii_digit()) {
        let (y, m, d) = match s.len() {
            2 | 4 => (year(s)?, 1, 1),
            6 => (year(&s[..4])?, s[4..].parse().ok()?, 1),
            7 => return NaiveDate::from_yo_opt(year(&s[..4])?, s[4..].parse().ok()?),
            8 => (year(&s[..4])?, s[4..6].parse().ok()?, s[6..].parse().ok()?),
            _ => return None,
        };
        return NaiveDate::from_ymd_opt(y, m, d);
    }
    if s.bytes().all(|c| c.is_ascii_alphanumeric()) {
        for fmt in ["%d%b%Y", "%b%d%Y", "%d%B%Y", "%B%d%Y"] {
            if let Ok(date) = NaiveDate::parse_from_str(s, fmt) {
                return Some(date);
            }
        }
    }
    let lower = s.to_ascii_lowercase();
    let words: Vec<_> = lower
        .split([',', ' ', '\t', '-', '/', '.'])
        .filter(|p| !p.is_empty())
        .collect();
    if words.len() == 5 {
        return nth_weekday(&words);
    }
    let mut parts = words.as_slice();
    let weekday = parts.first().and_then(|w| w.parse::<Weekday>().ok());
    if let Some(target) = weekday {
        if parts.len() == 1 {
            return now.checked_add_days(Days::new(target.days_since(now.weekday()).into()));
        }
        parts = &parts[1..];
    }
    let (y, m, d) = match *parts {
        ["today"] => return Some(now),
        ["tomorrow"] => return now.succ_opt(),
        ["yesterday"] => return now.pred_opt(),
        [direction @ ("last" | "next"), name] => {
            let target = name.parse::<Weekday>().ok()?;
            return if direction == "next" {
                now.checked_add_days(Days::new(
                    (1 + target.days_since(now.weekday().succ())) as u64,
                ))
            } else {
                now.checked_sub_days(Days::new(
                    (1 + now.weekday().pred().days_since(target)) as u64,
                ))
            };
        }
        [y, ordinal] if y.len() == 4 && ordinal.len() == 3 && s.contains('-') => {
            return NaiveDate::from_yo_opt(year(y)?, ordinal.parse().ok()?)
        }
        [y, m] if y.len() == 4 && m.len() == 2 && s.contains('-') => (year(y)?, m.parse().ok()?, 1),
        [m, y] if y.len() == 4 => (year(y)?, month(m)?, 1),
        [m, d] if month(m).is_some() => (now.year(), month(m)?, d.parse().ok()?),
        [d, m] if month(m).is_some() => (now.year(), month(m)?, d.parse().ok()?),
        [m, d] if s.contains(['/', '.']) => (now.year(), m.parse().ok()?, d.parse().ok()?),
        [m, d, y] if month(m).is_some() => (year(y)?, month(m)?, d.parse().ok()?),
        [y, m, d] if y.len() == 4 => (
            year(y)?,
            month(m).or_else(|| m.parse().ok())?,
            d.parse().ok()?,
        ),
        [d, m, y] if month(m).is_some() => (year(y)?, month(m)?, d.parse().ok()?),
        [y, m, d] if s.contains('-') => (year(y)?, m.parse().ok()?, d.parse().ok()?),
        [m, d, y] if s.contains(['/', '.']) => (year(y)?, m.parse().ok()?, d.parse().ok()?),
        _ => return None,
    };
    NaiveDate::from_ymd_opt(y, m, d).filter(|d| weekday.is_none_or(|w| d.weekday() == w))
}

fn zone_offset(zone: &str) -> Option<i64> {
    let hours = match zone.to_ascii_uppercase().as_str() {
        "UTC" | "GMT" | "UT" | "Z" | "WET" => 0,
        "EST" | "CDT" => -5,
        "EDT" | "AST" => -4,
        "CST" | "MDT" => -6,
        "MST" | "PDT" => -7,
        "PST" | "AKDT" => -8,
        "AKST" => -9,
        "HST" => -10,
        "CET" | "BST" | "WEST" => 1,
        "CEST" | "EET" | "IST" => 2,
        "EEST" | "MSK" => 3,
        "JST" | "KST" => 9,
        "HKT" | "SGT" => 8,
        "AEST" => 10,
        "AEDT" => 11,
        "NZST" => 12,
        "NZDT" => 13,
        _ => return None,
    };
    Some(hours * 3600)
}

fn default_offset() -> i64 {
    use chrono_tz::{OffsetName, Tz};
    let now = Local::now();
    if let Ok(zone) = std::env::var("TZ") {
        if let Some(seconds) = zone_offset(&zone) {
            return seconds;
        }
        if let Ok(tz) = zone.trim_start_matches(':').parse::<Tz>() {
            // DM5 consults its own abbreviation table before the numeric
            // offset. In particular, it reads IST as +02 even in India.
            if let Some(seconds) = now
                .with_timezone(&tz)
                .offset()
                .abbreviation()
                .and_then(zone_offset)
            {
                return seconds;
            }
        }
    }
    i64::from(now.offset().local_minus_utc())
}

fn wall_time(t: NaiveDateTime, offset: Option<i64>) -> Option<i64> {
    match offset {
        Some(s) => Some(t.and_utc().timestamp() - s),
        // Date::Manip's DM5 selects a single default zone at startup,
        // applying today's offset even to dates in a different DST season.
        None if !crate::groups::TYPESCRIPT.get().copied().unwrap_or_default() => {
            static DEFAULT: LazyLock<i64> = LazyLock::new(default_offset);
            Some(t.and_utc().timestamp() - *DEFAULT)
        }
        None => Local
            .from_local_datetime(&t)
            .earliest()
            .map(|t| t.timestamp()),
    }
}

pub fn timestamp(text: &str) -> Option<i64> {
    let raw = text.trim();
    if let Ok(t) = DateTime::parse_from_rfc3339(raw).or_else(|_| DateTime::parse_from_rfc2822(raw))
    {
        return Some(t.timestamp());
    }
    // For Apache dates DM5 uses the wall time, ignoring the suffix.
    for fmt in ["%d/%b/%Y:%H:%M:%S %z", "%d/%b/%Y:%H:%M:%S"] {
        if let Ok(t) = NaiveDateTime::parse_from_str(raw, fmt) {
            return wall_time(t, None);
        }
    }
    if let Some(epoch) = raw.strip_prefix("epoch ") {
        return epoch.trim().parse().ok();
    }
    static SHORT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^([0-9]{2}-[0-9]{2}-[0-9]{2})([0-9]{2})$").unwrap());
    static COMPACT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^([0-9]{8})([0-9]{2}(?::?[0-9]{2}){0,2})$").unwrap());
    static ISO: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(.+[0-9])T([0-9]{2})(?::?([0-9]{2})(?::?([0-9]{2})(?:\.[0-9]+)?)?)?(Z|[+-][0-9]{2}(?::?[0-9]{2})?)?$").unwrap()
    });
    static ORDINAL: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)([0-9])(?:st|nd|rd|th)\b").unwrap());
    static CLOCK: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?xi)(?:^|\s)(?:at\s+)?(noon|midnight|[0-9]{1,2}:[0-9]{2}(?::[0-9]{2}(?:\.[0-9]+)?)?(?:\s*[ap]\.?m\.?)?|[0-9]{1,2}\s*[ap]\.?m\.?)(?:$|\s)").unwrap()
    });
    static OFFSET: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"([+-])([0-9]{2})(?::?([0-9]{2}))?$").unwrap());
    let now = Local::now().naive_local();
    let short = SHORT.replace(raw, "${1}T${2}");
    let iso = COMPACT.replace(&short, "${1}T${2}");
    let mut offset = None;
    let (date, h, m, sec) = if let Some(c) = ISO.captures(&iso) {
        if let Some(zone) = c.get(5) {
            // DM5 reads +HH after a compact clock as local time and
            // accepts +HHMM. A minus sign instead terminates parsing of
            // a dashed calendar date or invalidates a compact date.
            let compact = !iso[c.get(2)?.start()..zone.start()].contains(':');
            if compact && zone.as_str().contains(':') {
                return None;
            }
            if compact && zone.as_str().starts_with('-') {
                return if c[1].contains('-') {
                    wall_time(calendar(&c[1], now.date())?.and_hms_opt(0, 0, 0)?, None)
                } else {
                    None
                };
            }
            let z = zone.as_str().replace(':', "");
            offset = if compact && z.len() == 3 {
                None
            } else {
                Some(if z.eq_ignore_ascii_case("z") {
                    0
                } else {
                    let sign = if z.starts_with('-') { -1 } else { 1 };
                    sign * (z[1..3].parse::<i64>().ok()? * 3600
                        + if z.len() == 3 {
                            0
                        } else {
                            z[3..].parse::<i64>().ok()? * 60
                        })
                })
            };
        }
        (
            c[1].to_owned(),
            c[2].parse().ok()?,
            c.get(3).map_or("0", |m| m.as_str()).parse().ok()?,
            c.get(4).map_or("0", |m| m.as_str()).parse().ok()?,
        )
    } else {
        let fixed = ORDINAL.replace_all(raw, "$1");
        let mut text = fixed.as_ref();
        if let Some(c) = OFFSET.captures(text).filter(|c| {
            let before = &text[..c.get(0).unwrap().start()];
            before.ends_with(' ') || before.contains(':')
        }) {
            let sign = if &c[1] == "-" { -1 } else { 1 };
            offset = Some(
                sign * (c[2].parse::<i64>().ok()? * 3600
                    + c.get(3).map_or("0", |m| m.as_str()).parse::<i64>().ok()? * 60),
            );
            text = &text[..c.get(0)?.start()];
        }
        let text = text
            .split_whitespace()
            .filter(|word| {
                if let Some(z) = zone_offset(word) {
                    offset = Some(z);
                    false
                } else {
                    true
                }
            })
            .collect::<Vec<_>>()
            .join(" ");
        if let Some(c) = CLOCK.captures(&text) {
            let span = c.get(0)?;
            let date = format!("{} {}", &text[..span.start()], &text[span.end()..]);
            let clock = c[1]
                .to_ascii_lowercase()
                .replace(' ', "")
                .replace("a.m.", "am")
                .replace("p.m.", "pm");
            let (h, m, s) = match clock.as_str() {
                "noon" => (12, 0, 0),
                "midnight" => (0, 0, 0),
                _ => {
                    let mut parts = clock
                        .strip_suffix("am")
                        .or_else(|| clock.strip_suffix("pm"))
                        .unwrap_or(&clock)
                        .split(':');
                    let mut h = parts.next()?.parse::<u32>().ok()?;
                    if clock.ends_with("am") || clock.ends_with("pm") {
                        if !(1..=12).contains(&h) {
                            return None;
                        }
                        h = h % 12 + if clock.ends_with("pm") { 12 } else { 0 };
                    }
                    (
                        h,
                        parts.next().unwrap_or("0").parse().ok()?,
                        parts
                            .next()
                            .unwrap_or("0")
                            .split('.')
                            .next()?
                            .parse()
                            .ok()?,
                    )
                }
            };
            (date, h, m, s)
        } else {
            if matches!(text.as_str(), "today" | "tomorrow" | "yesterday") {
                return wall_time(calendar(&text, now.date())?.and_time(now.time()), offset);
            }
            (text, 0, 0, 0)
        }
    };
    let mut day = if date.trim().is_empty() {
        if raw.is_empty() {
            return None;
        }
        now.date()
    } else {
        calendar(&date, now.date())?
    };
    if h == 24 && m == 0 && sec == 0 {
        day = day.succ_opt()?;
    }
    let clock = NaiveTime::from_hms_opt(if h == 24 && m == 0 && sec == 0 { 0 } else { h }, m, sec)?;
    wall_time(day.and_time(clock), offset)
}
