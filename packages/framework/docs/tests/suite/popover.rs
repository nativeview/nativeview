//! [`Popover`] asks the host for an OS popover only when the host declared one
//! (`NV_HOST_CAP_NATIVE_OVERLAY`): every other host, native toolkit or not, gets the opaque card.

use nativeview_abi::{ColorRgba, Key64, NV_HOST_CAP_NATIVE_OVERLAY};
use nativeview_docs::Popover;
use nativeview_interop::traits::{HostToolkit, PlatformOs, RealizedTables, TraitOverrides};
use nativeview_tables::tables::{Overlay, OverlayPresentation, Visual};
use nativeview_view::{Node, Text, TraitScope};

use crate::common::DocsHarness;

/// What the opened panel asks of the host, and whether it draws its own background and border.
#[derive(Debug, PartialEq)]
struct Panel {
    presentation: OverlayPresentation,
    background: bool,
    border: bool,
}

/// Mounts a docs [`Popover`] under `toolkit` with the host keys `realized` (`None`: the host
/// reported nothing), opens it, and reads the panel.
fn open_panel(toolkit: HostToolkit, realized: Option<Vec<u64>>) -> Panel {
    let mut h = DocsHarness::mount_view(move || {
        let mut overrides = TraitOverrides::new()
            .with::<PlatformOs>(PlatformOs::MacOs)
            .with::<HostToolkit>(toolkit);
        if let Some(keys) = realized {
            overrides = overrides.with::<RealizedTables>(RealizedTables::from_keys(keys));
        }
        let popover = Popover::new("settings", "Settings");
        TraitScope::new(overrides, popover.build(Node::new().child(Text("Settings")), || Text("Panel")))
    });
    assert!(h.maybe_find("settings-panel").is_none(), "closed at rest");
    h.press("settings-toggle");
    let panel = h.find("settings-panel");
    let store = h.surface.store();
    let overlay = store.try_row::<Overlay>(panel).expect("panel is an overlay");
    let visual = store.try_row::<Visual>(panel).expect("panel visual");
    Panel {
        presentation: overlay.presentation(),
        background: ColorRgba::from(visual.background()).a > 0,
        border: visual.border_width() > 0.0 && ColorRgba::from(visual.border_color()).a > 0,
    }
}

const DRAWN: Panel = Panel { presentation: OverlayPresentation::Inline, background: true, border: true };

#[test]
fn native_toolkits_without_a_popover_presenter_keep_the_drawn_card() {
    // Toolkits that declare their leaf tables but no presenter: SwiftUI on tvOS / watchOS, Compose,
    // GTK, Qt, Win32 and Flutter.
    for toolkit in [
        HostToolkit::SwiftUi,
        HostToolkit::AndroidCompose,
        HostToolkit::Gtk,
        HostToolkit::Qt,
        HostToolkit::Win32,
        HostToolkit::Flutter,
    ] {
        let leaf_tables = vec![Key64::of("nv.select").0];
        assert_eq!(open_panel(toolkit, Some(leaf_tables)), DRAWN, "{toolkit:?}");
    }
}

#[test]
fn a_host_that_declares_native_overlays_presents_the_panel_natively() {
    for toolkit in [HostToolkit::AppKit, HostToolkit::UiKit, HostToolkit::SwiftUi] {
        let panel = open_panel(toolkit, Some(vec![NV_HOST_CAP_NATIVE_OVERLAY.0]));
        assert_eq!(
            panel,
            Panel { presentation: OverlayPresentation::Native, background: false, border: false },
            "{toolkit:?}: the OS popover draws the chrome"
        );
    }
}

#[test]
fn no_host_report_draws_the_card() {
    assert_eq!(open_panel(HostToolkit::AppKit, None), DRAWN, "unreported AppKit fails closed");
    assert_eq!(open_panel(HostToolkit::Headless, None), DRAWN, "headless");
}
