//! The client's widgets around one child hand it on whole: what the child
//! shows over the window (a tooltip) shows through every one of them.

use std::cell::Cell;

use iced::{
    Color, Element, Point, Rectangle, Settings, Size,
    widget::{container, image::Handle, text, tooltip},
};
use iced_test::Simulator;

use crate::{
    app::Message,
    widgets::{
        Above, Autoscroll, AutoscrollLook, Below, Corner, CtrlWheel, Drags, FitWidth, Framed,
        Overhang, RightPress, Scrub, Spot, Watch, Whole,
    },
};

/// A box with a tooltip under it.
fn tipped<'a>() -> Element<'a, Message> {
    let tip = container(text("the tip"))
        .padding(8)
        .style(|_| container::Style {
            background: Some(Color::WHITE.into()),
            ..Default::default()
        });
    tooltip(
        container(text("box")).width(80).height(40),
        tip,
        tooltip::Position::Bottom,
    )
    .into()
}

#[test]
fn every_wrapper_shows_its_childs_tooltip() {
    let spot = Cell::new(Rectangle::default());
    let pressed = Cell::new(Point::ORIGIN);
    let picture = Handle::from_rgba(1, 1, vec![0; 4]);
    let look = AutoscrollLook {
        ground: Color::BLACK,
        edge: Color::BLACK,
        dot: Color::BLACK,
        up: picture.clone(),
        down: picture,
    };
    let wrapped: Vec<(&str, Element<'_, Message>)> = vec![
        ("Above", Above::new(tipped(), 4.0).into()),
        ("Below", Below::new(tipped(), 10.0).into()),
        ("Watch", Watch::new(tipped(), None, None).into()),
        (
            "RightPress",
            RightPress::new(tipped(), |_| Message::Menu(crate::menus::Event::Close)).into(),
        ),
        ("Corner", Corner::new(tipped(), 0.0, 0.0).into()),
        ("Spot", Spot::new(tipped(), &spot).into()),
        (
            "RightPress::spot",
            RightPress::spot(tipped(), &pressed).into(),
        ),
        (
            "Drags",
            Drags::new(tipped())
                .click(Message::Menu(crate::menus::Event::Close))
                .into(),
        ),
        (
            "CtrlWheel",
            CtrlWheel::new(
                tipped(),
                |_: &mut (), _| Some(Message::Menu(crate::menus::Event::Close)),
                |_| {},
            )
            .into(),
        ),
        ("Autoscroll", Autoscroll::new(tipped(), &[], look).into()),
        ("Framed", Framed::new(tipped(), Vec::new(), 0.0, 0.0).into()),
        ("FitWidth", FitWidth::new(tipped()).into()),
        (
            "Scrub",
            Scrub::new(tipped(), |_| Message::Menu(crate::menus::Event::Close)).into(),
        ),
    ];
    for (name, element) in wrapped {
        let mut ui = Simulator::with_size(
            Settings::default(),
            Size::new(300.0, 200.0),
            container(container(element).width(80)).padding(20),
        );
        // In the box, shifted or not; the tooltip comes under it.
        let over = Point::new(60.0, 45.0);
        let under = Rectangle::new(Point::new(20.0, 60.0), Size::new(200.0, 60.0));
        assert!(
            super::hover_draws(&mut ui, over, under),
            "{name}'s child's tooltip"
        );
    }
}

#[test]
fn an_overhanging_ring_reaches_as_far_past_its_avatar_on_every_side() {
    use iced::widget::{Space, stack};
    let green = Color::from_rgb(0.0, 1.0, 0.0);
    // A 22 px avatar at 10, 10 and a 28 px ring 3 px up and left of it,
    // as a speaker's in the voice list.
    let avatar = container(Space::new())
        .width(22)
        .height(22)
        .style(|_| container::Style {
            background: Some(Color::from_rgb(1.0, 0.0, 0.0).into()),
            ..Default::default()
        });
    let ring = container(Space::new())
        .width(28)
        .height(28)
        .style(move |_| container::Style {
            border: iced::Border {
                color: green,
                width: 2.0,
                radius: 0.0.into(),
            },
            ..Default::default()
        });
    let view = container(stack![avatar, Overhang::new(ring, -3.0, -3.0)]).padding(10);
    let mut ui = Simulator::with_size(Settings::default(), Size::new(60.0, 60.0), view);
    let (width, height, pixels) = super::drawn(&mut ui);
    let green_at = |x: u32, y: u32| {
        let at = ((y * width + x) * 4) as usize;
        pixels[at..at + 3] == [0, 255, 0]
    };
    let xs: Vec<u32> = (0..width)
        .filter(|&x| (0..height).any(|y| green_at(x, y)))
        .collect();
    let ys: Vec<u32> = (0..height)
        .filter(|&y| (0..width).any(|x| green_at(x, y)))
        .collect();
    // Drawn at twice the size: 7 to 35 px is 14 to 70.
    assert_eq!((xs[0], xs[xs.len() - 1] + 1), (14, 70), "left to right");
    assert_eq!((ys[0], ys[ys.len() - 1] + 1), (14, 70), "top to bottom");
}

#[test]
fn a_whole_banner_leaves_what_is_under_it_on_the_pixel_grid() {
    use iced::widget::column;
    let red = Color::from_rgb(1.0, 0.0, 0.0);
    // A 14 px line is 18.2 px tall: the banner 32.2 px, unrounded.
    let banner = container(text("a banner").size(14))
        .padding(7)
        .width(200)
        .style(move |_| container::Style {
            background: Some(red.into()),
            ..Default::default()
        });
    let view = column![Whole::new(banner), text("below")];
    let mut ui = Simulator::with_size(Settings::default(), Size::new(200.0, 100.0), view);
    let below = ui.find("below").expect("the text under it");
    let top = below.visible_bounds().expect("in view").y;
    assert_eq!(top, 33.0, "on the next whole pixel");
    // The banner's own ground fills the sliver it grew by.
    let (width, _, pixels) = super::drawn(&mut ui);
    let at = |x: usize, y: usize| &pixels[(y * width as usize + x) * 4..][..3];
    assert_eq!(at(20, 65), [255, 0, 0], "32.5 px down, the banner's");
}

#[test]
fn a_held_scrub_seeks_again_only_where_it_moved_along() {
    let scrub = Scrub::new(container(text("wave")).width(80).height(40), |at| {
        Message::Menu(crate::menus::Event::Scrolled(at))
    });
    let mut ui = Simulator::with_size(
        Settings::default(),
        Size::new(300.0, 200.0),
        container(scrub).padding(20),
    );
    let moved = |ui: &mut Simulator<'_, Message>, to: Point| {
        ui.point_at(to);
        ui.simulate([iced::Event::Mouse(iced::mouse::Event::CursorMoved {
            position: to,
        })]);
    };
    moved(&mut ui, Point::new(40.0, 30.0));
    ui.simulate([iced::Event::Mouse(iced::mouse::Event::ButtonPressed(
        iced::mouse::Button::Left,
    ))]);
    // Up and down along the same place, then across.
    moved(&mut ui, Point::new(40.0, 50.0));
    moved(&mut ui, Point::new(40.0, 25.0));
    moved(&mut ui, Point::new(80.0, 25.0));
    let seeks: Vec<f32> = ui
        .into_messages()
        .filter_map(|message| match message {
            Message::Menu(crate::menus::Event::Scrolled(at)) => Some(at),
            _ => None,
        })
        .collect();
    assert_eq!(seeks, [0.25, 0.75]);
}

#[test]
fn a_card_at_the_pointer_opens_below_it_while_it_fits() {
    use crate::widgets::{Anchor, Place};
    // 100 px tall at y 90: its foot at 190, inside the 8 px margin of a
    // 200 px window.
    let card: iced::widget::Container<'_, Message> = container(text("card")).width(100).height(100);
    let place = Place::new(card, Point::new(10.0, 90.0), 8.0).anchor(Anchor::Pointer);
    let mut ui = Simulator::with_size(Settings::default(), Size::new(300.0, 200.0), place);
    let card = ui.find("card").expect("the card");
    assert_eq!(card.visible_bounds().expect("shown").y, 90.0);
}

#[test]
fn a_card_at_the_pointer_opens_on_the_side_with_room() {
    use crate::widgets::{Anchor, Place};
    let card = |x: f32, width: f32| -> Element<'_, Message> {
        let card = container(text("card")).width(width).height(50);
        Place::new(card, Point::new(x, 20.0), 8.0)
            .anchor(Anchor::Pointer)
            .into()
    };
    let window = Size::new(300.0, 200.0);
    let left_edge = |x, width| {
        let mut ui = Simulator::with_size(Settings::default(), window, card(x, width));
        let card = ui.find("card").expect("the card");
        card.bounds().x
    };
    assert_eq!(left_edge(192.0, 100.0), 192.0, "it just fits on the right");
    assert_eq!(
        left_edge(193.0, 100.0),
        93.0,
        "its right edge at the pointer"
    );
    assert_eq!(left_edge(150.0, 200.0), 92.0, "neither side has room");
}

/// Discord's outline on a sidebar sharing a rounded pane's right side
/// (a glass gap): its top and left edges, the top one bending round the
/// pane's corner, and no line down the right.
#[test]
fn the_sidebar_outline_draws_no_right_edge_in_a_rounded_pane() {
    super::install_fonts();
    let red = Color::from_rgb(1.0, 0.0, 0.0);
    let sidebar = crate::theme_art::top_left_edges(
        iced::widget::Space::new()
            .width(iced::Length::Fill)
            .height(iced::Length::Fill)
            .into(),
        red,
        1.0,
        12.0,
    );
    let navigation: Element<'_, Message> = iced::widget::row![
        iced::widget::Space::new()
            .width(50)
            .height(iced::Length::Fill),
        sidebar
    ]
    .width(250)
    .height(300)
    .into();
    let pane: Element<'_, Message> =
        crate::widgets::Wrap::new(navigation, crate::widgets::Pane { radius: 16.0 }).into();
    let mut ui = Simulator::with_size(Settings::default(), Size::new(250.0, 300.0), pane);
    let (width, _, rgba) = super::drawn(&mut ui);
    // Drawn at twice the size: any red in the pixels round the point.
    let height = rgba.len() / 4 / width as usize;
    let reddish = |x: f32, y: f32| {
        let (x, y) = ((x * 2.0) as usize, (y * 2.0) as usize);
        (y.saturating_sub(2)..(y + 3).min(height)).any(|row| {
            (x.saturating_sub(2)..(x + 3).min(width as usize)).any(|column| {
                let at = (row * width as usize + column) * 4;
                rgba[at] > 128 && rgba[at + 1] < 100
            })
        })
    };
    assert!(reddish(150.0, 0.0), "the top edge");
    assert!(reddish(50.0, 150.0), "the left edge");
    assert!(!reddish(249.0, 150.0), "no right edge");
    assert!(!reddish(150.0, 299.0), "no bottom edge");
}
