//! Traductions, embarquées dans l'exécutable.
//!
//! Ajouter une langue : créer `locales/xx.lang` puis compléter `LANGUAGES`.
//! `build.rs` refuse de compiler si une clé ou un paramètre `{…}` manque.

use std::collections::HashMap;
use windows::Win32::Globalization::{
    GetLocaleInfoEx, GetUserDefaultUILanguage, LOCALE_SDECIMAL, LOCALE_SMONTHNAME1,
};
use windows::core::HSTRING;

struct Language {
    code: &'static str,
    /// Paramètres régionaux Windows, pour les noms de mois et le séparateur décimal.
    locale: &'static str,
    /// Identifiant principal de langue Windows (LANGID & 0x3FF).
    primary: u16,
    text: &'static str,
}

macro_rules! language {
    ($code:literal, $locale:literal, $primary:literal) => {
        Language {
            code: $code,
            locale: $locale,
            primary: $primary,
            text: include_str!(concat!("../locales/", $code, ".lang")),
        }
    };
}

static LANGUAGES: [Language; 7] = [
    language!("en", "en-US", 0x09), // langue par défaut
    language!("fr", "fr-FR", 0x0C),
    language!("de", "de-DE", 0x07),
    language!("es", "es-ES", 0x0A),
    language!("it", "it-IT", 0x10),
    language!("uk", "uk-UA", 0x22),
    language!("pt", "pt-PT", 0x16),
];

pub struct Tr {
    texts: HashMap<&'static str, String>,
    months: [String; 12],
    decimal: String,
}

impl Tr {
    /// Langue demandée (`fr`, `fr-FR`…), sinon celle de Windows, sinon l'anglais.
    pub fn new(code: Option<&str>) -> Self {
        let wanted = code.and_then(|c| {
            let c = c.split(['-', '_']).next().unwrap_or(c);
            LANGUAGES.iter().find(|l| l.code.eq_ignore_ascii_case(c))
        });
        let language = wanted.unwrap_or_else(|| {
            let id = unsafe { GetUserDefaultUILanguage() } & 0x3FF;
            LANGUAGES.iter().find(|l| l.primary == id).unwrap_or(&LANGUAGES[0])
        });
        let texts = language
            .text
            .lines()
            .filter(|l| !l.starts_with('#'))
            .filter_map(|l| l.split_once('='))
            .map(|(k, v)| (k.trim(), v.trim().replace("\\n", "\n")))
            .collect();
        let info = |kind: u32| {
            let mut buf = [0u16; 80];
            let len = unsafe {
                GetLocaleInfoEx(&HSTRING::from(language.locale), kind, Some(&mut buf))
            };
            String::from_utf16_lossy(&buf[..(len.max(1) - 1) as usize])
        };
        let months = std::array::from_fn(|i| {
            let name = info(LOCALE_SMONTHNAME1 + i as u32);
            let mut chars = name.chars();
            chars.next().map_or(String::new(), |c| c.to_uppercase().chain(chars).collect())
        });
        Self { texts, months, decimal: info(LOCALE_SDECIMAL) }
    }

    /// `--lang xx` parmi les arguments du programme.
    pub fn from_args() -> Self {
        let args: Vec<String> = std::env::args().collect();
        let code = args.iter().position(|a| a == "--lang").and_then(|i| args.get(i + 1));
        Self::new(code.map(String::as_str))
    }

    pub fn get<'a>(&'a self, key: &'a str) -> &'a str {
        self.texts.get(key).map_or(key, String::as_str)
    }

    pub fn fmt(&self, key: &str, params: &[(&str, &str)]) -> String {
        params
            .iter()
            .fold(self.get(key).to_owned(), |s, (name, value)| s.replace(&format!("{{{name}}}"), value))
    }

    /// Nom du mois (1 à 12).
    pub fn month(&self, month: u8) -> &str {
        &self.months[usize::from(month) - 1]
    }

    /// Nombre avec espaces fines insécables entre les milliers.
    pub fn number(&self, n: u64) -> String {
        let digits = n.to_string();
        let mut out = String::new();
        for (i, c) in digits.chars().enumerate() {
            if i > 0 && (digits.len() - i) % 3 == 0 {
                out.push('\u{202F}');
            }
            out.push(c);
        }
        out
    }

    /// Taille dans l'unité la plus adaptée.
    pub fn size(&self, bytes: f64) -> String {
        let units: Vec<&str> = self.get("unit_sizes").split(',').collect();
        let (mut value, mut unit) = (bytes, 0);
        while value >= 1000.0 && unit + 1 < units.len() {
            value /= 1024.0;
            unit += 1;
        }
        let digits = usize::from(unit > 0 && value < 100.0);
        format!("{} {}", format!("{value:.digits$}").replace('.', &self.decimal), units[unit])
    }

    pub fn speed(&self, bytes_per_second: f64) -> String {
        self.fmt("unit_speed", &[("size", &self.size(bytes_per_second))])
    }
}
