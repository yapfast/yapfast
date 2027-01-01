//! The fonts the window draws with, in a font system of the client's own.
//!
//! iced's default font system loads every font on the system (9,474 faces
//! on the machine it was measured on) and copies the fonts given through its
//! API. [`install`] replaces it with one that holds DM Sans and Twemoji from
//! the binary's own bytes and the system's monospace face for code. The
//! display name fonts join it the first time a name needs one
//! ([`name_font`]), a script DM Sans lacks loads the system's font for it
//! the first time the shaper meets it, and a character DM Sans, Twemoji and
//! its script's font lack (𝔟, ⓒ, ⠃: often the Common script's, which no
//! script asks for) loads the system's font for that character the first
//! time the shaper can't draw it ([`load_wanted`]). fontdb maps system font
//! files rather than reading them, so nothing is copied. On macOS the
//! database indexes the fonts shipped with the OS directly, leaving out faces
//! whose outlines the renderer can't draw.

use std::{
    borrow::Cow,
    collections::{HashMap, HashSet, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    sync::{Arc, Mutex},
};

use iced::{
    Font,
    advanced::graphics::text::{cosmic_text, font_system},
    font::{Family, Stretch, Style, Weight},
    futures::{Stream, StreamExt, channel::mpsc},
};

/// The family the window draws its text in: DM Sans, or while the person's
/// own font files are loaded ([`crate::custom_font`]), their faces under
/// the same name.
pub const FAMILY: &str = "DM Sans";

pub const REGULAR: Font = Font::with_name(FAMILY);
pub const MEDIUM: Font = Font {
    weight: Weight::Medium,
    ..REGULAR
};
pub const SEMIBOLD: Font = Font {
    weight: Weight::Semibold,
    ..REGULAR
};
pub const BOLD: Font = Font {
    weight: Weight::Bold,
    ..REGULAR
};
pub const ITALIC: Font = Font {
    style: Style::Italic,
    ..REGULAR
};

/// The family name of the Twemoji font `crates/yapfast-iced/build.rs` makes.
pub const TWEMOJI: &str = "Yapfast Twemoji";

const DM_SANS: &[u8] = include_bytes!("../../../assets/fonts/dm-sans/DMSans[opsz,wght].ttf");
/// Its italic, for Markdown's emphasis.
const DM_SANS_ITALIC: &[u8] =
    include_bytes!("../../../assets/fonts/dm-sans/DMSans-Italic[opsz,wght].ttf");

/// The theme's body face that text asking for DM Sans takes, and the one
/// it takes now: none while the person's own font files are loaded.
struct Alias {
    theme: Option<&'static str>,
    shown: Option<&'static str>,
}

static ALIAS: Mutex<Alias> = Mutex::new(Alias {
    theme: None,
    shown: None,
});

/// Makes `family` (a theme's body face, loaded) the face of all text that
/// asks for the app's own DM Sans, as Slint's `default-font-family`
/// follows a theme's body face; `None` gives DM Sans back. The person's own
/// font files ([`crate::custom_font`]) stand in for both while they're
/// loaded. Text already shown is shaped again in the new face.
pub fn set_default_family(family: Option<&'static str>) {
    update_alias(Some(family.filter(|family| *family != FAMILY)));
}

/// Has text asking for DM Sans take the person's own font files, or the
/// theme's body face again, after they changed.
pub(crate) fn own_font_changed() {
    update_alias(None);
}

/// Sets the theme's body face to `theme`, when given, and the alias to it
/// unless the person's own font files are loaded.
fn update_alias(theme: Option<Option<&'static str>>) {
    // Held while the alias is set, so the two never fall out of step.
    let mut alias = ALIAS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(theme) = theme {
        alias.theme = theme;
    }
    let shown = alias.theme.filter(|_| !crate::custom_font::in_use());
    if alias.shown == shown {
        return;
    }
    alias.shown = shown;
    cosmic_text::set_family_alias(shown.map(|family| (FAMILY, family)));
    let mut fonts = font_system().write().expect("font system");
    // The fallback's matches are cached by what text asks for, which
    // doesn't change.
    let _ = fonts.raw().db_mut();
    // Text shaped already is shaped again only when the version moves, as
    // in `load_wanted`.
    fonts.load_font(Cow::Owned(vec![0]));
}

/// Makes the window's font system: DM Sans and its italic, `twemoji` (the
/// font `crates/yapfast-iced/build.rs` packs, or nothing), and the system's
/// monospace face for code, with DM Sans then Twemoji as the fallback list,
/// so a display name font's missing space comes from DM Sans and ❤ from
/// Twemoji. What those two lack takes the system's font for the character
/// ([`load_wanted`]).
pub fn install(twemoji: &'static [u8]) {
    // `install` replaces the entire font database. Forget the theme-font
    // registry with it so a later load cannot mistake a face from the old
    // database for one still available to the shaper.
    *theme_fonts()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = ThemeFonts::default();
    let mut db = cosmic_text::fontdb::Database::new();
    db.load_font_source(cosmic_text::fontdb::Source::Binary(Arc::new(DM_SANS)));
    db.load_font_source(cosmic_text::fontdb::Source::Binary(Arc::new(
        DM_SANS_ITALIC,
    )));
    if !twemoji.is_empty() {
        db.load_font_source(cosmic_text::fontdb::Source::Binary(Arc::new(twemoji)));
    }
    #[cfg(target_os = "macos")]
    {
        db.load_fonts_dir("/System/Library/Fonts");
        // Drop every system face without a drawable outline table, so
        // fallback moves on to a font that draws. On macOS 27.3 this removes
        // only `Supplemental/NISC18030.ttf`, a bitmap-only (`bdat`) face
        // that has 忍 but would draw it blank.
        let undrawable: Vec<_> = db
            .faces()
            .filter(|face| file_of(&face.source).is_some())
            .filter(|face| !db.with_face_data(face.id, drawable).unwrap_or(false))
            .map(|face| face.id)
            .collect();
        for id in undrawable {
            db.remove_face(id);
        }
        db.set_monospace_family("Menlo");
    }
    #[cfg(not(target_os = "macos"))]
    {
        let found = monospace_file();
        if let Some(path) = &found
            && let Err(error) = db.load_font_file(path)
        {
            tracing::warn!(%error, path, "could not load the monospace font");
        }
        let mono = db
            .faces()
            .find(|face| face.monospaced)
            .map(|face| face.families[0].0.clone());
        tracing::info!(?found, ?mono, faces = db.len(), "fonts");
        if let Some(mono) = mono {
            db.set_monospace_family(mono);
        }
    }
    db.set_sans_serif_family(FAMILY);
    let locale = if cfg!(target_os = "macos") {
        sys_locale::get_locale().unwrap_or_else(|| "en-US".into())
    } else {
        "en-US".into()
    };
    #[cfg(windows)]
    preload_arabic(&mut db);
    let mut system = font_system().write().expect("font system");
    let fallback: &[&str] = if cfg!(target_os = "macos") {
        &[
            FAMILY,
            TWEMOJI,
            "Helvetica",
            "Arial",
            "Apple Symbols",
            "Hiragino Sans",
            "Hiragino Sans GB",
            "Apple SD Gothic Neo",
            "Heiti SC",
            "Heiti TC",
            "Arial Unicode MS",
        ]
    } else {
        &[FAMILY, TWEMOJI]
    };
    *system.raw() = cosmic_text::FontSystem::new_with_locale_and_db_and_fallback(
        locale,
        db,
        Fallback(fallback),
    );
}

#[cfg(windows)]
fn preload_arabic(db: &mut cosmic_text::fontdb::Database) {
    use cosmic_text::fontdb::{Language, Stretch, Style};
    let Some(windir) = std::env::var_os("WINDIR") else {
        return;
    };
    let fonts_dir = std::path::Path::new(&windir).join("Fonts");
    let alias_ar = *alias("ar");
    // Preload regular, semibold, and bold Windows Arabic faces so Arabic text
    // and bold headings shape crisply from the first frame while keeping the
    // UI locale in en-US.
    for file in [
        "segoeui.ttf",
        "seguisb.ttf",
        "segoeuib.ttf",
        "tahoma.ttf",
        "tahomabd.ttf",
        "arial.ttf",
        "arialbd.ttf",
    ] {
        let path = fonts_dir.join(file);
        if !path.exists() {
            continue;
        }
        if let Err(error) = db.load_font_file(&path) {
            tracing::warn!(%error, file, "could not preload Arabic font");
            continue;
        }
        let ids: Vec<_> = db
            .faces()
            .filter(|face| file_of(&face.source) == Some(path.as_path()))
            .map(|face| face.id)
            .collect();
        for id in ids {
            let Some(mut face) = db.face(id).cloned() else {
                continue;
            };
            face.families = vec![(alias_ar.to_owned(), Language::English_UnitedStates)];
            for style in [Style::Normal, Style::Italic] {
                let exists = db.faces().any(|known| {
                    file_of(&known.source) == Some(path.as_path())
                        && known.families == face.families
                        && known.style == style
                        && known.stretch == Stretch::Normal
                });
                if !exists {
                    db.push_face_info(cosmic_text::fontdb::FaceInfo {
                        style,
                        stretch: Stretch::Normal,
                        ..face.clone()
                    });
                }
            }
        }
    }
}

/// The system's monospace face, as fontconfig ranks them.
#[cfg(not(any(windows, target_os = "macos")))]
fn monospace_file() -> Option<String> {
    fc_match(&["-f", "%{file}", "monospace"]).filter(|path| !path.is_empty())
}

/// What `fc-match` prints for `args`, if it ran. A copy that can't run
/// (missing, or exiting on a library it can't link) is reported once and
/// not started again, so a system without it spends nothing on each
/// script and character.
#[cfg(not(windows))]
fn fc_match(args: &[&str]) -> Option<String> {
    use std::sync::atomic::{AtomicBool, Ordering};
    static BROKEN: AtomicBool = AtomicBool::new(false);
    if BROKEN.load(Ordering::Relaxed) {
        return None;
    }
    let failure = match fc_match_command(args).output() {
        Ok(output) if output.status.success() => return String::from_utf8(output.stdout).ok(),
        Ok(output) => format!(
            "{}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ),
        Err(error) => error.to_string(),
    };
    if !BROKEN.swap(true, Ordering::Relaxed) {
        tracing::warn!(
            failure,
            "fc-match did not run; text in scripts DM Sans lacks shows as boxes"
        );
    }
    None
}

/// `fc-match` without `LD_LIBRARY_PATH`: the libraries Yapfast was started
/// to find, as from its development shell or the Nix package's wrapper, are
/// other versions than the system's `fc-match` was built for, and it exits
/// at once on them ("undefined symbol: FcConfigSetWarningFlags").
#[cfg(not(windows))]
fn fc_match_command(args: &[&str]) -> std::process::Command {
    let mut command = std::process::Command::new("fc-match");
    command
        .args(args)
        .env_remove("LD_LIBRARY_PATH")
        .stdin(std::process::Stdio::null());
    command
}

/// Windows has no fontconfig: Consolas, which it ships.
#[cfg(windows)]
fn monospace_file() -> Option<String> {
    std::env::var("WINDIR")
        .ok()
        .map(|windows| format!("{windows}\\Fonts\\consola.ttf"))
        .filter(|path| std::path::Path::new(path).exists())
}

/// The fallback list, and the scripts the shaper asks about.
struct Fallback(&'static [&'static str]);

impl cosmic_text::Fallback for Fallback {
    fn common_fallback(&self) -> &[&'static str] {
        self.0
    }

    fn forbidden_fallback(&self) -> &[&'static str] {
        if cfg!(target_os = "macos") {
            return cosmic_text::PlatformFallback.forbidden_fallback();
        }
        &[]
    }

    /// cosmic-text asks once per script it meets. A script DM Sans may lack
    /// is queued for [`load_wanted`], which loads the system's font for it
    /// outside the shaper's lock. The answer names the alias that font's
    /// face will have, so the script's text takes it ahead of any font
    /// chosen for single characters.
    fn script_fallback(&self, script: unicode_script::Script, locale: &str) -> &[&'static str] {
        if cfg!(target_os = "macos") {
            use unicode_script::Script;
            // macOS's own script fallbacks (cosmic-text's `PlatformFallback`)
            // name PingFang, which isn't loaded: PingFangUI lives in a
            // private framework, not `/System/Library/Fonts`. Han, kana and
            // hangul are pointed at Hiragino, Apple SD Gothic Neo, Heiti and
            // Arial Unicode instead.
            return match script {
                Script::Han => match han_language(locale) {
                    "ja" => &[
                        "Hiragino Sans",
                        "Hiragino Sans GB",
                        "Heiti SC",
                        "Arial Unicode MS",
                    ],
                    "ko" => &[
                        "Apple SD Gothic Neo",
                        "Hiragino Sans GB",
                        "Heiti SC",
                        "Arial Unicode MS",
                    ],
                    "zh-tw" => &[
                        "Heiti TC",
                        "Hiragino Sans GB",
                        "Heiti SC",
                        "Arial Unicode MS",
                    ],
                    _ => &["Hiragino Sans GB", "Heiti SC", "Arial Unicode MS"],
                },
                Script::Hiragana | Script::Katakana => &[
                    "Hiragino Sans",
                    "Hiragino Sans GB",
                    "Heiti SC",
                    "Arial Unicode MS",
                ],
                Script::Hangul => &[
                    "Apple SD Gothic Neo",
                    "Hiragino Sans",
                    "Hiragino Sans GB",
                    "Arial Unicode MS",
                ],
                // `PlatformFallback` names Ayuthaya. Thonburi is the font
                // macOS itself falls back to for Thai, as Discord gets.
                Script::Thai => &["Thonburi"],
                _ => cosmic_text::PlatformFallback.script_fallback(script, locale),
            };
        }
        let Some(language) = script_language(script) else {
            return &[];
        };
        WANTED.lock().expect("wanted scripts").push(script);
        wake();
        std::slice::from_ref(alias(language))
    }

    /// cosmic-text (patch 1 in `vendor/cosmic-text`) hands over each
    /// cluster DM Sans, Twemoji and the script's font lack, every time it
    /// shapes one, and tries the families named here next.
    fn missing(&self, cluster: &str, families: &mut Vec<&'static str>) {
        if !cfg!(target_os = "macos") && ask(cluster, families) {
            wake();
        }
    }

    /// Twemoji draws an emoji ahead of DM Sans and the script's font
    /// (`vendor/cosmic-text` patch 5), which may have its character as
    /// text: DM Sans has ©, ®, ™, ↔, ↕ and a keycap's digit, `#` and `*`.
    fn emoji_fallback(&self) -> &[&'static str] {
        &[TWEMOJI]
    }

    fn is_emoji(&self, cluster: &str) -> bool {
        is_emoji(cluster)
    }
}

/// Whether `cluster` asks to be drawn as an emoji, as Unicode's emoji
/// presentation has it: a character that is one by default (⚽, 🌸), any
/// asked to be one with variation selector 16 (☀️, ©️), a keycap (1️⃣), a
/// flag or a skin tone. A character that is text by default stays text on
/// its own (©, ↔, ☀), as does any with the text selector.
fn is_emoji(cluster: &str) -> bool {
    let Some(first) = cluster.chars().next() else {
        return false;
    };
    if first.is_ascii() {
        return matches!(first, '0'..='9' | '#' | '*') && cluster.contains('\u{20e3}');
    }
    !cluster.contains('\u{fe0e}')
        && (cluster.contains('\u{fe0f}')
            || emoji_by_default(first)
            || cluster
                .chars()
                .any(|c| ('\u{1f3fb}'..='\u{1f3ff}').contains(&c)))
}

/// Whether `c` is an emoji without a selector (Unicode's Emoji_Presentation):
/// a few dozen below U+FFFF, and the pictographs from U+1F300 on.
fn emoji_by_default(c: char) -> bool {
    matches!(u32::from(c),
        0x231a..=0x231b | 0x23e9..=0x23ec | 0x23f0 | 0x23f3 | 0x25fd..=0x25fe
        | 0x2614..=0x2615 | 0x2648..=0x2653 | 0x267f | 0x2693 | 0x26a1
        | 0x26aa..=0x26ab | 0x26bd..=0x26be | 0x26c4..=0x26c5 | 0x26ce | 0x26d4
        | 0x26ea | 0x26f2..=0x26f3 | 0x26f5 | 0x26fa | 0x26fd | 0x2705
        | 0x270a..=0x270b | 0x2728 | 0x274c | 0x274e | 0x2753..=0x2755 | 0x2757
        | 0x2795..=0x2797 | 0x27b0 | 0x27bf | 0x2b1b..=0x2b1c | 0x2b50 | 0x2b55
        | 0x1f004 | 0x1f0cf | 0x1f18e | 0x1f191..=0x1f19a | 0x1f1e6..=0x1f1ff
        | 0x1f201 | 0x1f21a | 0x1f22f | 0x1f232..=0x1f236 | 0x1f238..=0x1f23a
        | 0x1f250..=0x1f251 | 0x1f300..=0x1faff)
}

/// Has the window call [`load_wanted`].
fn wake() {
    if let Some(wake) = &*WAKE.lock().expect("font wake") {
        let _ = wake.unbounded_send(());
    }
}

/// Each character a cluster was missing, sorted, with the family of the
/// face chosen for it, or none while it's being looked up or when no font
/// has it: each character is looked up once.
static CHOSEN: Mutex<Vec<(char, Option<&'static str>)>> = Mutex::new(Vec::new());

/// Adds the families chosen for `cluster`'s characters to `families`, and
/// queues it for [`load_wanted`] if it has a character not asked about
/// before. ASCII is DM Sans's, and the characters shapers draw nothing for
/// don't count.
fn ask(cluster: &str, families: &mut Vec<&'static str>) -> bool {
    let mut chosen = CHOSEN.lock().expect("chosen fonts");
    let mut new = false;
    for c in cluster.chars().filter(|&c| needs_glyph(c)) {
        match chosen.binary_search_by_key(&c, |&(known, _)| known) {
            Ok(at) => {
                if let Some(family) = chosen[at].1
                    && !families.contains(&family)
                {
                    families.push(family);
                }
            }
            Err(at) => {
                chosen.insert(at, (c, None));
                new = true;
            }
        }
    }
    if new {
        MISSING
            .lock()
            .expect("missing clusters")
            .push(cluster.into());
    }
    new
}

/// Whether a character needs a glyph of its own: not ASCII, which DM Sans
/// has, and not one of the default-ignorable characters (variation
/// selectors, joiners, tags), which a shaper hides when a font lacks them.
fn needs_glyph(c: char) -> bool {
    !c.is_ascii()
        && !matches!(c,
            '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}'..='\u{1160}' | '\u{17b4}'..='\u{17b5}'
            | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}'
            | '\u{ffa0}' | '\u{fff0}'..='\u{fff8}' | '\u{1bca0}'..='\u{1bca3}'
            | '\u{1d173}'..='\u{1d17a}' | '\u{e0000}'..='\u{e0fff}')
}

/// Clusters with characters not asked about before, waiting for a font.
static MISSING: Mutex<Vec<Box<str>>> = Mutex::new(Vec::new());

/// The family name a language's fallback face is known by too; one leaked
/// string per language, at most the few dozen [`script_language`] names.
fn alias(language: &'static str) -> &'static &'static str {
    static ALIASES: Mutex<Vec<(&'static str, &'static &'static str)>> = Mutex::new(Vec::new());
    let mut aliases = ALIASES.lock().expect("aliases");
    if let Some((_, alias)) = aliases.iter().find(|(known, _)| *known == language) {
        return alias;
    }
    let name: &'static str = Box::leak(format!("Yapfast fallback {language}").into_boxed_str());
    let alias: &'static &'static str = Box::leak(Box::new(name));
    aliases.push((language, alias));
    alias
}

/// Scripts the shaper met that want a fallback font, and the wake that has
/// the window load them.
static WANTED: Mutex<Vec<unicode_script::Script>> = Mutex::new(Vec::new());
static WAKE: Mutex<Option<mpsc::UnboundedSender<()>>> = Mutex::new(None);

/// One item each time fonts the shaper wanted are in, for a subscription:
/// the window then lays its text out again. The fonts are looked up and
/// loaded on a blocking thread, as asking fontconfig runs a program.
pub fn wakes() -> impl Stream<Item = ()> {
    let (wake, wakes) = mpsc::unbounded();
    if !WANTED.lock().expect("wanted scripts").is_empty()
        || !MISSING.lock().expect("missing clusters").is_empty()
    {
        let _ = wake.unbounded_send(());
    }
    *WAKE.lock().expect("font wake") = Some(wake);
    wakes.filter_map(|()| async {
        tokio::task::spawn_blocking(load_wanted)
            .await
            .unwrap_or(false)
            .then_some(())
    })
}

/// The language fontconfig knows a script by, for scripts DM Sans lacks.
/// Han goes by the locale: Chinese, Japanese and Korean draw it differently.
fn script_language(script: unicode_script::Script) -> Option<&'static str> {
    use unicode_script::Script;
    Some(match script {
        Script::Hangul => "ko",
        Script::Hiragana | Script::Katakana => "ja",
        Script::Han => {
            static HAN: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
            HAN.get_or_init(|| {
                let locale = ["LC_ALL", "LC_CTYPE", "LANG"]
                    .iter()
                    .find_map(|name| std::env::var(name).ok().filter(|value| !value.is_empty()))
                    .or_else(sys_locale::get_locale)
                    .unwrap_or_default();
                han_language(&locale)
            })
        }
        Script::Bopomofo => "zh-tw",
        Script::Cyrillic => "ru",
        Script::Greek => "el",
        Script::Arabic => "ar",
        Script::Hebrew => "he",
        Script::Armenian => "hy",
        Script::Georgian => "ka",
        Script::Thai => "th",
        Script::Lao => "lo",
        Script::Khmer => "km",
        Script::Myanmar => "my",
        Script::Devanagari => "hi",
        Script::Bengali => "bn",
        Script::Gurmukhi => "pa",
        Script::Gujarati => "gu",
        Script::Tamil => "ta",
        Script::Telugu => "te",
        Script::Kannada => "kn",
        Script::Malayalam => "ml",
        Script::Sinhala => "si",
        Script::Tibetan => "bo",
        Script::Ethiopic => "am",
        _ => return None,
    })
}

/// The language Han ideographs are drawn for in `locale`, a POSIX one
/// (`ja_JP.UTF-8`) or, from the system where no variable sets one (Windows,
/// macOS), a BCP 47 tag (`zh-Hant-TW`): Simplified Chinese unless it says
/// otherwise.
fn han_language(locale: &str) -> &'static str {
    let locale = locale.to_lowercase().replace('-', "_");
    let mut parts = locale.split(['_', '.', '@']);
    match parts.next().unwrap_or_default() {
        "ja" => "ja",
        "ko" => "ko",
        "zh" if parts.any(|part| matches!(part, "hant" | "tw" | "hk" | "mo")) => "zh-tw",
        _ => "zh-cn",
    }
}

/// The system's font for a language, as fontconfig ranks them, if it covers
/// the language: its file and face index.
#[cfg(not(windows))]
fn language_font(language: &str) -> Option<(String, u32)> {
    let output = fc_match(&[
        "-f",
        "%{file}\n%{index}\n%{lang}",
        &format!(":lang={language}"),
    ])?;
    let mut lines = output.lines();
    let (file, index, languages) = (
        lines.next()?,
        lines.next()?,
        lines.next().unwrap_or_default(),
    );
    // A variable font's named instance rides in the high bits.
    let index = index.parse::<u32>().ok()? & 0xffff;
    languages
        .split('|')
        .any(|known| known == language)
        .then(|| (file.to_owned(), index))
}

/// Windows has no fontconfig: the fonts it ships for each language.
#[cfg(windows)]
fn language_font(language: &str) -> Option<(String, u32)> {
    let files: &[&str] = match language {
        "ko" => &["malgun.ttf"],
        "ja" => &["YuGothM.ttc", "meiryo.ttc", "msgothic.ttc"],
        "zh-cn" => &["msyh.ttc", "simsun.ttc"],
        "zh-tw" => &["msjh.ttc", "mingliu.ttc"],
        "th" | "lo" | "km" => &["LeelawUI.ttf", "leelawad.ttf"],
        "my" => &["mmrtext.ttf"],
        "bo" => &["himalaya.ttf"],
        "am" => &["ebrima.ttf"],
        "hi" | "bn" | "pa" | "gu" | "ta" | "te" | "kn" | "ml" | "si" => {
            &["Nirmala.ttc", "Nirmala.ttf"]
        }
        "ar" => &["segoeui.ttf", "tahoma.ttf", "arial.ttf"],
        _ => &["segoeui.ttf"],
    };
    let fonts = std::path::Path::new(&std::env::var("WINDIR").ok()?).join("Fonts");
    files
        .iter()
        .map(|file| fonts.join(file))
        .find(|path| path.exists())
        .map(|path| (path.to_string_lossy().into_owned(), 0))
}

/// Loads the system's font for each script and each character the shaper
/// queued, one face per file, and has iced shape its text again: whether
/// anything changed.
pub fn load_wanted() -> bool {
    static TRIED: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    let start = std::time::Instant::now();
    let wanted = std::mem::take(&mut *WANTED.lock().expect("wanted scripts"));
    let mut languages = Vec::new();
    for script in wanted {
        let Some(language) = script_language(script) else {
            continue;
        };
        let mut tried = TRIED.lock().expect("tried languages");
        if !tried.contains(&language) {
            tried.push(language);
            languages.push((script, language));
        }
    }
    // The faces this call loads, which may have a queued character too.
    let mut added = Vec::new();
    let found = each_at_once(&languages, |&(_, language)| language_font(language));
    for ((script, language), found) in languages.into_iter().zip(found) {
        let Some((file, index)) = found else {
            tracing::info!(?script, language, "no fallback font");
            continue;
        };
        if let Some(id) = load_face(Some(language), &file, index, &[]) {
            tracing::info!(?script, language, file, index, "fallback font loaded");
            added.push(id);
        }
    }
    let mut changed = !added.is_empty();
    let clusters = std::mem::take(&mut *MISSING.lock().expect("missing clusters"));
    // A face chosen for a character of the same block before, or loaded
    // for a script just now, that has a cluster's characters too saves
    // asking the system.
    let reuse = |chars: &[char], blocks: &[u32]| {
        let mut system = font_system().write().expect("font system");
        let db = system.raw().db();
        let faces = FACES.lock().expect("chosen faces");
        faces
            .iter()
            .filter(|(block, _)| blocks.contains(block))
            .map(|&(_, id)| id)
            .chain(added.iter().copied())
            .find(|&id| has_chars(db, id, chars))
    };
    let mut asking = Vec::new();
    for cluster in clusters {
        let chars: Vec<char> = cluster.chars().filter(|&c| needs_glyph(c)).collect();
        let blocks: Vec<u32> = chars.iter().map(|&c| u32::from(c) >> 7).collect();
        match reuse(&chars, &blocks) {
            Some(id) => changed |= settle(&cluster, chars, &blocks, Some(id)),
            None => asking.push((cluster, chars, blocks)),
        }
    }
    // The system is asked about every cluster at once: each question runs a
    // program, and one after another a page of new characters took seconds.
    let candidates = each_at_once(&asking, |(_, chars, _)| char_fonts(chars));
    for ((cluster, chars, blocks), candidates) in asking.into_iter().zip(candidates) {
        // A cluster before it may have taken a face that has these too.
        let load = |candidates: Vec<(String, u32)>| {
            candidates.into_iter().find_map(|(file, index)| {
                let id = load_face(None, &file, index, &chars)?;
                tracing::info!(cluster = &*cluster, file, index, "fallback font loaded");
                Some(id)
            })
        };
        let found = reuse(&chars, &blocks)
            .or_else(|| load(candidates))
            .or_else(|| load(more_char_fonts(&chars)));
        changed |= settle(&cluster, chars, &blocks, found);
    }
    if changed {
        tracing::info!(elapsed = ?start.elapsed(), "fallback fonts chosen");
        shape_again();
    }
    changed
}

/// Tells the shaper the family of face `found` for each of a cluster's
/// `chars`, and keeps the face for their `blocks`: whether there is one.
fn settle(
    cluster: &str,
    chars: Vec<char>,
    blocks: &[u32],
    found: Option<cosmic_text::fontdb::ID>,
) -> bool {
    let Some(id) = found else {
        tracing::info!(cluster, "no font has it");
        return false;
    };
    let Some(family) = font_system()
        .write()
        .expect("font system")
        .raw()
        .db()
        .face(id)
        .and_then(|face| face.families.first())
        .map(|(family, _)| intern(family))
    else {
        return false;
    };
    {
        let mut faces = FACES.lock().expect("chosen faces");
        for &block in blocks {
            if !faces.contains(&(block, id)) {
                faces.push((block, id));
            }
        }
    }
    let mut chosen = CHOSEN.lock().expect("chosen fonts");
    for c in chars {
        if let Ok(at) = chosen.binary_search_by_key(&c, |&(known, _)| known) {
            chosen[at].1 = Some(family);
        }
    }
    true
}

/// `ask` for each of `items`, a few at a time on threads of their own when
/// there are several, as each may wait on a program: the answers in order.
fn each_at_once<T: Sync, A: Send>(items: &[T], ask: impl Fn(&T) -> A + Sync) -> Vec<A> {
    if items.len() < 2 {
        return items.iter().map(ask).collect();
    }
    let threads = std::thread::available_parallelism()
        .map_or(4, usize::from)
        .clamp(2, 16);
    let share = items.len().div_ceil(threads);
    let ask = &ask;
    std::thread::scope(|scope| {
        let parts: Vec<_> = items
            .chunks(share)
            .map(|part| scope.spawn(move || part.iter().map(ask).collect::<Vec<_>>()))
            .collect();
        parts
            .into_iter()
            .flat_map(|part| part.join().expect("a font lookup"))
            .collect()
    })
}

/// Has iced shape all its text again, after the fonts in the font system
/// changed. iced shapes text again only when its font system's version
/// moves, and only `load_font` moves it. It would copy a real font, so it
/// gets a one-byte stand-in, which fontdb rejects. An owned one: iced takes
/// borrowed bytes at an address it has seen before as loaded already, and
/// the version wouldn't move a second time. The window then lays out again
/// (`Message::FontsLoaded`).
pub fn shape_again() {
    font_system()
        .write()
        .expect("font system")
        .load_font(Cow::Owned(vec![0]));
}

/// The faces chosen for characters, by the block of 128 code points each
/// was chosen for.
static FACES: Mutex<Vec<(u32, cosmic_text::fontdb::ID)>> = Mutex::new(Vec::new());

/// A font family's name to hand cosmic-text, one leaked string per family
/// chosen, a few at most.
fn intern(family: &str) -> &'static str {
    static NAMES: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    let mut names = NAMES.lock().expect("family names");
    if let Some(name) = names.iter().find(|name| **name == family) {
        return name;
    }
    let name: &'static str = Box::leak(family.into());
    names.push(name);
    name
}

/// Adds the face `index` of `file` (a collection keeps only that one) if it
/// has a glyph for each of `chars`, and the face again where cosmic-text
/// would pass it over: under the alias of the `language` it's loaded for,
/// which the script's text asks for by name, and upright and italic at
/// normal width, as cosmic-text tries only the faces of the text's own style
/// and width. Any weight does: the shaper takes a face at the weight nearest
/// the text's (patch 2 in `vendor/cosmic-text`). Its id, if it's in.
fn load_face(
    language: Option<&'static str>,
    file: &str,
    index: u32,
    chars: &[char],
) -> Option<cosmic_text::fontdb::ID> {
    use cosmic_text::fontdb::{Language, Stretch, Style};
    let mut system = font_system().write().expect("font system");
    let db = system.raw().db_mut();
    let path = std::path::Path::new(file);
    let known = |db: &cosmic_text::fontdb::Database| {
        db.faces()
            .filter(|face| file_of(&face.source) == Some(path) && face.index == index)
            .map(|face| face.id)
            .next()
    };
    let id = match known(db) {
        Some(id) => id,
        None => {
            if let Err(error) = db.load_font_file(path) {
                tracing::warn!(%error, file, "could not load a fallback font");
                return None;
            }
            let loaded: Vec<_> = db
                .faces()
                .filter(|face| file_of(&face.source) == Some(path))
                .map(|face| (face.id, face.index))
                .collect();
            for &(id, face_index) in &loaded {
                if face_index != index || !has_chars(db, id, chars) {
                    db.remove_face(id);
                }
            }
            known(db)?
        }
    };
    if !has_chars(db, id, chars) {
        return None;
    }
    let mut face = db.face(id)?.clone();
    if let Some(language) = language {
        face.families = vec![(
            (*alias(language)).to_owned(),
            Language::English_UnitedStates,
        )];
    }
    for style in [Style::Normal, Style::Italic] {
        let there = db.faces().any(|known| {
            file_of(&known.source) == Some(path)
                && known.index == index
                && known.families == face.families
                && known.style == style
                && known.stretch == Stretch::Normal
        });
        if !there {
            db.push_face_info(cosmic_text::fontdb::FaceInfo {
                style,
                stretch: Stretch::Normal,
                ..face.clone()
            });
        }
    }
    Some(id)
}

/// The file a face comes from: named, or once drawn with, shared.
fn file_of(source: &cosmic_text::fontdb::Source) -> Option<&std::path::Path> {
    use cosmic_text::fontdb::Source;
    match source {
        Source::File(path) | Source::SharedFile(path, _) => Some(path),
        Source::Binary(_) => None,
    }
}

/// Whether face `index` of font file `data` has a table swash draws:
/// `glyf`, `CFF `, `CFF2`, `sbix` or `CBDT`. A face without one would draw
/// blank; on macOS 27.3, `install` drops only `Supplemental/NISC18030.ttf`,
/// a bitmap-only (`bdat`) face.
#[cfg(target_os = "macos")]
fn drawable(data: &[u8], index: u32) -> bool {
    let Ok(face) = ttf_parser::RawFace::parse(data, index) else {
        return false;
    };
    [b"glyf", b"CFF ", b"CFF2", b"sbix", b"CBDT"]
        .into_iter()
        .any(|tag| face.table(ttf_parser::Tag::from_bytes(tag)).is_some())
}

/// Whether face `id` has a glyph for each of `chars`, from its character
/// map, read where fontdb maps the file.
fn has_chars(
    db: &cosmic_text::fontdb::Database,
    id: cosmic_text::fontdb::ID,
    chars: &[char],
) -> bool {
    chars.is_empty()
        || db
            .with_face_data(id, |data, index| {
                ttf_parser::Face::parse(data, index)
                    .is_ok_and(|face| chars.iter().all(|&c| face.glyph_index(c).is_some()))
            })
            .unwrap_or(false)
}

/// The system's font for `chars`: fontconfig's best match for them.
#[cfg(not(windows))]
fn char_fonts(chars: &[char]) -> Vec<(String, u32)> {
    let output = fc_match(&["-f", "%{file}\n%{index}", &charset_pattern(chars)]);
    let mut lines = output.as_deref().unwrap_or_default().lines();
    match (
        lines.next(),
        lines.next().and_then(|index| index.parse::<u32>().ok()),
    ) {
        // A variable font's named instance rides in the high bits.
        (Some(file), Some(index)) if !file.is_empty() => vec![(file.to_owned(), index & 0xffff)],
        _ => Vec::new(),
    }
}

/// The system's other fonts that have all of `chars`, best first, for when
/// the best match lacks one of a cluster's characters: fontconfig's ranking
/// of the fonts that have each, as it prints their character sets.
#[cfg(not(windows))]
fn more_char_fonts(chars: &[char]) -> Vec<(String, u32)> {
    fc_match(&[
        "-s",
        "-f",
        "%{file}\t%{index}\t%{charset}\n",
        &charset_pattern(chars),
    ])
    .map(|output| fonts_with(&output, chars))
    .unwrap_or_default()
}

/// Windows' list is every font it has to try already.
#[cfg(windows)]
fn more_char_fonts(_chars: &[char]) -> Vec<(String, u32)> {
    Vec::new()
}

/// fontconfig's pattern for a font with `chars`.
#[cfg(not(windows))]
fn charset_pattern(chars: &[char]) -> String {
    let charset: Vec<String> = chars
        .iter()
        .map(|&c| format!("{:x}", u32::from(c)))
        .collect();
    format!(":charset={}", charset.join(" "))
}

/// The fonts of fontconfig's `file<TAB>index<TAB>charset` lines whose
/// character set has all of `chars`, in order.
#[cfg(any(not(windows), test))]
fn fonts_with(listed: &str, chars: &[char]) -> Vec<(String, u32)> {
    listed
        .lines()
        .filter_map(|line| {
            let mut fields = line.splitn(3, '\t');
            let (file, index, charset) = (fields.next()?, fields.next()?, fields.next()?);
            // A variable font's named instance rides in the high bits.
            let index = index.parse::<u32>().ok()? & 0xffff;
            (!file.is_empty() && chars.iter().all(|&c| charset_has(charset, c)))
                .then(|| (file.to_owned(), index))
        })
        .collect()
}

/// Whether fontconfig's printed character set (`20-7e a0 e01-e3a`, ranges
/// of hexadecimal code points in order) has `c`.
#[cfg(any(not(windows), test))]
fn charset_has(charset: &str, c: char) -> bool {
    let c = u32::from(c);
    let parse = |hex| u32::from_str_radix(hex, 16).ok();
    for range in charset.split_ascii_whitespace() {
        let (low, high) = range.split_once('-').unwrap_or((range, range));
        let (Some(low), Some(high)) = (parse(low), parse(high)) else {
            return false;
        };
        if c <= high {
            return c >= low;
        }
    }
    false
}

/// Windows has no fontconfig: the fonts it ships that may have `chars`, in
/// the order they're tried ([`windows_char_files`]), then the fonts the
/// person installed for themselves, which Windows keeps apart from its own.
#[cfg(windows)]
fn char_fonts(chars: &[char]) -> Vec<(String, u32)> {
    let shipped = std::env::var("WINDIR").ok().map(|windows| {
        let fonts = std::path::Path::new(&windows).join("Fonts");
        windows_char_files(chars)
            .map(|&(file, index)| (fonts.join(file), index))
            .filter(|(path, _)| path.exists())
            .collect::<Vec<_>>()
    });
    let own = std::env::var("LOCALAPPDATA").ok().map(|local| {
        font_files(&std::path::Path::new(&local).join(r"Microsoft\Windows\Fonts"))
            .into_iter()
            .map(|path| (path, 0))
            .collect::<Vec<_>>()
    });
    shipped
        .into_iter()
        .chain(own)
        .flatten()
        .map(|(path, index)| (path.to_string_lossy().into_owned(), index))
        .collect()
}

/// The font files in `folder`, by name.
#[cfg(any(windows, test))]
fn font_files(folder: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut files: Vec<_> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| {
                    ["ttf", "otf", "ttc", "otc"]
                        .iter()
                        .any(|known| extension.eq_ignore_ascii_case(known))
                })
        })
        .collect();
    files.sort();
    files
}

/// The fonts Windows ships for symbols, letter-like characters and the
/// scripts its UI font lacks, and the file's face for each.
#[cfg(any(windows, test))]
const WINDOWS_SYMBOLS: &[(&str, u32)] = &[
    ("segoeui.ttf", 0),
    ("seguisym.ttf", 0),
    // Cambria Math.
    ("cambria.ttc", 1),
    ("seguihis.ttf", 0),
    ("gadugi.ttf", 0),
    ("ebrima.ttf", 0),
    ("himalaya.ttf", 0),
    // Indic scripts (Nirmala UI, a collection from Windows 11 on), Thai, Lao,
    // Khmer and Buginese (Leelawadee UI), Myanmar, Mongolian, Yi, Tai Le, New
    // Tai Lue, Phags-pa, Javanese, Armenian and Georgian (Sylfaen), Thaana.
    ("Nirmala.ttc", 0),
    ("Nirmala.ttf", 0),
    ("LeelawUI.ttf", 0),
    ("mmrtext.ttf", 0),
    ("monbaiti.ttf", 0),
    ("msyi.ttf", 0),
    ("taile.ttf", 0),
    ("ntailu.ttf", 0),
    ("phagspa.ttf", 0),
    ("javatext.ttf", 0),
    ("sylfaen.ttf", 0),
    ("mvboli.ttf", 0),
    ("msgothic.ttc", 0),
    ("simsunb.ttf", 0),
    ("seguiemj.ttf", 0),
];

/// Windows' fonts for Han ideographs, kana and hangul, each with its own
/// part of them: Microsoft YaHei (Simplified Chinese), Microsoft JhengHei
/// (Traditional Chinese), Yu Gothic (Japanese), Malgun Gothic (Korean),
/// then SimSun's wide set. The font for the locale's language
/// ([`script_language`]) lacks many of the others' ideographs.
#[cfg(any(windows, test))]
const WINDOWS_CJK: &[(&str, u32)] = &[
    ("msyh.ttc", 0),
    ("msjh.ttc", 0),
    ("YuGothM.ttc", 0),
    ("malgun.ttf", 0),
    ("simsun.ttc", 0),
];

/// The Windows fonts tried for `chars`, in order: the CJK ones first for
/// a Han, kana or hangul character, then the symbol fonts.
#[cfg(any(windows, test))]
fn windows_char_files(chars: &[char]) -> impl Iterator<Item = &'static (&'static str, u32)> {
    use unicode_script::{Script, UnicodeScript};
    let cjk = chars.iter().any(|c| {
        matches!(
            c.script(),
            Script::Han | Script::Hiragana | Script::Katakana | Script::Hangul | Script::Bopomofo
        )
        // Vertical forms and CJK compatibility forms (︱, ︲, ︙), of the
        // Common script, which only the CJK fonts have: Discord's channel
        // names put ︱ between an emoji and the name.
        || matches!(c, '\u{fe10}'..='\u{fe1f}' | '\u{fe30}'..='\u{fe4f}')
    });
    let cjk: &[_] = if cjk { WINDOWS_CJK } else { &[] };
    cjk.iter().chain(WINDOWS_SYMBOLS)
}

/// The font of a display name style's `family` at `weight`, or DM Sans.
/// Each of the eleven files is added to the font system the first time a
/// name needs it; the bytes are the binary's own, mapped with it, and only
/// the faces asked for are parsed.
pub fn name_font(family: Option<&'static str>, weight: u16) -> Font {
    let Some(family) = family else {
        return Font {
            weight: font_weight(weight),
            ..REGULAR
        };
    };
    static LOADED: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    let mut loaded = LOADED.lock().expect("loaded name fonts");
    if !loaded.contains(&family) {
        loaded.push(family);
        if let Some(bytes) = name_font_bytes(family) {
            let mut system = font_system().write().expect("font system");
            // `db_mut` also forgets the matches cosmic-text cached.
            system
                .raw()
                .db_mut()
                .load_font_source(cosmic_text::fontdb::Source::Binary(Arc::new(bytes)));
            tracing::info!(family, "display name font loaded");
        }
    }
    Font {
        family: Family::Name(family),
        weight: font_weight(weight),
        ..REGULAR
    }
}

/// The bytes of a font used by a display name style.
fn name_font_bytes(family: &str) -> Option<&'static [u8]> {
    macro_rules! font {
        ($file:literal) => {
            include_bytes!(concat!("../../../assets/fonts/display-names/", $file)).as_slice()
        };
    }
    Some(match family {
        "Sakura" => font!("DisplayName-Sakura.ttf"),
        "Jellybean" => font!("DisplayName-Jellybean.ttf"),
        "Modern" => font!("DisplayName-Modern.ttf"),
        "Néo-castel" => font!("DisplayName-Medieval.otf"),
        "8Bit" => font!("DisplayName-8Bit.ttf"),
        "Sinistre" => font!("DisplayName-Vampyre.ttf"),
        "Tempo" => font!("DisplayName-Tempo.ttf"),
        "Monkey Bars" => font!("DisplayName-MonkeyBars.ttf"),
        "Mainframe" => font!("DisplayName-Mainframe.ttf"),
        "Headbang" => font!("DisplayName-Headbang.ttf"),
        "Journal" => font!("DisplayName-Journal.ttf"),
        _ => return None,
    })
}

/// iced's nine weights, nearest first: 548 shows as 500.
pub fn font_weight(weight: u16) -> Weight {
    match (weight + 50) / 100 {
        0 | 1 => Weight::Thin,
        2 => Weight::ExtraLight,
        3 => Weight::Light,
        4 => Weight::Normal,
        5 => Weight::Medium,
        6 => Weight::Semibold,
        7 => Weight::Bold,
        8 => Weight::ExtraBold,
        _ => Weight::Black,
    }
}

/// A name's own font, as a name style sets it: its family and weight.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NameFont {
    pub family: &'static str,
    pub weight: u16,
}

/// A name as it's given to the font system. Journal has no space, only a
/// no-break one, and cosmic-text draws the font's missing-glyph box for a
/// space rather than taking one from a fallback font.
pub fn shown_name(name: &str, font: Option<NameFont>) -> Cow<'_, str> {
    match font.map(|font| font.family) {
        Some("Journal") if name.contains(' ') => name.replace(' ', "\u{a0}").into(),
        _ => name.into(),
    }
}

/// The font a name shows in: its own, else DM Sans at `weight`.
pub fn style_font(font: Option<NameFont>, weight: u16) -> Font {
    match font {
        Some(font) => name_font(Some(font.family), font.weight),
        None => name_font(None, weight),
    }
}

/// A checked theme font loaded into the window's font system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThemeFont {
    /// The face to draw with, including the file's weight, width and style.
    pub font: Font,
    /// The family name iced looks the face up by.
    pub family: &'static str,
    /// Another, different file already occupies this family and face.
    /// iced cannot distinguish the two, so callers can surface the warning.
    pub clash: Option<ThemeFontClash>,
}

/// A different file already loaded under the same family and face.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThemeFontClash {
    pub family: &'static str,
}

/// Why bytes accepted for a theme could not be named as an iced font.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeFontError {
    /// The bytes are not a font ttf-parser can read.
    NotAFont,
    /// The font has neither a typographic nor an ordinary family name.
    Unnamed,
}

impl std::fmt::Display for ThemeFontError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::NotAFont => "isn't a font Yapfast can draw with",
            Self::Unnamed => "has no family name to draw it by",
        })
    }
}

impl std::error::Error for ThemeFontError {}

/// What distinguishes a face within a family. iced cannot select two files
/// with the same values here independently.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct ThemeFace {
    weight: u16,
    italic: bool,
    width: u16,
}

/// Theme fonts loaded for this font-system installation. Identical bytes are
/// parsed and inserted once; names are leaked once because [`Font`] requires
/// a static family name for the lifetime of the process.
#[derive(Default)]
struct ThemeFonts {
    names: HashSet<&'static str>,
    loaded: HashMap<u64, (&'static str, ThemeFace)>,
    faces: HashMap<(&'static str, ThemeFace), Vec<u64>>,
}

fn theme_fonts() -> &'static Mutex<ThemeFonts> {
    static THEME_FONTS: std::sync::OnceLock<Mutex<ThemeFonts>> = std::sync::OnceLock::new();
    THEME_FONTS.get_or_init(Mutex::default)
}

/// Loads a checked installed-theme font directly into Yapfast's custom
/// cosmic-text font system and returns the iced face that selects it.
///
/// The family is read the same way fontdb does: an English typographic family
/// first, then another typographic family, then the ordinary family. Repeated
/// bytes are deduplicated. A distinct file with the same family, weight,
/// width and style is loaded but reported as a clash because iced may draw
/// whichever one its database finds first.
pub fn load_theme_font(bytes: Vec<u8>) -> Result<ThemeFont, ThemeFontError> {
    let digest = theme_font_digest(&bytes);
    let mut registry = theme_fonts()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(&(family, face)) = registry.loaded.get(&digest) {
        return Ok(ThemeFont {
            font: theme_iced_font(family, face),
            family,
            clash: theme_font_clash(&registry, family, face, digest),
        });
    }

    let (name, face) = read_theme_font(&bytes)?;
    let family = match registry.names.get(name.as_str()) {
        Some(family) => *family,
        None => {
            let family: &'static str = Box::leak(name.into_boxed_str());
            registry.names.insert(family);
            family
        }
    };
    let clash = theme_font_clash(&registry, family, face, digest);

    // The core checked the bytes before installation; parsing is still kept
    // fallible above because a data folder may be damaged after that check.
    font_system()
        .write()
        .expect("font system")
        .raw()
        .db_mut()
        .load_font_source(cosmic_text::fontdb::Source::Binary(Arc::new(bytes)));

    registry.loaded.insert(digest, (family, face));
    registry
        .faces
        .entry((family, face))
        .or_default()
        .push(digest);
    if clash.is_some() {
        tracing::warn!(
            family,
            "an installed theme font clashes with another theme font face"
        );
    }
    Ok(ThemeFont {
        font: theme_iced_font(family, face),
        family,
        clash,
    })
}

/// The family name an installed-theme font would use, without loading it.
#[cfg(test)]
pub fn theme_font_family(bytes: &[u8]) -> Option<String> {
    read_theme_font(bytes).ok().map(|(family, _)| family)
}

fn read_theme_font(bytes: &[u8]) -> Result<(String, ThemeFace), ThemeFontError> {
    // ttf-parser is careful with untrusted input, but keep a malformed font
    // from unwinding through app startup if the data folder was altered.
    let read = std::panic::catch_unwind(|| {
        let face = ttf_parser::Face::parse(bytes, 0).ok()?;
        let name = |id: u16| {
            let mut found: Vec<(String, bool)> = face
                .names()
                .into_iter()
                .filter(|name| name.name_id == id && name.is_unicode())
                .filter_map(|name| {
                    let english = name.language() == ttf_parser::Language::English_UnitedStates;
                    name.to_string().map(|text| (text, english))
                })
                .collect();
            found.sort_by_key(|(_, english)| !english);
            found.into_iter().map(|(text, _)| text).next()
        };
        let family = name(ttf_parser::name_id::TYPOGRAPHIC_FAMILY)
            .or_else(|| name(ttf_parser::name_id::FAMILY));
        Some((
            family,
            ThemeFace {
                weight: face.weight().to_number(),
                italic: face.is_italic(),
                width: face.width().to_number(),
            },
        ))
    });
    match read {
        Ok(Some((Some(family), face))) if !family.is_empty() => Ok((family, face)),
        Ok(Some(_)) => Err(ThemeFontError::Unnamed),
        _ => Err(ThemeFontError::NotAFont),
    }
}

fn theme_font_clash(
    registry: &ThemeFonts,
    family: &'static str,
    face: ThemeFace,
    digest: u64,
) -> Option<ThemeFontClash> {
    registry
        .faces
        .get(&(family, face))
        .is_some_and(|digests| digests.iter().any(|other| *other != digest))
        .then_some(ThemeFontClash { family })
}

fn theme_iced_font(family: &'static str, face: ThemeFace) -> Font {
    let stretch = match face.width.clamp(1, 9) {
        1 => Stretch::UltraCondensed,
        2 => Stretch::ExtraCondensed,
        3 => Stretch::Condensed,
        4 => Stretch::SemiCondensed,
        5 => Stretch::Normal,
        6 => Stretch::SemiExpanded,
        7 => Stretch::Expanded,
        8 => Stretch::ExtraExpanded,
        _ => Stretch::UltraExpanded,
    };
    Font {
        weight: font_weight(face.weight),
        stretch,
        style: if face.italic {
            Style::Italic
        } else {
            Style::Normal
        },
        ..Font::with_name(family)
    }
}

fn theme_font_digest(bytes: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tests that load fallback fonts from the system share one font
    /// system and one queue of wanted scripts: run one at a time.
    fn fonts_guard() -> std::sync::MutexGuard<'static, ()> {
        static LOCK: Mutex<()> = Mutex::new(());
        LOCK.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    #[test]
    fn a_theme_font_is_named_loaded_and_deduplicated() {
        crate::testing::install_fonts();
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(
            "../../assets/fonts/atkinson-hyperlegible-next/AtkinsonHyperlegibleNext-Regular.ttf",
        );
        let bytes = std::fs::read(&path).expect("the checked-in readable font");
        let family = theme_font_family(&bytes).expect("its family");
        let first = load_theme_font(bytes.clone()).expect("loaded");
        assert_eq!(first.family, family);
        assert_eq!(first.font.family, Family::Name(first.family));
        assert_eq!(first.clash, None);
        let faces = font_system()
            .write()
            .expect("font system")
            .raw()
            .db()
            .faces()
            .filter(|face| face.families.iter().any(|(known, _)| known == first.family))
            .count();
        assert!(faces > 0, "inserted into the active font database");

        let again = load_theme_font(bytes).expect("loaded once");
        assert_eq!(again, first);
        assert_eq!(
            font_system()
                .write()
                .expect("font system")
                .raw()
                .db()
                .faces()
                .filter(|face| face.families.iter().any(|(known, _)| known == first.family))
                .count(),
            faces,
            "identical bytes do not add another face"
        );
    }

    #[test]
    fn damaged_theme_font_bytes_are_refused() {
        assert_eq!(
            load_theme_font(b"not a font".to_vec()).unwrap_err(),
            ThemeFontError::NotAFont
        );
        assert_eq!(theme_font_family(b"not a font"), None);
    }

    /// Each glyph of `text` in DM Sans at `weight`, upright or italic: its
    /// glyph id, and its face's file.
    #[cfg(not(target_os = "macos"))]
    fn shape(text: &str, weight: u16, italic: bool) -> Vec<(u16, Option<std::path::PathBuf>)> {
        let mut system = font_system().write().expect("font system");
        let raw = system.raw();
        let buffer = shape_buffer(raw, text, weight, italic);
        buffer
            .layout_runs()
            .flat_map(|run| {
                run.glyphs
                    .iter()
                    .map(|glyph| (glyph.glyph_id, glyph.font_id))
            })
            .map(|(glyph, id)| {
                let file = raw
                    .db()
                    .face(id)
                    .and_then(|face| file_of(&face.source).map(Into::into));
                (glyph, file)
            })
            .collect()
    }

    /// How many faces the font system holds from `file`.
    #[cfg(not(target_os = "macos"))]
    fn faces_from(file: &std::path::Path) -> usize {
        let mut system = font_system().write().expect("font system");
        system
            .raw()
            .db()
            .faces()
            .filter(|face| file_of(&face.source) == Some(file))
            .count()
    }

    /// A character none of the window's own fonts has (Fraktur, of the
    /// Common script) gets the system's font for it, loaded once, and
    /// draws in it at every weight and in italics.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_character_no_font_has_gets_the_systems_font_once() {
        let _fonts = fonts_guard();
        crate::testing::install_fonts();
        let name = "𝔟";
        let Some(file) = char_fonts(&['𝔟']).into_iter().find_map(|(file, index)| {
            let bytes = std::fs::read(&file).ok()?;
            let face = ttf_parser::Face::parse(&bytes, index).ok()?;
            face.glyph_index('𝔟')?;
            Some(std::path::PathBuf::from(file))
        }) else {
            eprintln!("no system font has 𝔟; nothing to test");
            return;
        };
        assert!(
            shape(name, 400, false).iter().all(|(glyph, _)| *glyph == 0),
            "boxes before"
        );
        assert!(load_wanted(), "a font was chosen");
        let faces = faces_from(&file);
        assert!(faces > 0, "{} loaded", file.display());
        for (weight, italic) in [(400, false), (600, false), (700, false), (400, true)] {
            let glyphs = shape(name, weight, italic);
            assert!(
                glyphs
                    .iter()
                    .all(|(glyph, face)| *glyph != 0 && face.as_deref() == Some(file.as_path())),
                "weight {weight}, italic {italic}: {glyphs:?}"
            );
        }
        // Shaped again, nothing more is looked up or loaded.
        assert!(
            !MISSING
                .lock()
                .expect("missing clusters")
                .iter()
                .any(|cluster| cluster.contains('\u{1d51f}'))
        );
        load_wanted();
        assert_eq!(faces_from(&file), faces);
    }

    fn shape_buffer(
        raw: &mut cosmic_text::FontSystem,
        text: &str,
        weight: u16,
        italic: bool,
    ) -> cosmic_text::Buffer {
        use cosmic_text::{Attrs, Buffer, Metrics, Shaping};
        let mut buffer = Buffer::new(raw, Metrics::new(16.0, 20.0));
        let attrs = Attrs::new()
            .family(cosmic_text::Family::Name(FAMILY))
            .weight(cosmic_text::Weight(weight))
            .style(if italic {
                cosmic_text::Style::Italic
            } else {
                cosmic_text::Style::Normal
            });
        buffer.set_text(raw, text, &attrs, Shaping::Advanced, None);
        buffer
    }

    /// DM Sans lacks ♪. Give it a known static fallback, including the
    /// italic alias added by load_face, independent of the system's fonts.
    #[test]
    fn only_a_fallback_missing_the_requested_style_needs_synthesis() {
        use cosmic_text::CacheKeyFlags as Flags;
        use cosmic_text::fontdb::{Database, Source, Style};

        let mut db = Database::new();
        let fallback: &[u8] = include_bytes!(
            "../../../assets/fonts/atkinson-hyperlegible-next/AtkinsonHyperlegibleNext-Regular.ttf"
        );
        db.load_font_source(Source::Binary(Arc::new(fallback)));
        let mut alias = db.faces().next().expect("static face").clone();
        alias.style = Style::Italic;
        db.push_face_info(alias);
        for bytes in [DM_SANS, DM_SANS_ITALIC] {
            db.load_font_source(Source::Binary(Arc::new(bytes)));
        }
        let mut system = cosmic_text::FontSystem::new_with_locale_and_db_and_fallback(
            "en-US".into(),
            db,
            Fallback(&["Atkinson Hyperlegible Next"]),
        );
        let bold = Flags::FAKE_BOLD;
        let slant = Flags::FAKE_ITALIC;
        for (weight, italic, expected) in [
            (400, false, Flags::empty()),
            (400, true, slant),
            (500, false, Flags::empty()),
            (600, false, bold),
            (700, false, bold),
            (700, true, bold | slant),
            (900, false, bold),
        ] {
            let buffer = shape_buffer(&mut system, "a♪", weight, italic);
            let glyphs = buffer.layout_runs().next().expect("one line").glyphs;
            assert_eq!(glyphs.len(), 2);
            assert_ne!(glyphs[1].glyph_id, 0, "the fallback draws ♪");
            assert_ne!(glyphs[0].font_id, glyphs[1].font_id);
            assert_eq!(glyphs[0].cache_key_flags, Flags::empty(), "DM Sans");
            assert_eq!(glyphs[1].cache_key_flags, expected, "{weight}, {italic}");
        }
        // VS16 requests emoji presentation even without an emoji font.
        let buffer = shape_buffer(&mut system, "♪\u{fe0f}😀♪\u{fe0f}", 700, true);
        let emoji = buffer.layout_runs().next().expect("one line").glyphs;
        assert!(emoji.iter().any(|glyph| glyph.glyph_id != 0));
        assert!(emoji.iter().all(|glyph| glyph.cache_key_flags.is_empty()));
    }

    /// A system fallback can itself be italic, bold or variable. Check the
    /// selected face for each glyph, as kana and Han can use different ones.
    #[test]
    fn fallback_scripts_use_the_styles_their_fonts_supply() {
        use cosmic_text::CacheKeyFlags as Flags;
        let _fonts = fonts_guard();
        crate::testing::install_fonts();
        for text in ["тест", "てすと四谷"] {
            let _ = shape_buffer(
                font_system().write().expect("font system").raw(),
                text,
                700,
                true,
            );
            load_wanted();
            let mut system = font_system().write().expect("font system");
            let raw = system.raw();
            for (weight, italic) in [
                (400, true),
                (600, false),
                (700, false),
                (700, true),
                (900, false),
            ] {
                let buffer = shape_buffer(raw, text, weight, italic);
                for glyph in buffer.layout_runs().flat_map(|run| run.glyphs) {
                    if glyph.glyph_id == 0 {
                        continue;
                    }
                    let face = raw
                        .get_font(glyph.font_id, glyph.font_weight)
                        .expect("shaped font");
                    assert_eq!(
                        glyph.cache_key_flags.contains(Flags::FAKE_BOLD),
                        face.fakes_bold(weight),
                        "{text}, {weight}"
                    );
                    assert_eq!(
                        glyph.cache_key_flags.contains(Flags::FAKE_ITALIC),
                        italic && !face.is_italic(),
                        "{text}, {weight}"
                    );
                }
            }
        }
    }

    /// Each script DM Sans lacks asks fontconfig for its language's font;
    /// Latin and the Common script (digits, emoji) ask for none.
    #[test]
    fn a_script_asks_for_its_languages_font() {
        use unicode_script::Script;
        for (script, language) in [
            (Script::Arabic, "ar"),
            (Script::Hebrew, "he"),
            (Script::Hiragana, "ja"),
            (Script::Katakana, "ja"),
            (Script::Hangul, "ko"),
            (Script::Devanagari, "hi"),
            (Script::Thai, "th"),
            (Script::Cyrillic, "ru"),
            (Script::Greek, "el"),
        ] {
            assert_eq!(script_language(script), Some(language), "{script:?}");
        }
        assert!(
            script_language(Script::Han)
                .is_some_and(|han| han.starts_with("zh") || han == "ja" || han == "ko")
        );
        assert_eq!(script_language(Script::Latin), None);
        assert_eq!(script_language(Script::Common), None);
    }

    /// Han goes by the locale, from a variable or the system.
    #[test]
    fn han_is_drawn_for_the_locales_language() {
        for (locale, language) in [
            ("ja_JP.UTF-8", "ja"),
            ("ja-JP", "ja"),
            ("ko_KR.UTF-8", "ko"),
            ("zh_TW.UTF-8", "zh-tw"),
            ("zh_HK", "zh-tw"),
            ("zh-Hant-TW", "zh-tw"),
            ("zh-Hans-CN", "zh-cn"),
            ("zh_CN.UTF-8", "zh-cn"),
            ("en_US.UTF-8", "zh-cn"),
            ("C", "zh-cn"),
            ("", "zh-cn"),
        ] {
            assert_eq!(han_language(locale), language, "{locale}");
        }
    }

    /// Each glyph of `text` shaped in DM Sans at normal weight: its glyph id
    /// and the face it drew in.
    #[cfg(target_os = "macos")]
    fn shape_ids(text: &str) -> Vec<(u16, cosmic_text::fontdb::ID)> {
        use cosmic_text::{Attrs, Buffer, Metrics, Shaping};
        let mut system = font_system().write().expect("font system");
        let raw = system.raw();
        let mut buffer = Buffer::new(raw, Metrics::new(16.0, 20.0));
        let attrs = Attrs::new().family(cosmic_text::Family::Name(FAMILY));
        buffer.set_text(raw, text, &attrs, Shaping::Advanced, None);
        buffer
            .layout_runs()
            .flat_map(|run| {
                run.glyphs
                    .iter()
                    .map(|glyph| (glyph.glyph_id, glyph.font_id))
            })
            .collect()
    }

    /// ︱, Han and Thai fall back to a macOS face the renderer draws with a
    /// glyph for every character. macOS's own script fallbacks name
    /// PingFang, which `install` doesn't load, and the one face it drops
    /// (`Supplemental/NISC18030.ttf`) has 忍 only as a bitmap.
    #[cfg(target_os = "macos")]
    #[test]
    fn macos_fallback_faces_draw_and_have_the_glyphs() {
        crate::testing::install_fonts();
        for text in ["│", "┃", "｜", "︱", "忍", "ภาษาไทย"] {
            let glyphs = shape_ids(text);
            assert!(!glyphs.is_empty(), "{text} shaped to nothing");
            let chars: Vec<char> = text.chars().collect();
            let mut system = font_system().write().expect("font system");
            let db = system.raw().db();
            for (glyph, id) in glyphs {
                assert_ne!(glyph, 0, "{text} drew a missing glyph");
                assert!(
                    db.with_face_data(id, drawable).unwrap_or(false),
                    "{text} went to a face with no drawable outlines: {:?}",
                    db.face(id).map(|face| &face.families)
                );
                assert!(
                    has_chars(db, id, &chars),
                    "{text} went to a face without all its characters: {:?}",
                    db.face(id).map(|face| &face.families)
                );
            }
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_draws_thai_in_thonburi() {
        crate::testing::install_fonts();
        let mut system = font_system().write().expect("font system");
        let raw = system.raw();
        for weight in [400, 500, 600, 700] {
            let buffer = shape_buffer(raw, "ทั่วไป", weight, false);
            let faces: Vec<_> = buffer
                .layout_runs()
                .flat_map(|run| run.glyphs)
                .map(|glyph| (glyph.glyph_id, glyph.font_id))
                .collect();
            assert!(!faces.is_empty());
            for (glyph, id) in faces {
                assert_ne!(glyph, 0, "weight {weight}");
                let families = &raw.db().face(id).expect("shaped face").families;
                assert_eq!(families[0].0, "Thonburi", "weight {weight}");
            }
        }
    }

    /// fontconfig's program runs without the library path Yapfast was
    /// started with, whose libraries it can't link against.
    #[cfg(not(windows))]
    #[test]
    fn fc_match_runs_without_the_apps_library_path() {
        let command = fc_match_command(&["monospace"]);
        assert!(
            command
                .get_envs()
                .any(|(name, value)| name == "LD_LIBRARY_PATH" && value.is_none())
        );
    }

    /// On Windows a Han, kana or hangul character tries the CJK fonts
    /// first, Simplified Chinese's first (#192), and anything else only
    /// the symbol fonts.
    #[test]
    fn windows_tries_its_cjk_fonts_for_ideographs() {
        let files = |chars: &[char]| -> Vec<&str> {
            windows_char_files(chars).map(|&(file, _)| file).collect()
        };
        for ideograph in ['湊', '这', 'み', '한'] {
            let tried = files(&[ideograph]);
            assert_eq!(tried[..2], ["msyh.ttc", "msjh.ttc"], "{ideograph}");
            assert_eq!(tried.len(), WINDOWS_CJK.len() + WINDOWS_SYMBOLS.len());
        }
        // ︱ and ︲ in a channel's name: only the CJK fonts have them.
        for form in ['︱', '︲', '︙'] {
            assert_eq!(files(&[form])[0], "msyh.ttc", "{form}");
        }
        assert_eq!(files(&['⓪']), files(&[]));
        assert_eq!(files(&['⓪'])[0], "segoeui.ttf");
    }

    /// Windows' list has a font for the scripts its UI font lacks, which
    /// showed as boxes: Mongolian, Yi, Javanese, Myanmar and so on.
    #[test]
    fn windows_tries_a_font_for_each_script_it_ships_one_for() {
        let files: Vec<&str> = windows_char_files(&['ᠮ']).map(|&(file, _)| file).collect();
        for file in [
            "Nirmala.ttc",
            "LeelawUI.ttf",
            "mmrtext.ttf",
            "monbaiti.ttf",
            "msyi.ttf",
            "javatext.ttf",
            "sylfaen.ttf",
            "mvboli.ttf",
        ] {
            assert!(files.contains(&file), "{file}");
        }
        assert_eq!(files.last(), Some(&"seguiemj.ttf"), "the emoji font last");
    }

    /// The person's own fonts are found by their file type, in name order.
    #[test]
    fn a_folders_font_files_are_listed_by_name() {
        let folder =
            std::env::temp_dir().join(format!("yapfast-font-files-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        for name in ["b.TTF", "a.otf", "c.ttc", "notes.txt", "d.woff2"] {
            std::fs::write(folder.join(name), []).unwrap();
        }
        let names: Vec<_> = font_files(&folder)
            .iter()
            .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(names, ["a.otf", "b.TTF", "c.ttc"]);
        assert!(font_files(&folder).is_empty(), "a folder that isn't there");
    }

    /// fontconfig's character sets are read as it prints them, and only the
    /// fonts with every one of a cluster's characters are tried, in its
    /// order: its best match alone may lack one.
    #[test]
    fn the_fonts_tried_have_all_of_a_clusters_characters() {
        let charset = "20-7e a0 e01-e3a 2800-28ff";
        assert!(charset_has(charset, 'A'));
        assert!(charset_has(charset, '\u{a0}'));
        assert!(charset_has(charset, '\u{e01}'));
        assert!(charset_has(charset, '\u{e3a}'));
        assert!(charset_has(charset, '⠃'));
        assert!(!charset_has(charset, '\u{e3b}'));
        assert!(!charset_has(charset, '\u{1f600}'));
        assert!(!charset_has("", 'A'));
        let listed = "/fonts/Thai.ttf\t0\te01-e3a e3f-e5b\n\
                      /fonts/Big.ttc\t65538\t20-7e e01-e5b 2800-28ff\n\
                      /fonts/Braille.ttf\t0\t2800-28ff\n\
                      \t0\t0-10ffff\n";
        assert_eq!(
            fonts_with(listed, &['\u{e01}']),
            [
                ("/fonts/Thai.ttf".to_owned(), 0),
                ("/fonts/Big.ttc".to_owned(), 2)
            ]
        );
        assert_eq!(
            fonts_with(listed, &['\u{e01}', '⠃']),
            [("/fonts/Big.ttc".to_owned(), 2)]
        );
        assert!(fonts_with(listed, &['\u{e000}']).is_empty());
    }

    /// Lookups run side by side, and their answers keep the questions' order.
    #[test]
    fn lookups_at_once_answer_in_order() {
        let items: Vec<u32> = (0..37).collect();
        let answers = each_at_once(&items, |&n| {
            std::thread::sleep(std::time::Duration::from_millis(u64::from(37 - n)));
            n * 2
        });
        assert_eq!(answers, items.iter().map(|n| n * 2).collect::<Vec<_>>());
        assert_eq!(each_at_once(&[7u32], |&n| n), [7]);
        assert!(each_at_once(&[] as &[u32], |&n| n).is_empty());
    }

    /// A cluster that asks to be an emoji is handed to Twemoji first; one
    /// that is text by default, or asks to be text, stays text.
    #[test]
    fn emoji_presentation_decides_what_twemoji_draws() {
        for emoji in [
            "©\u{fe0f}",
            "↔\u{fe0f}",
            "☀\u{fe0f}",
            "1\u{fe0f}\u{20e3}",
            "#\u{20e3}",
            "*\u{fe0f}\u{20e3}",
            "⚽",
            "⭐",
            "✅",
            "🌸",
            "🇯🇵",
            "👩\u{200d}💻",
            "✌🏿",
            "🫩",
        ] {
            assert!(is_emoji(emoji), "{emoji}");
        }
        for text in [
            "©",
            "™",
            "↔",
            "☀",
            "★",
            "✓",
            "♥",
            "1",
            "#",
            "a",
            "1\u{fe0f}",
            "⚽\u{fe0e}",
            "ก",
            "",
        ] {
            assert!(!is_emoji(text), "{text}");
        }
    }

    /// The shaper is told the family chosen for a character, and a
    /// character is queued for a font only the first time.
    #[test]
    fn a_character_is_asked_about_once() {
        let mut families = Vec::new();
        assert!(ask("\u{2803}x", &mut families), "new");
        assert!(!ask("\u{2803}", &mut families), "asked already");
        assert!(families.is_empty(), "nothing chosen yet");
        {
            let mut chosen = CHOSEN.lock().expect("chosen fonts");
            let at = chosen
                .binary_search_by_key(&'\u{2803}', |&(known, _)| known)
                .expect("asked");
            chosen[at].1 = Some("Braille Sans");
        }
        assert!(!ask("\u{2803}", &mut families));
        assert_eq!(families, ["Braille Sans"]);
        // Joiners and variation selectors draw nothing, and ASCII is DM Sans's.
        assert!(!ask("a\u{fe0f}\u{200d}", &mut families));
    }
}
