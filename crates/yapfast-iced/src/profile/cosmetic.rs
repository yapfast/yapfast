//! A profile's effect and frame: the effect lies over the card, the DM's
//! panel and the account's popover, its still
//! at rest and its layers while the pointer is on it and pictures
//! play ([`pictures::plays`]), each layer from its start for its duration
//! and again after its delay when it loops, until the last that doesn't
//! loop ends; the frame's still layers lie round the card and past its
//! sides ([`Framed`]). Neither costs anything where the profile has none,
//! and the effect asks for no frame while it doesn't play: a tick falls due
//! only when a layer shows or goes, and the layers' own frames are their
//! pictures' ([`crate::animated::Animated`]).

use std::time::{Duration, Instant};

use iced::{
    Element, Length, Rectangle, Size, Task,
    widget::{Space, container, stack},
};
use yapfast_core::{
    application::AppState,
    chat::{EffectLayer, ProfileEffect},
};

use super::{Event, Mode, Profiles, Shown};
use crate::{
    app::Message,
    widgets::{FrameAnchor, FrameKind, FrameLayer, Framed, Pic},
};

/// How far a frame reaches past the card's sides: the card's and the full
/// profile's.
pub(super) const FRAME_SIDE: f32 = 12.0;
const FRAME_SIDE_LARGE: f32 = 16.0;
/// How much lower the full profile's top staple sits.
const FRAME_TOP_SHIFT: f32 = 8.0;
/// A window shorter than this leaves no room above the full profile for
/// its frame, which then doesn't show, as Discord's.
const FRAME_ROOM: f32 = 785.0;

/// Which profile surface's effect a pointer or a tick is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EffectPlace {
    /// A card, or the full profile's left column.
    Card,
    /// The card beside a one-to-one DM.
    Panel,
    /// The account's own card in its popover.
    Popover,
}

impl EffectPlace {
    fn slot(self) -> usize {
        match self {
            EffectPlace::Card => 0,
            EffectPlace::Panel => 1,
            EffectPlace::Popover => 2,
        }
    }
}

/// When each effect began to play, by [`EffectPlace`]; ticks carry the
/// generation they were asked in, so an old one does nothing.
#[derive(Default)]
pub struct EffectClock {
    since: [Option<Instant>; 3],
    /// When the pointer came onto each, which the wait for the layers
    /// counts from.
    pointed: [Option<Instant>; 3],
    /// When the pointer last came onto or left each, which its fade
    /// counts from.
    turned: [Option<Instant>; 3],
    generation: u64,
}

/// Whether a layer shows `time` milliseconds after the effect began.
fn layer_shown(layer: &EffectLayer, time: u64) -> bool {
    let Some(since) = time.checked_sub(u64::from(layer.start)) else {
        return false;
    };
    let duration = u64::from(layer.duration);
    let cycle = duration + u64::from(layer.loop_delay);
    (layer.looped || since <= duration)
        && (!layer.looped || layer.loop_delay == 0 || since % cycle.max(1) <= duration)
}

/// When the last layer that doesn't loop ends, and whether any loops.
fn end(effect: &ProfileEffect) -> (u64, bool) {
    let last = effect
        .layers
        .iter()
        .map(|layer| u64::from(layer.start) + u64::from(layer.duration))
        .max()
        .unwrap_or(0);
    (last, effect.layers.iter().any(|layer| layer.looped))
}

/// Whether the effect has played out `time` milliseconds in.
fn finished(effect: &ProfileEffect, time: u64) -> bool {
    let (last, loops) = end(effect);
    !loops && time > last
}

/// The next time after `time` that a layer shows or goes, or the effect
/// ends; none when nothing more changes.
fn next_change(effect: &ProfileEffect, time: u64) -> Option<u64> {
    let mut times = Vec::new();
    for layer in &effect.layers {
        let start = u64::from(layer.start);
        let duration = u64::from(layer.duration);
        times.push(start);
        if !layer.looped {
            times.push(start + duration + 1);
        } else if layer.loop_delay > 0 && time >= start {
            let cycle = duration + u64::from(layer.loop_delay);
            let into = start + (time - start) / cycle * cycle;
            times.extend([into + duration + 1, into + cycle]);
        }
    }
    let (last, loops) = end(effect);
    if !loops {
        times.push(last + 1);
    }
    times.into_iter().filter(|&at| at > time).min()
}

/// The effect a profile wears, when the profile switches show effects and
/// the core has fetched it.
pub(super) fn worn_effect<'a>(state: &'a AppState, shown: &Shown) -> Option<&'a ProfileEffect> {
    let sku = state
        .cosmetics
        .effect(shown.look.profile().effect.as_deref())?;
    state
        .profile_effects
        .iter()
        .find(|effect| effect.sku == sku)
        .map(|effect| &**effect)
}

/// The longest an effect's clock waits for its layers to come.
const LAYER_WAIT: Duration = Duration::from_secs(3);

/// How long an effect takes to fade as the pointer comes or goes, and how
/// faint it is under the pointer: Discord's `.profileEffects` has
/// `transition: opacity .6s ease-in-out` and `.hovered` `opacity: .35`.
const FADE: Duration = Duration::from_millis(600);
const HOVERED: f32 = 0.35;

/// The effect's opacity: easing to [`HOVERED`] since the pointer came
/// onto the card, and back to whole since it left.
pub(super) fn effect_opacity(pointed: bool, turned: Option<Instant>, now: Instant) -> f32 {
    let Some(turned) = turned else {
        return 1.0;
    };
    let t = (now.duration_since(turned).as_secs_f32() / FADE.as_secs_f32()).clamp(0.0, 1.0);
    // CSS's ease-in-out, closely enough.
    let eased = if t < 0.5 {
        2.0 * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(2) / 2.0
    };
    let (from, to) = if pointed {
        (1.0, HOVERED)
    } else {
        (HOVERED, 1.0)
    };
    from + (to - from) * eased
}

/// The effect's pictures to ask for: its still, and its layers while the
/// card is pointed at.
pub(super) fn effect_pictures(state: &AppState, shown: &Shown, pointed: bool) -> Vec<String> {
    let Some(effect) = worn_effect(state, shown) else {
        return Vec::new();
    };
    let mut urls: Vec<String> = effect.still.iter().cloned().collect();
    if pointed {
        urls.extend(effect.layers.iter().map(|layer| layer.src.clone()));
    }
    urls
}

/// The frame's pictures to ask for.
pub(super) fn frame_pictures(state: &AppState, shown: &Shown) -> Vec<String> {
    let profile = shown.look.profile();
    state
        .cosmetics
        .frame(Some(&profile.frame))
        .into_iter()
        .flat_map(|frame| frame.iter())
        .map(|layer| layer.src.clone())
        .collect()
}

impl Profiles {
    /// The pointer came onto a card or left it: its effect starts from the
    /// beginning, or stops. `place` is which card.
    pub(super) fn point_effect(
        &mut self,
        place: EffectPlace,
        pointed: bool,
        reduced_motion: bool,
        state: &AppState,
    ) -> Task<Message> {
        let slot = place.slot();
        let clock = &mut self.effect;
        if pointed == clock.since[slot].is_some() {
            return Task::none();
        }
        let since = pointed.then(Instant::now);
        clock.since[slot] = since;
        clock.pointed[slot] = since;
        // Reduce motion takes it there at once.
        let turned = Instant::now();
        clock.turned[slot] = if reduced_motion {
            turned.checked_sub(FADE)
        } else {
            Some(turned)
        };
        clock.generation += 1;
        let generation = clock.generation;
        self.effect_tick(generation, state)
    }

    /// A card opened or grew to the full profile: nothing points at it
    /// yet, so its effect rests until the pointer comes onto it.
    pub(super) fn unpoint_card(&mut self) {
        self.pointed = false;
        self.effect.since[EffectPlace::Card.slot()] = None;
        self.effect.generation += 1;
    }

    /// The account's card closed: its effect stops, and a tick asked for it
    /// does nothing. A generation already asked for stays valid for the
    /// other cards' effects.
    pub(super) fn unpoint_account(&mut self) {
        let slot = EffectPlace::Popover.slot();
        self.effect.since[slot] = None;
        self.effect.pointed[slot] = None;
        self.effect.turned[slot] = None;
    }

    /// A layer of a playing effect shows or goes now: the view takes it,
    /// and the next such time is asked for.
    pub(super) fn effect_tick(&mut self, generation: u64, state: &AppState) -> Task<Message> {
        if generation != self.effect.generation {
            return Task::none();
        }
        let now = Instant::now();
        let Self {
            shown,
            panel,
            account,
            effect,
            ..
        } = self;
        let account_shown = account.as_ref().map(|(_, shown)| shown);
        // As Discord's client, the clock waits until every layer has come,
        // or three seconds, so a layer that arrives late doesn't lose its
        // start; until then it starts again from now.
        let mut held = false;
        for (shown, place) in [
            (shown.as_ref(), EffectPlace::Card),
            (panel.as_ref(), EffectPlace::Panel),
            (account_shown, EffectPlace::Popover),
        ] {
            let slot = place.slot();
            let pointed = effect.pointed[slot];
            let (Some(shown), Some(start), Some(pointed)) =
                (shown, effect.since[slot].as_mut(), pointed)
            else {
                continue;
            };
            let Some(effect) = worn_effect(state, shown) else {
                continue;
            };
            let waiting = effect
                .layers
                .iter()
                .any(|layer| !state.pictures.contains_key(&layer.src));
            if waiting && now.duration_since(pointed) < LAYER_WAIT {
                *start = now;
                held = true;
            }
        }
        if held {
            return crate::after(
                Duration::from_millis(100),
                Message::Profile(Event::EffectTick(generation)),
            );
        }
        // A fade under way is drawn frame by frame, for its 0.6 s only, on
        // a card that wears an effect.
        let fading = [shown.as_ref(), panel.as_ref(), account_shown]
            .into_iter()
            .zip(effect.turned)
            .any(|(shown, turned)| {
                shown.and_then(|shown| worn_effect(state, shown)).is_some()
                    && turned.is_some_and(|turned| now.duration_since(turned) < FADE)
            });
        if fading {
            return crate::after(
                Duration::from_millis(16),
                Message::Profile(Event::EffectTick(generation)),
            );
        }
        let next = [
            (shown.as_ref(), effect.since[EffectPlace::Card.slot()]),
            (panel.as_ref(), effect.since[EffectPlace::Panel.slot()]),
            (account_shown, effect.since[EffectPlace::Popover.slot()]),
        ]
        .into_iter()
        .filter_map(|(shown, since)| {
            let effect = worn_effect(state, shown?)?;
            let time = now.duration_since(since?).as_millis() as u64;
            next_change(effect, time).map(|at| at - time)
        })
        .min();
        match next {
            Some(wait) => crate::after(
                Duration::from_millis(wait),
                Message::Profile(Event::EffectTick(generation)),
            ),
            None => Task::none(),
        }
    }
}

/// The card `card`, `width` wide, with its effect over it and its frame
/// round it, as `mode` shows them.
pub(super) fn dressed<'a>(
    ctx: crate::ctx::Ctx<'a>,
    shown: &'a Shown,
    mode: Mode,
    width: f32,
    card: Element<'a, Message>,
) -> Element<'a, Message> {
    let slot = match mode {
        Mode::Docked => EffectPlace::Panel.slot(),
        Mode::Card | Mode::Side => EffectPlace::Card.slot(),
    };
    let since = ctx.profiles.effect.since[slot];
    let card = if mode != Mode::Docked && !super::inks(ctx, &shown.look, mode).themed {
        crate::theme_art::surface_over(
            card,
            ctx,
            yapfast_core::themes::package::art::ArtSurface::CardOver,
        )
    } else {
        card
    };
    let card = if mode == Mode::Docked {
        crate::theme_effects::interactive(card, ctx)
    } else {
        crate::theme_effects::foil(
            card,
            ctx,
            yapfast_core::themes::package::art::FoilSurface::Card,
        )
    };
    let turned = ctx.profiles.effect.turned[slot];
    let opacity = effect_opacity(since.is_some(), turned, Instant::now());
    let card = match effect_view(ctx, shown, width, since, opacity) {
        Some(effect) => stack![card, effect].into(),
        None => card,
    };
    let framed = match mode {
        Mode::Card => true,
        Mode::Side => ctx.look.window.height > FRAME_ROOM,
        Mode::Docked => false,
    };
    match framed.then(|| frame_art(ctx, shown, mode, width)) {
        Some(layers) if !layers.is_empty() => {
            let (side, shift) = if mode.large() {
                (FRAME_SIDE_LARGE, FRAME_TOP_SHIFT)
            } else {
                (FRAME_SIDE, 0.0)
            };
            Framed::new(card, layers, side, shift).into()
        }
        _ => card,
    }
}

/// The account's own card in its popover: `card`, `width` wide, with the
/// account's effect over it and its frame round it, without a theme's card
/// surfaces, which the popover draws in its own ground. The result is always
/// a stack whose first child is `card`, so `Place::beside` finds the Switch
/// Accounts row by the same layout path with or without cosmetics.
pub(super) fn popover_dressed<'a>(
    ctx: crate::ctx::Ctx<'a>,
    shown: Option<&Shown>,
    width: f32,
    card: Element<'a, Message>,
) -> Element<'a, Message> {
    let slot = EffectPlace::Popover.slot();
    let since = ctx.profiles.effect.since[slot];
    let turned = ctx.profiles.effect.turned[slot];
    let opacity = effect_opacity(since.is_some(), turned, Instant::now());
    let effect = shown.and_then(|shown| effect_view(ctx, shown, width, since, opacity));
    let mut stack = stack![card];
    if let Some(effect) = effect {
        stack = stack.push(effect);
    }
    let card: Element<'a, Message> = stack.into();
    let Some(shown) = shown else {
        return card;
    };
    let layers = frame_art(ctx, shown, Mode::Card, width);
    if layers.is_empty() {
        card
    } else {
        Framed::new(card, layers, FRAME_SIDE, 0.0).into()
    }
}

/// Whether the pointer is on the account's popover card, whose effect plays
/// then.
pub(super) fn popover_pointed(ctx: crate::ctx::Ctx<'_>) -> bool {
    ctx.profiles.effect.pointed[EffectPlace::Popover.slot()].is_some()
}

/// The effect over a card `width` wide: its still at rest, its layers
/// showing `since` it began to play while pictures play and until it
/// has played out.
fn effect_view<'a>(
    ctx: crate::ctx::Ctx<'a>,
    shown: &Shown,
    width: f32,
    since: Option<Instant>,
    opacity: f32,
) -> Option<Element<'a, Message>> {
    if ctx
        .themes
        .content(
            &ctx.look.theme.id,
            ctx.layout.theme_content.contains(&ctx.look.theme.id),
        )
        .is_some_and(|c| c.profiles.effects == yapfast_core::themes::content::Shown::Hide)
    {
        return None;
    }
    let effect = worn_effect(ctx.state, shown).filter(|effect| !effect.layers.is_empty())?;
    let pictures = &ctx.state.pictures;
    let time = since.map(|since| since.elapsed().as_millis() as u64);
    let playing = ctx.plays_kind(crate::layout::AnimationKind::Other)
        && time.is_some_and(|time| !finished(effect, time));
    let tall = |url: &str| {
        let picture = pictures.get(url)?;
        (picture.width > 0).then(|| (width * picture.height as f32 / picture.width as f32).round())
    };
    let mut layers = stack![Space::new().width(Length::Fill).height(Length::Fill)];
    if playing {
        let time = time.unwrap_or_default();
        for layer in effect
            .layers
            .iter()
            .filter(|layer| layer_shown(layer, time))
        {
            let Some(height) = tall(&layer.src) else {
                continue;
            };
            let at = Rectangle::new(
                iced::Point::new(layer.x as f32, layer.y as f32),
                Size::new(width, height),
            );
            let size = Size::new(width, (at.y + height).max(1.0));
            if let Some(moving) = ctx.moving(&layer.src, size, at, false) {
                // The profile's hover clock controls all layers together.
                layers = layers.push(moving.on_hover(false).opacity(opacity));
            } else if let Some(still) = ctx.picture(&layer.src, width as u32, height as u32, false)
            {
                layers = layers.push(Pic::new(still, size).at(at).opacity(opacity));
            }
        }
    } else {
        let url = effect.still.as_deref()?;
        let height = tall(url)?;
        let still = ctx.picture(url, width as u32, height as u32, false)?;
        layers = layers.push(Pic::new(still, Size::new(width, height)).opacity(opacity));
    }
    Some(
        container(layers)
            .width(Length::Fill)
            .height(Length::Fill)
            .clip(true)
            .into(),
    )
}

/// The editor's tile of the effect worn: its still over a little
/// card, as Discord's tile shows it (a light panel, the name's and
/// bio's bars at the lower left), `size` big.
pub(super) fn effect_tile<'a>(
    ctx: crate::ctx::Ctx<'a>,
    shown: &Shown,
    size: Size,
) -> Option<Element<'a, Message>> {
    let effect = worn_effect(ctx.state, shown)?;
    if effect.still.is_none() && effect.layers.is_empty() {
        return None;
    }
    let bar = |x: f32, y: f32, width: f32, height: f32, radius: f32, colour: u32| {
        crate::controls::placed(
            container(Space::new())
                .width(size.width * width)
                .height(size.height * height)
                .style(move |_| crate::style::rounded(crate::style::hex(colour), radius)),
            size.width * x,
            size.height * y,
        )
    };
    let mut tile = stack![
        Space::new().width(size.width).height(size.height),
        bar(0.2, 0.12, 0.6, 0.38, 2.0, 0x8f8f93),
        bar(0.19, 0.81, 0.28, 0.06, 1.0, 0x4d4e63),
        bar(0.19, 0.9, 0.26, 0.07, 1.0, 0x414255),
    ];
    let still = effect.still.as_deref().and_then(|url| {
        let picture = ctx.state.pictures.get(url)?;
        let height = (size.width * picture.height as f32 / picture.width.max(1) as f32).round();
        let handle = ctx.picture(url, size.width as u32, height as u32, false)?;
        Some(Pic::new(handle, Size::new(size.width, height)))
    });
    if let Some(still) = still {
        tile = tile.push(container(still).height(size.height).clip(true));
    }
    Some(tile.into())
}

/// The frame's layers at the width it's drawn, `side` past each of the
/// card's sides; the full profile leaves out the staple at the foot,
/// as Discord's does.
fn frame_art(ctx: crate::ctx::Ctx<'_>, shown: &Shown, mode: Mode, width: f32) -> Vec<FrameLayer> {
    let state = ctx.state;
    let profile = shown.look.profile();
    let Some(frame) = state.cosmetics.frame(Some(&profile.frame)) else {
        return Vec::new();
    };
    let side = if mode.large() {
        FRAME_SIDE_LARGE
    } else {
        FRAME_SIDE
    };
    let across = width + 2.0 * side;
    frame
        .iter()
        .filter_map(|layer| {
            let kind = match layer.kind.as_str() {
                "staple" => FrameKind::Staple,
                "rail" => FrameKind::Rail,
                "border" => FrameKind::Border,
                _ => return None,
            };
            let anchor = match layer.anchor.as_str() {
                "bottom" => FrameAnchor::Bottom,
                "center" => FrameAnchor::Center,
                _ => FrameAnchor::Top,
            };
            if mode.large() && kind == FrameKind::Staple && anchor == FrameAnchor::Bottom {
                return None;
            }
            let picture = state.pictures.get(&layer.src)?;
            if picture.width == 0 {
                return None;
            }
            let height = (across * picture.height as f32 / picture.width as f32).round();
            let handle = ctx.picture(&layer.src, across as u32, height as u32, false)?;
            Some(FrameLayer {
                picture: handle,
                height,
                kind,
                anchor,
                front: layer.front,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layer(start: u32, duration: u32, looped: bool, loop_delay: u32) -> EffectLayer {
        EffectLayer {
            src: String::new(),
            x: 0,
            y: 0,
            start,
            duration,
            looped,
            loop_delay,
        }
    }

    /// The effect eases to 35% under the pointer over 0.6 s, and back,
    /// as Discord's `.profileEffects` transition does.
    #[test]
    fn an_effect_fades_under_the_pointer_and_back() {
        let at = Instant::now();
        let after = |ms: u64| at + Duration::from_millis(ms);
        assert_eq!(effect_opacity(false, None, at), 1.0, "at rest");
        assert_eq!(effect_opacity(true, Some(at), at), 1.0);
        assert!((effect_opacity(true, Some(at), after(300)) - 0.675).abs() < 0.01);
        assert!((effect_opacity(true, Some(at), after(600)) - HOVERED).abs() < 1e-5);
        assert_eq!(effect_opacity(false, Some(at), after(1000)), 1.0);
        assert!(effect_opacity(false, Some(at), after(100)) < 0.5);
    }

    #[test]
    fn layers_show_from_their_start_for_their_duration_and_again_when_they_loop() {
        let once = layer(100, 500, false, 0);
        assert!(!layer_shown(&once, 50));
        assert!(layer_shown(&once, 100) && layer_shown(&once, 600));
        assert!(!layer_shown(&once, 601));
        let again = layer(0, 400, true, 600);
        assert!(layer_shown(&again, 300));
        assert!(!layer_shown(&again, 700), "in its delay");
        assert!(layer_shown(&again, 1100), "the next round");
        let always = layer(0, 400, true, 0);
        assert!(layer_shown(&always, 5000));
    }

    #[test]
    fn ticks_fall_only_when_a_layer_shows_or_goes() {
        let effect = ProfileEffect {
            sku: "1".into(),
            still: None,
            layers: vec![layer(100, 500, false, 0), layer(200, 300, false, 0)],
        };
        assert_eq!(next_change(&effect, 0), Some(100));
        assert_eq!(next_change(&effect, 100), Some(200));
        assert_eq!(next_change(&effect, 200), Some(501));
        assert_eq!(next_change(&effect, 501), Some(601));
        assert!(finished(&effect, 601));
        assert_eq!(next_change(&effect, 601), None, "played out: no more ticks");
        // A layer that loops forever with no delay asks for nothing more
        // once it shows.
        let looping = ProfileEffect {
            layers: vec![layer(0, 400, true, 0)],
            ..effect
        };
        assert_eq!(next_change(&looping, 10), None);
        assert!(!finished(&looping, 100_000));
    }
}
