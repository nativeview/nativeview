//! Integration tests for Option A safe-by-default consumable safe-area architecture:
//! - [`SafeArea`] masking + consumption (zero double-padding)
//! - [`AppShell`] slot-aware bleeding (`top: Navbar`, `bottom`, body, full-bleed opt-out)
//! - Reactive rotation updates through nested `TraitValueScope` (`portrait -> landscape -> desktop`)
//! - [`Navbar`], [`Sheet`], [`BottomSheet`], and [`KeyboardAvoidingView`] safe-area defaults
//! - [`use_window_safe_area_insets`] escape hatch inside consumed scopes

use std::cell::RefCell;

use nativeview_abi::EdgeInsets;
use nativeview_interop::traits::{ReactiveTraitStore, SafeAreaEdges, SafeAreaInsets, TraitStore};
use nativeview_reactive::Signal;
use nativeview_ui::{
    use_safe_area_insets, use_window_safe_area_insets, AppBrand, Appearance, AppShell,
    KeyboardAvoidingView, Navbar, SafeArea, ThemeConfig, ThemeProvider,
};
use nativeview_view::{component, view, AnyView, Text, TraitProvider, View};

use crate::common::UiHarness;

thread_local! {
    static SAFE_STORE: RefCell<Option<ReactiveTraitStore>> = const { RefCell::new(None) };
}

fn format_insets(i: SafeAreaInsets) -> String {
    format!("{}:{}:{}:{}", i.top, i.right, i.bottom, i.left)
}

#[component]
fn InsetReadout(#[prop(default = "readout")] test_id: &'static str) -> impl View {
    Text(move || format_insets(use_safe_area_insets())).test_id(test_id)
}

#[component]
fn WindowInsetReadout(#[prop(default = "window-readout")] test_id: &'static str) -> impl View {
    Text(move || format_insets(use_window_safe_area_insets())).test_id(test_id)
}

fn with_safe_area_store<F, V>(initial: SafeAreaInsets, body: F) -> impl View
where
    F: FnOnce() -> V,
    V: View + 'static,
{
    let mut raw = TraitStore::new();
    raw.set::<SafeAreaInsets>(initial);
    let store = ReactiveTraitStore::new_root(raw);
    SAFE_STORE.with(|slot| *slot.borrow_mut() = Some(store.clone()));
    let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);
    TraitProvider::new(store, ThemeProvider::new().theme(theme).children(body()))
}

#[test]
fn app_shell_default_applies_safe_area_and_prevents_double_padding_across_rotations() {
    SAFE_STORE.with(|s| *s.borrow_mut() = None);
    let mut h = UiHarness::new(|| {
        with_safe_area_store(SafeAreaInsets::new(59.0, 0.0, 34.0, 0.0), || {
            view! {
                AppShell(
                    test_id: "shell",
                    top: AnyView::new(view! {
                        Navbar(test_id: "nav") {
                            InsetReadout(test_id: "nav-inner-insets")
                        }
                    }),
                ) {
                    InsetReadout(test_id: "body-insets")
                    WindowInsetReadout(test_id: "body-window-insets")
                    SafeArea(test_id: "nested-safe") {
                        Text("Nested")
                    }
                }
            }
        })
    });
    let store = SAFE_STORE
        .with(|s| s.borrow().clone())
        .expect("trait store");

    // 1. Portrait Dynamic Island (top=59, bottom=34):
    //    - Navbar bleeds behind Dynamic Island and adds top=59 to its base vertical padding.
    let nav_pad = h.padding(h.find("nav"));
    assert!(
        nav_pad.top >= 59.0,
        "Navbar top padding must clear Dynamic Island (>= 59), got {}",
        nav_pad.top
    );
    let base_x = nav_pad.left;
    assert_eq!(base_x, 12.0);
    assert_eq!(nav_pad.right, base_x);
    //    - Navbar consumes TOP | HORIZONTAL for its own children (bottom=0 from AppShell top slot).
    assert_eq!(h.text_of("nav-inner-insets"), "0:0:0:0");
    //    - Body skips TOP (owned by Navbar), applies BOTTOM=34, and consumes ALL for descendants.
    assert_eq!(h.text_of("body-insets"), "0:0:0:0");
    assert_eq!(
        h.text_of("body-window-insets"),
        "59:0:34:0",
        "use_window_safe_area_insets must expose raw OS insets inside consumed scope"
    );
    //    - Nested SafeArea inside body sees ZERO (zero double-padding!).
    assert_eq!(h.padding(h.find("nested-safe")), EdgeInsets::all(0.0));

    // 2. Rotate to landscape (top=0, right=59, bottom=21, left=59):
    //    Reactive TraitValueScope MUST re-evaluate against parent store (never stale).
    h.surface.in_root_scope(|| {
        assert!(store.set::<SafeAreaInsets>(SafeAreaInsets::new(0.0, 59.0, 21.0, 59.0)));
    });
    h.render();
    let nav_land = h.padding(h.find("nav"));
    assert!(
        nav_land.top < 20.0,
        "landscape Navbar top padding should drop back to base, got {}",
        nav_land.top
    );
    assert_eq!(nav_land.left, base_x + 59.0);
    assert_eq!(nav_land.right, base_x + 59.0);
    assert_eq!(h.text_of("body-insets"), "0:0:0:0");
    assert_eq!(h.text_of("body-window-insets"), "0:59:21:59");
    assert_eq!(h.padding(h.find("nested-safe")), EdgeInsets::all(0.0));

    // 3. Desktop / zero insets: everything collapses back to clean base spacing.
    h.surface.in_root_scope(|| {
        assert!(store.set::<SafeAreaInsets>(SafeAreaInsets::ZERO));
    });
    h.render();
    let nav_desk = h.padding(h.find("nav"));
    assert_eq!(nav_desk.left, base_x);
    assert_eq!(nav_desk.right, base_x);
    assert_eq!(h.text_of("body-window-insets"), "0:0:0:0");
}

#[test]
fn app_shell_full_bleed_opt_out_preserves_unconsumed_insets_for_floating_safe_area() {
    SAFE_STORE.with(|s| *s.borrow_mut() = None);
    let h = UiHarness::new(|| {
        with_safe_area_store(SafeAreaInsets::new(59.0, 0.0, 34.0, 0.0), || {
            view! {
                AppShell(
                    test_id: "full-bleed-shell",
                    safe_area: SafeAreaEdges::NONE,
                ) {
                    InsetReadout(test_id: "unconsumed-insets")
                    SafeArea(
                        test_id: "floating-hud",
                        edges: SafeAreaEdges::TOP | SafeAreaEdges::HORIZONTAL,
                        base_padding: EdgeInsets::all(8.0),
                    ) {
                        InsetReadout(test_id: "hud-inner-insets")
                    }
                }
            }
        })
    });

    // Opting out of AppShell safe_area leaves all OS insets unconsumed for descendants.
    assert_eq!(h.text_of("unconsumed-insets"), "59:0:34:0");
    // Floating HUD applies TOP (59 + 8 = 67) while preserving base_padding=8 on other sides.
    assert_eq!(
        h.padding(h.find("floating-hud")),
        EdgeInsets {
            top: 67.0,
            right: 8.0,
            bottom: 8.0,
            left: 8.0,
        }
    );
    // Inside the HUD, TOP is consumed while BOTTOM (34) remains unconsumed.
    assert_eq!(h.text_of("hud-inner-insets"), "0:0:34:0");
}

#[test]
fn keyboard_avoiding_view_consumes_bottom_safe_area_only_when_included() {
    SAFE_STORE.with(|s| *s.borrow_mut() = None);
    let h = UiHarness::new(|| {
        with_safe_area_store(SafeAreaInsets::new(47.0, 0.0, 34.0, 0.0), || {
            view! {
                Node {
                    KeyboardAvoidingView(test_id: "kav-inc", include_safe_area: true) {
                        InsetReadout(test_id: "kav-inc-inner")
                        SafeArea(test_id: "kav-inc-nested", edges: SafeAreaEdges::BOTTOM) {
                            Text("Inside")
                        }
                    }
                    KeyboardAvoidingView(test_id: "kav-exc", include_safe_area: false) {
                        InsetReadout(test_id: "kav-exc-inner")
                    }
                }
            }
        })
    });

    assert_eq!(h.padding(h.find("kav-inc")).bottom, 34.0);
    assert_eq!(h.text_of("kav-inc-inner"), "47:0:0:0");
    assert_eq!(h.padding(h.find("kav-inc-nested")).bottom, 0.0);

    assert_eq!(h.padding(h.find("kav-exc")).bottom, 0.0);
    assert_eq!(h.text_of("kav-exc-inner"), "47:0:34:0");
}

#[cfg(feature = "overlays")]
#[test]
fn sheet_and_bottom_sheet_respect_and_consume_safe_area_by_default() {
    use nativeview_ui::{BottomSheet, Sheet, SheetSide};

    SAFE_STORE.with(|s| *s.borrow_mut() = None);
    let h = UiHarness::new(|| {
        with_safe_area_store(SafeAreaInsets::new(59.0, 20.0, 34.0, 16.0), || {
            let open = Signal::new(true);
            view! {
                Node {
                    Sheet(open: open, side: SheetSide::Left, test_id: "left-sheet") {
                        InsetReadout(test_id: "left-sheet-inner")
                    }
                    BottomSheet(open: open, test_id: "bot-sheet") {
                        InsetReadout(test_id: "bot-sheet-inner")
                    }
                }
            }
        })
    });

    // Left sheet pads TOP=59, BOTTOM=34, LEFT=16 (NOT RIGHT=20!) and consumes TOP|BOTTOM|LEFT.
    assert_eq!(
        h.padding(h.find("left-sheet")),
        EdgeInsets {
            top: 59.0,
            right: 0.0,
            bottom: 34.0,
            left: 16.0,
        }
    );
    assert_eq!(h.text_of("left-sheet-inner"), "0:20:0:0");

    // BottomSheet adds BOTTOM=34, LEFT=16, RIGHT=20 on top of theme.spacing.lg (24.0), leaving TOP=59.
    let bs_id = h.find("bot-sheet");
    let bs_pad = h.padding(bs_id);
    assert_eq!(
        bs_pad,
        EdgeInsets {
            top: bs_pad.top,
            right: bs_pad.top + 20.0,
            bottom: bs_pad.top + 34.0,
            left: bs_pad.top + 16.0,
        }
    );
    assert!(bs_pad.top > 0.0, "BottomSheet should retain theme base padding");
    assert_eq!(h.text_of("bot-sheet-inner"), "59:0:0:0");
}
