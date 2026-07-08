use daftari_core::Date;

use crate::period::{Period, PeriodId};

/// Returns the number of days in `month` of `year`, accounting for leap years.
fn days_in_month(year: i16, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
            if leap {
                29
            } else {
                28
            }
        }
        _ => unreachable!("month is always 1..=12"),
    }
}

/// Generates twelve calendar-month periods covering `year`, ids assigned
/// `first_id, first_id + 1, ..., first_id + 11` in January-to-December order.
/// Each period's label is `"<Month> <year>"`.
pub fn monthly_periods(year: i16, first_id: u64) -> Vec<Period> {
    const MONTH_NAMES: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    (1..=12u8)
        .map(|month| {
            let start = Date::new(year, month, 1).expect("day 1 is always valid");
            let last_day = days_in_month(year, month);
            let end = Date::new(year, month, last_day).expect("computed from days_in_month");
            let label = format!("{} {year}", MONTH_NAMES[(month - 1) as usize]);
            Period::new(PeriodId(first_id + (month - 1) as u64), start, end, label)
                .expect("start <= end by construction")
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_calendar_year_produces_twelve_periods() {
        let periods = monthly_periods(2024, 1);
        assert_eq!(periods.len(), 12);
        let ids: Vec<PeriodId> = periods.iter().map(|p| p.id()).collect();
        assert_eq!(ids, (1..=12).map(PeriodId).collect::<Vec<_>>());
    }

    #[test]
    fn february_length_follows_the_leap_rule() {
        let leap = monthly_periods(2024, 1);
        assert_eq!(leap[1].end(), Date::new(2024, 2, 29).unwrap());
        let common = monthly_periods(2023, 1);
        assert_eq!(common[1].end(), Date::new(2023, 2, 28).unwrap());
        // 2000 is divisible by 400: leap. 1900 is divisible by 100 but not 400:
        // common.
        let century_leap = monthly_periods(2000, 1);
        assert_eq!(century_leap[1].end(), Date::new(2000, 2, 29).unwrap());
        let century_common = monthly_periods(1900, 1);
        assert_eq!(century_common[1].end(), Date::new(1900, 2, 28).unwrap());
    }

    #[test]
    fn months_are_contiguous_and_correctly_labeled() {
        let periods = monthly_periods(2024, 1);
        assert_eq!(periods[0].start(), Date::new(2024, 1, 1).unwrap());
        assert_eq!(periods[0].end(), Date::new(2024, 1, 31).unwrap());
        assert_eq!(periods[0].label(), "January 2024");
        assert_eq!(periods[11].start(), Date::new(2024, 12, 1).unwrap());
        assert_eq!(periods[11].end(), Date::new(2024, 12, 31).unwrap());
        assert_eq!(periods[11].label(), "December 2024");
        // April has 30 days.
        assert_eq!(periods[3].end(), Date::new(2024, 4, 30).unwrap());
    }
}
