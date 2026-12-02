//! Appearance's see-through window: how much of the desktop shows through
//! the window's grounds, whether the desktop blurs what's behind it, and
//! the frosted finish over that, as themes' glass panes are finished
//! (`theme_art`'s glass). Text and what rises over the window (menus,
//! popouts, cards, tooltips) stay solid ([`crate::theme::Theme::see_through`]).
//!
//! The window is made transparent only while the amount is above 0, so the
//! default window is drawn as before. The blur is the desktop's: Yapfast
//! asks for it through the root crate's [`crate::Desktop::blur_behind`],
//! by the protocol each system offers, and where none does the frosted
//! finish shows alone over the clear window.

use std::sync::atomic::{AtomicU8, Ordering};

use iced::{
    Color, Element,
    advanced::{Renderer as _, renderer},
};

use crate::widgets::{At, GlassLook, Hooks, Renderer, Stateless, Wrap, draw_frost_edges};

/// What's behind the window, as the desktop draws it: clear, blurred or
/// frosted, as a theme's `window` layer names it.
pub use yapfast_core::themes::window::Look;

/// The material Windows 11 draws behind the window, the one blur setting a
/// system lets an app choose: Acrylic blurs strongest, Mica takes the
/// wallpaper's colour, faintly, and Mica Alt more of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Backdrop {
    #[default]
    Acrylic,
    Mica,
    MicaAlt,
}

impl Backdrop {
    pub const ALL: [Self; 3] = [Self::Acrylic, Self::Mica, Self::MicaAlt];
}

/// Appearance's See-through settings, kept in `layout.json` as
/// `see_through`: whether the theme's window look counts, and the person's
/// own, which counts otherwise ([`SeeThrough::with_theme`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct SeeThrough {
    /// The theme's `window` layer decides, where it has one (the default);
    /// off, the person's own below, solid included, on every theme.
    pub follow_theme: bool,
    /// How much of the desktop shows through the grounds, in percent; 0 is
    /// the solid window Yapfast always had.
    pub amount: u8,
    pub look: Look,
    /// The frost's light wash over the blur, in percent.
    pub tint: u8,
    /// The glass edges: a light line along the top and left and a soft
    /// shadow inside the edges.
    pub edges: bool,
    pub grain: bool,
    /// Each pane (the rail and lists, the conversation) is its own sheet of
    /// glass; off, the whole window is one.
    pub each_pane: bool,
    /// Windows' material behind the window.
    pub backdrop: Backdrop,
}

impl Default for SeeThrough {
    fn default() -> Self {
        Self {
            follow_theme: true,
            amount: 0,
            look: Look::Clear,
            tint: 40,
            edges: true,
            grain: true,
            each_pane: true,
            backdrop: Backdrop::Acrylic,
        }
    }
}

impl SeeThrough {
    /// What shows: the theme's window look while following it and it sets
    /// one, else the person's own. Windows' material stays the person's.
    pub fn with_theme(self, theme: Option<yapfast_core::themes::window::Window>) -> Self {
        match theme {
            Some(window) if self.follow_theme => Self {
                amount: window.amount,
                look: window.look,
                tint: window.frost,
                edges: window.edges,
                grain: window.grain,
                each_pane: window.each_pane,
                ..self
            },
            _ => self,
        }
    }

    /// Whether the window is made transparent: the amount is above 0, the
    /// system can show it ([`AVAILABLE`]) and the GPU draws it (the CPU
    /// renderer's buffer has no alpha).
    pub fn on(&self) -> bool {
        AVAILABLE && self.amount > 0 && crate::renderer::gpu()
    }

    /// The share of the desktop the grounds let through, 0 to 1.
    pub fn clear(&self) -> f32 {
        if self.on() {
            f32::from(self.amount.min(100)) / 100.0
        } else {
            0.0
        }
    }

    /// What the desktop is asked to draw behind the window: nothing while
    /// it's solid or clear.
    pub fn asked(&self) -> Option<Backdrop> {
        (self.on() && self.look.blurs()).then_some(self.backdrop)
    }

    pub fn frosted(&self) -> bool {
        self.on() && self.look == Look::Frosted
    }
}

/// Whether the window can show the desktop through it on this system. Not
/// on Windows yet: wgpu 27 makes the Direct3D 12 surface from the window's
/// HWND (`Dx12SwapchainKind::DxgiFromHwnd`, iced_wgpu's default), and that
/// swapchain is only ever opaque, so the faded grounds would show without
/// their alpha instead of the desktop. A swapchain made from a
/// DirectComposition visual (`DxgiFromVisual`) takes alpha; tried on real
/// Windows, it would bring See-through back there.
pub const AVAILABLE: bool = !cfg!(windows);

/// What the desktop said of blurring behind the window, the last time it
/// was asked: 0 not asked, 1 it blurs, 2 it can't.
static BLUR: AtomicU8 = AtomicU8::new(0);

/// Whether the desktop blurs behind the window, if it was asked.
pub fn blur_supported() -> Option<bool> {
    match BLUR.load(Ordering::Relaxed) {
        1 => Some(true),
        2 => Some(false),
        _ => None,
    }
}

pub fn heard_blur(supported: Option<bool>) {
    BLUR.store(
        match supported {
            Some(true) => 1,
            Some(false) => 2,
            None => 0,
        },
        Ordering::Relaxed,
    );
}

/// `content`, a pane of the see-through window, frosted as `see` asks: the
/// wash and grain under it, the glass edges over it. As it was otherwise.
pub fn frost<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    see: &SeeThrough,
    theme: &crate::theme::Theme,
) -> Element<'a, M> {
    let content = content.into();
    if !see.frosted() {
        return content;
    }
    let tint = f32::from(see.tint.min(100)) / 100.0;
    // White frost on a dark theme, a darker one on a light theme, as the
    // theme's own washes are.
    let wash = theme.wash(if theme.dark { 0.14 } else { 0.22 } * tint);
    let look = see.edges.then(|| GlassLook {
        ground: Color::TRANSPARENT.into(),
        opacity: 0.0,
        radii: [0.0; 4],
        rim: Some((theme.wash(if theme.dark { 0.07 } else { 0.12 }), 1.0)),
        highlight: Some(Color {
            a: if theme.dark { 0.28 } else { 0.7 },
            ..Color::WHITE
        }),
        inset: Some((
            Color {
                a: if theme.dark { 0.22 } else { 0.08 },
                ..Color::BLACK
            },
            10.0,
        )),
    });
    let grain = see
        .grain
        .then(|| theme.wash(if theme.dark { 0.09 } else { 0.12 }));
    Wrap::new(content, Frost { wash, grain, look }).into()
}

/// A frosted pane's finish, drawn round its child.
struct Frost {
    wash: Color,
    grain: Option<Color>,
    look: Option<GlassLook>,
}

impl<M> Hooks<M> for Frost {
    type State = Stateless;

    fn draw(
        &self,
        _state: &Stateless,
        renderer: &mut Renderer,
        at: At,
        child: &mut dyn FnMut(&mut Renderer),
    ) {
        let pane = at.bounds;
        if self.wash.a > 0.0 {
            renderer.fill_quad(
                renderer::Quad {
                    bounds: pane,
                    ..Default::default()
                },
                self.wash,
            );
        }
        if let Some(colour) = self.grain {
            crate::theme_art::grain(renderer, pane, colour);
            // The grain is a layer of its own; the pane's content goes in
            // one over it, so the grain lies under the words.
            renderer.with_layer(at.viewport, |renderer| child(renderer));
        } else {
            child(renderer);
        }
        if let Some(look) = &self.look {
            draw_frost_edges(renderer, pane, look);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_theme_counts_while_followed_and_the_persons_own_otherwise() {
        use yapfast_core::themes::window::Window;
        let frosted = Window {
            amount: 40,
            look: Look::Frosted,
            frost: 60,
            ..Window::default()
        };
        let own = SeeThrough {
            amount: 20,
            look: Look::Clear,
            ..SeeThrough::default()
        };
        // Followed, the theme's look shows; Windows' material stays yours.
        let shown = own.with_theme(Some(frosted));
        assert_eq!(
            (shown.amount, shown.look, shown.tint),
            (40, Look::Frosted, 60)
        );
        assert_eq!(shown.backdrop, own.backdrop);
        // A theme without one leaves yours.
        assert_eq!(own.with_theme(None), own);
        // Your own wins on every theme, solid included.
        let solid = SeeThrough {
            follow_theme: false,
            amount: 0,
            ..SeeThrough::default()
        };
        assert_eq!(solid.with_theme(Some(frosted)).amount, 0);
    }

    #[test]
    fn off_by_default_and_read_from_a_partial_layout() {
        let stock = SeeThrough::default();
        assert_eq!(stock.amount, 0);
        assert!(stock.follow_theme);
        assert_eq!(stock.clear(), 0.0);
        assert_eq!(stock.asked(), None);
        assert!(!stock.frosted());
        let kept: SeeThrough = serde_json::from_str(r#"{"amount":30,"look":"frosted"}"#).unwrap();
        assert_eq!(kept.amount, 30);
        assert_eq!(kept.look, Look::Frosted);
        assert_eq!(kept.tint, 40);
        assert!(kept.each_pane && kept.edges && kept.grain);
        assert_eq!(kept.backdrop, Backdrop::Acrylic);
    }
}
