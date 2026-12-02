//! The daily ranked run: which seed a player gets on which day.
//!
//! Every player gets their own seed each day, derived from the date and their
//! name. The difficulty ramp is the same for everyone; only the words and
//! lanes differ. Tying the seed to the name is what stops one player handing
//! in another's replay: it would not be a run of *their* seed.
//!
//! Nothing here is secret, and nothing needs to be. A score counts because
//! the run can be replayed, not because the seed was hidden.

use std::fmt;

/// A calendar date (proleptic Gregorian, UTC by convention).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Date {
    pub year: i32,
    /// 1 to 12.
    pub month: u32,
    /// 1 to 31.
    pub day: u32,
}

impl Date {
    /// The date `days` days after 1970-01-01. A frontend gets `days` by
    /// dividing Unix time by 86,400; the core has no clock of its own.
    pub fn from_days_since_epoch(days: i64) -> Self {
        // Howard Hinnant's civil_from_days.
        let z = days.saturating_add(719_468);
        let era = z.div_euclid(146_097);
        let day_of_era = z.rem_euclid(146_097);
        let year_of_era =
            (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
        let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let shifted_month = (5 * day_of_year + 2) / 153;
        let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
        let month = if shifted_month < 10 {
            shifted_month + 3
        } else {
            shifted_month - 9
        };
        let year = year_of_era + era * 400 + i64::from(month <= 2);
        Self {
            year: year.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
            month: month as u32,
            day: day as u32,
        }
    }

    /// The inverse of [`Date::from_days_since_epoch`].
    pub fn days_since_epoch(self) -> i64 {
        // Howard Hinnant's days_from_civil.
        let year = i64::from(self.year) - i64::from(self.month <= 2);
        let era = year.div_euclid(400);
        let year_of_era = year.rem_euclid(400);
        let month = i64::from(self.month);
        let shifted_month = if month > 2 { month - 3 } else { month + 9 };
        let day_of_year = (153 * shifted_month + 2) / 5 + i64::from(self.day) - 1;
        let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
        era * 146_097 + day_of_era - 719_468
    }

    /// The day before.
    pub fn previous(self) -> Self {
        Self::from_days_since_epoch(self.days_since_epoch() - 1)
    }

    /// Reads `YYYY-MM-DD`. `None` for anything else, including dates that do
    /// not exist (`2026-02-30`).
    pub fn parse(text: &str) -> Option<Self> {
        let bytes = text.as_bytes();
        if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
            return None;
        }
        let digits = |range: std::ops::Range<usize>| -> Option<u32> {
            let part = text.get(range)?;
            if !part.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            part.parse().ok()
        };
        let date = Self {
            year: i32::try_from(digits(0..4)?).ok()?,
            month: digits(5..7)?,
            day: digits(8..10)?,
        };
        // A real date survives a round trip through the day count.
        (Self::from_days_since_epoch(date.days_since_epoch()) == date).then_some(date)
    }
}

impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

/// The seed `player` plays on `date`. Names compare without regard to ASCII
/// case, as GitHub logins do.
pub fn ranked_seed(date: Date, player: &str) -> u64 {
    // FNV-1a over a labelled string, then a SplitMix64 finaliser so that
    // names differing in one letter get unrelated seeds.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut feed = |bytes: &[u8]| {
        for &byte in bytes {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    feed(b"typeslayer-ranked:");
    feed(date.to_string().as_bytes());
    feed(b":");
    for byte in player.bytes() {
        feed(&[byte.to_ascii_lowercase()]);
    }
    let mut z = hash.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(year: i32, month: u32, day: u32) -> Date {
        Date { year, month, day }
    }

    #[test]
    fn day_counts_map_to_known_dates() {
        assert_eq!(Date::from_days_since_epoch(0), date(1970, 1, 1));
        assert_eq!(Date::from_days_since_epoch(-1), date(1969, 12, 31));
        assert_eq!(Date::from_days_since_epoch(11_016), date(2000, 2, 29));
        // 2026-12-01 00:00:00 UTC is Unix time 1,796,083,200.
        assert_eq!(
            Date::from_days_since_epoch(1_796_083_200 / 86_400),
            date(2026, 12, 1)
        );
        assert_eq!(date(2026, 12, 1).days_since_epoch(), 20_788);
    }

    #[test]
    fn every_day_for_centuries_round_trips_and_follows_the_last() {
        let mut previous = Date::from_days_since_epoch(-200_000);
        for days in -199_999..200_000 {
            let today = Date::from_days_since_epoch(days);
            assert_eq!(today.days_since_epoch(), days, "{today}");
            assert!(today > previous);
            assert_eq!(today.previous(), previous);
            assert!((1..=12).contains(&today.month) && (1..=31).contains(&today.day));
            previous = today;
        }
        // Extreme inputs do not panic.
        let _ = Date::from_days_since_epoch(i64::MAX);
        let _ = Date::from_days_since_epoch(i64::MIN);
    }

    #[test]
    fn dates_print_and_parse() {
        assert_eq!(date(2026, 3, 7).to_string(), "2026-03-07");
        assert_eq!(Date::parse("2026-03-07"), Some(date(2026, 3, 7)));
        assert_eq!(Date::parse("2024-02-29"), Some(date(2024, 2, 29)));
        for bad in [
            "",
            "2026-3-7",
            "2026/03/07",
            "2026-02-30",
            "2025-02-29",
            "2026-13-01",
            "2026-00-10",
            "2026-01-00",
            "20261-1-01",
            "abcd-ef-gh",
            "2026-03-07 ",
            "+026-03-07",
            "２０２６-03-07",
        ] {
            assert_eq!(Date::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn seeds_depend_on_the_day_and_the_player_but_not_on_case() {
        let today = date(2026, 12, 1);
        let seed = ranked_seed(today, "vladcipariu91");
        assert_eq!(seed, ranked_seed(today, "VladCipariu91"));
        assert_ne!(seed, ranked_seed(today.previous(), "vladcipariu91"));
        assert_ne!(seed, ranked_seed(today, "vladcipariu92"));
        assert_ne!(seed, ranked_seed(today, ""));
        // Pinned: changing the derivation would orphan every recorded run.
        assert_eq!(
            ranked_seed(date(2026, 1, 1), "octocat"),
            94_929_468_082_939_714
        );
    }

    #[test]
    fn seeds_are_spread_out() {
        let today = date(2026, 12, 1);
        let seeds: std::collections::HashSet<u64> = (0..5000)
            .map(|n| ranked_seed(today, &format!("player{n}")))
            .collect();
        assert_eq!(seeds.len(), 5000);
        let high_bits = seeds.iter().filter(|s| *s >> 63 == 1).count();
        assert!((2200..2800).contains(&high_bits), "{high_bits}");
    }
}
