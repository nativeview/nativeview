//! NativeView `view!` mount, reactive `tex` update, and ARIA spoken-label tests.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{ColorRgba, FrameId, SurfaceId};
use nativeview_math::{math_view, MathDisplayMode, MathRenderMode, MathView, MathViewProps};
use nativeview_reactive::Signal;
use nativeview_tables::tables::{register_core_tables, Accessibility, AriaRole, TextContent};
use nativeview_view::{view, ReactiveSurface};

#[test]
fn math_view_mounts_and_sets_accessible_spoken_label() {
    register_core_tables();
    let mut surface = ReactiveSurface::new(SurfaceId::from_raw_or_null(1), || {
        view! {
            MathView(
                tex: r"\frac{-b \pm \sqrt{b^2 - 4ac}}{2a}",
                display: MathDisplayMode::Display,
                font_size: 20.0,
                color: Some(ColorRgba::rgb(20, 24, 31)),
                test_id: Some("quad-eq".to_owned()),
            )
        }
    });
    surface.reconcile(FrameId(1));

    let store = surface.store();
    let has_img_aria = store.live_nodes().any(|id| {
        store.try_row::<Accessibility>(id).is_some_and(|a| {
            a.role() == Some(AriaRole::Image)
                && a.label().contains("square root of b squared minus 4 a c")
        })
    });
    assert!(has_img_aria, "expected AriaRole::Image with spoken math label");

    let has_radical_text = store.live_nodes().any(|id| {
        store
            .try_row::<TextContent>(id)
            .is_some_and(|t| t.text().contains('√') || t.text().contains('±'))
    });
    assert!(has_radical_text, "expected native text nodes for rendered equation");
}

#[test]
fn math_view_reacts_to_tex_signal_updates_and_updates_aria() {
    register_core_tables();
    let tex_slot: Rc<Cell<Option<Signal<String>>>> = Rc::new(Cell::new(None));
    let slot = Rc::clone(&tex_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::from_raw_or_null(2), move || {
        let tex = Signal::new(r"x^2".to_owned());
        slot.set(Some(tex));
        MathView::builder()
            .tex(move || tex.get())
            .display(MathDisplayMode::Inline)
            .build()
    });

    surface.reconcile(FrameId(1));
    let initial_spoken = surface.store().live_nodes().find_map(|id| {
        surface
            .store()
            .try_row::<Accessibility>(id)
            .filter(|a| a.role() == Some(AriaRole::Image))
            .map(|a| a.label().to_owned())
    });
    assert_eq!(initial_spoken.as_deref(), Some("x squared"));

    {
        let _enter = surface.runtime().enter();
        if let Some(sig) = tex_slot.get() {
            sig.set(r"\sqrt[3]{y}".to_owned());
        }
    }
    let changes = surface.reconcile(FrameId(2));
    assert!(!changes.is_empty());

    let updated_spoken = surface.store().live_nodes().find_map(|id| {
        surface
            .store()
            .try_row::<Accessibility>(id)
            .filter(|a| a.role() == Some(AriaRole::Image))
            .map(|a| a.label().to_owned())
    });
    assert_eq!(updated_spoken.as_deref(), Some("cube root of y"));
}

#[test]
fn math_view_props_helper_and_aria_override_work() {
    register_core_tables();
    let mut surface = ReactiveSurface::new(SurfaceId::from_raw_or_null(3), || {
        math_view(
            MathViewProps::new(r"\begin{pmatrix} a & b \\ c & d \end{pmatrix}")
                .display(MathDisplayMode::Display)
                .font_size(16.0)
                .color(ColorRgba::rgb(10, 10, 10))
                .mode(MathRenderMode::Compact)
                .aria_label("custom matrix label")
                .test_id("matrix-eq"),
        )
    });
    surface.reconcile(FrameId(1));

    let label = surface.store().live_nodes().find_map(|id| {
        surface
            .store()
            .try_row::<Accessibility>(id)
            .filter(|a| a.role() == Some(AriaRole::Image))
            .map(|a| a.label().to_owned())
    });
    assert_eq!(label.as_deref(), Some("custom matrix label"));
}

#[test]
fn math_view_renders_big_ops_accents_styles_colors_and_cases() {
    register_core_tables();
    let mut surface = ReactiveSurface::new(SurfaceId::from_raw_or_null(4), || {
        MathView::builder()
            .tex(r"\sum_{k=1}^n \vec{v}_k + \int_0^1 \hat{x}\,dx + \textcolor{#2563eb}{\mathbb{R}} + \begin{cases} 1 & x \geq 0 \\ 0 & x < 0 \end{cases}")
            .display(MathDisplayMode::Display)
            .build()
    });
    surface.reconcile(FrameId(1));

    let store = surface.store();
    assert!(store.live_nodes().any(|id| {
        store.try_row::<TextContent>(id).is_some_and(|t| t.text().contains('∑'))
    }));
    assert!(store.live_nodes().any(|id| {
        store.try_row::<TextContent>(id).is_some_and(|t| t.text().contains('∫'))
    }));
    assert!(store.live_nodes().any(|id| {
        store.try_row::<TextContent>(id).is_some_and(|t| t.text().contains('ℝ'))
    }));
}
