//! English interface text doubles as the lookup key. The build compiles
//! the .po files into read-only tables. Switching languages only changes
//! which table we consult, so existing UI strings stay valid.

use std::{
    cell::Cell,
    fmt::{Display, Write},
    sync::atomic::{AtomicU8, Ordering},
};

use crate::clock::DateFormat;

struct Catalog {
    offsets: &'static [u32],
    text: &'static str,
}

impl Catalog {
    fn lookup(&self, context: &str, text: &str, form: usize) -> Option<&'static str> {
        static KEYS: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/keys.rs"));
        let i = KEYS.binary_search(&(context, text)).ok()?;
        let forms = &self.text[self.offsets[i] as usize..self.offsets[i + 1] as usize];
        forms.split('\0').nth(form).filter(|s| !s.is_empty())
    }
}

struct Locale {
    code: &'static str,
    name: &'static str,
    plural: Plural,
    dates: Option<DateFormat>,
    catalog: Option<Catalog>,
}

macro_rules! translated {
    ($code:literal, $region:literal, $name:literal, $plural:ident, $dates:ident) => {
        Locale {
            code: $code,
            name: $name,
            plural: Plural::$plural,
            dates: Some(DateFormat::$dates),
            catalog: Some(include!(concat!(
                env!("OUT_DIR"),
                "/",
                $code,
                "-",
                $region,
                ".rs"
            ))),
        }
    };
}

const fn english(catalog: Option<Catalog>, code: &'static str, name: &'static str) -> Locale {
    Locale {
        code,
        name,
        plural: Plural::OneOther,
        dates: None,
        catalog,
    }
}

// Settings order. Only the code is saved in the layout.
static LOCALES: &[Locale] = &[
    english(None, "en-US", "English (US)"),
    english(
        Some(include!(concat!(env!("OUT_DIR"), "/en-GB.rs"))),
        "en-GB",
        "English (UK)",
    ),
    translated!("id", "ID", "Bahasa Indonesia", Single, DayMonthYear),
    translated!("cs", "CZ", "Čeština", Czech, DayMonthYear),
    translated!("de", "DE", "Deutsch", OneOther, DayMonthYear),
    translated!("es", "ES", "Español", OneOther, DayMonthYear),
    translated!("fr", "FR", "Français", ZeroOneOther, DayMonthYear),
    translated!("it", "IT", "Italiano", OneOther, DayMonthYear),
    translated!("nl", "NL", "Nederlands", OneOther, DayMonthYear),
    translated!("pl", "PL", "Polski", Polish, DayMonthYear),
    translated!("pt", "BR", "Português (Brasil)", ZeroOneOther, DayMonthYear),
    translated!("vi", "VN", "Tiếng Việt", Single, DayMonthYear),
    translated!("tr", "TR", "Türkçe", OneOther, DayMonthYear),
    translated!("be", "BY", "Беларуская", Slavic, DayMonthYear),
    translated!("ru", "RU", "Русский", Slavic, DayMonthYear),
    translated!("uk", "UA", "Українська", Slavic, DayMonthYear),
    translated!("ar", "SA", "العربية", Arabic, DayMonthYear),
    translated!("fa", "IR", "فارسی", ZeroOneOther, YearMonthDay),
    translated!("ko", "KR", "한국어", Single, YearMonthDay),
    translated!("zh", "CN", "简体中文", Single, YearMonthDay),
    translated!("ja", "JP", "日本語", Single, YearMonthDay),
];

/// Indices follow the Plural-Forms header in each catalog.
enum Plural {
    Single,
    OneOther,
    ZeroOneOther,
    Czech,
    Arabic,
    Slavic,
    Polish,
}

impl Plural {
    fn index(&self, n: usize) -> usize {
        match self {
            Self::Single => 0,
            Self::OneOther => usize::from(n != 1),
            Self::ZeroOneOther => usize::from(n > 1),
            Self::Czech => match n {
                1 => 0,
                2..=4 => 1,
                _ => 2,
            },
            Self::Arabic => match n {
                0..=2 => n,
                _ => match n % 100 {
                    3..=10 => 3,
                    11..=99 => 4,
                    _ => 5,
                },
            },
            Self::Slavic if n % 10 == 1 && n % 100 != 11 => 0,
            Self::Polish if n == 1 => 0,
            Self::Slavic | Self::Polish
                if (2..=4).contains(&(n % 10)) && !(12..=14).contains(&(n % 100)) =>
            {
                1
            }
            Self::Slavic | Self::Polish => 2,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Language(u8);

impl Language {
    pub const ENGLISH: Language = Language(0);

    pub fn offered() -> impl ExactSizeIterator<Item = Language> {
        (0..LOCALES.len()).map(|i| Self(i as u8))
    }

    fn locale(self) -> &'static Locale {
        &LOCALES[self.index()]
    }

    pub fn index(self) -> usize {
        usize::from(self.0)
    }

    pub fn code(self) -> &'static str {
        self.locale().code
    }

    pub fn name(self) -> &'static str {
        self.locale().name
    }

    pub(crate) fn date_order(self) -> Option<DateFormat> {
        self.locale().dates
    }

    pub fn from_code(code: &str) -> Option<Language> {
        Self::offered().find(|l| l.code().eq_ignore_ascii_case(code))
    }

    fn from_tag(tag: &str) -> Option<Language> {
        let tag = tag.split(['.', '@']).next()?.replace('_', "-");
        let mut parts = tag.split('-');
        let language = parts.next()?;
        if language.eq_ignore_ascii_case("en") {
            let british = parts.any(|part| {
                ["GB", "AU", "NZ", "IE", "ZA", "IN"]
                    .iter()
                    .any(|code| part.eq_ignore_ascii_case(code))
            });
            return Self::from_code(if british { "en-GB" } else { "en-US" });
        }
        Self::from_code(&tag).or_else(|| Self::from_code(language))
    }

    pub fn system() -> Language {
        // The simulated system stays English when a test changes the UI language.
        if PINNED.get().is_some() {
            return Self::ENGLISH;
        }
        sys_locale::get_locale()
            .and_then(|tag| Self::from_tag(&tag))
            .unwrap_or(Self::ENGLISH)
    }

    fn lookup(self, context: &str, text: &str, form: usize) -> Option<&'static str> {
        self.locale().catalog.as_ref()?.lookup(context, text, form)
    }
}

static CURRENT: AtomicU8 = AtomicU8::new(0);

thread_local! {
    static PINNED: Cell<Option<Language>> = const { Cell::new(None) };
}

/// Isolate the language of a window test from other tests in this process.
pub fn pin_language(language: Option<Language>) {
    PINNED.set(language);
}

pub fn set_language(language: Language) {
    if PINNED.get().is_some() {
        PINNED.set(Some(language));
    } else {
        CURRENT.store(language.0, Ordering::Relaxed);
    }
}

pub fn language() -> Language {
    PINNED
        .get()
        .unwrap_or_else(|| Language(CURRENT.load(Ordering::Relaxed)))
}

/// Mark a constant for extraction: `const NAMES: [&str; 2] = [later("Day"), later("Month")]`.
pub const fn later(text: &'static str) -> &'static str {
    text
}

/// `text` in the current language; in English when it has no translation.
pub fn tr(text: &'static str) -> &'static str {
    tr_in(language(), text)
}

/// `text` in `language`.
pub fn tr_in(language: Language, text: &'static str) -> &'static str {
    language.lookup("", text, 0).unwrap_or(text)
}

/// `text` as `context` tells it apart from the same words elsewhere, in the
/// current language.
pub fn tr_ctx(context: &'static str, text: &'static str) -> &'static str {
    tr_ctx_in(language(), context, text)
}

pub fn tr_ctx_in(language: Language, context: &'static str, text: &'static str) -> &'static str {
    language.lookup(context, text, 0).unwrap_or(text)
}

/// `text` with its `{}` filled in order, and `{0}`, `{1}` by place, from
/// `values`; so a language can put them in the order its sentence needs.
pub fn fill(text: &str, values: &[&dyn Display]) -> String {
    let mut next = values.iter().copied();
    render(text, |field| {
        if field.is_empty() {
            next.next()
        } else {
            values.get(field.parse::<usize>().ok()?).copied()
        }
    })
}

pub(crate) fn named(text: &str, values: &[(&str, &dyn Display)]) -> String {
    render(text, |field| {
        values
            .iter()
            .find(|(key, _)| *key == field)
            .map(|(_, value)| *value)
    })
}

/// Write values directly into one buffer. Never interpret braces in a value.
fn render<'a>(mut text: &str, mut value: impl FnMut(&str) -> Option<&'a dyn Display>) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    while let Some((before, after)) = text.split_once('{') {
        let Some((field, rest)) = after.split_once('}') else {
            break;
        };
        out.push_str(before);
        match value(field) {
            Some(value) => write!(out, "{value}").unwrap(),
            None => write!(out, "{{{field}}}").unwrap(),
        }
        text = rest;
    }
    out.push_str(text);
    out
}

/// A counted text, `one` for 1 and `other` for the rest in English, in the
/// form the current language gives `n`, with `{n}` replaced by the count.
pub fn trn(one: &'static str, other: &'static str, n: usize) -> String {
    trn_in(language(), one, other, n)
}

pub fn trn_in(language: Language, one: &'static str, other: &'static str, n: usize) -> String {
    let index = language.locale().plural.index(n);
    let english = if n == 1 { one } else { other };
    let form = language.lookup("", one, index).unwrap_or(english);
    named(form, &[("n", &n)])
}

#[cfg(test)]
#[path = "../build/po.rs"]
mod po;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fill_puts_values_in_by_order_or_place() {
        assert_eq!(fill("Kick {}", &[&"Sam"]), "Kick Sam");
        assert_eq!(fill("{} of {}", &[&2, &5]), "2 of 5");
        assert_eq!(fill("{1} von {0}", &[&5, &2]), "2 von 5");
        assert_eq!(fill("{name} stays", &[&1]), "{name} stays");
        assert_eq!(fill("open {", &[&1]), "open {");
        assert_eq!(
            named("{name}: {count}", &[("name", &"{count}"), ("count", &4)]),
            "{count}: 4"
        );
    }

    fn german() -> Language {
        Language::from_code("de").unwrap()
    }

    #[test]
    fn language_choices_round_trip_by_code() {
        for language in Language::offered() {
            assert_eq!(Language::from_code(language.code()), Some(language));
        }
        assert_eq!(Language::ENGLISH.code(), "en-US");
        assert_eq!(german().name(), "Deutsch");
        assert_eq!(Language::from_tag("en_US.UTF-8"), Some(Language::ENGLISH));
        assert_eq!(Language::from_tag("en-AU").unwrap().code(), "en-GB");
        assert_eq!(Language::from_tag("de_AT"), Some(german()));
        for (tag, code) in [
            ("pt_BR.UTF-8", "pt"),
            ("zh-Hans-CN", "zh"),
            ("es-419", "es"),
            ("ar_EG", "ar"),
        ] {
            assert_eq!(Language::from_tag(tag).unwrap().code(), code);
        }
        assert_eq!(Language::from_tag("xx"), None);
    }

    #[test]
    fn compiled_catalog_distinguishes_context_and_number() {
        let de = german();
        assert_eq!(tr_in(de, "Next"), "Weiter");
        assert_eq!(tr_ctx_in(de, "month", "May"), "Mai");
        assert_eq!(tr_ctx_in(de, "unknown", "May"), "May");
        assert_eq!(
            trn_in(de, "{n} other", "{n} others", 2),
            "2 weitere Personen"
        );
    }

    #[test]
    fn plural_forms_count_as_each_language_does() {
        assert_eq!(Plural::Single.index(17), 0);
        assert_eq!(Plural::OneOther.index(0), 1);
        assert_eq!(Plural::ZeroOneOther.index(0), 0);
        assert_eq!(
            [0, 1, 2, 4, 5, 21].map(|n| Plural::Czech.index(n)),
            [2, 0, 1, 1, 2, 2]
        );
        assert_eq!(
            [0, 1, 2, 3, 10, 11, 99, 100, 101, 102, 103].map(|n| Plural::Arabic.index(n)),
            [0, 1, 2, 3, 3, 4, 4, 5, 5, 5, 3]
        );
        let counts = [1, 2, 5, 11, 12, 21, 22, 25];
        assert_eq!(
            counts.map(|n| Plural::Slavic.index(n)),
            [0, 1, 2, 2, 2, 0, 1, 2]
        );
        assert_eq!(
            counts.map(|n| Plural::Polish.index(n)),
            [0, 1, 2, 2, 2, 2, 1, 2]
        );
    }

    #[test]
    fn compiled_plural_forms_follow_the_locale() {
        let days = |code, n| trn_in(Language::from_code(code).unwrap(), "{n} day", "{n} days", n);
        assert_eq!(days("ja", 7), "7 日");
        assert_eq!(days("cs", 3), "3 dny");
        assert_eq!(days("cs", 5), "5 dní");
        assert_eq!(days("ar", 2), "يومان");
        assert_eq!(days("ar", 5), "5 أيام");
        assert_eq!(days("ar", 11), "11 يومًا");
        assert_eq!(days("ar", 100), "100 يوم");
    }

    #[test]
    fn a_po_file_gives_texts_forms_and_contexts() {
        let po = r#"
msgid ""
msgstr ""
"Plural-Forms: nplurals=2; plural=(n != 1);\n"

#: src/x.rs:1
msgid "Hello"
msgstr "Hallo"

msgctxt "month"
msgid "May"
msgstr "Mai"

#, fuzzy
msgid "Fuzzy"
msgstr "Unsicher"

msgid "Untranslated"
msgstr ""

msgid "{n} file"
msgid_plural "{n} files"
msgstr[0] "{n} Datei"
msgstr[1] "{n} Dateien"

msgid "Two "
"lines \"quoted\"\n"
msgstr "Zwei "
"Zeilen"
"#;
        let entries = super::po::parse(po);
        let key = |id: &str| (String::new(), id.to_owned());
        assert_eq!(entries[&key("Hello")], ["Hallo"]);
        assert_eq!(entries[&("month".into(), "May".into())], ["Mai"]);
        assert!(!entries.contains_key(&key("Fuzzy")));
        assert!(!entries.contains_key(&key("Untranslated")));
        assert_eq!(entries[&key("{n} file")], ["{n} Datei", "{n} Dateien"]);
        assert_eq!(entries[&key("Two lines \"quoted\"\n")], ["Zwei Zeilen"]);
        assert_eq!(entries.len(), 4);
    }

    #[test]
    fn regional_catalogs_use_the_system_language_and_fallback() {
        let uk = Language::from_tag("en_GB.UTF-8").unwrap();
        assert_eq!(tr_in(uk, "Banner color"), "Banner colour");
        assert_eq!(tr_in(uk, "Activity"), "Activity");
        assert_eq!(tr_in(Language::ENGLISH, "Banner color"), "Banner color");
        assert_eq!(
            tr_in(Language::from_tag("ko-KR").unwrap(), "Settings"),
            "설정"
        );
        assert_eq!(
            tr_in(Language::from_tag("be-BY").unwrap(), "Settings"),
            "Налады"
        );
    }

    #[test]
    fn belarusian_and_korean_day_counts() {
        let be = Language::from_code("be").unwrap();
        let ko = Language::from_code("ko").unwrap();
        for (n, expected) in [
            (1, "1 дзень"),
            (2, "2 дні"),
            (11, "11 дзён"),
            (21, "21 дзень"),
        ] {
            assert_eq!(trn_in(be, "{n} day", "{n} days", n), expected);
            assert_eq!(trn_in(ko, "{n} day", "{n} days", n), format!("{n}일"));
        }
    }

    #[test]
    fn untranslated_texts_read_in_english() {
        assert_eq!(
            tr_in(german(), "No such text anywhere"),
            "No such text anywhere"
        );
        assert_eq!(tr_in(Language::ENGLISH, "Activity"), "Activity");
        assert_eq!(
            trn_in(
                Language::ENGLISH,
                "{n} mutual friend",
                "{n} mutual friends",
                1
            ),
            "1 mutual friend"
        );
        assert_eq!(
            trn_in(
                Language::ENGLISH,
                "{n} mutual friend",
                "{n} mutual friends",
                5
            ),
            "5 mutual friends"
        );
    }

    #[test]
    fn a_pinned_language_stays_on_its_thread() {
        let german = german();
        std::thread::spawn(move || {
            pin_language(Some(german));
            assert_eq!(language(), german);
            set_language(Language::ENGLISH);
            assert_eq!(language(), Language::ENGLISH);
            set_language(german);
            assert_eq!(tr("Activity"), tr_in(german, "Activity"));
        })
        .join()
        .unwrap();
        assert_eq!(language(), Language::ENGLISH, "the process's is unchanged");
    }

    #[test]
    fn names_and_counts_fill_in() {
        // The process-wide language is left alone, since other tests read it.
        assert_eq!(fill(tr("Message @{}"), &[&"sam"]), "Message @sam");
        assert_eq!(fill(tr("Message #{}"), &[&"dev"]), "Message #dev");
        assert_eq!(fill(tr("{0} and {1}"), &[&"a", &"b"]), "a and b");
    }
}
