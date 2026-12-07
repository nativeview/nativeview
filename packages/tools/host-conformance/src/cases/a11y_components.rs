//! Accessibility roles/labels and core interactive component semantics + paint conformance cases.

use nativeview_abi::InteractionEvent::Press;
use nativeview_store::Length;
use nativeview_tables::tables::{
    Accessibility, AlignItems, AriaRole, AriaTriState, FlexDirection, Interaction, JustifyContent, Layout, TextContent,
    Visual,
};

use super::{BLUE, GREEN, H, RED, TRACK, W, WHITE, background, pad, pressable, sized};
use crate::builder::CaseBuilder;
use crate::model::CaseVector;

pub(super) fn cases() -> Vec<CaseVector> {
    vec![a11y_roles_labels(), components_interactive_controls_a11y_and_paint(), components_progress_bar_value_and_paint()]
}

fn a11y_roles_labels() -> CaseVector {
    let mut c = CaseBuilder::new("a11y/roles_labels", W, H);
    let n = c.frame(|tx| {
        let button = pressable(tx, 120.0, 40.0);
        tx.edit::<Accessibility>(button).role(Some(AriaRole::Button)).label("Submit");
        let heading = sized(tx, 200.0, 30.0);
        tx.edit::<TextContent>(heading).text("Settings");
        tx.edit::<Accessibility>(heading).role(Some(AriaRole::Heading)).label("Settings").level(Some(1));
        let check = sized(tx, 24.0, 24.0);
        tx.edit::<Interaction>(check).listen(Press);
        tx.edit::<Accessibility>(check).role(Some(AriaRole::Checkbox)).label("Agree");
        let image = sized(tx, 48.0, 48.0);
        tx.edit::<Accessibility>(image).role(Some(AriaRole::Image)).label("Logo");
        background(tx, &[heading, button, check, image]);
        (button, heading, check, image)
    });
    c.expect_a11y(n.0, AriaRole::Button, "Submit")
        .expect_a11y(n.1, AriaRole::Heading, "Settings")
        .expect_a11y(n.2, AriaRole::Checkbox, "Agree")
        .expect_a11y(n.3, AriaRole::Image, "Logo");
    // Relabel through a delta frame.
    c.frame(|tx| {
        tx.edit::<Accessibility>(n.0).label("Send");
    });
    c.expect_a11y(n.0, AriaRole::Button, "Send");
    c.finish()
}

fn components_interactive_controls_a11y_and_paint() -> CaseVector {
    let mut c = CaseBuilder::new("components/interactive_controls_a11y_and_paint", W, H);
    let (sw, sw_thumb, radio, radio_dot) = c.frame(|tx| {
        let col = sized(tx, 260.0, 180.0);
        tx.edit::<Layout>(col)
            .flex_direction(FlexDirection::Column)
            .align_items(AlignItems::FlexStart)
            .row_gap(Length::points(16.0));
        pad(tx, col, 12.0);

        // Switch control: track (80x36) with left-aligned thumb (28x28) when off.
        let sw = sized(tx, 80.0, 36.0);
        tx.edit::<Layout>(sw)
            .flex_direction(FlexDirection::Row)
            .justify_content(JustifyContent::FlexStart)
            .align_items(AlignItems::Center);
        pad(tx, sw, 4.0);
        tx.edit::<Visual>(sw).background(RED).border_radius(18.0);
        tx.edit::<Interaction>(sw).listen(Press);
        tx.edit::<Accessibility>(sw)
            .role(Some(AriaRole::Switch))
            .label("Dark mode off")
            .checked(Some(AriaTriState::False));
        let sw_thumb = sized(tx, 28.0, 28.0);
        tx.edit::<Visual>(sw_thumb).background(WHITE).border_radius(14.0);
        tx.set_children(sw, &[sw_thumb]);

        // Radio control: outer ring (36x36) + center dot (16x16, initially matching track).
        let radio = sized(tx, 36.0, 36.0);
        tx.edit::<Layout>(radio).justify_content(JustifyContent::Center).align_items(AlignItems::Center);
        tx.edit::<Visual>(radio).background(TRACK).border_radius(18.0);
        tx.edit::<Interaction>(radio).listen(Press);
        tx.edit::<Accessibility>(radio)
            .role(Some(AriaRole::Radio))
            .label("Standard")
            .checked(Some(AriaTriState::False));
        let radio_dot = sized(tx, 16.0, 16.0);
        tx.edit::<Visual>(radio_dot).background(TRACK).border_radius(8.0);
        tx.set_children(radio, &[radio_dot]);

        tx.set_children(col, &[sw, radio]);
        background(tx, &[col]);
        (sw, sw_thumb, radio, radio_dot)
    });
    let sr = c.rect(sw);
    // Initial: Switch off (checked=false, thumb left WHITE, right track RED); Radio unselected (checked=false, center TRACK).
    c.expect_a11y(sw, AriaRole::Switch, "Dark mode off")
        .expect_a11y_checked(sw, AriaTriState::False)
        .expect_a11y(radio, AriaRole::Radio, "Standard")
        .expect_a11y_checked(radio, AriaTriState::False)
        .expect_pixel_at(sw_thumb, WHITE)
        .expect_pixel(sr.x + sr.width - 14.0, sr.y + sr.height * 0.5, RED)
        .expect_pixel_at(radio_dot, TRACK);
    // Click switch -> Press arrives -> app toggles switch on (GREEN track, thumb moves right, checked=true).
    c.click_node(sw).expect_events(&[(sw, Press)]);
    c.frame(|tx| {
        tx.edit::<Layout>(sw).justify_content(JustifyContent::FlexEnd);
        tx.edit::<Visual>(sw).background(GREEN);
        tx.edit::<Accessibility>(sw).label("Dark mode on").checked(Some(AriaTriState::True));
    });
    c.expect_frames(&[sw_thumb])
        .expect_a11y(sw, AriaRole::Switch, "Dark mode on")
        .expect_a11y_checked(sw, AriaTriState::True)
        .expect_pixel_at(sw_thumb, WHITE)
        .expect_pixel(sr.x + 14.0, sr.y + sr.height * 0.5, GREEN);
    // Click radio -> Press arrives -> app selects radio (center dot paints BLUE, checked=true).
    c.click_node(radio).expect_events(&[(radio, Press)]);
    c.frame(|tx| {
        tx.edit::<Visual>(radio_dot).background(BLUE);
        tx.edit::<Accessibility>(radio).label("Standard selected").checked(Some(AriaTriState::True));
    });
    c.expect_a11y(radio, AriaRole::Radio, "Standard selected")
        .expect_a11y_checked(radio, AriaTriState::True)
        .expect_pixel_at(radio_dot, BLUE);
    c.finish()
}

fn components_progress_bar_value_and_paint() -> CaseVector {
    let mut c = CaseBuilder::new("components/progress_bar_value_and_paint", W, H);
    let (track, fill, advance) = c.frame(|tx| {
        let col = sized(tx, 260.0, 140.0);
        tx.edit::<Layout>(col)
            .flex_direction(FlexDirection::Column)
            .align_items(AlignItems::FlexStart)
            .row_gap(Length::points(16.0));
        pad(tx, col, 16.0);

        let track = sized(tx, 200.0, 24.0);
        tx.edit::<Layout>(track).flex_direction(FlexDirection::Row).align_items(AlignItems::Stretch);
        tx.edit::<Visual>(track).background(TRACK);
        tx.edit::<Accessibility>(track)
            .role(Some(AriaRole::ProgressBar))
            .label("Upload progress")
            .value_min(Some(0.0))
            .value_max(Some(100.0))
            .value_now(Some(25.0));
        let fill = tx.create();
        tx.edit::<Layout>(fill).width(Length::percent(25.0)).height(Length::percent(100.0));
        tx.edit::<Visual>(fill).background(BLUE);
        tx.set_children(track, &[fill]);

        let advance = pressable(tx, 120.0, 36.0);
        tx.edit::<Accessibility>(advance).role(Some(AriaRole::Button)).label("Advance 25%");

        tx.set_children(col, &[track, advance]);
        background(tx, &[col]);
        (track, fill, advance)
    });
    let tr = c.rect(track);
    let cy = tr.y + tr.height * 0.5;
    // Initial 25% (50px filled): ProgressBar role + value_now=25, 25px inside is BLUE, 100px is TRACK.
    c.expect_frames(&[track, fill])
        .expect_a11y(track, AriaRole::ProgressBar, "Upload progress")
        .expect_a11y_value(track, 25.0)
        .expect_a11y(advance, AriaRole::Button, "Advance 25%")
        .expect_pixel(tr.x + 25.0, cy, BLUE)
        .expect_pixel(tr.x + 100.0, cy, TRACK);
    // Click Advance -> delta updates progress fill to 75% (150px), value_now=75, and GREEN.
    c.click_node(advance).expect_events(&[(advance, Press)]);
    c.frame(|tx| {
        tx.edit::<Layout>(fill).width(Length::percent(75.0));
        tx.edit::<Visual>(fill).background(GREEN);
        tx.edit::<Accessibility>(track).value_now(Some(75.0));
        tx.edit::<Accessibility>(advance).label("Advance 75%");
    });
    c.expect_frames(&[fill])
        .expect_a11y(track, AriaRole::ProgressBar, "Upload progress")
        .expect_a11y_value(track, 75.0)
        .expect_a11y(advance, AriaRole::Button, "Advance 75%")
        .expect_pixel(tr.x + 100.0, cy, GREEN)
        .expect_pixel(tr.x + 175.0, cy, TRACK);
    c.finish()
}
