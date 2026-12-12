//! Date e numeri nel formato della lingua corrente.
//!
//! - italiano: `2 dic 2026 14:30`, numeri `1.234.567`
//! - inglese: `Dec 2, 2026 2:30 PM`, numeri `1,234,567`
//!
//! Gli istanti sono secondi Unix e si mostrano nell'ora locale del computer ([`Tr::format_date`],
//! [`Tr::format_date_time`]). Chi vuole un altro fuso li sposta e usa [`Tr::civil_date_time`].

use crate::{Lang, Tr};

const MONTHS_IT: [&str; 12] = [
    "gen", "feb", "mar", "apr", "mag", "giu", "lug", "ago", "set", "ott", "nov", "dic",
];
const MONTHS_EN: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

const MONTHS_LONG_IT: [&str; 12] = [
    "gennaio",
    "febbraio",
    "marzo",
    "aprile",
    "maggio",
    "giugno",
    "luglio",
    "agosto",
    "settembre",
    "ottobre",
    "novembre",
    "dicembre",
];
const MONTHS_LONG_EN: [&str; 12] = [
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

/// Anno, mese (1-12) e giorno (1-31) di un giorno contato dal 1° gennaio 1970.
pub fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let c = Civil::from_unix(days * 86_400);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    (c.year, c.month as u32, c.day as u32)
}

/// Giorno contato dal 1° gennaio 1970 di una data (mese 1-12). Algoritmo days_from_civil (Howard Hinnant).
pub fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let m = i64::from(month);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Secondi a est di UTC dell'ora locale nell'istante `secs` (ora legale compresa). jiff tiene in memoria il fuso
/// del sistema: costa poco anche chiamata per ogni riga visibile. 0 per istanti fuori dal suo intervallo.
fn local_offset(secs: i64) -> i64 {
    jiff::Timestamp::from_second(secs).map_or(0, |t| {
        i64::from(jiff::tz::TimeZone::system().to_offset(t).seconds())
    })
}

/// Giorno (contato dal 1° gennaio 1970) in cui cade l'istante `secs` nell'ora locale.
pub fn local_day(secs: i64) -> i64 {
    (secs + local_offset(secs)).div_euclid(86_400)
}

/// Istante Unix in cui comincia un giorno nell'ora locale.
pub fn local_day_start(day: i64) -> i64 {
    let (year, month, d) = civil_from_days(day);
    let start = || {
        let date = jiff::civil::Date::new(
            i16::try_from(year).ok()?,
            i8::try_from(month).ok()?,
            i8::try_from(d).ok()?,
        )
        .ok()?;
        let start = date.to_zoned_datetime(jiff::tz::TimeZone::system()).ok()?;
        Some(start.timestamp().as_second())
    };
    start().unwrap_or(day * 86_400)
}

/// Componenti di data e ora di un istante Unix, così com'è (senza applicare un fuso).
struct Civil {
    year: i64,
    /// 1-12
    month: usize,
    day: i64,
    hour: i64,
    minute: i64,
}

impl Civil {
    fn from_unix(secs: i64) -> Self {
        let days = secs.div_euclid(86_400);
        let rem = secs.rem_euclid(86_400);
        // Algoritmo civil_from_days (Howard Hinnant).
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = doy - (153 * mp + 2) / 5 + 1;
        let month = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = yoe + era * 400 + i64::from(month <= 2);
        Self {
            year,
            month: usize::try_from(month).unwrap_or(1),
            day,
            hour: rem / 3600,
            minute: rem % 3600 / 60,
        }
    }
}

impl Tr {
    /// Solo la data, nell'ora locale: `2 dic 2026` / `Dec 2, 2026`.
    pub fn format_date(self, secs: i64) -> String {
        self.civil_date(secs + local_offset(secs))
    }

    /// Data e ora locali: `2 dic 2026 14:30` / `Dec 2, 2026 2:30 PM`.
    pub fn format_date_time(self, secs: i64) -> String {
        self.civil_date_time(secs + local_offset(secs))
    }

    /// Come [`Self::format_date`], senza applicare un fuso.
    pub fn civil_date(self, secs: i64) -> String {
        let c = Civil::from_unix(secs);
        let m = c.month - 1;
        match self.lang() {
            Lang::It => format!("{} {} {}", c.day, MONTHS_IT[m], c.year),
            Lang::En => format!("{} {}, {}", MONTHS_EN[m], c.day, c.year),
        }
    }

    /// Come [`Self::format_date_time`], senza applicare un fuso.
    pub fn civil_date_time(self, secs: i64) -> String {
        let c = Civil::from_unix(secs);
        let date = self.civil_date(secs);
        match self.lang() {
            Lang::It => format!("{date} {:02}:{:02}", c.hour, c.minute),
            Lang::En => {
                let suffix = if c.hour < 12 { "AM" } else { "PM" };
                let h12 = match c.hour % 12 {
                    0 => 12,
                    h => h,
                };
                format!("{date} {h12}:{:02} {suffix}", c.minute)
            }
        }
    }

    /// Mese e anno per esteso: `dicembre 2026` / `December 2026`.
    pub fn month_year(self, year: i64, month: u32) -> String {
        let m = (month.clamp(1, 12) - 1) as usize;
        match self.lang() {
            Lang::It => format!("{} {year}", MONTHS_LONG_IT[m]),
            Lang::En => format!("{} {year}", MONTHS_LONG_EN[m]),
        }
    }

    /// Iniziali dei giorni della settimana, da lunedì.
    pub fn weekdays_short(self) -> [&'static str; 7] {
        match self.lang() {
            Lang::It => ["Lu", "Ma", "Me", "Gi", "Ve", "Sa", "Do"],
            Lang::En => ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"],
        }
    }

    /// Intero con il separatore delle migliaia: `355.825` / `355,825`.
    pub fn format_thousands(self, n: usize) -> String {
        let sep = self.pick('.', ',');
        let s = n.to_string();
        let mut out = String::with_capacity(s.len() + s.len() / 3);
        for (i, ch) in s.chars().enumerate() {
            if i > 0 && (s.len() - i).is_multiple_of(3) {
                out.push(sep);
            }
            out.push(ch);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use crate::{Lang, Tr};

    const IT: Tr = Tr(Lang::It);
    const EN: Tr = Tr(Lang::En);

    #[test]
    fn dates_in_italian() {
        assert_eq!(IT.civil_date_time(0), "1 gen 1970 00:00");
        assert_eq!(IT.civil_date_time(951_782_400), "29 feb 2000 00:00"); // anno bisestile secolare
        assert_eq!(IT.civil_date_time(1_709_164_799), "28 feb 2024 23:59");
        assert_eq!(IT.civil_date_time(1_798_761_599), "31 dic 2026 23:59");
        assert_eq!(IT.civil_date_time(-1), "31 dic 1969 23:59"); // commit con data prima del 1970
        assert_eq!(IT.civil_date(1_798_761_599), "31 dic 2026");
    }

    #[test]
    fn dates_in_english() {
        assert_eq!(EN.civil_date_time(0), "Jan 1, 1970 12:00 AM");
        assert_eq!(EN.civil_date_time(43_200), "Jan 1, 1970 12:00 PM");
        assert_eq!(EN.civil_date_time(1_709_164_799), "Feb 28, 2024 11:59 PM");
        assert_eq!(EN.civil_date_time(1_798_761_599), "Dec 31, 2026 11:59 PM");
        assert_eq!(EN.civil_date(1_798_761_599), "Dec 31, 2026");
    }

    #[test]
    fn thousands_separator() {
        assert_eq!(IT.format_thousands(0), "0");
        assert_eq!(IT.format_thousands(999), "999");
        assert_eq!(IT.format_thousands(355_825), "355.825");
        assert_eq!(EN.format_thousands(1_000_000), "1,000,000");
    }
}
