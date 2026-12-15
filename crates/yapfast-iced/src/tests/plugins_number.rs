//! A plugin's number field in the window: its steppers and its range, as
//! Limitless Screenshare's frame rate uses them.

use super::*;
use iced::keyboard::{Key, key::Named};

/// A dialog with one number cell, `max` the most it takes and `value` what
/// the plugin gave it.
fn number_dialog(app: &mut App, value: &str, max: u32) {
    draw(
        app,
        Slot::Dialog,
        &format!(
            r#"{{ "rows": [{{ "cells": [{{ "kind": "title", "text": "Stream quality" }}] }},
                          {{ "cells": [{{ "kind": "number", "id": "fps", "text": "Frame rate",
                                          "value": "{value}", "min": 1, "max": {max}, "step": 1 }}] }}] }}"#
        ),
    );
}

fn field() -> iced::widget::Id {
    iced::widget::Id::new("plugin-number-fps")
}

/// Types `text` into the number field, then presses Enter in it.
fn type_and_submit(app: &mut App, text: &str) {
    interact(app, |ui| {
        ui.click(field()).expect("the number field");
        ui.typewrite(text);
    });
    interact(app, |ui| {
        ui.click(field()).expect("the number field");
        ui.tap_key(Key::Named(Named::Enter));
    });
}

/// The minus and plus buttons move what the field shows, and the plugin's
/// drawing stays as it was (a plugin that keeps the number without drawing
/// again isn't left showing the old one).
#[test]
fn the_steppers_of_a_plugins_number_show_the_new_value() {
    let (mut app, _data) = preview();
    let source = folder_plugin();
    load(&mut app, source.path());
    number_dialog(&mut app, "60", 120);
    assert!(shows(&app, "60"), "starts on the plugin's number");
    interact(&mut app, |ui| {
        ui.click("+").expect("the plus button");
    });
    assert!(shows(&app, "61"), "plus adds the step");
    interact(&mut app, |ui| {
        ui.click("+").expect("the plus button");
    });
    assert!(shows(&app, "62"), "and again from what shows");
    interact(&mut app, |ui| {
        ui.click("\u{2212}").expect("the minus button");
    });
    interact(&mut app, |ui| {
        ui.click("\u{2212}").expect("the minus button");
    });
    interact(&mut app, |ui| {
        ui.click("\u{2212}").expect("the minus button");
    });
    assert!(shows(&app, "59"), "minus takes the step off");
}

/// With the plugin's own range (Limitless Screenshare's 1 to 120) a typed 90
/// is kept and a number past the end stops at 120; under the stock 60 a
/// number typed above that is brought back to 60. The steppers stop at the
/// same ends.
#[test]
fn a_typed_number_is_kept_within_the_range_the_plugin_gave() {
    let (mut app, _data) = preview();
    let source = folder_plugin();
    load(&mut app, source.path());
    // The plugin's range of 120: 90 stays and plus goes on from it.
    number_dialog(&mut app, "", 120);
    type_and_submit(&mut app, "90");
    assert!(shows(&app, "90"), "90 is within 1 to 120");
    interact(&mut app, |ui| {
        ui.click("+").expect("the plus button");
    });
    assert!(shows(&app, "91"));
    // 914 is past the end: it stops at 120, and plus stays there.
    type_and_submit(&mut app, "4");
    assert!(shows(&app, "120"), "914 stops at the range's end");
    interact(&mut app, |ui| {
        ui.click("+").expect("the plus button");
    });
    assert!(shows(&app, "120"), "plus stops at the range's end");
    // The same number under a range that stops at 60 is brought to 60.
    number_dialog(&mut app, "", 60);
    type_and_submit(&mut app, "");
    assert!(shows(&app, "60"), "a range of 60 holds 120 to 60");
    interact(&mut app, |ui| {
        ui.click("\u{2212}").expect("the minus button");
    });
    assert!(shows(&app, "59"));
}
