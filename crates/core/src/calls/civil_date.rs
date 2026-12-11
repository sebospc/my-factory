/// The UTC calendar day of a unix time in milliseconds, as YYYY-MM-DD.
#[must_use]
pub fn civil_date(at_unix_ms: i64) -> String {
    // Howard Hinnant's days-to-civil: exact for every day of the proleptic Gregorian calendar, no date crate needed.
    let days = at_unix_ms.div_euclid(86_400_000) + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_fall_on_their_utc_calendar_date() {
        assert_eq!("1970-01-01", civil_date(0));
        assert_eq!("1969-12-31", civil_date(-1));
        assert_eq!("2000-02-29", civil_date(951_782_400_000));
        assert_eq!("2026-12-11", civil_date(1_796_947_200_000));
        assert_eq!("2026-12-10", civil_date(1_796_947_200_000 - 1));
    }
}
