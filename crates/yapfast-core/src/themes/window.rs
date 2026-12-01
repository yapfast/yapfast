//! A theme's window look: how much of the desktop shows through the
//! window's grounds, whether the desktop blurs it, and the frosted finish
//! over it, as Settings → Appearance → See-through window sets them. A
//! theme without a `window` layer leaves the window solid, as before; the
//! person can follow the theme's look (the default) or keep their own.
//!
//! ```json
//! "window": { "see_through": 40, "look": "frosted", "frost": 40,
//!             "edges": true, "grain": true, "each_pane": true }
//! ```
//!
//! Like the other layers it can sit at the top level, for every variant,
//! or in a variant, whose keys win.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::package::{Error, named, number, object};

/// What's behind the window, as the desktop draws it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Look {
    /// The desktop as it is.
    #[default]
    Clear,
    /// The desktop blurred.
    Blurred,
    /// The desktop blurred, under a light wash, grain and glass edges.
    Frosted,
}

impl Look {
    pub const ALL: [Self; 3] = [Self::Clear, Self::Blurred, Self::Frosted];

    pub fn name(self) -> &'static str {
        match self {
            Self::Clear => "clear",
            Self::Blurred => "blurred",
            Self::Frosted => "frosted",
        }
    }

    pub fn blurs(self) -> bool {
        self != Self::Clear
    }
}

/// A window look, as a theme or the person sets it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Window {
    /// How much of the desktop shows through the grounds, in percent; 0 is
    /// the solid window.
    #[serde(rename = "see_through", alias = "amount")]
    pub amount: u8,
    pub look: Look,
    /// The frost's light wash over the blur, in percent.
    #[serde(alias = "tint")]
    pub frost: u8,
    /// A light line along the top and left and a soft shadow inside the
    /// edges, as themes' glass panes have.
    pub edges: bool,
    pub grain: bool,
    /// Each pane is its own sheet of glass; off, the whole window is one.
    pub each_pane: bool,
}

impl Default for Window {
    fn default() -> Self {
        Self {
            amount: 0,
            look: Look::Clear,
            frost: 40,
            edges: true,
            grain: true,
            each_pane: true,
        }
    }
}

/// The most a theme may let through: past it, a busy desktop leaves
/// nothing for the theme's grounds to read against.
pub const MOST: u8 = 90;

/// Reads a `window` layer at `place` over what an earlier layer set, so a
/// variant's keys win over the shared ones.
pub(super) fn read_window(
    value: &Value,
    place: &str,
    window: &mut Option<Window>,
    notes: &mut Vec<String>,
) -> Result<(), Error> {
    let fields = object(value, place)?;
    let mut read = window.unwrap_or_default();
    for (key, value) in fields {
        let here = format!("{place}.{key}");
        let percent = |value: &Value| -> Result<u8, Error> {
            Ok(number(value, &here, (0.0, 100.0))?.round() as u8)
        };
        let flag = |value: &Value| -> Result<bool, Error> {
            value
                .as_bool()
                .ok_or_else(|| Error(format!("\"{here}\" is true or false")))
        };
        match key.as_str() {
            "see_through" => {
                read.amount = number(value, &here, (0.0, f32::from(MOST)))?.round() as u8;
            }
            "look" => read.look = named(value, &here, &Look::ALL, Look::name)?,
            "frost" => read.frost = percent(value)?,
            "edges" => read.edges = flag(value)?,
            "grain" => read.grain = flag(value)?,
            "each_pane" => read.each_pane = flag(value)?,
            _ => notes.push(format!("\"{here}\" isn't something window takes; ignored")),
        }
    }
    *window = Some(read);
    Ok(())
}

/// The ground text reads against at `amount` over the worst desktop: the
/// theme's ground mixed with white under a dark theme, black under a light
/// one, each `0xRRGGBB`.
pub fn worst_ground(ground: u32, dark: bool, amount: u8) -> u32 {
    let share = f32::from(amount.min(100)) / 100.0;
    let behind: u8 = if dark { 0xff } else { 0x00 };
    let channel = |shift: u32| {
        let own = f32::from(((ground >> shift) & 0xff) as u8);
        (own * (1.0 - share) + f32::from(behind) * share).round() as u32
    };
    (channel(16) << 16) | (channel(8) << 8) | channel(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_a_window_layer_and_lets_a_variant_win() {
        let mut notes = Vec::new();
        let mut window = None;
        read_window(
            &json!({ "see_through": 40, "look": "frosted", "grain": false, "glow": 1 }),
            "window",
            &mut window,
            &mut notes,
        )
        .unwrap();
        read_window(
            &json!({ "see_through": 20 }),
            "variants.light.window",
            &mut window,
            &mut notes,
        )
        .unwrap();
        let window = window.unwrap();
        assert_eq!(window.amount, 20);
        assert_eq!(window.look, Look::Frosted);
        assert!(!window.grain);
        assert!(window.edges, "unset keys keep their default");
        assert_eq!(
            notes,
            ["\"window.glow\" isn't something window takes; ignored"]
        );
    }

    #[test]
    fn refuses_what_it_cant_draw() {
        let mut window = None;
        let mut notes = Vec::new();
        assert!(
            read_window(
                &json!({ "see_through": 95 }),
                "window",
                &mut window,
                &mut notes
            )
            .is_err()
        );
        assert!(
            read_window(
                &json!({ "look": "glass" }),
                "window",
                &mut window,
                &mut notes
            )
            .is_err()
        );
        assert!(
            read_window(
                &json!({ "edges": "yes" }),
                "window",
                &mut window,
                &mut notes
            )
            .is_err()
        );
    }

    #[test]
    fn the_worst_ground_moves_toward_the_desktop() {
        assert_eq!(worst_ground(0x1e1f24, true, 0), 0x1e1f24);
        assert_eq!(worst_ground(0x000000, true, 100), 0xffffff);
        assert_eq!(worst_ground(0xffffff, false, 50), 0x808080);
    }
}
