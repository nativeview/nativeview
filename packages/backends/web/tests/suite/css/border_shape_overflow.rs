use nativeview_abi::ColorRgba;
use nativeview_backend_web::WebBackend;
use nativeview_engine::shape::{BoxShapeExt, Cutout};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba, RowPatch};
use nativeview_tables::tables::{
    register_core_tables, BackgroundFillRes, Layout, Overflow, Responsive, Visual,
};
use nativeview_tables::{
    BackgroundFill, BoxShape, BoxShapeRes, Corner, GradientStop, InteractionState, LinearGradient,
    StyleRule, StyleRules,
};

#[test]
fn custom_border_shape_emits_bg_custom_property_for_chrome_fill_and_hover_recolor() {
    register_core_tables();
    nativeview_tables::usage::BACKGROUND_FILL.mark();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let card = tx.create();
    let nested_transparent = tx.create();
    let cutout = BoxShapeRes(
        BoxShape::rect(8.0)
            .cutout(Corner::TopLeft, Cutout::circle(24.0).gap(4.0).hug_deg(180.0)),
    );
    tx.edit::<Layout>(card)
        .width(Length::points(200.0))
        .height(Length::points(120.0));
    tx.edit::<Visual>(card)
        .background(Rgba::rgb(30, 41, 59))
        .border_width(2.0)
        .border_color(Rgba::rgb(56, 189, 248))
        .border_shape(Some(&cutout));
    let mut hover_patch = RowPatch::new();
    hover_patch.set(Visual::BACKGROUND, Rgba::rgb(51, 65, 85));
    hover_patch.set(Visual::OVERFLOW_X, Overflow::Hidden);
    hover_patch.set(Visual::OVERFLOW_Y, Overflow::Hidden);
    let grad = BackgroundFillRes(BackgroundFill::Linear(LinearGradient::new(
        90.0,
        vec![
            GradientStop::new(0.0, ColorRgba::rgb(14, 165, 233)),
            GradientStop::new(1.0, ColorRgba::rgb(99, 102, 241)),
        ],
    )));
    tx.with_temp_resources(|scope| {
        let grad_id = scope.intern(&grad);
        let mut focus_patch = RowPatch::new();
        focus_patch.set_res_id(Visual::BACKGROUND_FILL, grad_id);
        focus_patch.set(Visual::OVERFLOW_X, Overflow::Visible);
        focus_patch.set(Visual::OVERFLOW_Y, Overflow::Visible);
        scope.tx().edit::<Responsive>(card).style_rules(Some(&StyleRules::new(vec![
            StyleRule::state(InteractionState::HOVER, hover_patch),
            StyleRule::state(InteractionState::FOCUS, focus_patch),
        ])));
    });

    // Overlapping single-axis rules on an `overflow: hidden` base: `:hover { overflow-x: visible }`
    // and `:focus { overflow-y: visible }` must each toggle ONLY their own axis space-toggle so
    // the node clips when 0 or 1 rule matches and becomes visible when BOTH match simultaneously.
    let single_axis = tx.create();
    tx.edit::<Layout>(single_axis)
        .width(Length::points(120.0))
        .height(Length::points(60.0));
    tx.edit::<Visual>(single_axis)
        .background(Rgba::rgb(15, 23, 42))
        .border_width(2.0)
        .border_color(Rgba::rgb(56, 189, 248))
        .overflow_x(Overflow::Hidden)
        .overflow_y(Overflow::Hidden)
        .border_shape(Some(&cutout));
    let mut hx = RowPatch::new();
    hx.set(Visual::OVERFLOW_X, Overflow::Visible);
    let mut fy = RowPatch::new();
    fy.set(Visual::OVERFLOW_Y, Overflow::Visible);
    tx.edit::<Responsive>(single_axis).style_rules(Some(&StyleRules::new(vec![
        StyleRule::state(InteractionState::HOVER, hx),
        StyleRule::state(InteractionState::FOCUS, fy),
    ])));

    // Nested transparent shaped child must emit explicit `--nv-bs-bg:transparent` + own axis resets.
    tx.edit::<Layout>(nested_transparent)
        .width(Length::points(80.0))
        .height(Length::points(40.0));
    tx.edit::<Visual>(nested_transparent)
        .border_width(1.0)
        .border_color(Rgba::rgb(148, 163, 184))
        .border_shape(Some(&cutout));

    tx.set_children(card, &[nested_transparent]);
    tx.set_children(NodeId::ROOT, &[card, single_axis]);
    tx.commit_into(&mut changes);

    let mut web = WebBackend::new();
    web.commit(&store, &changes).unwrap();
    let ssr = web.render_ssr(&store);
    assert!(
        ssr.style_css.contains("--nv-bs-bc:#38bdf8;") && ssr.style_css.contains("--nv-bs-bg:#1e293b;"),
        "expected both --nv-bs-bc and --nv-bs-bg on painted custom border_shape:\n{}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains("--nv-bs-bg:transparent;--nv-bs-vx: ;--nv-bs-vy: ;--nv-bs-vis:var(--nv-bs-vx) var(--nv-bs-vy);"),
        "expected transparent nested custom shape to reset --nv-bs-bg and space-toggle vars:\n{}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains("background-color:#334155;--nv-bs-bg:#334155;"),
        "expected :hover background patch to update --nv-bs-bg:\n{}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains("overflow:hidden;--nv-bs-vx:initial;--nv-bs-vy:initial;"),
        "expected :hover overflow:hidden patch to invalidate both axis space toggles:\n{}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains("--nv-bs-vx:initial;--nv-bs-vy:initial;--nv-bs-vis:var(--nv-bs-vx) var(--nv-bs-vy);"),
        "expected overflow:hidden base to initialize both axis toggles to initial:\n{}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains("overflow-x:visible;--nv-bs-vx: ;}")
            && ssr.style_css.contains("overflow-y:visible;--nv-bs-vy: ;}"),
        "single-axis rules must emit ONLY their own axis space toggle:\n{}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains("--nv-bs-bg:linear-gradient(90deg,#0ea5e9 0%,#6366f1 100%);"),
        "expected :focus gradient background_fill patch to update --nv-bs-bg:\n{}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains("overflow:visible;--nv-bs-vx: ;--nv-bs-vy: ;"),
        "expected :focus overflow:visible patch to set both axis space toggles:\n{}",
        ssr.style_css
    );
}
