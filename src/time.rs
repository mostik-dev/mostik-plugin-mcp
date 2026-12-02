//! Times as answers write them and agents give them. The plugin knows no zone but the offset of the call.

use mostik_plugin_api::Clock;

use crate::lang::{either, plural, tr};
use crate::text::one_line;

pub const MINUTE: u64 = 60_000_000;
pub const HOUR: u64 = 60 * MINUTE;
pub const DAY: u64 = 24 * HOUR;

/// The date of day `days` since 1970-01-01 (Howard Hinnant's algorithm).
fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}

/// The day since 1970-01-01 of a date.
fn days_of(year: i64, month: i64, day: i64) -> i64 {
    let year = year - i64::from(month <= 2);
    let era = year.div_euclid(400);
    let yoe = year.rem_euclid(400);
    let doy = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// The time of a call in the user's zone.
#[derive(Debug, Clone, Copy)]
pub struct Now(pub Clock);

impl Now {
    pub fn ts(self) -> u64 {
        self.0.ts
    }

    fn offset(self) -> i64 {
        i64::from(self.0.utc_offset_min) * 60
    }

    /// Local seconds since 1970 of `ts`.
    fn local(self, ts: u64) -> i64 {
        (ts / 1_000_000) as i64 + self.offset()
    }

    /// The local date: `28.11.2026`, in English `2026-11-28`; [`Now::parse`] reads both.
    pub fn date(self, ts: u64) -> String {
        let (y, m, d) = civil(self.local(ts).div_euclid(86_400));
        tr!("{d:02}.{m:02}.{y}", "{y}-{m:02}-{d:02}")
    }

    /// The local time: `14:05`.
    pub fn time(self, ts: u64) -> String {
        let s = self.local(ts).rem_euclid(86_400);
        format!("{:02}:{:02}", s / 3600, s / 60 % 60)
    }

    pub fn at(self, ts: u64) -> String {
        format!("{} {}", self.date(ts), self.time(ts))
    }

    /// A time exactly, as [`Now::parse`] reads it back: `2026-11-28T14:05:30.000001` of the user's zone.
    pub fn exact(self, ts: u64) -> String {
        let local = self.local(ts);
        let (y, m, d) = civil(local.div_euclid(86_400));
        let s = local.rem_euclid(86_400);
        format!(
            "{y}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:06}",
            s / 3600,
            s / 60 % 60,
            s % 60,
            ts % 1_000_000
        )
    }

    /// The user's zone: `UTC+03:00`.
    pub fn zone(self) -> String {
        let o = self.0.utc_offset_min;
        let sign = if o < 0 { '-' } else { '+' };
        format!("UTC{sign}{:02}:{:02}", o.unsigned_abs() / 60, o.unsigned_abs() % 60)
    }

    /// How long ago, in one unit.
    pub fn ago(self, ts: u64) -> String {
        match self.0.ts.saturating_sub(ts) {
            d if d < MINUTE => either("только что", "just now").into(),
            d if d < HOUR => tr!("{} мин назад", "{} min ago", d / MINUTE),
            d if d < DAY => tr!("{} ч назад", "{} h ago", d / HOUR),
            d => {
                let days = plural((d / DAY) as usize, ["день", "дня", "дней"], ["day", "days"]);
                tr!("{days} назад", "{days} ago")
            }
        }
    }

    /// A time as agents write it: `24h`, `7d`, `3w`, `today`, `yesterday`, `now` (and the same in
    /// Russian), `2026-11-28`, `28.11.2026`, `2026-11-28T14:05[:30[.5]][Z|+03:00]`, or as answers write
    /// it. A date is its start, or for `end` the start of the next day.
    pub fn parse(self, s: &str, end: bool) -> Result<u64, String> {
        // As an answer has it at the end of a sentence.
        let bare = s.trim().trim_end_matches(['.', ',', ';']);
        self.read(&bare.to_lowercase(), end).ok_or_else(|| {
            tr!(
                "«{}» не время: пишите 7d, 24h, вчера, 2026-11-28 или 2026-11-28T14:05",
                "«{}» is not a time: write 7d, 24h, yesterday, 2026-11-28 or 2026-11-28T14:05",
                one_line(s, 80)
            )
        })
    }

    fn read(self, s: &str, end: bool) -> Option<u64> {
        let micros = |local: i64| u64::try_from(local - self.offset()).ok()?.checked_mul(1_000_000);
        let day_at = |day: i64| micros((day + i64::from(end)) * 86_400);
        let today = self.local(self.0.ts).div_euclid(86_400);
        match s {
            "today" | "сегодня" => return day_at(today),
            "yesterday" | "вчера" => return day_at(today - 1),
            "now" | "сейчас" => return Some(self.0.ts),
            _ => {}
        }
        for (unit, length) in [('h', HOUR), ('d', DAY), ('w', 7 * DAY)] {
            if let Some(n) = s
                .strip_suffix(unit)
                .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
            {
                return self.0.ts.checked_sub(n.parse::<u64>().ok()?.checked_mul(length)?);
            }
        }
        let (date, clock) = match s.split_once(['t', ' ']) {
            Some((date, clock)) => (date, Some(clock.trim())),
            None => (s, None),
        };
        let number = |p: &str| {
            (!p.is_empty() && p.len() <= 4 && p.bytes().all(|b| b.is_ascii_digit()))
                .then(|| p.parse::<i64>().ok())
                .flatten()
        };
        let parts: Vec<i64> = match date.contains('.') {
            true => date.rsplit('.').map(number).collect::<Option<_>>()?,
            false => date.split('-').map(number).collect::<Option<_>>()?,
        };
        let [year, month, day] = parts[..] else {
            return None;
        };
        let days = days_of(year, month, day);
        // Not a day its month does not have.
        if !(1970..=9999).contains(&year) || civil(days) != (year, month, day) {
            return None;
        }
        let Some(clock) = clock else {
            return day_at(days);
        };
        // The user's zone, unless it names its own: Z, +03:00, -01:30.
        let (clock, zone) = match clock.strip_suffix('z') {
            Some(clock) => (clock, Some(0)),
            None => match clock.rfind(['+', '-']) {
                Some(at) => {
                    let sign = if clock[at..].starts_with('-') { -60 } else { 60 };
                    let (h, m, 0, 0) = clock_of(&clock[at + 1..])? else {
                        return None;
                    };
                    (&clock[..at], Some(sign * (h * 60 + m)))
                }
                None => (clock, None),
            },
        };
        let (h, m, sec, fraction) = clock_of(clock)?;
        let seconds = days * 86_400 + h * 3600 + m * 60 + sec;
        let at = match zone {
            Some(offset) => u64::try_from(seconds - offset).ok()?.checked_mul(1_000_000)?,
            None => micros(seconds)?,
        };
        Some(at + fraction)
    }
}

/// `14:05`, `14:05:30`, `14:05:30.5`: hours, minutes, seconds and microseconds.
fn clock_of(s: &str) -> Option<(i64, i64, i64, u64)> {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let two = |s: &str| (digits(s) && s.len() <= 2).then(|| s.parse::<i64>().ok()).flatten();
    let mut parts = s.split(':');
    let (h, m) = (two(parts.next()?)?, two(parts.next()?)?);
    let (sec, fraction) = match parts.next() {
        None => (0, 0),
        Some(s) => {
            let (sec, fraction) = s.split_once('.').unwrap_or((s, "0"));
            if !digits(fraction) {
                return None;
            }
            let micros: String = fraction.chars().chain(['0'; 6]).take(6).collect();
            (two(sec)?, micros.parse().ok()?)
        }
    };
    (h <= 23 && m <= 59 && sec <= 59 && parts.next().is_none()).then_some((h, m, sec, fraction))
}

#[cfg(test)]
mod tests {
    use super::*;
    use mostik_plugin_api::{Lang, guest::in_lang};

    // 2026-12-01 02:30 in Moscow.
    const NOW: u64 = 1_796_081_400_000_000;

    fn now() -> Now {
        Now(Clock {
            ts: NOW,
            utc_offset_min: 180,
        })
    }

    #[test]
    fn times_are_of_the_users_zone() {
        in_lang(Lang::Ru, || {
            assert_eq!(
                (now().at(NOW), now().zone()),
                ("01.12.2026 02:30".into(), "UTC+03:00".into())
            );
            let west = Now(Clock {
                ts: NOW,
                utc_offset_min: -210,
            });
            assert_eq!(
                (west.at(NOW), west.zone()),
                ("30.11.2026 20:00".into(), "UTC-03:30".into())
            );
        });
        assert_eq!(in_lang(Lang::En, || now().at(NOW)), "2026-12-01 02:30");
    }

    #[test]
    fn every_day_is_its_date() {
        for day in (-1000..60_000).step_by(7) {
            let (y, m, d) = civil(day);
            assert_eq!(days_of(y, m, d), day);
        }
        assert_eq!(civil(11_016), (2000, 2, 29));
    }

    #[test]
    fn agents_write_times_in_their_ways() {
        in_lang(Lang::Ru, || {
            let at = |s: &str, end| now().at(now().parse(s, end).unwrap());
            for (s, end, want) in [
                ("today", false, "01.12.2026 00:00"),
                ("Сегодня", true, "02.12.2026 00:00"),
                ("вчера", false, "30.11.2026 00:00"),
                ("2026-11-28", false, "28.11.2026 00:00"),
                ("2026-11-28", true, "29.11.2026 00:00"),
                ("28.11.2026", false, "28.11.2026 00:00"),
                ("2026-11-28T14:05", true, "28.11.2026 14:05"),
                ("2026-11-28 14:05:30", false, "28.11.2026 14:05"),
                ("2026-11-28T14:05:30Z", false, "28.11.2026 17:05"),
                ("2026-11-28T23:30:00.250+00:00", false, "29.11.2026 02:30"),
                ("2026-11-28T14:05-01:30", false, "28.11.2026 18:35"),
                ("7d", false, "24.11.2026 02:30"),
                ("24H", false, "30.11.2026 02:30"),
                ("2w", false, "17.11.2026 02:30"),
            ] {
                assert_eq!(at(s, end), want, "{s}");
            }
            let second = now().parse("2026-11-28T14:05:59.9Z", false).unwrap();
            assert_eq!(second - now().parse("2026-11-28T14:05Z", false).unwrap(), 59_900_000);
        });
        for bad in [
            "",
            "soon",
            "2026-13-01",
            "2026-11",
            "d",
            "-1d",
            "+1d",
            "1.5d",
            "99999999999999999999d",
            "2026-11-28T25:00",
            "2026-11-28T",
            "2026-02-31",
            "2026-11-28T10:00x",
            "2026-11-28T10:00+3",
            "2026-11-28T10:00:60Z",
            "2026-11-28T10:00:30.junkZ",
            "2026-11-28T10:00+03:00:30",
            "1969-12-31",
            "02026-11-28",
        ] {
            assert!(now().parse(bad, false).is_err(), "{bad}");
        }
        // The same is read the same whatever the language, and an answer's own time can be given back.
        for s in ["вчера", "yesterday", "28.11.2026", "2026-11-28T14:05", "7d"] {
            let [ru, en] = Lang::ALL.map(|l| in_lang(l, || now().parse(s, false)));
            assert!(ru.is_ok() && ru == en, "{s}");
        }
        assert_eq!(now().parse(&now().exact(NOW + 1_234_567), false), Ok(NOW + 1_234_567));
        for lang in Lang::ALL {
            let minute = NOW / MINUTE * MINUTE;
            assert_eq!(in_lang(lang, || now().parse(&now().at(minute), false)), Ok(minute));
        }
    }

    #[test]
    fn what_is_no_time_is_told_without_marks() {
        let told = |lang| in_lang(lang, || now().parse("[pay000:1]\n«soon»", false)).unwrap_err();
        assert!(told(Lang::Ru).starts_with("«(pay000:1] / \"soon\"» не время"));
        assert!(told(Lang::En).starts_with("«(pay000:1] / \"soon\"» is not a time"));
    }

    #[test]
    fn how_long_ago_is_one_unit() {
        in_lang(Lang::Ru, || {
            assert_eq!(now().ago(NOW + 5), "только что");
            assert_eq!(now().ago(NOW - 5 * MINUTE), "5 мин назад");
            assert_eq!(now().ago(NOW - 3 * HOUR), "3 ч назад");
            assert_eq!(now().ago(NOW - 2 * DAY), "2 дня назад");
        });
        in_lang(Lang::En, || assert_eq!(now().ago(NOW - DAY), "1 day ago"));
    }
}
