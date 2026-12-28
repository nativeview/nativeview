//! Scene publisher, non-destructive toggle pruning, budget caps, RGBA fallback, C ABI
//! `NvWidgetBatch`, and `CountingAlloc` steady-state zero-allocation verification for
//! `nativeview-widgets`.

mod c_abi_and_alloc;

use std::sync::Arc;

use nativeview_abi::{
    Key64, SceneFact, NV_BOX_KIND_BOX, NV_BOX_KIND_CONTENTS, NV_BOX_KIND_NONE,
    NV_RUNTIME_SCHEMA_HASH,
};
use nativeview_adaptive_paint::{AdaptivePaint, SystemColor};
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable, Rgba};
use nativeview_image::{Image, ImageSrc};
use nativeview_svg::{Svg, SvgPicture};
use nativeview_tables::tables::{
    register_core_tables, Display, Layout, TextContent, Visual,
};
use nativeview_toggle::{Toggle, ToggleValue};
use nativeview_widgets::{
    fallback_system_color_for_node, match_stock_light_theme_rgba, register_widget_tables,
    BudgetKind, ImageAccentMode, WidgetAction, WidgetAnimCurve, WidgetContentTransition,
    WidgetError, WidgetPresenceTransition, WidgetScenePublisher, WidgetStyle, WidgetStyleValue,
    MAX_SVG_OP_BYTES, MAX_WIDGET_ANIM_DURATION_MS, MAX_WIDGET_DEPTH, MAX_WIDGET_NODES,
    WIDGET_STYLE_ACCENTABLE, WIDGET_STYLE_MONOSPACED_DIGIT, WIDGET_STYLE_PRIVACY_SENSITIVE,
};

nativeview_test_support::install_counting_allocator!();

pub(crate) fn init_tables() {
    register_core_tables();
    register_widget_tables();
    let _ = Toggle::slot();
    let _ = Svg::slot();
}

#[test]
fn widget_tables_word_sizes_and_effects_locked() {
    assert_eq!(WidgetStyle::DESC.words(), 4);
    assert_eq!(WidgetStyle::DESC.words() * 4, 16);
    assert_eq!(WidgetStyle::DESC.name, "nv.widget.style");
    assert_eq!(WidgetStyle::DESC.storage, nativeview_abi::table::Storage::Sparse);
    assert_ne!(
        WidgetStyle::DESC.flags & nativeview_abi::table::table_flags::PUBLISH_TO_SCENE,
        0
    );

    assert_eq!(WidgetAction::DESC.words(), 8);
    assert_eq!(WidgetAction::DESC.words() * 4, 32);
    assert_eq!(WidgetAction::DESC.name, "nv.widget.action");
    assert_eq!(WidgetAction::DESC.storage, nativeview_abi::table::Storage::Sparse);
    assert_ne!(
        WidgetAction::DESC.flags & nativeview_abi::table::table_flags::PUBLISH_TO_SCENE,
        0
    );
    for field in WidgetAction::DESC.fields {
        assert_eq!(
            field.effects,
            nativeview_abi::table::effect::EVENTS,
            "WidgetAction field `{}` must be events-only",
            field.name
        );
    }
}

#[test]
fn publisher_publishes_exhaustive_scene_facts_and_box_kinds() {
    init_tables();
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let hidden = tx.create();
    let contents = tx.create();
    let visible = tx.create();
    tx.set_children(NodeId::ROOT, &[hidden, contents, visible]);
    tx.edit::<Layout>(hidden).display(Display::None);
    tx.edit::<Layout>(contents).display(Display::Contents);
    tx.edit::<Layout>(visible).display(Display::Flex);
    tx.edit::<TextContent>(visible).text("hello");
    WidgetStyleValue::default()
        .accentable(true)
        .privacy_sensitive(true)
        .monospaced_digit(true)
        .image_accent_mode(ImageAccentMode::Accented)
        .content_transition(WidgetContentTransition::NumericTextCountdown)
        .presence_transition(WidgetPresenceTransition::BlurReplace)
        .anim_duration_ms(5_000)
        .anim_curve(WidgetAnimCurve::SpringSnappy)
        .node_key(0xCAFE_BABE_1234_5678)
        .write(&mut tx, visible);
    tx.commit_into(&mut ChangeSet::default());

    let mut publisher = WidgetScenePublisher::new();
    let view = *publisher.publish(&store).expect("publish");

    assert_eq!(view.schema_hash, NV_RUNTIME_SCHEMA_HASH);
    assert_eq!(view.frame_id, 1);
    assert!(view.scene_epoch >= 1);
    assert_eq!(view.paragraph_count, 0);
    assert!(view.node_to_paragraph.is_null());
    assert_eq!(view.scroll_count, 0);
    assert_eq!(view.dirty_resource_count, 0);
    assert!(view.dirty_resources.is_null());
    assert_eq!(view.fact_count as usize, SceneFact::ALL.len());
    assert!(!view.facts.is_null());

    // SAFETY: `view.facts` points to `publisher`'s live `Box<[NvSceneFact; FACTS]>`.
    let facts = unsafe { core::slice::from_raw_parts(view.facts, view.fact_count as usize) };
    let box_fact = facts
        .iter()
        .find(|f| f.fact_id == Key64(SceneFact::BoxKinds.id()))
        .expect("BoxKinds fact present");
    assert_eq!(box_fact.count, view.node_capacity);
    // SAFETY: `box_fact.data` has `node_capacity` bytes.
    let box_kinds = unsafe { core::slice::from_raw_parts(box_fact.data, box_fact.count as usize) };
    assert_eq!(box_kinds[hidden.node_index().as_usize()], NV_BOX_KIND_NONE);
    assert_eq!(
        box_kinds[contents.node_index().as_usize()],
        NV_BOX_KIND_CONTENTS
    );
    assert_eq!(box_kinds[visible.node_index().as_usize()], NV_BOX_KIND_BOX);

    let style = store.try_row::<WidgetStyle>(visible).expect("style row");
    assert_eq!(
        style.style_flags().0,
        WIDGET_STYLE_ACCENTABLE | WIDGET_STYLE_PRIVACY_SENSITIVE | WIDGET_STYLE_MONOSPACED_DIGIT
    );
    assert_eq!(style.image_accent_mode(), ImageAccentMode::Accented);
    assert_eq!(
        style.content_transition(),
        WidgetContentTransition::NumericTextCountdown
    );
    assert_eq!(
        style.presence_transition(),
        WidgetPresenceTransition::BlurReplace
    );
    assert_eq!(style.anim_duration_ms().0, MAX_WIDGET_ANIM_DURATION_MS);
    assert_eq!(style.anim_curve(), WidgetAnimCurve::SpringSnappy);
    assert_eq!(style.node_key(), 0xCAFE_BABE_1234_5678);

    let view2 = publisher.publish(&store).expect("publish 2");
    assert_eq!(view2.frame_id, 2);
}

#[test]
fn publisher_prunes_toggle_descendants_non_destructively_before_budgets() {
    init_tables();
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let switch_node = tx.create();
    tx.set_children(NodeId::ROOT, &[switch_node]);
    ToggleValue {
        checked: true,
        disabled: false,
        label: "Auto-sync".to_owned(),
        tint: None,
    }.write(&mut tx, switch_node);

    let mut parent = switch_node;
    let mut fallback_chain = Vec::new();
    for _ in 0..12 {
        let child = tx.create();
        tx.set_children(parent, &[child]);
        fallback_chain.push(child);
        parent = child;
    }
    let leaves: Vec<NodeId> = (0..60).map(|_| tx.create()).collect();
    tx.set_children(parent, &leaves);
    tx.commit_into(&mut ChangeSet::default());

    let mut publisher = WidgetScenePublisher::new();
    publisher
        .publish(&store)
        .expect("nv.toggle descendants must be pruned before MAX_DEPTH/MAX_NODES");

    assert_eq!(store.children(switch_node), &[fallback_chain[0]]);
    assert_eq!(store.children(parent).len(), 60);

    let mut tx2 = store.tx();
    tx2.detach::<Toggle>(switch_node);
    tx2.commit_into(&mut ChangeSet::default());
    let err = publisher
        .publish(&store)
        .expect_err("unpruned tree must exceed depth budget");
    assert!(matches!(
        err,
        WidgetError::BudgetExceeded {
            kind: BudgetKind::Depth,
            limit: MAX_WIDGET_DEPTH,
            ..
        }
    ));
}

#[test]
fn publisher_enforces_depth_nodes_svg_and_inline_raster_budgets() {
    init_tables();
    let mut publisher = WidgetScenePublisher::new();

    // 1. Node count cap (> 64 nodes).
    let mut store_nodes = NodeStore::new();
    let mut tx = store_nodes.tx();
    let kids: Vec<NodeId> = (0..MAX_WIDGET_NODES).map(|_| tx.create()).collect();
    tx.set_children(NodeId::ROOT, &kids);
    tx.commit_into(&mut ChangeSet::default());
    let err = publisher.publish(&store_nodes).expect_err("65 nodes > 64");
    assert!(matches!(
        err,
        WidgetError::BudgetExceeded {
            kind: BudgetKind::Nodes,
            actual: 65,
            limit: MAX_WIDGET_NODES,
        }
    ));

    // 2. Inline raw raster bitmap (`ImageSrc::EncodedBytes`) rejected.
    let mut store_img = NodeStore::new();
    let mut tx = store_img.tx();
    let img = tx.create();
    tx.set_children(NodeId::ROOT, &[img]);
    tx.set_resource(
        img,
        Image::SRC,
        Some(&ImageSrc::EncodedBytes(Arc::from([0x89, b'P', b'N', b'G']))),
    );
    tx.commit_into(&mut ChangeSet::default());
    assert_eq!(
        publisher.publish(&store_img).unwrap_err(),
        WidgetError::InlineRasterForbidden
    );

    // Data URI raster rejected.
    let mut tx = store_img.tx();
    tx.set_resource(
        img,
        Image::SRC,
        Some(&ImageSrc::Url("data:image/png;base64,AAAA".to_owned())),
    );
    tx.commit_into(&mut ChangeSet::default());
    assert_eq!(
        publisher.publish(&store_img).unwrap_err(),
        WidgetError::InlineRasterForbidden
    );

    // Small `data:image/svg+xml` allowed; oversized `data:image/svg+xml` (case-insensitive) rejected.
    let mut tx = store_img.tx();
    tx.set_resource(
        img,
        Image::SRC,
        Some(&ImageSrc::Url(
            "data:image/svg+xml,<svg xmlns='http://www.w3.org/2000/svg'/>".to_owned(),
        )),
    );
    tx.commit_into(&mut ChangeSet::default());
    publisher.publish(&store_img).expect("small SVG data URI allowed");

    let huge_svg_uri = format!("  DATA:IMAGE/SVG+XML,{}", "a".repeat(MAX_SVG_OP_BYTES));
    let mut tx = store_img.tx();
    tx.set_resource(img, Image::SRC, Some(&ImageSrc::Url(huge_svg_uri)));
    tx.commit_into(&mut ChangeSet::default());
    assert!(matches!(
        publisher.publish(&store_img),
        Err(WidgetError::BudgetExceeded {
            kind: BudgetKind::SvgOpBytes,
            limit: MAX_SVG_OP_BYTES,
            ..
        })
    ));

    let mut tx = store_img.tx();
    tx.set_resource(
        img,
        Image::SRC,
        Some(&ImageSrc::Url("https://cdn.example/thumb.webp".to_owned())),
    );
    tx.commit_into(&mut ChangeSet::default());
    publisher.publish(&store_img).expect("remote URL allowed");

    // 3. `SvgPicture` op-stream budget (> 2048 B rejected, <= 2048 B accepted).
    let mut store_svg = NodeStore::new();
    let mut tx = store_svg.tx();
    let svg_node = tx.create();
    tx.set_children(NodeId::ROOT, &[svg_node]);
    let small_pic = SvgPicture::from_paths(24.0, 24.0, &["M0 0 L24 24"]);
    tx.set_resource(svg_node, Svg::PICTURE, Some(&small_pic));
    tx.commit_into(&mut ChangeSet::default());
    publisher.publish(&store_svg).expect("small SVG allowed");

    let big_paths: Vec<String> = (0..120)
        .map(|i| format!("M{i} {i} L{} {} L{} {}", i + 1, i + 2, i + 3, i + 4))
        .collect();
    let big_refs: Vec<&str> = big_paths.iter().map(String::as_str).collect();
    let big_pic = SvgPicture::from_paths(24.0, 24.0, &big_refs);
    let mut tx = store_svg.tx();
    tx.set_resource(svg_node, Svg::PICTURE, Some(&big_pic));
    tx.commit_into(&mut ChangeSet::default());
    assert!(matches!(
        publisher.publish(&store_svg),
        Err(WidgetError::BudgetExceeded {
            kind: BudgetKind::SvgOpBytes,
            limit: MAX_SVG_OP_BYTES,
            ..
        })
    ));
}

#[test]
fn stock_light_theme_rgba_fallback_matches_all_non_white_tokens_and_respects_adaptive_paint() {
    init_tables();
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let legacy = tx.create();
    let adaptive = tx.create();
    tx.set_children(NodeId::ROOT, &[legacy, adaptive]);
    tx.edit::<Visual>(legacy).background(Rgba::rgb(37, 99, 235));
    tx.edit::<AdaptivePaint>(adaptive)
        .bg_system(SystemColor::SurfaceElevated);
    tx.commit_into(&mut ChangeSet::default());

    // Exact alignment with `default_system_fallbacks` in `packages/modules/adaptive-paint/src/lib.rs`.
    let cases = [
        (Rgba::rgb(255, 255, 255), SystemColor::SurfaceBase),
        (Rgba::rgb(248, 250, 252), SystemColor::SurfaceCanvas), // #F8FAFC
        (Rgba::rgb(241, 245, 249), SystemColor::SurfaceSubtle), // #F1F5F9
        (Rgba::rgb(15, 23, 42), SystemColor::LabelPrimary),     // #0F172A
        (Rgba::rgb(71, 85, 105), SystemColor::LabelSecondary),  // #475569
        (Rgba::rgb(100, 116, 139), SystemColor::LabelTertiary), // #64748B
        (Rgba::rgb(226, 232, 240), SystemColor::BorderSubtle),  // #E2E8F0
        (Rgba::rgb(148, 163, 184), SystemColor::BorderStrong),  // #94A3B8
        (Rgba::rgb(37, 99, 235), SystemColor::Accent),          // #2563EB
        (Rgba::rgb(219, 234, 254), SystemColor::AccentSubtle),  // #DBEAFE
        (Rgba::rgb(22, 163, 74), SystemColor::Success),         // #16A34A
        (Rgba::rgb(217, 119, 6), SystemColor::Warning),         // #D97706
        (Rgba::rgb(220, 38, 38), SystemColor::Danger),          // #DC2626
        (Rgba::rgb(2, 132, 199), SystemColor::Info),            // #0284C7
        // Semi-transparent or unknown colors must NOT match.
        (Rgba::new(37, 99, 235, 128), SystemColor::None),
        (Rgba::rgb(12, 34, 56), SystemColor::None),
    ];
    for (rgba, expected) in cases {
        assert_eq!(
            match_stock_light_theme_rgba(rgba),
            expected,
            "mismatch for rgba ({}, {}, {}, {})",
            rgba.r(),
            rgba.g(),
            rgba.b(),
            rgba.a()
        );
    }

    assert_eq!(
        fallback_system_color_for_node(&store, legacy, Rgba::rgb(37, 99, 235)),
        SystemColor::Accent
    );
    assert_eq!(
        fallback_system_color_for_node(&store, adaptive, Rgba::rgb(37, 99, 235)),
        SystemColor::None
    );
}
