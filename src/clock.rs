//! Dates, times and lengths of time, without a crate for them: a moment with the local time's offset from UTC at
//! that moment, .NET's date formats (which PowerShell scripts use), and reading dates written as text.

use crate::value::civil_from_days;

/// A moment: milliseconds since 1970-01-01 UTC, and the local time's offset from UTC then, in minutes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Date {
    pub ms: i64,
    pub offset: i32,
}

/// A date's parts in its own local time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Parts {
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    pub ms: u32,
    /// 0 for Sunday
    pub weekday: u32,
}

const DAY_MS: i64 = 86_400_000;
/// The first and last moments .NET's DateTime holds (years 1 to 9999); dates are kept inside them, so their
/// arithmetic can't overflow.
pub const MIN_MS: i64 = -62_135_596_800_000;
pub const MAX_MS: i64 = 253_402_300_799_999;

/// Whether a moment is one a date can hold (years 1 to 9999, as .NET's DateTime).
pub fn in_range(ms: i64) -> bool {
    (MIN_MS..=MAX_MS).contains(&ms)
}

/// Whether a date's local time is one a date can hold: .NET's DateTime keeps its years 1 to 9999 on the clock
/// where it is, so 9999-12-31 23:59:59 local is a date west of UTC too, though past 9999 in UTC (2026-12-10:
/// `[datetime]::MaxValue` failed on a computer six hours behind UTC).
fn local_in_range(ms: i64, offset: i32) -> bool {
    in_range(ms + i64::from(offset) * 60_000)
}
const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

/// Days from 1970-01-01 to a calendar date (Howard Hinnant's algorithm).
pub fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let m = i64::from(month);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

pub fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        2 if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

impl Date {
    /// The moment `ms` after 1970 UTC, with the offset `offset` gives for it.
    pub fn at(ms: i64, offset: impl Fn(i64) -> i32) -> Self {
        Self { ms, offset: offset(ms.div_euclid(1000)) }
    }

    pub fn utc(ms: i64) -> Self {
        Self { ms, offset: 0 }
    }

    pub fn parts(&self) -> Parts {
        let local = self.ms + i64::from(self.offset) * 60_000;
        let days = local.div_euclid(DAY_MS);
        let rest = local.rem_euclid(DAY_MS);
        let (year, month, day) = civil_from_days(days);
        Parts {
            year,
            month,
            day,
            hour: (rest / 3_600_000) as u32,
            minute: (rest / 60_000 % 60) as u32,
            second: (rest / 1000 % 60) as u32,
            ms: (rest % 1000) as u32,
            weekday: (days + 4).rem_euclid(7) as u32,
        }
    }

    /// The local midnight starting its day, keeping its offset.
    pub fn midnight(&self) -> Self {
        let local = self.ms + i64::from(self.offset) * 60_000;
        Self { ms: local.div_euclid(DAY_MS) * DAY_MS - i64::from(self.offset) * 60_000, offset: self.offset }
    }

    /// Months (and years, as 12 months) added, the day kept unless the month is shorter, as .NET's AddMonths; a
    /// date past year 9999 or before year 1 is held at that end.
    pub fn add_months(&self, months: i64, offset: impl Fn(i64) -> i32) -> Self {
        let total = self.month_number().saturating_add(months).clamp(12, 9999 * 12 + 11);
        let date = self.in_month(total, offset);
        let shift = i64::from(date.offset) * 60_000;
        Date { ms: (date.ms + shift).clamp(MIN_MS, MAX_MS) - shift, offset: date.offset }
    }

    /// [`Date::add_months`], or None when the date it gives isn't in years 1 to 9999 (where .NET's AddMonths fails).
    pub fn checked_add_months(&self, months: i64, offset: impl Fn(i64) -> i32) -> Option<Self> {
        let total = self.month_number().checked_add(months).filter(|t| (12..=9999 * 12 + 11).contains(t))?;
        Some(self.in_month(total, offset)).filter(|date| local_in_range(date.ms, date.offset))
    }

    /// Months since year 0 to this date's local month.
    fn month_number(&self) -> i64 {
        let p = self.parts();
        p.year * 12 + i64::from(p.month) - 1
    }

    /// This date's local day and time in the month `total` months after year 0 (the day kept unless that month is
    /// shorter).
    fn in_month(&self, total: i64, offset: impl Fn(i64) -> i32) -> Self {
        let p = self.parts();
        let (year, month) = (total.div_euclid(12), (total.rem_euclid(12) + 1) as u32);
        let day = p.day.min(days_in_month(year, month));
        from_local(days_from_civil(year, month, day) * DAY_MS + local_time_of_day(&p), offset)
    }

    /// The date `ms` milliseconds on (back when negative), or None when that isn't in years 1 to 9999.
    pub fn checked_add_ms(&self, ms: i64) -> Option<i64> {
        self.ms.checked_add(ms).filter(|&at| local_in_range(at, self.offset))
    }

    /// The date in .NET's format: custom (`yyyy-MM-dd HH:mm:ss`) or standard (`o`, `s`, `u`, `d`, `D`, `t`, `T`,
    /// `g`, `G`, `f`, `F`, `R`), in the invariant culture's names.
    pub fn format(&self, format: &str) -> String {
        let custom = match format {
            "" | "G" => "MM/dd/yyyy HH:mm:ss",
            "d" => "MM/dd/yyyy",
            "D" => "dddd, dd MMMM yyyy",
            "t" => "HH:mm",
            "T" => "HH:mm:ss",
            "g" => "MM/dd/yyyy HH:mm",
            "f" => "dddd, dd MMMM yyyy HH:mm",
            "F" => "dddd, dd MMMM yyyy HH:mm:ss",
            "o" | "O" => "yyyy-MM-ddTHH:mm:ss.fffffffzzz",
            "s" => "yyyy-MM-ddTHH:mm:ss",
            "u" => return Date::utc(self.ms).format("yyyy-MM-dd HH:mm:ssZ"),
            "r" | "R" => return Date::utc(self.ms).format("ddd, dd MMM yyyy HH:mm:ss 'GMT'"),
            "M" | "m" => "MMMM dd",
            "Y" | "y" => "yyyy MMMM",
            other => other,
        };
        self.custom(custom)
    }

    fn custom(&self, format: &str) -> String {
        let p = self.parts();
        let chars: Vec<char> = format.chars().collect();
        let mut out = String::new();
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            if c == '\'' || c == '"' {
                i += 1;
                while i < chars.len() && chars[i] != c {
                    out.push(chars[i]);
                    i += 1;
                }
                i += 1;
                continue;
            }
            if c == '\\' {
                if let Some(next) = chars.get(i + 1) {
                    out.push(*next);
                }
                i += 2;
                continue;
            }
            if c == '%' && chars.len() > i + 1 {
                i += 1;
                continue;
            }
            let run = chars[i..].iter().take_while(|&&x| x == c).count();
            let hour12 = if p.hour.is_multiple_of(12) { 12 } else { p.hour % 12 };
            match c {
                'y' => match run {
                    1 => out.push_str(&(p.year % 100).to_string()),
                    2 => out.push_str(&format!("{:02}", p.year % 100)),
                    n => out.push_str(&format!("{:0n$}", p.year)),
                },
                'M' => match run {
                    1 => out.push_str(&p.month.to_string()),
                    2 => out.push_str(&format!("{:02}", p.month)),
                    3 => out.push_str(&MONTHS[p.month as usize - 1][..3]),
                    _ => out.push_str(MONTHS[p.month as usize - 1]),
                },
                'd' => match run {
                    1 => out.push_str(&p.day.to_string()),
                    2 => out.push_str(&format!("{:02}", p.day)),
                    3 => out.push_str(&DAYS[p.weekday as usize][..3]),
                    _ => out.push_str(DAYS[p.weekday as usize]),
                },
                'H' => out.push_str(&if run == 1 { p.hour.to_string() } else { format!("{:02}", p.hour) }),
                'h' => out.push_str(&if run == 1 { hour12.to_string() } else { format!("{hour12:02}") }),
                'm' => out.push_str(&if run == 1 { p.minute.to_string() } else { format!("{:02}", p.minute) }),
                's' => out.push_str(&if run == 1 { p.second.to_string() } else { format!("{:02}", p.second) }),
                'f' | 'F' => {
                    let digits = format!("{:03}0000", p.ms);
                    let part = &digits[..run.min(7)];
                    if c == 'F' {
                        let part = part.trim_end_matches('0');
                        // (No fraction leaves out the point before it too, as .NET's ss.FFF writes 09)
                        if part.is_empty() && out.ends_with('.') {
                            out.pop();
                        }
                        out.push_str(part);
                    } else {
                        out.push_str(part);
                    }
                }
                't' => {
                    let ampm = if p.hour < 12 { "AM" } else { "PM" };
                    out.push_str(if run == 1 { &ampm[..1] } else { ampm });
                }
                'z' => {
                    let sign = if self.offset < 0 { '-' } else { '+' };
                    let (h, m) = (self.offset.abs() / 60, self.offset.abs() % 60);
                    match run {
                        1 => out.push_str(&format!("{sign}{h}")),
                        2 => out.push_str(&format!("{sign}{h:02}")),
                        _ => out.push_str(&format!("{sign}{h:02}:{m:02}")),
                    }
                }
                'K' => {
                    if self.offset == 0 {
                        out.push('Z');
                    } else {
                        out.push_str(&self.custom("zzz"));
                    }
                }
                other => {
                    for _ in 0..run {
                        out.push(other);
                    }
                }
            }
            i += run;
        }
        out
    }

    /// The date in strftime's format (`%Y-%m-%d %H:%M:%S`), as `date +...` takes it.
    pub fn strftime(&self, format: &str) -> String {
        let p = self.parts();
        let mut out = String::new();
        let mut chars = format.chars();
        while let Some(c) = chars.next() {
            if c != '%' {
                out.push(c);
                continue;
            }
            match chars.next() {
                Some('Y') => out.push_str(&format!("{:04}", p.year)),
                Some('y') => out.push_str(&format!("{:02}", p.year % 100)),
                Some('m') => out.push_str(&format!("{:02}", p.month)),
                Some('d') => out.push_str(&format!("{:02}", p.day)),
                Some('e') => out.push_str(&format!("{:>2}", p.day)),
                Some('H') => out.push_str(&format!("{:02}", p.hour)),
                Some('I') => out.push_str(&format!("{:02}", if p.hour.is_multiple_of(12) { 12 } else { p.hour % 12 })),
                Some('M') => out.push_str(&format!("{:02}", p.minute)),
                Some('S') => out.push_str(&format!("{:02}", p.second)),
                Some('p') => out.push_str(if p.hour < 12 { "AM" } else { "PM" }),
                Some('s') => out.push_str(&self.ms.div_euclid(1000).to_string()),
                Some('j') => out.push_str(&format!("{:03}", days_from_civil(p.year, p.month, p.day) - days_from_civil(p.year, 1, 1) + 1)),
                Some('A') => out.push_str(DAYS[p.weekday as usize]),
                Some('a') => out.push_str(&DAYS[p.weekday as usize][..3]),
                Some('B') => out.push_str(MONTHS[p.month as usize - 1]),
                Some('b') => out.push_str(&MONTHS[p.month as usize - 1][..3]),
                Some('F') => out.push_str(&self.strftime("%Y-%m-%d")),
                Some('T') => out.push_str(&self.strftime("%H:%M:%S")),
                Some('z') => out.push_str(&self.custom("zzz").replace(':', "")),
                Some('Z') => out.push_str(if self.offset == 0 { "UTC" } else { "" }),
                Some('%') => out.push('%'),
                Some(other) => {
                    out.push('%');
                    out.push(other);
                }
                None => out.push('%'),
            }
        }
        out
    }
}

fn local_time_of_day(p: &Parts) -> i64 {
    i64::from(p.hour) * 3_600_000 + i64::from(p.minute) * 60_000 + i64::from(p.second) * 1000 + i64::from(p.ms)
}

/// A local time (milliseconds since 1970 as written on a local clock) as a moment, with the offset in force then.
pub fn from_local(local: i64, offset: impl Fn(i64) -> i32) -> Date {
    // (The offset is the one at the moment found, checked once more for a change of offset between)
    let guess = offset(local.div_euclid(1000));
    let ms = local - i64::from(guess) * 60_000;
    let actual = offset(ms.div_euclid(1000));
    let ms = if actual == guess { ms } else { local - i64::from(actual) * 60_000 };
    Date { ms, offset: offset(ms.div_euclid(1000)) }
}

/// A date written as text: ISO 8601 (`2026-12-10`, `2026-12-10T14:30:00`, with `Z` or `+02:00`, a fraction of a
/// second, or a space for the T), or `12/10/2026 14:30:00` as the invariant culture writes it. Without an offset
/// it is local time.
pub fn parse(text: &str, offset: impl Fn(i64) -> i32) -> Option<Date> {
    let text = text.trim();
    let (date, time) = match text.find(['T', ' ']) {
        Some(at) => (&text[..at], text[at + 1..].trim()),
        None => (text, ""),
    };
    let (year, month, day) = if date.contains('-') {
        let mut it = date.split('-');
        let y = it.next()?.parse::<i64>().ok()?;
        let m = it.next()?.parse::<u32>().ok()?;
        let d = it.next()?.parse::<u32>().ok()?;
        if it.next().is_some() {
            return None;
        }
        (y, m, d)
    } else if date.contains('/') {
        let mut it = date.split('/');
        let m = it.next()?.parse::<u32>().ok()?;
        let d = it.next()?.parse::<u32>().ok()?;
        let y = it.next()?.parse::<i64>().ok()?;
        (y, m, d)
    } else {
        return None;
    };
    if !(1..=9999).contains(&year) || !(1..=12).contains(&month) || day == 0 || day > days_in_month(year, month) {
        return None;
    }
    // (The time, then what's after it: Z, +hh:mm, -hh:mm or AM/PM)
    let mut zone: Option<i32> = None;
    let mut time = time.to_string();
    let upper = time.to_uppercase();
    let mut pm = None;
    if let Some(rest) = upper.strip_suffix("PM").or_else(|| upper.strip_suffix("AM")) {
        pm = Some(upper.ends_with("PM"));
        time = rest.trim().to_string();
    }
    if let Some(rest) = time.strip_suffix('Z').or_else(|| time.strip_suffix('z')) {
        zone = Some(0);
        time = rest.to_string();
    } else if let Some(at) = time.rfind(['+', '-']) {
        let sign = if time[at..].starts_with('-') { -1 } else { 1 };
        let zone_text = time[at + 1..].replace(':', "");
        if !zone_text.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        let (h, m) = match zone_text.len() {
            2 => (zone_text.parse::<i32>().ok()?, 0),
            4 => (zone_text[..2].parse::<i32>().ok()?, zone_text[2..].parse::<i32>().ok()?),
            _ => return None,
        };
        zone = Some(sign * (h * 60 + m));
        time = time[..at].to_string();
    }
    let (mut hour, mut minute, mut second, mut ms) = (0u32, 0u32, 0u32, 0u32);
    if !time.is_empty() {
        let mut it = time.split(':');
        hour = it.next()?.trim().parse().ok()?;
        minute = it.next().map(str::parse).transpose().ok()?.unwrap_or(0);
        if let Some(sec) = it.next() {
            let (whole, fraction) = sec.split_once('.').unwrap_or((sec, ""));
            second = whole.parse().ok()?;
            if !fraction.is_empty() {
                let digits: String = fraction.chars().chain("000".chars()).take(3).collect();
                ms = digits.parse().ok()?;
            }
        }
    }
    if let Some(pm) = pm {
        if hour > 12 {
            return None;
        }
        hour = match (hour, pm) {
            (12, false) => 0,
            (12, true) => 12,
            (h, true) => h + 12,
            (h, false) => h,
        };
    }
    if hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let local = days_from_civil(year, month, day) * DAY_MS
        + i64::from(hour) * 3_600_000
        + i64::from(minute) * 60_000
        + i64::from(second) * 1000
        + i64::from(ms);
    let date = match zone {
        Some(z) => {
            let ms = local - i64::from(z) * 60_000;
            Date { ms, offset: offset(ms.div_euclid(1000)) }
        }
        None => from_local(local, offset),
    };
    local_in_range(date.ms, date.offset).then_some(date)
}

/// A length of time as .NET's TimeSpan writes it: `[-][d.]hh:mm:ss[.fffffff]`.
pub fn span_text(seconds: f64) -> String {
    let negative = seconds < 0.0;
    let ticks = (seconds.abs() * 10_000_000.0).round() as i64;
    let (days, rest) = (ticks / 864_000_000_000, ticks % 864_000_000_000);
    let (h, m, s, f) = (rest / 36_000_000_000, rest / 600_000_000 % 60, rest / 10_000_000 % 60, rest % 10_000_000);
    let mut text = String::new();
    if negative {
        text.push('-');
    }
    if days > 0 {
        text.push_str(&format!("{days}."));
    }
    text.push_str(&format!("{h:02}:{m:02}:{s:02}"));
    if f > 0 {
        text.push_str(&format!(".{f:07}"));
    }
    text
}

/// A length of time written as .NET writes one (`1.02:03:04.5`, `00:00:30`), in seconds.
pub fn parse_span(text: &str) -> Option<f64> {
    let text = text.trim();
    let (negative, text) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let parts: Vec<&str> = text.split(':').collect();
    if parts.len() < 2 || parts.len() > 3 {
        return None;
    }
    let (days, hours) = match parts[0].split_once('.') {
        Some((d, h)) => (d.parse::<f64>().ok()?, h.parse::<f64>().ok()?),
        None => (0.0, parts[0].parse::<f64>().ok()?),
    };
    let minutes = parts[1].parse::<f64>().ok()?;
    let seconds = parts.get(2).map(|s| s.parse::<f64>()).transpose().ok()?.unwrap_or(0.0);
    let total = days * 86_400.0 + hours * 3600.0 + minutes * 60.0 + seconds;
    Some(if negative { -total } else { total })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utc(_: i64) -> i32 {
        0
    }

    /// A zone two hours behind UTC in 2026's winter (before 1 April) and one hour behind after.
    fn zone(secs: i64) -> i32 {
        if secs < days_from_civil(2026, 4, 1) * 86_400 { -120 } else { -60 }
    }

    #[test]
    fn dates_are_formatted_as_dotnet_formats_them() {
        let date = parse("2026-03-05T14:07:09.250", utc).unwrap();
        assert_eq!(date.format("yyyy-MM-dd HH:mm:ss.fff"), "2026-03-05 14:07:09.250");
        assert_eq!(date.format("yyyyMMdd-HHmmss"), "20260305-140709");
        assert_eq!(date.format("ddd d MMM yy h:mm tt"), "Thu 5 Mar 26 2:07 PM");
        assert_eq!(date.format("dddd, MMMM d 'at' H\\h"), "Thursday, March 5 at 14h");
        assert_eq!(date.format("o"), "2026-03-05T14:07:09.2500000+00:00");
        assert_eq!(date.format("s"), "2026-03-05T14:07:09");
        assert_eq!(date.format(""), "03/05/2026 14:07:09");
        assert_eq!(date.strftime("%Y-%m-%d %H:%M:%S %j %a %% %s"), "2026-03-05 14:07:09 064 Thu % 1772719629");
    }

    #[test]
    fn dates_read_from_text_in_local_time_unless_they_say_their_offset() {
        let local = parse("2026-03-05 10:00", zone).unwrap();
        assert_eq!((local.offset, local.format("HH:mm").as_str()), (-120, "10:00"));
        assert_eq!(Date::utc(local.ms).format("HH:mm"), "12:00");
        let given = parse("2026-03-05T10:00:00+01:00", zone).unwrap();
        assert_eq!(Date::utc(given.ms).format("HH:mm"), "09:00");
        assert_eq!(given.format("HH:mm zzz"), "07:00 -02:00");
        assert_eq!(parse("2026-03-05T10:00:00Z", zone).unwrap().ms, parse("2026-03-05T12:00:00+02:00", zone).unwrap().ms);
        assert_eq!(parse("3/5/2026 2:30 PM", utc).unwrap().format("s"), "2026-03-05T14:30:00");
        assert_eq!(parse("2026-02-30", utc), None);
        assert_eq!(parse("soon", utc), None);
    }

    #[test]
    fn months_added_keep_the_day_and_the_local_time_across_a_change_of_offset() {
        let date = parse("2026-01-31 09:00", zone).unwrap();
        let later = date.add_months(1, zone);
        assert_eq!(later.format("yyyy-MM-dd HH:mm"), "2026-02-28 09:00");
        let spring = parse("2026-03-15 09:00", zone).unwrap().add_months(1, zone);
        assert_eq!((spring.format("yyyy-MM-dd HH:mm"), spring.offset), ("2026-04-15 09:00".into(), -60));
        assert_eq!(parse("2026-03-15 09:45", zone).unwrap().midnight().format("s"), "2026-03-15T00:00:00");
    }

    #[test]
    fn lengths_of_time_as_dotnet_writes_them() {
        assert_eq!(span_text(30.0), "00:00:30");
        assert_eq!(span_text(93_784.5), "1.02:03:04.5000000");
        assert_eq!(span_text(-90.0), "-00:01:30");
        assert_eq!(parse_span("1.02:03:04.5"), Some(93_784.5));
        assert_eq!(parse_span("00:10"), Some(600.0));
        assert_eq!(parse_span("ten"), None);
        assert_eq!(parse_span("-1:00"), Some(-3600.0));
        assert_eq!(parse_span("1:2:3:4"), None);
        assert_eq!(parse_span("x.1:00"), None);
        assert_eq!(span_text(0.000_000_1), "00:00:00.0000001");
    }

    #[test]
    fn every_standard_format_writes_as_the_invariant_culture_does() {
        let date = parse("2026-03-05T14:07:09.250", utc).unwrap();
        let formats = [
            ("G", "03/05/2026 14:07:09"),
            ("d", "03/05/2026"),
            ("D", "Thursday, 05 March 2026"),
            ("t", "14:07"),
            ("T", "14:07:09"),
            ("g", "03/05/2026 14:07"),
            ("f", "Thursday, 05 March 2026 14:07"),
            ("F", "Thursday, 05 March 2026 14:07:09"),
            ("O", "2026-03-05T14:07:09.2500000+00:00"),
            ("u", "2026-03-05 14:07:09Z"),
            ("r", "Thu, 05 Mar 2026 14:07:09 GMT"),
            ("R", "Thu, 05 Mar 2026 14:07:09 GMT"),
            ("m", "March 05"),
            ("Y", "2026 March"),
        ];
        for (format, written) in formats {
            assert_eq!(date.format(format), written, "{format}");
        }
        let local = parse("2026-03-05T14:07:09.250", zone).unwrap();
        assert_eq!(local.format("u"), "2026-03-05 16:07:09Z");
    }

    #[test]
    fn custom_formats_take_every_part() {
        let date = parse("2005-01-02T03:04:05.006", utc).unwrap();
        assert_eq!(date.format("y yy yyy yyyy M MM MMM MMMM d dd"), "5 05 2005 2005 1 01 Jan January 2 02");
        assert_eq!(date.format("h hh H HH m mm s ss t tt"), "3 03 3 03 4 04 5 05 A AM");
        assert_eq!(date.format("f ff fff ffff FFF FFFFFFF"), "0 00 006 0060 006 006");
        assert_eq!(date.format("%d|\\|\"q\"|%"), "2||q|%");
        assert_eq!(date.format("z zz zzz K"), "+0 +00 +00:00 Z");
        assert_eq!(date.format("ss\\"), "05");
        let behind = parse("2026-03-05T22:30:00", zone).unwrap();
        assert_eq!(behind.format("z zz zzz K hh tt"), "-2 -02 -02:00 -02:00 10 PM");
        let ahead = parse("2026-03-05T00:00:00+05:30", |_| 330).unwrap();
        assert_eq!(ahead.format("zzz h"), "+05:30 12");
    }

    #[test]
    fn a_fraction_of_nothing_leaves_out_its_point() {
        // (ss.FFF once wrote 09. for a whole second, where .NET writes 09)
        let whole = parse("2026-03-05T14:07:09", utc).unwrap();
        assert_eq!(whole.format("HH:mm:ss.FFF"), "14:07:09");
        assert_eq!(whole.format("ss.fff"), "09.000");
        assert_eq!(parse("2026-03-05T14:07:09.5", utc).unwrap().format("ss.FFF"), "09.5");
    }

    #[test]
    fn strftime_takes_every_part() {
        let date = parse("2005-01-02T15:04:05", utc).unwrap();
        assert_eq!(date.strftime("%y %e %I %p %A %B %b %F %T %z %Z %q %"), "05  2 03 PM Sunday January Jan 2005-01-02 15:04:05 +0000 UTC %q %");
        let morning = parse("2026-03-05T00:30:00", zone).unwrap();
        assert_eq!(morning.strftime("%I %p %z [%Z]"), "12 AM -0200 []");
    }

    #[test]
    fn dates_are_read_from_every_shape_and_refused_when_wrong() {
        assert_eq!(parse("2026-03-05T10:00:00-0130", utc).unwrap().format("s"), "2026-03-05T11:30:00");
        assert_eq!(parse("2026-03-05T10:00+05", utc).unwrap().format("s"), "2026-03-05T05:00:00");
        assert_eq!(parse("2026-03-05 12:00 AM", utc).unwrap().format("HH"), "00");
        assert_eq!(parse("2026-03-05 12:00 PM", utc).unwrap().format("HH"), "12");
        assert_eq!(parse("2026-03-05 9 AM", utc).unwrap().format("HH:mm"), "09:00");
        assert_eq!(parse("2026-03-05T10:00:00z", utc).unwrap().format("HH"), "10");
        for wrong in ["2026-03-05-01", "2026-13-01", "2026-03-00", "2026-03-05T10:00+1", "2026-03-05T24:00", "2026-03-05T10:60", "2026-03-05T10:00:61", "2026-03-05T1x:00", "2026-03-05T10:00:0x", "3/5", "2026-03-05T10:00+ab"] {
            assert_eq!(parse(wrong, utc), None, "{wrong}");
        }
        assert_eq!(parse("2024-02-29", utc).unwrap().format("MM-dd"), "02-29");
        assert_eq!(parse("2026-03-05 13:00 PM", utc), None);
        assert_eq!(parse("2100-02-29", utc), None);
        assert_eq!(days_in_month(2000, 2), 29);
    }

    #[test]
    fn hostile_dates_are_refused_without_panicking() {
        // (A zone with a wide char once sliced inside it; an hour past u32 with PM, or a year past 9999, overflowed)
        assert_eq!(parse("2026-03-05T10:00+1é1", utc), None);
        assert_eq!(parse("2026-03-05 4294967295:00 PM", utc), None);
        assert_eq!(parse("9999999999999999-01-01", utc), None);
        assert_eq!(parse("10000-01-01", utc), None);
        assert_eq!(parse("0-01-01", utc), None);
        assert_eq!(parse("0001-01-01T00:00:00+01:00", utc), None);
        assert_eq!(parse("9999-12-31T23:59:59.999", utc).unwrap().ms, MAX_MS);
        assert_eq!(parse("0001-01-01", utc).unwrap().ms, MIN_MS);
    }

    /// The years 1 to 9999 are on the local clock, as .NET's DateTime keeps them: the last moment of 9999 six hours
    /// behind UTC is a date, though past 9999 in UTC, and a moment past it isn't.
    #[test]
    fn the_range_of_dates_is_on_the_local_clock() {
        let behind = |_: i64| -360;
        let last = parse("9999-12-31T23:59:59", behind).unwrap();
        assert_eq!(last.format("yyyy-MM-dd HH:mm:ss"), "9999-12-31 23:59:59");
        assert_eq!(parse("0001-01-01", behind).unwrap().format("yyyy-MM-dd"), "0001-01-01");
        assert_eq!(parse("0001-01-01T03:00:00+01:00", behind), None);
        assert_eq!(last.checked_add_ms(999), Some(last.ms + 999));
        assert_eq!(last.checked_add_ms(1000), None);
        let late = parse("9999-11-30T22:00:00", behind).unwrap();
        assert_eq!(late.add_months(5, behind).format("yyyy-MM-dd HH:mm"), "9999-12-30 22:00");
        assert_eq!(late.checked_add_months(1, behind).unwrap().format("yyyy-MM-dd HH:mm"), "9999-12-30 22:00");
    }

    #[test]
    fn months_added_past_the_range_hold_at_its_end_or_are_refused() {
        let date = parse("2026-03-05", utc).unwrap();
        assert_eq!(date.add_months(i64::MAX, utc).format("yyyy-MM-dd"), "9999-12-05");
        assert_eq!(date.add_months(i64::MIN, utc).format("yyyy-MM-dd"), "0001-01-05");
        assert_eq!(date.checked_add_months(i64::MAX, utc), None);
        assert_eq!(date.checked_add_months(-2026 * 12, utc), None);
        assert_eq!(date.checked_add_months(12, utc).unwrap().format("yyyy-MM-dd"), "2027-03-05");
        assert_eq!(date.checked_add_ms(i64::MAX), None);
        assert_eq!(date.checked_add_ms(1000), Some(date.ms + 1000));
        assert_eq!(Date::utc(MAX_MS).checked_add_ms(1), None);
    }
}
