//! Calendar dates as `YYYY-MM-DD` strings, which sort chronologically as plain text.

/// Days since 1970-01-01, computed with Howard Hinnant's `days_from_civil` algorithm.
fn number(day: &str) -> Option<i64> {
    let mut parts = day.split('-');
    let (year, month, date) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() || year.len() != 4 || month.len() != 2 || date.len() != 2 {
        return None;
    }
    let (year, month, date): (i64, i64, i64) =
        (year.parse().ok()?, month.parse().ok()?, date.parse().ok()?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&date) {
        return None;
    }
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year.rem_euclid(400);
    let of_year = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + date - 1;
    Some(era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468)
}

fn named(number: i64) -> String {
    let shifted = number + 719_468;
    let era = shifted.div_euclid(146_097);
    let of_era = shifted.rem_euclid(146_097);
    let year_of_era = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * of_year + 2) / 153;
    let date = of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{date:02}")
}

pub(crate) fn is_day(day: &str) -> bool {
    number(day).is_some_and(|number| named(number) == day)
}

/// The Monday of the week that contains `day`.
pub(crate) fn monday(day: &str) -> Option<String> {
    let number = number(day)?;
    // 1970-01-01 was a Thursday.
    Some(named(number - (number + 3).rem_euclid(7)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_week_starts_on_its_monday_across_months_and_years() {
        assert_eq!(monday("2026-11-28").as_deref(), Some("2026-11-23"));
        assert_eq!(monday("2026-11-23").as_deref(), Some("2026-11-23"));
        assert_eq!(monday("2026-11-29").as_deref(), Some("2026-11-23"));
        assert_eq!(monday("2027-01-01").as_deref(), Some("2026-12-28"));
        assert_eq!(monday("2024-03-01").as_deref(), Some("2024-02-26"));
    }

    #[test]
    fn a_day_that_no_calendar_has_is_refused() {
        assert!(is_day("2024-02-29"));
        assert!(!is_day("2026-02-29"));
        assert!(!is_day("2026-13-01"));
        assert!(!is_day("../../etc"));
    }
}
