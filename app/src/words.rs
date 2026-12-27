//! Numbers and sizes the way people write them in each language.

pub use sweep_core::{Lang, Text};

const KIB: u64 = 1 << 10;
const MIB: u64 = 1 << 20;
const GIB: u64 = 1 << 30;
/// A space that never breaks a line.
const NB: char = '\u{a0}';

/// The language of the interface with everything that depends on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Words(pub Lang);

impl Words {
    pub fn t(self, ru: &'static str, en: &'static str) -> String {
        self.of(&Text::new(ru, en)).to_string()
    }

    pub fn of(self, text: &Text) -> &'static str {
        text.get(self.0)
    }

    /// `«Discord»`, `“Discord”`.
    pub fn quoted(self, what: &str) -> String {
        if self.0 == Lang::Ru { format!("«{what}»") } else { format!("“{what}”") }
    }

    /// `4,7 ГБ`, `612 МБ`.
    pub fn size(self, bytes: u64) -> String {
        let (unit, name) = match bytes {
            GIB.. => (GIB, self.t("ГБ", "GB")),
            MIB.. => (MIB, self.t("МБ", "MB")),
            KIB.. => (KIB, self.t("КБ", "KB")),
            _ => (1, self.t("Б", "B")),
        };
        let v = bytes as f64 / unit as f64;
        let digits = usize::from(unit == GIB && v < 99.95);
        format!("{}{NB}{name}", self.decimal(v, digits))
    }

    /// `C: и D:`
    pub fn list(self, items: &[String]) -> String {
        match items {
            [rest @ .., last] if !rest.is_empty() => format!("{} {} {last}", rest.join(", "), self.t("и", "and")),
            _ => items.concat(),
        }
    }

    /// `2,4`; whole numbers without a tail.
    pub fn decimal(self, v: f64, digits: usize) -> String {
        let s = format!("{v:.digits$}");
        let s = s.strip_suffix(".0").unwrap_or(&s);
        if self.0 == Lang::Ru { s.replace('.', ",") } else { s.to_string() }
    }

    /// `9 207` or `9,207`.
    pub fn number(self, n: u64) -> String {
        let digits = n.to_string();
        let mut out = String::new();
        for (i, c) in digits.chars().enumerate() {
            if i > 0 && (digits.len() - i).is_multiple_of(3) {
                out.push(if self.0 == Lang::Ru { NB } else { ',' });
            }
            out.push(c);
        }
        out
    }

    /// A number with its noun: one, few, many in Russian; the first and the last of `en` in English.
    pub fn count(self, n: usize, ru: [&str; 3], en: [&str; 2]) -> String {
        let word = match self.0 {
            Lang::En => en[usize::from(n != 1)],
            Lang::Ru => match (n % 10, n % 100) {
                (1, x) if x != 11 => ru[0],
                (2..=4, x) if !(12..=14).contains(&x) => ru[1],
                _ => ru[2],
            },
        };
        format!("{}{NB}{word}", self.number(n as u64))
    }
}

/// Text for a narrow place: long paths in it break after a backslash, and never after the letter of a drive.
pub fn narrow(text: &str) -> String {
    text.replace('\\', "\\\u{200b}").replace(":\\", ":\u{2060}\\")
}

/// A round amount of bytes for one cell, so that `parts` together take up at most `cells` cells.
pub fn cell_size(parts: &[u64], cells: usize) -> u64 {
    const STEPS: [u64; 21] = [10, 11, 12, 13, 14, 15, 16, 18, 20, 22, 25, 28, 30, 35, 40, 45, 50, 60, 70, 80, 90];
    let fits = |size: u64| parts.iter().map(|p| p.div_ceil(size)).sum::<u64>() <= cells as u64;
    let round = |unit: u64, tens: u64| STEPS.into_iter().map(move |s| s * tens * unit / 10);
    let sizes = [1, 10, 100]
        .into_iter()
        .flat_map(|t| round(KIB, t))
        .chain([1, 10, 100].into_iter().flat_map(|t| round(MIB, t)));
    sizes.chain((0..6).flat_map(|t| round(GIB, 10u64.pow(t)))).find(|s| fits(*s)).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_numbers() {
        let (ru, en) = (Words(Lang::Ru), Words(Lang::En));
        let nb = |s: &str| s.replace(' ', "\u{a0}");
        assert_eq!(ru.size(5_046_586_573), nb("4,7 ГБ"));
        assert_eq!(en.size(5_046_586_573), nb("4.7 GB"));
        assert_eq!((ru.size(612 * MIB), ru.size(2 * GIB), ru.size(0)), (nb("612 МБ"), nb("2 ГБ"), nb("0 Б")));
        assert_eq!(
            (ru.number(9207), en.number(1_234_567), ru.number(38)),
            (nb("9 207"), "1,234,567".into(), "38".into())
        );
        let programs = |n| ru.count(n, ["программа", "программы", "программ"], ["program", "programs"]);
        assert_eq!(
            [programs(1), programs(3), programs(11), programs(21), programs(25)].map(|s| s.replace('\u{a0}', " ")),
            ["1 программа", "3 программы", "11 программ", "21 программа", "25 программ"]
        );
        assert_eq!(en.count(1, [""; 3], ["file", "files"]), nb("1 file"));
    }

    #[test]
    fn a_cell_is_a_round_amount_and_the_field_is_well_filled() {
        assert_eq!(cell_size(&[0], 78), KIB);
        for total in [1, 5 * MIB, 300 * MIB, 7_800 * MIB, 40 * GIB, 900 * GIB] {
            let size = cell_size(&[total / 3, total - total / 3], 78);
            let used = (total / 3).div_ceil(size) + (total - total / 3).div_ceil(size);
            assert!(used <= 78 && (total < 100 * KIB || used >= 60), "{total}: {used} of {size}");
        }
    }
}
