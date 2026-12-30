//! Hyprland's own socket. Its portal leaves it to the person to bind an
//! app's global shortcut to keys in Hyprland's configuration, so the Game
//! Overlay's would do nothing until they had. Yapfast binds that one while
//! it runs, never over a bind that's there, and has Hyprland not animate the
//! overlay. It writes no configuration.

use std::{
    io::{Read, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

use anyhow::{Context, Result, bail};

/// What Yapfast's binds are described as, which tells them from others.
const OURS: &str = "Yapfast: ";

/// Keys bound to one of Yapfast's shortcuts.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Bind {
    /// Modifiers and then the key, as `SHIFT + grave`.
    keys: String,
    /// The shortcut, as Hyprland names it: `app:id`.
    shortcut: String,
    label: String,
}

/// The binds held, each by which [`Bound`] holds it.
struct Binds {
    /// Hyprland has them. Not while the keys are for what's in front.
    made: bool,
    held: Vec<(u64, Bind)>,
}

static BOUND: Mutex<Binds> = Mutex::new(Binds {
    made: true,
    held: Vec::new(),
});

fn bound() -> std::sync::MutexGuard<'static, Binds> {
    BOUND.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn runs() -> bool {
    socket(".socket.sock").is_ok_and(|path| path.exists())
}

pub fn socket(name: &str) -> Result<PathBuf> {
    let instance = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").context("not on Hyprland")?;
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").context("no runtime folder")?;
    Ok(PathBuf::from(runtime)
        .join("hypr")
        .join(instance)
        .join(name))
}

/// Hyprland's answer to a request, as `hyprctl` makes them.
pub fn ask(request: &str) -> Result<String> {
    let mut stream = UnixStream::connect(socket(".socket.sock")?)?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.write_all(request.as_bytes())?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer)?;
    Ok(answer)
}

/// Keys bound until it's dropped.
pub struct Bound(u64);

impl Bound {
    pub fn new() -> Self {
        static MADE: AtomicU64 = AtomicU64::new(0);
        Self(MADE.fetch_add(1, Ordering::Relaxed))
    }

    /// Binds `trigger`, in the XDG shortcuts specification's words
    /// (`SHIFT+grave`), to the portal's shortcut `id`, and gives the keys as
    /// Hyprland has them.
    pub fn bind(&self, id: &str, trigger: &str, label: &str) -> Result<String> {
        let bind = Bind {
            keys: keys(trigger),
            shortcut: shortcut(&ask("j/globalshortcuts")?, id)
                .context("Hyprland doesn't have the shortcut")?,
            label: label.to_owned(),
        };
        let mut bound = bound();
        if bound.made {
            make(&bind)?;
        } else {
            free(&bind)?;
        }
        let keys = bind.keys.clone();
        // An older one's for the same keys is replaced: it's no longer its
        // to take back.
        bound.held.retain(|(_, other)| other.keys != keys);
        bound.held.push((self.0, bind));
        Ok(keys)
    }
}

impl Drop for Bound {
    fn drop(&mut self) {
        let mut bound = bound();
        let made = bound.made;
        for (_, bind) in bound.held.extract_if(.., |(holder, _)| *holder == self.0) {
            if made {
                taken_back(&bind);
            }
        }
    }
}

/// Has Hyprland take the keys for Yapfast, or leaves them to the window in
/// front. Away from the caller, as it waits for Hyprland's answers.
pub fn take_keys(take: bool) {
    static WANTED: AtomicBool = AtomicBool::new(true);
    WANTED.store(take, Ordering::Relaxed);
    if !runs() {
        return;
    }
    let apply = || {
        let mut bound = bound();
        // The latest wish, whichever thread gets here last.
        let take = WANTED.load(Ordering::Relaxed);
        if bound.made == take {
            return;
        }
        bound.made = take;
        if take {
            make_all(&bound);
        } else {
            for (_, bind) in &bound.held {
                taken_back(bind);
            }
        }
    };
    if let Err(error) = std::thread::Builder::new()
        .name("yapfast-hyprland".into())
        .spawn(apply)
    {
        tracing::warn!(%error, "couldn't change the overlay's keys");
    }
}

fn taken_back(bind: &Bind) {
    if let Err(error) = unbind(bind) {
        tracing::debug!(%error, "couldn't take a shortcut's keys back");
    }
}

/// Takes the keys back when Yapfast is told to end by a signal, as they'd
/// do nothing for anyone after, and then ends as the signal would have.
pub fn take_back_on_signals() {
    use tokio::signal::unix::{SignalKind, signal};
    static WATCHED: std::sync::Once = std::sync::Once::new();
    WATCHED.call_once(|| {
        for kind in [SignalKind::terminate(), SignalKind::interrupt()] {
            let Ok(mut told) = signal(kind) else {
                continue;
            };
            tokio::spawn(async move {
                told.recv().await;
                let mut bound = bound();
                let made = bound.made;
                for (_, bind) in bound.held.drain(..) {
                    if made {
                        taken_back(&bind);
                    }
                }
                // SAFETY: neither call takes a pointer. The signal's own
                // action ends the process, without running anything else.
                unsafe {
                    libc::signal(kind.as_raw_value(), libc::SIG_DFL);
                    libc::raise(kind.as_raw_value());
                }
            });
        }
    });
}

/// Reading its configuration again dropped the binds that aren't in it.
pub fn bind_again() {
    let bound = bound();
    if bound.made {
        make_all(&bound);
    }
}

/// Has Hyprland show the Game Overlay's surface as it is at once. It
/// animates a surface's size, so one that opens from a pinned widget over the
/// whole monitor would zoom in. The rule is for that surface alone, and goes
/// as Hyprland reads its configuration.
pub fn still_overlay() {
    let still = || -> Result<()> {
        let namespace = "^yapfast-overlay$";
        let made = ask(&format!(
            "eval hl.layer_rule({{ name = {}, match = {{ namespace = {} }}, no_anim = true }})",
            quoted("yapfast-overlay"),
            quoted(namespace),
        ))?;
        if made.trim() == "ok" {
            return Ok(());
        }
        let made = ask(&format!(
            "keyword layerrule no_anim true,match:namespace {namespace}"
        ))?;
        if made.trim() != "ok" {
            bail!("Hyprland said: {}", made.trim());
        }
        Ok(())
    };
    if let Err(error) = still() {
        tracing::info!(
            error = format!("{error:#}"),
            "Hyprland animates the overlay"
        );
    }
}

fn make_all(bound: &Binds) {
    for (_, bind) in &bound.held {
        if let Err(error) = make(bind) {
            tracing::info!(
                error = format!("{error:#}"),
                "couldn't bind a shortcut again"
            );
        }
    }
}

/// Fails if the keys do something else already.
fn free(bind: &Bind) -> Result<()> {
    match holder(&ask("j/binds")?, &bind.keys) {
        // Left by a Yapfast that ended without taking it back.
        Some(label) if label.starts_with(OURS) => unbind(bind),
        Some(label) => bail!("the keys already do something else ({label})"),
        None => Ok(()),
    }
}

fn make(bind: &Bind) -> Result<()> {
    free(bind)?;
    let label = format!("{OURS}{}", bind.label);
    // Its configuration is Lua from 0.55, and its requests with it.
    let made = ask(&format!(
        "eval hl.bind({}, hl.dsp.global({}), {{ description = {} }})",
        quoted(&bind.keys),
        quoted(&bind.shortcut),
        quoted(&label),
    ))?;
    if made.trim() == "ok" {
        return Ok(());
    }
    let (modifiers, key) = split(&bind.keys);
    let made = ask(&format!(
        "keyword bindd {modifiers},{key},{label},global,{}",
        bind.shortcut
    ))?;
    if made.trim() != "ok" {
        bail!("Hyprland said: {}", made.trim());
    }
    Ok(())
}

fn unbind(bind: &Bind) -> Result<()> {
    let gone = ask(&format!("eval hl.unbind({})", quoted(&bind.keys)))?;
    if gone.trim() != "ok" {
        let (modifiers, key) = split(&bind.keys);
        ask(&format!("keyword unbind {modifiers},{key}"))?;
    }
    Ok(())
}

/// `CTRL+SHIFT+m` as Hyprland writes it: `CTRL + SHIFT + m`.
fn keys(trigger: &str) -> String {
    trigger.replace("LOGO", "SUPER").replace('+', " + ")
}

fn split(keys: &str) -> (String, &str) {
    let (modifiers, key) = keys.rsplit_once(" + ").unwrap_or(("", keys));
    (modifiers.replace(" + ", " "), key)
}

/// A string as Lua reads it.
fn quoted(text: &str) -> String {
    let mut quoted = String::from("\"");
    for character in text.chars().filter(|c| !c.is_control()) {
        if matches!(character, '"' | '\\') {
            quoted.push('\\');
        }
        quoted.push(character);
    }
    quoted.push('"');
    quoted
}

/// The shortcut `id` among those apps have, by whatever app name the
/// portal gave Yapfast.
fn shortcut(listed: &str, id: &str) -> Option<String> {
    let listed: serde_json::Value = serde_json::from_str(listed).ok()?;
    let mut names = listed
        .as_array()?
        .iter()
        .filter_map(|shortcut| shortcut["name"].as_str())
        .filter(|name| {
            name.rsplit_once(':')
                .is_some_and(|(_, shortcut)| shortcut == id)
        });
    // Yapfast's own first, as another app may use the same id.
    let first = names.clone().find(|name| name.contains(crate::APP_ID));
    first.or_else(|| names.next()).map(str::to_owned)
}

/// What `keys` do already, outside submaps: the bind's description or what
/// it runs.
fn holder(binds: &str, keys: &str) -> Option<String> {
    let binds: serde_json::Value = serde_json::from_str(binds).ok()?;
    let (modifiers, key) = split(keys);
    let mask: u64 = modifiers
        .split(' ')
        .map(|modifier| match modifier {
            "SHIFT" => 1,
            "CTRL" => 4,
            "ALT" => 8,
            "SUPER" => 64,
            _ => 0,
        })
        .sum();
    binds.as_array()?.iter().find_map(|bind| {
        let taken = bind["modmask"].as_u64() == Some(mask)
            && bind["submap"].as_str().unwrap_or_default().is_empty()
            && bind["key"]
                .as_str()
                .is_some_and(|bound| bound.eq_ignore_ascii_case(key));
        taken.then(|| {
            let said = |field: &str| bind[field].as_str().filter(|text| !text.is_empty());
            said("description")
                .or_else(|| said("dispatcher"))
                .unwrap_or("another bind")
                .to_owned()
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_trigger_is_written_hyprlands_way() {
        assert_eq!(keys("SHIFT+grave"), "SHIFT + grave");
        assert_eq!(keys("CTRL+LOGO+m"), "CTRL + SUPER + m");
        assert_eq!(split("CTRL + SUPER + m"), ("CTRL SUPER".to_owned(), "m"));
        assert_eq!(split("F9"), (String::new(), "F9"));
        assert_eq!(quoted(r#"a"b\c"#), r#""a\"b\\c""#);
    }

    #[test]
    fn a_shortcut_is_found_by_its_id() {
        let listed = r#"[{"name":"other:keybind-1"},{"name":"someapp:keybind-12"}]"#;
        assert_eq!(
            shortcut(listed, "keybind-1").as_deref(),
            Some("other:keybind-1")
        );
        assert_eq!(shortcut(listed, "keybind-2"), None);
        let ours = format!(
            r#"[{{"name":"other:keybind-1"}},{{"name":"{}:keybind-1"}}]"#,
            crate::APP_ID
        );
        assert_eq!(
            shortcut(&ours, "keybind-1"),
            Some(format!("{}:keybind-1", crate::APP_ID))
        );
    }

    #[test]
    fn keys_someone_bound_are_seen() {
        let binds = r#"[
            {"modmask":64,"submap":"","key":"grave","description":"","dispatcher":"exec"},
            {"modmask":1,"submap":"resize","key":"grave","description":"in a submap"},
            {"modmask":1,"submap":"","key":"Grave","description":"theirs","dispatcher":"exec"}
        ]"#;
        assert_eq!(holder(binds, "SHIFT + grave").as_deref(), Some("theirs"));
        assert_eq!(holder(binds, "SUPER + grave").as_deref(), Some("exec"));
        assert_eq!(holder(binds, "CTRL + grave"), None);
    }
}
