//! The log's timestamps: `<2026-12-19T09:13:10.065Z>` (UTC, millisecond resolution).

/// Days since 1970-01-01 for a proleptic Gregorian date.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Splits a log line into its UTC unix milliseconds and the text after the timestamp (leading space trimmed).
pub fn parse_timestamp(line: &str) -> Option<(i64, &str)> {
    let b = line.as_bytes();
    let shape = [(0, b'<'), (5, b'-'), (8, b'-'), (11, b'T'), (14, b':'), (17, b':'), (20, b'.'), (24, b'Z'), (25, b'>')];
    if b.len() < 26 || shape.iter().any(|&(i, c)| b[i] != c) {
        return None;
    }
    let num = |from: usize, to: usize| line.get(from..to)?.parse::<i64>().ok();
    let (year, month, day) = (num(1, 5)?, num(6, 8)?, num(9, 11)?);
    let (hour, minute, second, ms) = (num(12, 14)?, num(15, 17)?, num(18, 20)?, num(21, 24)?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let seconds = days_from_civil(year, month, day) * 86_400 + hour * 3_600 + minute * 60 + second;
    Some((seconds * 1_000 + ms, line[26..].trim_start()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_epoch_and_a_real_line() {
        assert_eq!(parse_timestamp("<1970-01-01T00:00:00.000Z> x"), Some((0, "x")));
        // 2026-12-19T09:13:10.065Z
        let (ms, rest) = parse_timestamp("<2026-12-19T09:13:10.065Z> [Notice] <A> b").unwrap();
        assert_eq!(ms, 1_797_671_590_065);
        assert_eq!(rest, "[Notice] <A> b");
    }

    #[test]
    fn rejects_other_lines() {
        assert_eq!(parse_timestamp("no timestamp"), None);
        assert_eq!(parse_timestamp("<2026-13-19T09:13:10.065Z> x"), None);
        assert_eq!(parse_timestamp("<2026-12-19T09:13:10.065Z"), None);
    }
}
