use nativeview_tables::tables::OverlayLayer;
use nativeview_web_html::{ClosedBy, PopoverMode};

use super::OverlaySpec;
use crate::positioning::{Placement, PositionOptions};

fn anchored(layer: OverlayLayer) -> OverlaySpec {
    OverlaySpec::anchored(
        layer,
        "t".to_owned(),
        true,
        PositionOptions::new(Placement::Bottom),
    )
}

#[test]
fn popover_mode_derives_from_overlay_flags() {
    assert_eq!(
        anchored(OverlayLayer::Popover).html_popover_mode(),
        PopoverMode::Auto
    );
    assert_eq!(
        anchored(OverlayLayer::Menu).html_popover_mode(),
        PopoverMode::Auto
    );
    assert_eq!(
        anchored(OverlayLayer::Hint).html_popover_mode(),
        PopoverMode::Hint
    );
    let sticky = anchored(OverlayLayer::Popover).with_close_on_escape(false);
    assert_eq!(sticky.html_popover_mode(), PopoverMode::Manual);
    assert!(sticky.options.light_dismiss_on(sticky.layer));
    // A hover card: hint layer (opening it never closes an `auto` popover) that an outside
    // press still closes.
    let card = anchored(OverlayLayer::Hint).with_light_dismiss(true);
    assert_eq!(card.html_popover_mode(), PopoverMode::Hint);
    assert!(card.options.light_dismiss_on(card.layer));
    assert!(
        !anchored(OverlayLayer::Hint)
            .options
            .light_dismiss_on(OverlayLayer::Hint)
    );
    assert_eq!(
        anchored(OverlayLayer::Hint)
            .with_close_on_escape(false)
            .html_popover_mode(),
        PopoverMode::Manual
    );
    let toast = OverlaySpec::manual_popover(true);
    assert_eq!(toast.html_popover_mode(), PopoverMode::Manual);
    assert!(!toast.options.light_dismiss_on(toast.layer));
}

#[test]
fn dialog_closed_by_derives_from_overlay_flags() {
    let cases = [
        ((true, true), ClosedBy::Any),
        ((false, true), ClosedBy::CloseRequest),
        ((true, false), ClosedBy::None),
        ((false, false), ClosedBy::None),
    ];
    for ((backdrop, escape), want) in cases {
        let spec = OverlaySpec::modal(true, backdrop, escape, Default::default());
        assert_eq!(
            spec.html_closed_by(),
            want,
            "backdrop={backdrop} escape={escape}"
        );
        assert_eq!(spec.options.light_dismiss_on(spec.layer), backdrop);
    }
}
