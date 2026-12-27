use jiff::{fmt::strtime, tz::TimeZone, Timestamp, ZonedDateTime};

/// Translate legacy long-view directives before handing the pattern to Jiff.
/// Process one directive at a time so that %%+ is still a literal "%+".
pub fn date_pattern(input: &str) -> Option<String> {
    let mut result = String::with_capacity(input.len());
    let mut chars = input.chars();
    while let Some(c) = chars.next() {
        if c != '%' {
            result.push(c);
            continue;
        }
        match chars.next()? {
            '+' => result.push_str("%FT%T%.f%:z"),
            'v' => result.push_str("%e-%b-%Y"),
            'c' => result.push_str("%a %b %e %T %Y"),
            'x' => result.push_str("%m/%d/%y"),
            'X' => result.push_str("%T"),
            'r' => result.push_str("%I:%M:%S %p"),
            'f' => result.push_str("%9f"),
            'Z' => result.push_str("%:z"),
            'Q' => return None,
            c => {
                result.push('%');
                result.push(c);
            }
        }
    }
    strtime::format(
        &result,
        &Timestamp::UNIX_EPOCH.to_zoned_datetime(TimeZone::UTC),
    )
    .ok()?;
    Some(result)
}

pub fn local_time(seconds: u64) -> Option<ZonedDateTime> {
    let ts = Timestamp::from_second(seconds.try_into().ok()?).ok()?;
    Some(ts.to_zoned_datetime(TimeZone::system()))
}

/// Preserve the relative-date labels and rounding used in the long view.
pub fn relative_time(delta_seconds: i64) -> String {
    const MINUTE: u64 = 60;
    const HOUR: u64 = 60 * MINUTE;
    const DAY: u64 = 24 * HOUR;
    let seconds = delta_seconds.unsigned_abs();
    if seconds <= 10 {
        return "now".into();
    }
    let periods = [
        (345 * DAY, 547 * DAY, 365 * DAY, "year"),
        (29 * DAY, 45 * DAY, 30 * DAY, "month"),
        (156 * HOUR, 252 * HOUR, 7 * DAY, "week"),
        (22 * HOUR, 36 * HOUR, DAY, "day"),
        (45 * MINUTE, 90 * MINUTE, HOUR, "hour"),
        (45, 90, MINUTE, "minute"),
    ];
    let label = periods
        .into_iter()
        .find(|&(start, ..)| seconds > start)
        .map(|(_, singular, unit, name)| {
            if seconds > singular {
                format!("{} {name}s", (seconds / unit).max(2))
            } else if name == "hour" {
                "an hour".to_string()
            } else {
                format!("a {name}")
            }
        })
        .unwrap_or_else(|| format!("{seconds} seconds"));
    if delta_seconds < 0 {
        format!("{label} ago")
    } else {
        format!("in {label}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn existing_date_patterns_keep_their_meaning() {
        let dt = Timestamp::UNIX_EPOCH.to_zoned_datetime(TimeZone::UTC);
        let pattern = date_pattern("%%+ %+ %v %c %x %X %r %f %Z").unwrap();
        assert_eq!(strtime::format(&pattern, &dt).unwrap(),
            "%+ 1970-01-01T00:00:00+00:00  1-Jan-1970 Thu Jan  1 00:00:00 1970 01/01/70 00:00:00 12:00:00 AM 000000000 +00:00");
        for invalid in ["%", "%Q", "date %?"] {
            assert!(date_pattern(invalid).is_none());
        }
        assert!(local_time(u64::MAX).is_none());
    }

    #[test]
    fn relative_dates_distinguish_past_and_future() {
        assert_eq!(relative_time(-10), "now");
        assert_eq!(relative_time(-11), "11 seconds ago");
        assert_eq!(relative_time(60), "in a minute");
        assert_eq!(relative_time(-3600), "an hour ago");
        assert_eq!(relative_time(-172800), "2 days ago");
        assert_eq!(relative_time(31536000), "in a year");
    }
}
