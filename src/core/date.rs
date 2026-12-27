//! Date de prise de vue : lue dans le nom du fichier, sinon date du smartphone.

/// Jour calendaire ; `UNKNOWN` quand aucune date n'est disponible.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Day {
    pub year: u16,
    pub month: u8,
    pub day: u8,
}

/// Jours entre l'origine des dates OLE (30/12/1899) et l'époque Unix.
const OLE_TO_UNIX_DAYS: f64 = 25569.0;

impl Day {
    pub const UNKNOWN: Self = Self { year: 0, month: 0, day: 0 };

    pub fn new(year: u16, month: u8, day: u8) -> Option<Self> {
        let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        let last = match month {
            4 | 6 | 9 | 11 => 30,
            2 if leap => 29,
            2 => 28,
            1..=12 => 31,
            _ => return None,
        };
        ((1990..=2100).contains(&year) && (1..=last).contains(&day))
            .then_some(Self { year, month, day })
    }

    /// Reconnaît `IMG_20250131_…`, `20250131143000`, `Screenshot_2025-01-31-…`.
    pub fn from_name(name: &str) -> Option<Self> {
        let b = name.as_bytes();
        let num = |from: usize, len: usize| -> Option<u16> {
            let part = b.get(from..from + len)?;
            part.iter().all(u8::is_ascii_digit).then(|| {
                part.iter().fold(0, |n, c| n * 10 + u16::from(c - b'0'))
            })
        };
        let make = |i: usize, m: usize, d: usize| {
            Self::new(num(i, 4)?, num(m, 2)? as u8, num(d, 2)? as u8)
        };
        (0..b.len())
            .filter(|&i| b[i].is_ascii_digit() && (i == 0 || !b[i - 1].is_ascii_digit()))
            .find_map(|i| {
                let run = b[i..].iter().take_while(|c| c.is_ascii_digit()).count();
                match run {
                    8 | 14 | 17 => make(i, i + 4, i + 6),
                    4 => {
                        let sep = *b.get(i + 4)?;
                        let ends = b.get(i + 10).is_none_or(|c| !c.is_ascii_digit());
                        (matches!(sep, b'-' | b'_' | b'.') && b.get(i + 7) == Some(&sep) && ends)
                            .then(|| make(i, i + 5, i + 8))?
                    }
                    _ => None,
                }
            })
    }

    /// Date OLE (`VT_DATE`) telle que fournie par le smartphone, en heure locale.
    pub fn from_ole(date: f64) -> Option<Self> {
        if !date.is_finite() || !(0.0..100_000.0).contains(&date) {
            return None;
        }
        // Algorithme « civil from days » (calendrier grégorien proleptique).
        let z = (date.floor() - OLE_TO_UNIX_DAYS) as i64 + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = doy - (153 * mp + 2) / 5 + 1;
        let month = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = yoe + era * 400 + i64::from(month <= 2);
        Self::new(year as u16, month as u8, day as u8)
    }
}

/// Convertit une date OLE en heure locale vers un instant système.
pub fn ole_to_system_time(date: f64) -> Option<std::time::SystemTime> {
    use std::time::{Duration, SystemTime};
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::System::Time::{
        FileTimeToSystemTime, SystemTimeToFileTime, TzSpecificLocalTimeToSystemTime,
    };
    /// Secondes entre le 01/01/1601 (FILETIME) et l'époque Unix.
    const FILETIME_TO_UNIX: u64 = 11_644_473_600;

    Day::from_ole(date)?;
    let unix = ((date - OLE_TO_UNIX_DAYS) * 86_400.0).round();
    if unix < 0.0 {
        return None;
    }
    let ticks = (unix as u64 + FILETIME_TO_UNIX) * 10_000_000;
    let local_ft = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let (mut local, mut utc) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    let mut ft = FILETIME::default();
    unsafe {
        FileTimeToSystemTime(&local_ft, &mut local).ok()?;
        TzSpecificLocalTimeToSystemTime(None, &local, &mut utc).ok()?;
        SystemTimeToFileTime(&utc, &mut ft).ok()?;
    }
    let ticks = (u64::from(ft.dwHighDateTime) << 32) | u64::from(ft.dwLowDateTime);
    let secs = (ticks / 10_000_000).checked_sub(FILETIME_TO_UNIX)?;
    Some(SystemTime::UNIX_EPOCH + Duration::from_secs(secs))
}
