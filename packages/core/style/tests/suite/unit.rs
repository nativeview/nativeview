//! Comprehensive unit tests for `nativeview-style`:
//! - `Arc::make_mut` sharing on `state_rules`, `responsive`, `container_rules`
//! - `StyleOverrideMask` masking across `LayoutMask`, `StyleMask`, `LayoutExtMask`, color channels,
//!   `Transform`, and `ShowOn` during both `apply_to_tx_with_prev` and `clear_diff_from`
//! - `StyleExtension` apply & clear with masked color channels
//! - `Style` type alias, clamping, merging, and M0 zero-clone resource setters.

use std::any::Any;
use std::sync::{Arc, Mutex};

use nativeview_abi::num::MAX_STYLE_SCALAR;
use nativeview_abi::{ColorRgba, Dimension};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba, Transaction};
use nativeview_tables::container::ContainerQuery;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::layout_ext::GridTrack;
use nativeview_tables::paint::{BackgroundFill, GradientStop};
use nativeview_tables::tables::{
    register_core_tables, BackgroundFillRes, BoxShadow, BoxShadows, Display, FlexWrap, FontStyle,
    GridLayout, GridTracks, Interaction, Layout, Overflow, OverflowAnchor, OverflowWrap,
    OverscrollBehavior, PointerCaptureMode, PointerEvents, Responsive, Scroll, ScrollAxes,
    TextAlign, TextDecoration, Transform, Typography, UserSelect, Visual, WhiteSpace,
};
use nativeview_tables::interaction::CursorKind;
use nativeview_tables::transform::Transform2D;
use nativeview_tables::StylePatchExt;

use nativeview_style::{
    pack_media_query, Style, StyleExtension, StyleOverrideMask, TypedStyle, E_DISPLAY, E_GRID_COLS,
    E_MAR_INLINE_END, E_MAR_INLINE_START, E_PAD_INLINE_END, E_PAD_INLINE_START, L_GAP, L_MAR_LEFT,
    L_MAR_RIGHT, L_PAD_LEFT, L_PAD_RIGHT, L_WIDTH, OVERRIDE_BACKGROUND_FILL, OVERRIDE_BOX_SHADOWS,
    OVERRIDE_CAPTURE_MODE, OVERRIDE_CONTAINER_RULES, OVERRIDE_CURSOR, OVERRIDE_FLEX_WRAP,
    OVERRIDE_FONT_FAMILY, OVERRIDE_FONT_STYLE, OVERRIDE_FONT_WEIGHT, OVERRIDE_LETTER_SPACING,
    OVERRIDE_LINE_HEIGHT,
    OVERRIDE_OVERFLOW_ANCHOR, OVERRIDE_OVERFLOW_WRAP, OVERRIDE_OVERFLOW_X, OVERRIDE_OVERFLOW_Y,
    OVERRIDE_OVERSCROLL_X, OVERRIDE_OVERSCROLL_Y, OVERRIDE_POINTER_EVENTS, OVERRIDE_RESPONSIVE,
    OVERRIDE_STATE_RULES, OVERRIDE_TEXT_ALIGN, OVERRIDE_TEXT_DECORATION, OVERRIDE_USER_SELECT,
    OVERRIDE_WHITE_SPACE, STYLE_COLOR_BG, STYLE_COLOR_BORDER, STYLE_COLOR_TEXT, S_OPACITY,
};

#[derive(Debug, Clone, Default)]
struct MockExtLog {
    applied: Vec<u8>,
    cleared: Vec<u8>,
}

#[derive(Debug, Clone)]
struct MockColorExtension {
    bg_tag: u8,
    text_tag: u8,
    border_tag: u8,
    log: Arc<Mutex<MockExtLog>>,
}

impl Default for MockColorExtension {
    fn default() -> Self {
        Self {
            bg_tag: 0,
            text_tag: 0,
            border_tag: 0,
            log: Arc::new(Mutex::new(MockExtLog::default())),
        }
    }
}

impl PartialEq for MockColorExtension {
    fn eq(&self, other: &Self) -> bool {
        self.bg_tag == other.bg_tag
            && self.text_tag == other.text_tag
            && self.border_tag == other.border_tag
    }
}

impl StyleExtension for MockColorExtension {
    fn clone_arc(&self) -> Arc<dyn StyleExtension> {
        Arc::new(self.clone())
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "type-erased StyleExtension equality check in unit test mock"
    )]
    fn eq_ext(&self, other: &dyn StyleExtension) -> bool {
        other
            .as_any()
            .downcast_ref::<Self>()
            .is_some_and(|o| o == self)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "type-erased StyleExtension merge in unit test mock"
    )]
    fn merge_from(&mut self, other: Option<&dyn StyleExtension>, overridden_channels: u8) -> bool {
        let other_ext = other.and_then(|o| o.as_any().downcast_ref::<Self>());
        if overridden_channels & STYLE_COLOR_BG != 0 {
            self.bg_tag = other_ext.map_or(0, |o| o.bg_tag);
        }
        if overridden_channels & STYLE_COLOR_TEXT != 0 {
            self.text_tag = other_ext.map_or(0, |o| o.text_tag);
        }
        if overridden_channels & STYLE_COLOR_BORDER != 0 {
            self.border_tag = other_ext.map_or(0, |o| o.border_tag);
        }
        self.bg_tag != 0 || self.text_tag != 0 || self.border_tag != 0
    }

    fn clear_color_channels(&mut self, channels: u8) -> bool {
        if channels & STYLE_COLOR_BG != 0 {
            self.bg_tag = 0;
        }
        if channels & STYLE_COLOR_TEXT != 0 {
            self.text_tag = 0;
        }
        if channels & STYLE_COLOR_BORDER != 0 {
            self.border_tag = 0;
        }
        self.bg_tag != 0 || self.text_tag != 0 || self.border_tag != 0
    }

    fn apply_to_tx(
        &self,
        _prev: Option<&dyn StyleExtension>,
        tx: &mut Transaction<'_>,
        node: NodeId,
        override_color_channels: u8,
    ) {
        self.log.lock().expect("log").applied.push(override_color_channels);
        if self.bg_tag != 0 && (override_color_channels & STYLE_COLOR_BG) == 0 {
            tx.edit::<Visual>(node)
                .background(Rgba::rgb(self.bg_tag, 0, 0));
        }
        if self.text_tag != 0 && (override_color_channels & STYLE_COLOR_TEXT) == 0 {
            tx.edit::<Typography>(node)
                .color(Rgba::rgb(0, self.text_tag, 0));
        }
        if self.border_tag != 0 && (override_color_channels & STYLE_COLOR_BORDER) == 0 {
            tx.edit::<Visual>(node)
                .border_color(Rgba::rgb(0, 0, self.border_tag));
        }
    }

    fn clear_from(&self, tx: &mut Transaction<'_>, node: NodeId, override_color_channels: u8) {
        self.log.lock().expect("log").cleared.push(override_color_channels);
        if self.bg_tag != 0
            && (override_color_channels & STYLE_COLOR_BG) == 0
            && tx.store().has::<Visual>(node)
        {
            tx.edit::<Visual>(node).background(Rgba::TRANSPARENT);
        }
        if self.text_tag != 0
            && (override_color_channels & STYLE_COLOR_TEXT) == 0
            && tx.store().has::<Typography>(node)
        {
            tx.edit::<Typography>(node).clear_color();
        }
        if self.border_tag != 0
            && (override_color_channels & STYLE_COLOR_BORDER) == 0
            && tx.store().has::<Visual>(node)
        {
            tx.edit::<Visual>(node).border_color(Rgba::TRANSPARENT);
        }
    }
}

#[test]
fn arc_make_mut_shares_on_clone_and_mutates_in_place_when_unique() {
    let empty = Style::new();
    assert!(empty.state_rules_arc().is_none());
    assert!(empty.responsive_rules_arc().is_none());
    assert!(empty.container_rules_arc().is_none());

    // Chaining while unique keeps the same Arc allocation via `Arc::make_mut`.
    let chained = TypedStyle::new()
        .on_hover_with(|p| p.bg(ColorRgba::rgb(10, 20, 30)))
        .at_with(MediaQuery::compact(), |p| p.padding(8.0))
        .at_container_with(ContainerQuery::min_width(320), |p| p.gap(12.0));
    let state_ptr = Arc::as_ptr(chained.state_rules_arc().expect("state rules allocated"));
    let resp_ptr = Arc::as_ptr(
        chained
            .responsive_rules_arc()
            .expect("responsive rules allocated"),
    );
    let cont_ptr = Arc::as_ptr(
        chained
            .container_rules_arc()
            .expect("container rules allocated"),
    );

    let chained = chained
        .on_active_with(|p| p.opacity(0.8))
        .at_with(MediaQuery::expanded(), |p| p.padding(16.0))
        .at_container_with(ContainerQuery::min_width(640), |p| p.gap(20.0));
    assert_eq!(
        Arc::as_ptr(chained.state_rules_arc().expect("state")),
        state_ptr,
        "unique chaining must reuse the same Arc<Vec> allocation"
    );
    assert_eq!(
        Arc::as_ptr(chained.responsive_rules_arc().expect("resp")),
        resp_ptr
    );
    assert_eq!(
        Arc::as_ptr(chained.container_rules_arc().expect("cont")),
        cont_ptr
    );

    // Cloning shares the exact same Arc pointers (0 allocs).
    let cloned = chained.clone();
    assert!(Arc::ptr_eq(
        chained.state_rules_arc().expect("a"),
        cloned.state_rules_arc().expect("b"),
    ));
    assert!(Arc::ptr_eq(
        chained.responsive_rules_arc().expect("a"),
        cloned.responsive_rules_arc().expect("b"),
    ));
    assert!(Arc::ptr_eq(
        chained.container_rules_arc().expect("a"),
        cloned.container_rules_arc().expect("b"),
    ));

    // Mutating the clone copies-on-write without affecting the original.
    let forked = cloned.on_focus_with(|p| p.border_width(2.0));
    assert_eq!(chained.state_rules().len(), 2);
    assert_eq!(forked.state_rules().len(), 3);
    assert!(!Arc::ptr_eq(
        chained.state_rules_arc().expect("orig"),
        forked.state_rules_arc().expect("forked"),
    ));

    // Merging into an empty style shares the Arc without cloning the Vec.
    let merged = TypedStyle::new().width_px(100.0).merged(&chained);
    assert!(Arc::ptr_eq(
        chained.state_rules_arc().expect("orig"),
        merged.state_rules_arc().expect("merged"),
    ));
}

#[test]
fn style_override_mask_protects_standalone_modifiers_on_apply_and_clear() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        // Standalone fast-lane modifiers write their owned fields first.
        tx.edit::<Layout>(n)
            .width(Length::points(320.0))
            .display(Display::None);
        tx.edit::<Visual>(n)
            .opacity(0.4)
            .background(Rgba::rgb(1, 2, 3))
            .border_color(Rgba::rgb(4, 5, 6));
        tx.edit::<Typography>(n).color(Rgba::rgb(7, 8, 9));
        tx.edit::<Transform>(n).translate_x(42.0).scale_x(2.0);
        let standalone_q = MediaQuery::compact();
        let (sw, senv) = pack_media_query(standalone_q);
        tx.edit::<Responsive>(n)
            .show_on_widths(sw)
            .show_on_env(senv);
        tx.commit_into(&mut changes);
        n
    };

    let mut overrides = StyleOverrideMask::new();
    overrides
        .mark_layout(L_WIDTH)
        .mark_layout_ext(E_DISPLAY)
        .mark_style(S_OPACITY)
        .mark_bg()
        .mark_color()
        .mark_border_color()
        .mark_transform()
        .mark_show_on();

    let s1 = TypedStyle::new()
        .width_px(100.0)
        .height_px(50.0)
        .display(Display::Grid)
        .bg(ColorRgba::rgb(200, 0, 0))
        .border(2.0, ColorRgba::rgb(0, 200, 0))
        .opacity(0.95)
        .color(ColorRgba::rgb(0, 0, 200))
        .font_size(18.0)
        .transform(Transform2D::IDENTITY.with_translate(99.0, 99.0))
        .show_on(MediaQuery::expanded())
        .on_hover_with(|p| p.radius(6.0));

    {
        let mut tx = store.tx();
        s1.apply_to_tx_with_prev(None, &mut tx, node, Some(&overrides));
        tx.commit_into(&mut changes);
    }

    // Overridden fields remain strictly at standalone modifier values, while non-overridden fields apply.
    let lay = store.try_row::<Layout>(node).expect("Layout attached");
    assert_eq!(lay.width(), Length::points(320.0), "width must stay overridden");
    assert_eq!(lay.height(), Length::points(50.0), "non-overridden height must apply");
    assert_eq!(lay.display(), Display::None, "display must stay overridden");

    let vis = store.try_row::<Visual>(node).expect("Visual attached");
    assert!((vis.opacity() - 0.4).abs() < 1e-6, "opacity must stay overridden");
    assert_eq!(vis.background(), Rgba::rgb(1, 2, 3), "bg must stay overridden");
    assert_eq!(vis.border_color(), Rgba::rgb(4, 5, 6), "border_color must stay overridden");
    assert!((vis.border_width() - 2.0).abs() < 1e-6, "non-overridden border_width must apply");

    let typo = store.try_row::<Typography>(node).expect("Typography attached");
    assert_eq!(typo.color(), Rgba::rgb(7, 8, 9), "text color must stay overridden");
    assert!((typo.font_size() - 18.0).abs() < 1e-6, "non-overridden font_size must apply");

    let tf = store.try_row::<Transform>(node).expect("Transform attached");
    assert!((tf.translate_x() - 42.0).abs() < 1e-6, "Transform must stay overridden");
    assert!((tf.scale_x() - 2.0).abs() < 1e-6);

    let (expected_w, expected_env) = pack_media_query(MediaQuery::compact());
    let resp = store.try_row::<Responsive>(node).expect("Responsive attached");
    assert_eq!(resp.show_on_widths(), expected_w, "show_on must stay overridden");
    assert_eq!(resp.show_on_env(), expected_env);
    assert!(store.try_row::<Interaction>(node).is_some());

    // Clearing the entire TypedStyle (`next = None`) must clear non-overridden fields without
    // detaching tables or clobbering any standalone override!
    {
        let mut tx = store.tx();
        s1.clear_diff_from(None, &mut tx, node, Some(&overrides));
        tx.commit_into(&mut changes);
    }

    let lay = store.try_row::<Layout>(node).expect("Layout must remain attached");
    assert_eq!(lay.width(), Length::points(320.0));
    assert_eq!(lay.display(), Display::None);
    assert_eq!(lay.height(), Length::AUTO, "non-overridden height must be cleared");

    let vis = store.try_row::<Visual>(node).expect("Visual must remain attached");
    assert!((vis.opacity() - 0.4).abs() < 1e-6);
    assert_eq!(vis.background(), Rgba::rgb(1, 2, 3));
    assert_eq!(vis.border_color(), Rgba::rgb(4, 5, 6));
    assert!((vis.border_width() - 0.0).abs() < 1e-6, "non-overridden border_width must be cleared");

    let typo = store
        .try_row::<Typography>(node)
        .expect("Typography must remain attached");
    assert_eq!(typo.color(), Rgba::rgb(7, 8, 9));
    assert!(!typo.is_font_size_explicit(), "non-overridden font_size must be cleared");

    let tf = store
        .try_row::<Transform>(node)
        .expect("Transform must remain attached");
    assert!((tf.translate_x() - 42.0).abs() < 1e-6);

    let resp = store
        .try_row::<Responsive>(node)
        .expect("Responsive must remain attached");
    assert_eq!(resp.show_on_widths(), expected_w);
    assert_eq!(resp.show_on_env(), expected_env);
}

#[test]
fn style_extension_apply_and_clear_respect_override_color_channels() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let log = Arc::new(Mutex::new(MockExtLog::default()));

    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Visual>(n).background(Rgba::rgb(10, 20, 30));
        tx.commit_into(&mut changes);
        n
    };

    let mut s = TypedStyle::new();
    {
        let ext = s.extension_mut::<MockColorExtension>();
        ext.bg_tag = 250;
        ext.text_tag = 180;
        ext.border_tag = 90;
        ext.log = Arc::clone(&log);
    }

    // Override ONLY bg channel (e.g. standalone `.bg_adaptive(...)`).
    let mut overrides = StyleOverrideMask::new();
    overrides.mark_color_channels(STYLE_COLOR_BG);

    {
        let mut tx = store.tx();
        s.apply_to_tx_with_prev(None, &mut tx, node, Some(&overrides));
        tx.commit_into(&mut changes);
    }

    assert_eq!(log.lock().expect("log").applied, vec![STYLE_COLOR_BG]);
    let vis = store.try_row::<Visual>(node).expect("Visual");
    assert_eq!(
        vis.background(),
        Rgba::rgb(10, 20, 30),
        "bg override channel must protect standalone background"
    );
    assert_eq!(
        vis.border_color(),
        Rgba::rgb(0, 0, 90),
        "non-overridden border channel must be applied by extension"
    );
    let typo = store.try_row::<Typography>(node).expect("Typography");
    assert_eq!(
        typo.color(),
        Rgba::rgb(0, 180, 0),
        "non-overridden text channel must be applied by extension"
    );

    // Clear with the same override mask: extension clears text & border but preserves bg.
    {
        let mut tx = store.tx();
        s.clear_diff_from(None, &mut tx, node, Some(&overrides));
        tx.commit_into(&mut changes);
    }

    assert_eq!(log.lock().expect("log").cleared, vec![STYLE_COLOR_BG]);
    let vis = store.try_row::<Visual>(node).expect("Visual");
    assert_eq!(vis.background(), Rgba::rgb(10, 20, 30));
    assert_eq!(vis.border_color(), Rgba::TRANSPARENT);
    let typo = store.try_row::<Typography>(node).expect("Typography");
    assert!(!typo.is_color_explicit());
}

#[test]
fn typed_style_clamps_extreme_scalars_and_handles_clean_detach_without_overrides() {
    register_core_tables();
    let clamped = TypedStyle::new()
        .width(Dimension::Points(1e8))
        .height(Dimension::Percent(f32::INFINITY))
        .gap(2e7)
        .margin(-2e7)
        .font_size(1e8);
    assert_eq!(clamped.layout().width, Dimension::Points(MAX_STYLE_SCALAR));
    assert_eq!(clamped.layout().height, Dimension::Percent(0.0));
    assert_eq!(clamped.layout().gap, MAX_STYLE_SCALAR);
    assert_eq!(clamped.layout().margin.top, -MAX_STYLE_SCALAR);
    assert_eq!(clamped.style().font_size, MAX_STYLE_SCALAR);

    // Without overrides, clearing `next = None` detaches Layout, Visual, Typography, Transform cleanly.
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };
    let s = TypedStyle::new()
        .width_px(80.0)
        .bg(ColorRgba::WHITE)
        .color(ColorRgba::BLACK)
        .rotate(15.0);
    {
        let mut tx = store.tx();
        s.apply_to_tx(&mut tx, node);
        tx.commit_into(&mut changes);
    }
    assert!(store.has::<Layout>(node));
    assert!(store.has::<Visual>(node));
    assert!(store.has::<Typography>(node));
    assert!(store.has::<Transform>(node));
    {
        let mut tx = store.tx();
        s.clear_diff_from(None, &mut tx, node, None);
        tx.commit_into(&mut changes);
    }
    assert!(!store.has::<Layout>(node));
    assert!(!store.has::<Visual>(node));
    assert!(!store.has::<Typography>(node));
    assert!(!store.has::<Transform>(node));
}

#[test]
fn symmetric_cross_field_override_aliasing_protects_padding_margin_gap_and_background_fill() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    // Case 1: Inline overrides protect physical L_PAD_LEFT/RIGHT, L_MAR_LEFT/RIGHT;
    // L_GAP override protects E_COL_GAP/E_ROW_GAP; S_BG override gates background_fill.
    let node1 = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Layout>(n)
            .padding_left(Length::points(11.0))
            .padding_right(Length::points(12.0))
            .margin_left(Length::points(13.0))
            .margin_right(Length::points(14.0))
            .column_gap(Length::points(15.0))
            .row_gap(Length::points(16.0));
        tx.edit::<Visual>(n).background(Rgba::rgb(9, 8, 7));
        tx.commit_into(&mut changes);
        n
    };
    let mut ov1 = StyleOverrideMask::new();
    ov1.mark_layout_ext(
        E_PAD_INLINE_START | E_PAD_INLINE_END | E_MAR_INLINE_START | E_MAR_INLINE_END,
    )
    .mark_layout(L_GAP)
    .mark_bg();

    let s1 = TypedStyle::new()
        .padding(99.0)
        .margin(88.0)
        .column_gap(77.0)
        .row_gap(66.0)
        .linear_gradient(
            90.0,
            vec![
                GradientStop::new(0.0, ColorRgba::rgb(255, 0, 0)),
                GradientStop::new(1.0, ColorRgba::rgb(0, 0, 255)),
            ],
        );
    {
        let mut tx = store.tx();
        s1.apply_to_tx_with_prev(None, &mut tx, node1, Some(&ov1));
        tx.commit_into(&mut changes);
    }
    let lay1 = store.try_row::<Layout>(node1).expect("Layout");
    assert_eq!(lay1.padding_left(), Length::points(11.0));
    assert_eq!(lay1.padding_right(), Length::points(12.0));
    assert_eq!(lay1.padding_top(), Length::points(99.0));
    assert_eq!(lay1.margin_left(), Length::points(13.0));
    assert_eq!(lay1.margin_right(), Length::points(14.0));
    assert_eq!(lay1.margin_top(), Length::points(88.0));
    assert_eq!(lay1.column_gap(), Length::points(15.0));
    assert_eq!(lay1.row_gap(), Length::points(16.0));
    let vis1 = store.try_row::<Visual>(node1).expect("Visual");
    assert_eq!(vis1.background(), Rgba::rgb(9, 8, 7));
    assert!(
        vis1.background_fill().is_none(),
        "S_BG override must gate background_fill"
    );

    // Case 2: Physical L_PAD_LEFT/RIGHT & L_MAR_LEFT/RIGHT overrides prevent setting
    // padding_inline_logical / margin_inline_logical when no inline edge is written.
    let node2 = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[node1, n]);
        tx.edit::<Layout>(n)
            .padding_left(Length::points(5.0))
            .padding_right(Length::points(6.0))
            .margin_left(Length::points(7.0))
            .margin_right(Length::points(8.0));
        tx.commit_into(&mut changes);
        n
    };
    let mut ov2 = StyleOverrideMask::new();
    ov2.mark_layout(L_PAD_LEFT | L_PAD_RIGHT | L_MAR_LEFT | L_MAR_RIGHT);
    let s2 = TypedStyle::new()
        .padding_inline_start(50.0)
        .padding_inline_end(60.0)
        .margin_inline_start(70.0)
        .margin_inline_end(80.0);
    {
        let mut tx = store.tx();
        s2.apply_to_tx_with_prev(None, &mut tx, node2, Some(&ov2));
        tx.commit_into(&mut changes);
    }
    let lay2 = store.try_row::<Layout>(node2).expect("Layout");
    assert!(!lay2.padding_inline_logical(), "must not set logical flag when all inline padding edges are overridden");
    assert!(!lay2.margin_inline_logical(), "must not set logical flag when all inline margin edges are overridden");
    assert_eq!(lay2.padding_left(), Length::points(5.0));
    assert_eq!(lay2.padding_right(), Length::points(6.0));
    assert_eq!(lay2.margin_left(), Length::points(7.0));
    assert_eq!(lay2.margin_right(), Length::points(8.0));
}

#[test]
fn non_bitmask_standalone_modifiers_are_protected_on_apply_and_clear_without_detach() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    let standalone_shadow = BoxShadow::new(1.0, 2.0, 3.0, Rgba::BLACK);
    let standalone_fill = BackgroundFill::Solid(ColorRgba::rgb(0, 200, 0));
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Layout>(n).flex_wrap(FlexWrap::Wrap);
        tx.edit::<Visual>(n)
            .overflow_x(Overflow::Scroll)
            .overflow_y(Overflow::Hidden)
            .box_shadows(Some(&BoxShadows(Arc::from([standalone_shadow]))))
            .background_fill(Some(&BackgroundFillRes(standalone_fill.clone())));
        tx.edit::<Typography>(n)
            .font_family("Mono")
            .line_height(Length::points(22.0))
            .letter_spacing(1.5)
            .font_weight(700)
            .font_style(FontStyle::Italic)
            .text_align(TextAlign::Right)
            .white_space(WhiteSpace::NoWrap)
            .overflow_wrap(OverflowWrap::BreakWord)
            .text_decoration(TextDecoration::UNDERLINE)
            .user_select(UserSelect::None);
        tx.edit::<Scroll>(n)
            .axes(ScrollAxes::Both)
            .overscroll_behavior_x(OverscrollBehavior::Contain)
            .overscroll_behavior_y(OverscrollBehavior::None)
            .overflow_anchor(OverflowAnchor::None);
        tx.edit::<Interaction>(n)
            .cursor(CursorKind::Pointer)
            .capture_mode(PointerCaptureMode::OnPrimaryDown)
            .pointer_events(Some(PointerEvents::None));
        tx.commit_into(&mut changes);
        n
    };

    let mut ov = StyleOverrideMask::new();
    ov.mark_extra(
        OVERRIDE_FLEX_WRAP
            | OVERRIDE_OVERFLOW_X
            | OVERRIDE_OVERFLOW_Y
            | OVERRIDE_BOX_SHADOWS
            | OVERRIDE_BACKGROUND_FILL
            | OVERRIDE_FONT_FAMILY
            | OVERRIDE_LINE_HEIGHT
            | OVERRIDE_LETTER_SPACING
            | OVERRIDE_FONT_WEIGHT
            | OVERRIDE_FONT_STYLE
            | OVERRIDE_TEXT_ALIGN
            | OVERRIDE_WHITE_SPACE
            | OVERRIDE_OVERFLOW_WRAP
            | OVERRIDE_TEXT_DECORATION
            | OVERRIDE_USER_SELECT
            | OVERRIDE_OVERSCROLL_X
            | OVERRIDE_OVERSCROLL_Y
            | OVERRIDE_OVERFLOW_ANCHOR
            | OVERRIDE_CURSOR
            | OVERRIDE_CAPTURE_MODE
            | OVERRIDE_POINTER_EVENTS
            | OVERRIDE_STATE_RULES
            | OVERRIDE_RESPONSIVE
            | OVERRIDE_CONTAINER_RULES,
    );

    let s = TypedStyle::new()
        .flex_wrap(FlexWrap::NoWrap)
        .overflow_x(Overflow::Visible)
        .overflow_y(Overflow::Auto)
        .box_shadows(vec![BoxShadow::new(9.0, 9.0, 9.0, Rgba::rgb(255, 0, 0))])
        .background_fill(BackgroundFill::Solid(ColorRgba::rgb(255, 0, 0)))
        .font_family("Sans")
        .line_height_px(14.0)
        .letter_spacing(-0.25)
        .font_weight(400)
        .font_style(FontStyle::Normal)
        .text_align(TextAlign::Left)
        .white_space(WhiteSpace::Normal)
        .overflow_wrap(OverflowWrap::Normal)
        .text_decoration(TextDecoration::empty())
        .user_select(UserSelect::Text)
        .overscroll_behavior_x(OverscrollBehavior::Auto)
        .overscroll_behavior_y(OverscrollBehavior::Auto)
        .overflow_anchor(OverflowAnchor::Auto)
        .cursor(CursorKind::Text)
        .capture_mode(PointerCaptureMode::None)
        .pointer_events(PointerEvents::Auto)
        .on_hover_with(|p| p.opacity(0.5))
        .at_with(MediaQuery::compact(), |p| p.padding(4.0))
        .at_container_with(ContainerQuery::min_width(200), |p| p.gap(8.0));

    {
        let mut tx = store.tx();
        s.apply_to_tx_with_prev(None, &mut tx, node, Some(&ov));
        tx.commit_into(&mut changes);
    }
    // Clear completely: tables with non-bitmask overrides MUST NOT detach or lose standalone values!
    {
        let mut tx = store.tx();
        s.clear_diff_from(None, &mut tx, node, Some(&ov));
        tx.commit_into(&mut changes);
    }

    let lay = store.try_row::<Layout>(node).expect("Layout must stay attached");
    assert_eq!(lay.flex_wrap(), FlexWrap::Wrap);
    let vis = store.try_row::<Visual>(node).expect("Visual must stay attached");
    assert_eq!(vis.overflow_x(), Overflow::Scroll);
    assert_eq!(vis.overflow_y(), Overflow::Hidden);
    let shadows_view = store
        .resource::<BoxShadows>(vis.box_shadows())
        .expect("shadows");
    assert_eq!(shadows_view.len(), 1);
    assert_eq!(shadows_view.get(0), Some(standalone_shadow));
    assert_eq!(
        store
            .resource::<BackgroundFillRes>(vis.background_fill())
            .expect("fill")
            .to_owned(),
        standalone_fill
    );
    let typo = store.try_row::<Typography>(node).expect("Typography must stay attached");
    assert_eq!(typo.font_family(), "Mono");
    assert_eq!(typo.line_height(), Length::points(22.0));
    assert_eq!(typo.letter_spacing(), 1.5);
    assert_eq!(typo.font_weight(), 700);
    assert_eq!(typo.font_style(), FontStyle::Italic);
    assert_eq!(typo.text_align(), TextAlign::Right);
    assert_eq!(typo.white_space(), WhiteSpace::NoWrap);
    assert_eq!(typo.overflow_wrap(), OverflowWrap::BreakWord);
    assert_eq!(typo.text_decoration(), TextDecoration::UNDERLINE);
    assert_eq!(typo.user_select(), UserSelect::None);
    let sc = store.try_row::<Scroll>(node).expect("Scroll");
    assert_eq!(sc.overscroll_behavior_x(), OverscrollBehavior::Contain);
    assert_eq!(sc.overscroll_behavior_y(), OverscrollBehavior::None);
    assert_eq!(sc.overflow_anchor(), OverflowAnchor::None);
    let inter = store.try_row::<Interaction>(node).expect("Interaction");
    assert_eq!(inter.cursor(), CursorKind::Pointer);
    assert_eq!(inter.capture_mode(), PointerCaptureMode::OnPrimaryDown);
    assert_eq!(inter.pointer_events(), Some(PointerEvents::None));
    assert!(inter.state_rules().is_none());
    assert!(store.try_row::<Responsive>(node).is_none());
}

#[test]
fn apply_to_tx_with_prev_and_overrides_rewrites_newly_unmasked_fields_even_when_style_unchanged() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let log = Arc::new(Mutex::new(MockExtLog::default()));

    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Visual>(n).background(Rgba::rgb(1, 1, 1));
        tx.commit_into(&mut changes);
        n
    };

    let mut style = TypedStyle::new()
        .display_grid()
        .grid_cols(vec![GridTrack::fr(1.0), GridTrack::fr(2.0)])
        .box_shadows(vec![BoxShadow::new(0.0, 4.0, 8.0, Rgba::BLACK)]);
    {
        let ext = style.extension_mut::<MockColorExtension>();
        ext.bg_tag = 210;
        ext.log = Arc::clone(&log);
    }

    // First apply with GridLayout cols, box_shadows, and bg channel masked out.
    let mut masked = StyleOverrideMask::new();
    masked
        .mark_layout_ext(E_GRID_COLS)
        .mark_box_shadows()
        .mark_bg();
    {
        let mut tx = store.tx();
        style.apply_to_tx_with_prev_and_overrides(None, None, &mut tx, node, Some(&masked));
        tx.commit_into(&mut changes);
    }
    assert!(store.try_row::<GridLayout>(node).is_none());
    assert!(store.try_row::<Visual>(node).expect("v").box_shadows().is_none());
    assert_eq!(store.try_row::<Visual>(node).expect("v").background(), Rgba::rgb(1, 1, 1));

    // Re-apply the EXACT same `TypedStyle` (cloned, Arc::ptr_eq!) with overrides removed.
    let same_style = style.clone();
    {
        let mut tx = store.tx();
        same_style.apply_to_tx_with_prev_and_overrides(
            Some(&style),
            Some(&masked),
            &mut tx,
            node,
            None,
        );
        tx.commit_into(&mut changes);
    }
    let gl = store
        .try_row::<GridLayout>(node)
        .expect("newly unmasked GridLayout must be written");
    assert_eq!(
        store
            .resource::<GridTracks>(gl.template_columns())
            .expect("cols")
            .len(),
        2
    );
    let vis = store.try_row::<Visual>(node).expect("Visual");
    assert!(!vis.box_shadows().is_none(), "newly unmasked box_shadows must be written");
    assert_eq!(
        vis.background(),
        Rgba::rgb(210, 0, 0),
        "newly unmasked StyleExtension bg channel must be written"
    );
}

#[test]
fn typed_style_named_container_apply_merge_and_clear() {
    use nativeview_tables::container::{ContainerQuery, ContainerRules};

    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };

    let mut merged = TypedStyle::new()
        .container_inline_size()
        .container_name("shell")
        .width(Dimension::Cqw(50.0));
    let extra = TypedStyle::new()
        .at_named_container_with("shell", ContainerQuery::min_width(480), |p| p.opacity(0.6));
    merged.merge(&extra);

    {
        let mut tx = store.tx();
        merged.apply_to_tx_with_prev(None, &mut tx, node, None);
        tx.commit_into(&mut changes);
    }
    let resp = store.try_row::<Responsive>(node).expect("Responsive attached");
    assert_eq!(resp.container_name(), "shell");
    let rules = store.resource::<ContainerRules>(resp.container_rules()).expect("rules");
    let item = rules.iter_named().next().expect("named rule");
    assert_eq!(item.name.as_ref().map(|b| b.as_str()), Some("shell"));
    assert_eq!(store.row::<Layout>(node).width(), Length::cqw(50.0));

    // Clearing removes container_name and container_rules cleanly.
    {
        let mut tx = store.tx();
        merged.clear_diff_from(None, &mut tx, node, None);
        tx.commit_into(&mut changes);
    }
    let resp = store.try_row::<Responsive>(node).expect("Responsive");
    assert_eq!(resp.container_name(), "");
    assert!(resp.container_rules().is_none());
}

#[test]
fn letter_spacing_and_italic_round_trip_merge_clear_and_override() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };

    // Positive tracking (`1.2`), negative display tracking (`-0.5`), and explicit `0.0` round-trip.
    for (val, expected) in [(1.2_f32, 1.2_f32), (-0.5, -0.5), (0.0, 0.0), (f32::NAN, 0.0)] {
        let st = TypedStyle::new().letter_spacing(val).italic();
        assert_eq!(st.letter_spacing, Some(expected));
        assert_eq!(st.font_style, Some(FontStyle::Italic));
        let mut tx = store.tx();
        st.apply_to_tx(&mut tx, node);
        tx.commit_into(&mut changes);

        let typo = store.try_row::<Typography>(node).expect("Typography attached");
        assert!(typo.is_letter_spacing_explicit());
        assert_eq!(typo.letter_spacing(), expected);
        assert!(typo.is_font_style_explicit());
        assert_eq!(typo.font_style(), FontStyle::Italic);
    }

    // Merge overrides letter_spacing cleanly (last writer wins).
    let base = TypedStyle::new().letter_spacing(1.2).font_weight(600);
    let over = TypedStyle::new().letter_spacing(-0.5);
    let merged = base.merged(&over);
    assert_eq!(merged.letter_spacing, Some(-0.5));
    assert_eq!(merged.font_weight, Some(600));

    // Override mask protects standalone letter_spacing during both apply and clear_diff_from.
    {
        let mut tx = store.tx();
        tx.edit::<Typography>(node).letter_spacing(2.25);
        tx.commit_into(&mut changes);
    }
    let mut ov = StyleOverrideMask::new();
    ov.mark_extra(OVERRIDE_LETTER_SPACING);
    assert!(ov.has_any_typography_table_override());

    let styled = TypedStyle::new().letter_spacing(-0.75).font_weight(500);
    {
        let mut tx = store.tx();
        styled.apply_to_tx_with_prev(None, &mut tx, node, Some(&ov));
        tx.commit_into(&mut changes);
    }
    let typo = store.try_row::<Typography>(node).expect("Typography");
    assert_eq!(typo.letter_spacing(), 2.25, "override mask must preserve standalone letter_spacing");
    assert_eq!(typo.font_weight(), 500);

    {
        let mut tx = store.tx();
        styled.clear_diff_from(None, &mut tx, node, Some(&ov));
        tx.commit_into(&mut changes);
    }
    let typo = store
        .try_row::<Typography>(node)
        .expect("Typography must stay attached when letter_spacing is overridden");
    assert!(typo.is_letter_spacing_explicit());
    assert_eq!(typo.letter_spacing(), 2.25);
    assert!(!typo.is_font_weight_explicit());

    // Unmasked clear drops letter_spacing cleanly.
    {
        let mut tx = store.tx();
        let only_ls = TypedStyle::new().letter_spacing(0.8);
        only_ls.apply_to_tx(&mut tx, node);
        only_ls.clear_diff_from(None, &mut tx, node, None);
        tx.commit_into(&mut changes);
    }
    assert!(
        store.try_row::<Typography>(node).is_none(),
        "clearing sole Typography field must detach Typography"
    );
}

#[test]
fn typed_style_element_anchoring_scope_fill_and_fallback_roundtrip() {
    use nativeview_style::OVERRIDE_ANCHOR;
    use nativeview_tables::container::AnchoredFallbackQuery;
    use nativeview_tables::tables::{
        AnchorFlags, AnchorPlacement, AnchorSizeMatch, ContainerRules, Responsive,
    };

    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };

    let s1 = TypedStyle::new()
        .anchor_name("active-tab")
        .anchor_scope_all()
        .anchor_target("other")
        .anchor_fill_both()
        .anchor_placement(AnchorPlacement::TopStart)
        .anchor_offset(6.0)
        .anchor_flip(true)
        .anchor_shift(true)
        .on_anchor_fallback_with(AnchoredFallbackQuery::FlipBlock, |p| {
            p.bg(ColorRgba::rgb(220, 38, 38))
        });

    {
        let mut tx = store.tx();
        s1.apply_to_tx(&mut tx, node);
        tx.commit_into(&mut changes);
    }
    let resp = store.try_row::<Responsive>(node).expect("Responsive row");
    assert_eq!(resp.anchor_name(), "active-tab");
    assert_eq!(resp.anchor_target(), "other");
    assert_eq!(resp.anchor_offset_px(), 6.0);
    assert_eq!(resp.anchor_placement(), AnchorPlacement::TopStart);
    assert_eq!(resp.anchor_size_match(), AnchorSizeMatch::Both);
    assert_eq!(
        resp.anchor_flags(),
        AnchorFlags::SCOPE_ALL | AnchorFlags::FLIP | AnchorFlags::SHIFT
    );
    let crules = store.resource::<ContainerRules>(resp.container_rules()).unwrap();
    assert_eq!(crules.len(), 1);
    assert_eq!(
        crules.iter().next().unwrap().0.anchored_fallback_opt(),
        Some(AnchoredFallbackQuery::FlipBlock)
    );

    // Merge overrides individual anchor fields cleanly.
    let merged = s1.clone().merged(&TypedStyle::new().anchor_fill_width().anchor_offset(12.0));
    let ma = merged.anchor.as_deref().unwrap();
    assert_eq!(ma.anchor_name.as_deref(), Some("active-tab"));
    assert_eq!(ma.anchor_size_match, Some(AnchorSizeMatch::Width));
    assert_eq!(ma.anchor_offset_px, Some(12.0));

    // OVERRIDE_ANCHOR_DECL protects anchor_name/SCOPE_ALL while allowing TypedStyle positioning
    // props AND preserving the existing SCOPE_ALL flag bit.
    let mut ov_decl = StyleOverrideMask::new();
    ov_decl.mark_extra(nativeview_style::OVERRIDE_ANCHOR_DECL);
    {
        let mut tx = store.tx();
        TypedStyle::new()
            .anchor_name("clobbered")
            .anchor_scope(false)
            .anchor_target("retargeted")
            .anchor_flip(false)
            .apply_to_tx_with_prev(Some(&s1), &mut tx, node, Some(&ov_decl));
        tx.commit_into(&mut changes);
    }
    let after_decl = store.row::<Responsive>(node);
    assert_eq!(after_decl.anchor_name(), "active-tab");
    assert_eq!(after_decl.anchor_target(), "retargeted");
    assert_eq!(
        after_decl.anchor_flags(),
        AnchorFlags::SCOPE_ALL | AnchorFlags::SHIFT,
        "unspecified SHIFT and masked SCOPE_ALL bits must be preserved"
    );

    // OVERRIDE_ANCHOR_POS protects positioning props while allowing anchor_name updates.
    let mut ov_pos = StyleOverrideMask::new();
    ov_pos.mark_extra(nativeview_style::OVERRIDE_ANCHOR_POS);
    {
        let mut tx = store.tx();
        TypedStyle::new()
            .anchor_name("renamed")
            .anchor_target("ignored")
            .anchor_shift(false)
            .apply_to_tx_with_prev(Some(&s1), &mut tx, node, Some(&ov_pos));
        tx.commit_into(&mut changes);
    }
    let after_pos = store.row::<Responsive>(node);
    assert_eq!(after_pos.anchor_name(), "renamed");
    assert_eq!(after_pos.anchor_target(), "retargeted");
    assert!(after_pos.anchor_flags().contains(AnchorFlags::SHIFT));

    // OVERRIDE_ANCHOR protects both declaration and positioning props.
    let mut ov = StyleOverrideMask::new();
    ov.mark_extra(OVERRIDE_ANCHOR);
    {
        let mut tx = store.tx();
        TypedStyle::new()
            .anchor_name("clobbered")
            .anchor_target("clobbered-target")
            .apply_to_tx_with_prev(Some(&s1), &mut tx, node, Some(&ov));
        tx.commit_into(&mut changes);
    }
    assert_eq!(store.row::<Responsive>(node).anchor_name(), "renamed");
    assert_eq!(store.row::<Responsive>(node).anchor_target(), "retargeted");

    // Clear diff resets anchor fields when unmasked.
    {
        let mut tx = store.tx();
        s1.clear_diff_from(None, &mut tx, node, None);
        tx.commit_into(&mut changes);
    }
    let cleared = store.row::<Responsive>(node);
    assert_eq!(cleared.anchor_name(), "");
    assert_eq!(cleared.anchor_target(), "");
    assert_eq!(cleared.anchor_size_match(), AnchorSizeMatch::None);
    assert_eq!(cleared.anchor_flags(), AnchorFlags::EMPTY);
}
