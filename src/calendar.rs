//! Month grid for the calendar panel (pure logic, tested on Linux).

pub const MONTHS: [&str; 12] = [
    "Enero",
    "Febrero",
    "Marzo",
    "Abril",
    "Mayo",
    "Junio",
    "Julio",
    "Agosto",
    "Septiembre",
    "Octubre",
    "Noviembre",
    "Diciembre",
];

/// Week starts on Monday, as in Spain.
pub const WEEK: [&str; 7] = ["L", "M", "X", "J", "V", "S", "D"];

pub fn is_leap(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

pub fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if is_leap(year) => 29,
        _ => 28,
    }
}

/// Day of the week, 0 = Monday ... 6 = Sunday (Sakamoto's method).
pub fn weekday(year: i32, month: u32, day: u32) -> u32 {
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if month < 3 { year - 1 } else { year };
    let sunday0 =
        (y + y / 4 - y / 100 + y / 400 + T[(month - 1) as usize] + day as i32).rem_euclid(7);
    ((sunday0 + 6) % 7) as u32
}

/// Moves `(year, month)` by `delta` months.
pub fn add_months(year: i32, month: u32, delta: i32) -> (i32, u32) {
    let idx = year * 12 + month as i32 - 1 + delta;
    (idx.div_euclid(12), (idx.rem_euclid(12) + 1) as u32)
}

/// The 42 cells (6 weeks) of a month: (day number, belongs to the month).
pub fn grid(year: i32, month: u32) -> Vec<(u32, bool)> {
    let first = weekday(year, month, 1);
    let len = days_in_month(year, month);
    let (py, pm) = add_months(year, month, -1);
    let prev_len = days_in_month(py, pm);
    (0..42i32)
        .map(|i| {
            let n = i - first as i32 + 1;
            if n < 1 {
                ((prev_len as i32 + n) as u32, false)
            } else if n as u32 > len {
                (n as u32 - len, false)
            } else {
                (n as u32, true)
            }
        })
        .collect()
}

/// Weeks the month actually needs (5 or 6; 4 for a February starting on Monday).
pub fn weeks(year: i32, month: u32) -> u32 {
    (weekday(year, month, 1) + days_in_month(year, month)).div_ceil(7)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weekdays() {
        assert_eq!(weekday(2026, 12, 14), 0); // Monday
        assert_eq!(weekday(2026, 12, 1), 1); // Tuesday
        assert_eq!(weekday(2024, 2, 29), 3); // Thursday
        assert_eq!(weekday(2027, 1, 1), 4); // Friday
    }

    #[test]
    fn month_grid() {
        let g = grid(2026, 12);
        assert_eq!(g[0], (30, false));
        assert_eq!(g[1], (1, true));
        assert_eq!(g[14], (14, true));
        assert_eq!(weeks(2026, 12), 5);
        assert_eq!(weeks(2021, 2), 4);
        assert_eq!(add_months(2026, 12, 1), (2027, 1));
        assert_eq!(add_months(2026, 1, -1), (2025, 12));
        assert_eq!(days_in_month(2028, 2), 29);
    }
}
