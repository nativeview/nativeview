//! OS-native leaves follow the app's `ThemeProvider` scheme (their host widgets and the menus and
//! pickers they open), not the OS appearance; outside a provider they keep following the OS. The
//! provider declares it once on a layout-transparent ancestor, so bare leaves keep no `Visual` row.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_interop::traits::{HostToolkit, PlatformOs, RealizedTables, TraitOverrides};
use nativeview_reactive::LocalSignal;
use nativeview_tables::tables::{ColorSchemeHint, Visual};
use nativeview_ui::prelude::*;
use nativeview_view::{AnyView, TraitScope};

use super::{all_leaf_keys, controls_view, leaf_states_in};
use crate::common::UiHarness;

fn native(view: AnyView) -> AnyView {
    AnyView::new(TraitScope::new(
        TraitOverrides::new()
            .with::<PlatformOs>(PlatformOs::Android)
            .with::<HostToolkit>(HostToolkit::AndroidCompose)
            .with::<RealizedTables>(RealizedTables::from_keys(all_leaf_keys())),
        view,
    ))
}

/// The scheme a host resolves for each leaf: the nearest `Visual::color_scheme` that is not
/// `Auto`, walking up from the leaf (Android `effectiveColorScheme`, C++
/// `resolve_effective_is_dark`, CSS `color-scheme` inheritance).
fn schemes(h: &UiHarness) -> Vec<(&'static str, ColorSchemeHint)> {
    let store = h.surface.store();
    let effective = |mut node| loop {
        let hint = store.try_row::<Visual>(node).map_or(ColorSchemeHint::Auto, |v| v.color_scheme());
        if hint != ColorSchemeHint::Auto {
            return hint;
        }
        match store.parent(node) {
            Some(p) if p != node => node = p,
            _ => return ColorSchemeHint::Auto,
        }
    };
    leaf_states_of(h).into_iter().map(|id| (id, effective(h.find(id)))).collect()
}

fn leaf_states_of(h: &UiHarness) -> Vec<&'static str> {
    let ids = leaf_states_in(h.surface.store());
    for (id, is_native) in &ids {
        assert!(is_native, "{id} mounts its OS-native leaf");
    }
    ids.into_iter().map(|(id, _)| id).collect()
}

#[test]
fn native_leaves_follow_the_theme_provider_scheme() {
    let slot: Rc<Cell<Option<LocalSignal<bool>>>> = Rc::default();
    let out = Rc::clone(&slot);
    let mut h = UiHarness::new(move || {
        let dark = LocalSignal::new(true);
        out.set(Some(dark));
        native(AnyView::new(
            ThemeProvider::builder()
                .theme(move || if dark.get() { Theme::DARK } else { Theme::LIGHT })
                .children(controls_view(None))
                .build(),
        ))
    });
    for (id, scheme) in schemes(&h) {
        assert_eq!(scheme, ColorSchemeHint::Dark, "{id} under a dark theme");
    }

    let dark = slot.get().expect("the view ran");
    h.surface.in_root_scope(|| dark.set(false));
    h.render();
    for (id, scheme) in schemes(&h) {
        assert_eq!(scheme, ColorSchemeHint::Light, "{id} after switching to the light theme");
    }
}

#[test]
fn native_leaves_without_a_theme_provider_follow_the_os() {
    let h = UiHarness::new(|| native(controls_view(None)));
    for (id, scheme) in schemes(&h) {
        assert_eq!(scheme, ColorSchemeHint::Auto, "{id} without a ThemeProvider");
    }
}
