//! NativeView `view!` mount, reactive `tex` update, and ARIA spoken-label tests.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{ColorRgba, FrameId, SurfaceId};
use nativeview_math::{MathDisplayMode, MathRenderMode, MathView, MathViewProps, math_view};
use nativeview_reactive::Signal;
use nativeview_store::Rgba;
use nativeview_style::TypedStyle;
use nativeview_tables::layout_ext::LayoutDirection;
use nativeview_tables::tables::{
    Accessibility, AlignSelf, AriaRole, Direction, Layout, TextContent, Typography,
    register_core_tables,
};
use nativeview_view::{Node, ReactiveSurface, view};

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
    let img_node = store.live_nodes().find(|&id| {
        store.try_row::<Accessibility>(id).is_some_and(|a| {
            a.role() == Some(AriaRole::Image)
                && !a.hidden()
                && a.label().contains("square root of b squared minus 4 a c")
        })
    });
    assert!(
        img_node.is_some(),
        "expected visible AriaRole::Image root with spoken math label"
    );

    let hidden_wrapper = store.live_nodes().find(|&id| {
        store
            .try_row::<Accessibility>(id)
            .is_some_and(|a| a.hidden())
    });
    assert!(
        hidden_wrapper.is_some(),
        "expected aria-hidden visual subtree wrapper so screen readers do not double-read symbols"
    );

    // Every decorative TextContent leaf must be nested beneath an aria-hidden ancestor.
    let mut text_count = 0usize;
    for id in store.live_nodes() {
        if store.try_row::<TextContent>(id).is_some() {
            text_count += 1;
            let mut cur = Some(id);
            let mut has_hidden_ancestor = false;
            while let Some(node_id) = cur {
                if store
                    .try_row::<Accessibility>(node_id)
                    .is_some_and(|a| a.hidden())
                {
                    has_hidden_ancestor = true;
                    break;
                }
                cur = store.parent(node_id);
            }
            assert!(
                has_hidden_ancestor,
                "decorative text node {id:?} must have an aria-hidden ancestor"
            );
        }
    }
    assert!(text_count > 0, "expected decorative native text nodes");

    let has_radical_text = store.live_nodes().any(|id| {
        store
            .try_row::<TextContent>(id)
            .is_some_and(|t| t.text().contains('√') || t.text().contains('±'))
    });
    assert!(
        has_radical_text,
        "expected native text nodes for rendered equation"
    );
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
        store
            .try_row::<TextContent>(id)
            .is_some_and(|t| t.text().contains('∑'))
    }));
    assert!(store.live_nodes().any(|id| {
        store
            .try_row::<TextContent>(id)
            .is_some_and(|t| t.text().contains('∫'))
    }));
    assert!(store.live_nodes().any(|id| {
        store
            .try_row::<TextContent>(id)
            .is_some_and(|t| t.text().contains('ℝ'))
    }));
}

#[test]
fn math_view_compact_mode_script_alignment_currentcolor_and_matrix_columns() {
    register_core_tables();

    // Compact mode tightens inline script/fraction font size compared to Native mode.
    let mut native_inline = ReactiveSurface::new(SurfaceId::from_raw_or_null(5), || {
        MathView::builder()
            .tex(r"\frac{a}{b} + x^2")
            .display(MathDisplayMode::Inline)
            .font_size(20.0)
            .mode(MathRenderMode::Native)
            .build()
    });
    native_inline.reconcile(FrameId(1));

    let mut compact_inline = ReactiveSurface::new(SurfaceId::from_raw_or_null(6), || {
        MathView::builder()
            .tex(r"\frac{a}{b} + x^2")
            .display(MathDisplayMode::Inline)
            .font_size(20.0)
            .mode(MathRenderMode::Compact)
            .build()
    });
    compact_inline.reconcile(FrameId(1));

    let find_text_font_size = |surface: &ReactiveSurface, target: &str| -> f32 {
        let store = surface.store();
        store
            .live_nodes()
            .find_map(|id| {
                store
                    .try_row::<TextContent>(id)
                    .filter(|t| t.text() == target)
                    .and_then(|_| store.try_row::<Typography>(id))
                    .map(|t| t.font_size())
            })
            .unwrap_or(0.0)
    };
    assert!(
        find_text_font_size(&compact_inline, "a") < find_text_font_size(&native_inline, "a"),
        "Compact inline fraction must use tighter font size than Native"
    );
    assert!(
        find_text_font_size(&compact_inline, "2") < find_text_font_size(&native_inline, "2"),
        "Compact inline script must use tighter font size than Native"
    );

    // Single sup aligns FlexStart, single sub aligns FlexEnd, and currentcolor resets color.
    let mut scripts_and_color = ReactiveSurface::new(SurfaceId::from_raw_or_null(7), || {
        MathView::builder()
            .tex(r"x^2 + y_i + \textcolor{red}{a + \textcolor{currentcolor}{b}}")
            .display(MathDisplayMode::Display)
            .build()
    });
    scripts_and_color.reconcile(FrameId(1));
    let store = scripts_and_color.store();
    let has_flex_start = store.live_nodes().any(|id| {
        store
            .try_row::<Layout>(id)
            .is_some_and(|l| l.align_self() == AlignSelf::FlexStart)
    });
    let has_flex_end = store.live_nodes().any(|id| {
        store
            .try_row::<Layout>(id)
            .is_some_and(|l| l.align_self() == AlignSelf::FlexEnd)
    });
    assert!(has_flex_start, "single superscript must align FlexStart");
    assert!(has_flex_end, "single subscript must align FlexEnd");

    let a_color = store.live_nodes().find_map(|id| {
        store
            .try_row::<TextContent>(id)
            .filter(|t| t.text() == "a")
            .and_then(|_| store.try_row::<Typography>(id))
            .map(|t| t.color())
    });
    let b_color = store.live_nodes().find_map(|id| {
        store
            .try_row::<TextContent>(id)
            .filter(|t| t.text() == "b")
            .and_then(|_| store.try_row::<Typography>(id))
            .map(|t| t.color())
    });
    assert_eq!(a_color, Some(Rgba::new(255, 0, 0, 255)));
    assert_ne!(
        b_color,
        Some(Rgba::new(255, 0, 0, 255)),
        "\\textcolor{{currentcolor}} must reset color inside outer \\textcolor{{red}}"
    );

    // Equalized matrix column widths: column 0 cells in row 0 (`100`) and row 1 (`1`) share min_width.
    let mut matrix_surface = ReactiveSurface::new(SurfaceId::from_raw_or_null(8), || {
        MathView::builder()
            .tex(r"\begin{pmatrix} 100 & a \\ 1 & b \end{pmatrix}")
            .display(MathDisplayMode::Display)
            .build()
    });
    matrix_surface.reconcile(FrameId(1));
    let mstore = matrix_surface.store();
    let cell_min_width_for = |target: &str| {
        let text_id = mstore.live_nodes().find(|&id| {
            mstore
                .try_row::<TextContent>(id)
                .is_some_and(|t| t.text() == target)
        })?;
        let cell_id = mstore.parent(text_id)?;
        mstore.try_row::<Layout>(cell_id).map(|l| l.min_width())
    };
    let w_100 = cell_min_width_for("100");
    let w_1 = cell_min_width_for("1");
    assert!(
        w_100.is_some() && w_100 == w_1,
        "matrix col 0 min_widths must match: {w_100:?} vs {w_1:?}"
    );
}

#[test]
fn math_view_forces_ltr_direction_inside_rtl_container() {
    register_core_tables();
    let mut surface = ReactiveSurface::new(SurfaceId::from_raw_or_null(9), || {
        Node::new()
            .style(TypedStyle::col().direction(LayoutDirection::Rtl))
            .child(
                MathView::builder()
                    .tex(r"\frac{a}{b} + x^2 = y")
                    .display(MathDisplayMode::Display)
                    .test_id(Some("rtl-guarded-math".to_owned()))
                    .build(),
            )
    });
    surface.reconcile(FrameId(1));

    let store = surface.store();
    let math_id = store
        .live_nodes()
        .find(|&id| {
            store
                .try_row::<Accessibility>(id)
                .is_some_and(|a| a.role() == Some(AriaRole::Image))
        })
        .expect("MathView root node");
    let layout = store.try_row::<Layout>(math_id).expect("MathView layout");
    assert_eq!(
        layout.direction(),
        Direction::Ltr,
        "MathView must force Direction::Ltr even inside an RTL parent"
    );
}
