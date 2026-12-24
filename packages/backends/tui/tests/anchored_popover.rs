//! Integration tests for anchored `OverlayLayer::Popover` positioning, hit-testing,
//! scroll tracking, and zero-stale-cell close cleanup on [`TuiBackend`].

use std::num::NonZeroU16;

use nativeview_abi::InteractionEvent;
use nativeview_backend_tui::TuiBackend;
use nativeview_engine::{StoreBackend, StoreWireReplica};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{
    core_realization_order, AlignItems, DebugId, FlexDirection, Interaction, JustifyContent,
    Layout, Overflow, Overlay, OverlayFlags, OverlayLayer, OverlayPlacement, Scroll, TextContent,
    Typography, Visual,
};

fn flush_into_vt(backend: &mut TuiBackend, vt: &mut vt100::Parser, out: &mut Vec<u8>) -> usize {
    out.clear();
    let dirty = backend.flush(None, out);
    vt.process(out);
    dirty
}

fn vt_rows(vt: &vt100::Parser, cols: u16, rows: u16) -> Vec<String> {
    (0..usize::from(rows))
        .map(|r| vt.screen().rows(0, cols).nth(r).unwrap_or_default())
        .collect()
}

fn find_substring_cell(vt: &vt100::Parser, cols: u16, rows: u16, needle: &str) -> Option<(u16, u16)> {
    let chars: Vec<char> = needle.chars().collect();
    if chars.is_empty() {
        return None;
    }
    for r in 0..rows {
        for c in 0..=cols.saturating_sub(chars.len() as u16) {
            let mut matched = true;
            for (k, ch) in chars.iter().enumerate() {
                let Some(cell) = vt.screen().cell(r, c + k as u16) else {
                    matched = false;
                    break;
                };
                if cell.contents().chars().next() != Some(*ch) {
                    matched = false;
                    break;
                }
            }
            if matched {
                return Some((c, r));
            }
        }
    }
    None
}

fn build_navbar_scene_with_popover(
    store: &mut NodeStore,
    changes: &mut ChangeSet,
    open: bool,
) -> (NodeId, NodeId, NodeId, [NodeId; 3], [NodeId; 3]) {
    let mut tx = store.tx();
    tx.edit::<Layout>(NodeId::ROOT)
        .flex_direction(FlexDirection::Column)
        .width(Length::points(140.0 * 8.0))
        .height(Length::points(40.0 * 16.0));
    tx.edit::<Visual>(NodeId::ROOT)
        .background(Rgba::rgb(15, 15, 18));
    tx.edit::<Typography>(NodeId::ROOT)
        .color(Rgba::rgb(241, 245, 249));

    // Navbar row (140 cols wide, 44pt tall, space-between: brand left, Select trigger right).
    let mut navbar = tx.spawn();
    navbar
        .edit::<Layout>()
        .flex_direction(FlexDirection::Row)
        .justify_content(JustifyContent::SpaceBetween)
        .align_items(AlignItems::Center)
        .width(Length::percent(100.0))
        .height(Length::points(44.0))
        .padding_top(Length::points(6.0))
        .padding_bottom(Length::points(6.0))
        .padding_left(Length::points(14.0))
        .padding_right(Length::points(14.0));
    navbar.edit::<Visual>().background(Rgba::rgb(20, 20, 24));
    let navbar_id = navbar.id();

    let mut brand = tx.spawn();
    brand
        .edit::<Layout>()
        .width(Length::points(180.0))
        .height(Length::points(16.0));
    brand.edit::<TextContent>().text("NV Native View");
    let brand_id = brand.id();

    let mut right_group = tx.spawn();
    right_group
        .edit::<Layout>()
        .flex_direction(FlexDirection::Row)
        .align_items(AlignItems::Center)
        .column_gap(Length::points(8.0));
    let right_group_id = right_group.id();

    // Select root wrapper with right-aligned trigger + anchored OverlayLayer::Popover child.
    let mut select_root = tx.spawn();
    select_root
        .edit::<Layout>()
        .flex_direction(FlexDirection::Column)
        .width(Length::points(112.0))
        .height(Length::points(28.0));
    let select_root_id = select_root.id();

    let mut trigger = tx.spawn();
    trigger
        .edit::<Layout>()
        .flex_direction(FlexDirection::Row)
        .align_items(AlignItems::Center)
        .justify_content(JustifyContent::SpaceBetween)
        .width(Length::points(112.0))
        .height(Length::points(28.0))
        .padding_left(Length::points(8.0))
        .padding_right(Length::points(8.0));
    trigger
        .edit::<Visual>()
        .background(Rgba::rgb(28, 28, 34))
        .border_width(1.0)
        .border_color(Rgba::rgb(90, 96, 110))
        .border_radius(6.0);
    trigger
        .edit::<DebugId>()
        .id("docs-language-trigger")
        .test_id("docs-language-trigger");
    let trigger_id = trigger.id();

    let mut trigger_label = tx.spawn();
    trigger_label
        .edit::<Layout>()
        .width(Length::points(64.0))
        .height(Length::points(16.0));
    trigger_label.edit::<TextContent>().text("Rust");
    let trigger_label_id = trigger_label.id();
    tx.set_children(trigger_id, &[trigger_label_id]);

    // Trailing spacer so the trigger sits around col ~93 (like the docs navbar).
    let mut trailing = tx.spawn();
    trailing
        .edit::<Layout>()
        .width(Length::points(240.0))
        .height(Length::points(28.0));
    trailing.edit::<TextContent>().text("Search");
    let trailing_id = trailing.id();

    // Anchored OverlayLayer::Popover mirroring `nativeview_ui::Select`'s listbox.
    let mut popover = tx.spawn();
    popover
        .edit::<Layout>()
        .flex_direction(FlexDirection::Column)
        .min_width(Length::points(180.0))
        .padding_top(Length::points(4.0))
        .padding_bottom(Length::points(4.0))
        .padding_left(Length::points(4.0))
        .padding_right(Length::points(4.0))
        .row_gap(Length::points(2.0));
    popover
        .edit::<Visual>()
        .background(Rgba::rgb(30, 32, 42))
        .border_width(1.0)
        .border_color(Rgba::rgb(120, 130, 150))
        .border_radius(6.0)
        .overflow_y(Overflow::Auto);
    let mut opts = OverlayFlags::FLIP
        | OverlayFlags::SHIFT
        | OverlayFlags::AUTO_SIZE
        | OverlayFlags::LIGHT_DISMISS
        | OverlayFlags::CLOSE_ON_ESCAPE;
    if open {
        opts |= OverlayFlags::OPEN;
    }
    popover
        .edit::<Overlay>()
        .layer(OverlayLayer::Popover)
        .anchor_id("docs-language-trigger")
        .placement(OverlayPlacement::BottomStart)
        .offset_px(4.0)
        .viewport_padding_px(8.0)
        .options(opts);
    let popover_id = popover.id();

    let labels = ["Rust", "Swift", "Kotlin"];
    let mut opt_ids = [NodeId::NULL; 3];
    let mut opt_lbl_ids = [NodeId::NULL; 3];
    for (i, label) in labels.iter().enumerate() {
        let mut opt = tx.spawn();
        opt.edit::<Layout>()
            .flex_direction(FlexDirection::Row)
            .align_items(AlignItems::Center)
            .width(Length::points(170.0))
            .height(Length::points(36.0))
            .padding_left(Length::points(12.0))
            .padding_right(Length::points(12.0));
        opt.edit::<Interaction>().listen(InteractionEvent::Press);
        if i == 0 {
            opt.edit::<Visual>()
                .background(Rgba::rgb(45, 52, 70))
                .border_width(1.0)
                .border_color(Rgba::rgb(96, 165, 250))
                .border_radius(4.0);
        }
        let oid = opt.id();
        let mut lbl = tx.spawn();
        lbl.edit::<Layout>()
            .width(Length::points(80.0))
            .height(Length::points(16.0));
        lbl.edit::<TextContent>().text(label);
        let lid = lbl.id();
        tx.set_children(oid, &[lid]);
        opt_ids[i] = oid;
        opt_lbl_ids[i] = lid;
    }
    tx.set_children(popover_id, &opt_ids);

    tx.set_children(select_root_id, &[trigger_id, popover_id]);
    tx.set_children(right_group_id, &[select_root_id, trailing_id]);
    tx.set_children(navbar_id, &[brand_id, right_group_id]);

    // Body content below the navbar so close-repaint must cleanly restore underlying content.
    let mut body = tx.spawn();
    body.edit::<Layout>()
        .flex_direction(FlexDirection::Column)
        .width(Length::percent(100.0))
        .flex_grow(1.0)
        .padding_top(Length::points(16.0))
        .padding_left(Length::points(16.0));
    body.edit::<Visual>().background(Rgba::rgb(15, 15, 18));
    let body_id = body.id();

    let mut body_line = tx.spawn();
    body_line
        .edit::<Layout>()
        .width(Length::points(320.0))
        .height(Length::points(16.0));
    body_line.edit::<TextContent>().text("Underlying body text");
    let body_line_id = body_line.id();
    tx.set_children(body_id, &[body_line_id]);

    tx.set_children(NodeId::ROOT, &[navbar_id, body_id]);
    tx.commit_into(changes);

    (select_root_id, trigger_id, popover_id, opt_ids, opt_lbl_ids)
}

#[test]
fn anchored_popover_renders_under_right_trigger_hit_tests_and_clears_cleanly_over_wire() {
    let mut src_store = NodeStore::new();
    let mut src_changes = ChangeSet::default();
    let (select_root_id, trigger_id, popover_id, opt_ids, opt_lbl_ids) =
        build_navbar_scene_with_popover(&mut src_store, &mut src_changes, false);

    // Encode via NV02 wire into StoreWireReplica<TuiBackend> (exact host dylib path).
    let mut encoder = WireEncoder::default();
    let mut wire = Vec::new();
    encoder.encode(&src_store, &src_changes, &mut wire);

    let mut replica = StoreWireReplica::new(TuiBackend::new(140, 40), core_realization_order());
    let mut vt = vt100::Parser::new(NonZeroU16::new(40).unwrap(), NonZeroU16::new(140).unwrap(), 0);
    let mut ansi = Vec::new();

    // Frame 1: closed popover baseline.
    replica.submit_nv02_frame(&wire).expect("frame 1");
    flush_into_vt(replica.backend_mut(), &mut vt, &mut ansi);
    let baseline_rows = vt_rows(&vt, 140, 40);
    let baseline_snap = {
        let (store, backend) = replica.store_and_backend_mut();
        backend.paint_with_store(store);
        backend.snapshot_text()
    };
    let (trigger_col, trigger_row) =
        find_substring_cell(&vt, 140, 40, "Rust").expect("trigger label visible");
    assert!(
        trigger_col >= 80,
        "trigger must be right-aligned (got col={trigger_col}):\n{}",
        baseline_rows[usize::from(trigger_row)]
    );

    // Frame 2: open the anchored popover by setting OverlayFlags::OPEN.
    {
        let mut tx = src_store.tx();
        let cur = tx.store().try_row::<Overlay>(popover_id).unwrap().options();
        tx.edit::<Overlay>(popover_id)
            .options(cur | OverlayFlags::OPEN);
        tx.commit_into(&mut src_changes);
    }
    wire.clear();
    encoder.encode(&src_store, &src_changes, &mut wire);
    replica.submit_nv02_frame(&wire).expect("frame 2 open");

    let resolved = replica
        .backend()
        .scene()
        .resolved_overlay(popover_id)
        .expect("popover must resolve as open overlay");
    let trigger_rect = replica
        .backend()
        .visual_rect_of(replica.store(), trigger_id)
        .expect("trigger visual rect");
    assert_eq!(
        resolved.anchor, trigger_id,
        "popover must resolve anchor to docs-language-trigger (not NodeId::NULL)"
    );
    assert!(
        (resolved.origin_x - trigger_rect.x).abs() <= 1.0,
        "popover origin_x ({}) must align with trigger x ({})",
        resolved.origin_x,
        trigger_rect.x
    );
    assert!(
        resolved.origin_y >= trigger_rect.y + trigger_rect.height,
        "popover origin_y ({}) must sit below trigger bottom ({})",
        resolved.origin_y,
        trigger_rect.y + trigger_rect.height
    );

    // Paint and flush Frame 2 into vt100.
    let (store, backend) = replica.store_and_backend_mut();
    backend.ensure_painted_with_store(store);
    flush_into_vt(backend, &mut vt, &mut ansi);
    let open_rows = vt_rows(&vt, 140, 40);

    // Navbar brand logo on the left must remain untouched (popover must NOT paint at col 0..2).
    assert!(
        open_rows[usize::from(trigger_row)].contains("NV Native View"),
        "popover must not cover left-aligned navbar brand logo:\n{}",
        open_rows[..14].join("\n")
    );
    let (tl_col, tl_row) = find_substring_cell(&vt, 140, 40, "╭")
        .expect("popover top-left border corner must be painted");
    assert!(
        tl_col + 2 >= trigger_col && tl_col <= trigger_col + 2,
        "popover border col ({tl_col}) must sit directly beneath trigger col ({trigger_col}):\n{}",
        open_rows[..14].join("\n")
    );
    assert!(
        tl_row > trigger_row,
        "popover border row ({tl_row}) must sit below trigger row ({trigger_row})"
    );

    // First option ("Rust") AND second option ("Swift") must both be visible inside the popover
    // (never clipped out by the popover's 1-cell border inset!).
    let (swift_col, swift_row) =
        find_substring_cell(&vt, 140, 40, "Swift").expect("Swift option visible in popover");
    assert!(
        swift_col > tl_col && swift_row > tl_row,
        "Swift ({swift_col}, {swift_row}) must sit inside popover starting at ({tl_col}, {tl_row})"
    );
    let rust_in_popover = ((tl_row + 1)..swift_row)
        .find(|&r| {
            open_rows[usize::from(r)]
                .chars()
                .skip(usize::from(tl_col))
                .take(24)
                .collect::<String>()
                .contains("Rust")
        });
    assert!(
        rust_in_popover.is_some(),
        "first option 'Rust' must be visible between border row {tl_row} and Swift row {swift_row}:\n{}",
        open_rows[..14].join("\n")
    );

    // Hit-testing on the Swift option cell inside the popover must hit Swift's option/label node.
    let hit = replica
        .backend()
        .hit_test_cell(replica.store(), swift_col, swift_row);
    assert!(
        hit == Some(opt_ids[1]) || hit == Some(opt_lbl_ids[1]),
        "hit_test_cell({swift_col}, {swift_row}) must hit Swift option ({:?} / {:?}), got {hit:?}",
        opt_ids[1],
        opt_lbl_ids[1]
    );

    // Frame 3: close popover by clearing OverlayFlags::OPEN -> zero stale border/glyph cells.
    {
        let mut tx = src_store.tx();
        let cur = tx.store().try_row::<Overlay>(popover_id).unwrap().options();
        tx.edit::<Overlay>(popover_id)
            .options(cur & !OverlayFlags::OPEN);
        tx.commit_into(&mut src_changes);
    }
    wire.clear();
    encoder.encode(&src_store, &src_changes, &mut wire);
    replica.submit_nv02_frame(&wire).expect("frame 3 close");
    assert!(replica.backend().scene().open_overlays().is_empty());

    let (store, backend) = replica.store_and_backend_mut();
    backend.ensure_painted_with_store(store);
    let closed_snap = backend.snapshot_text();
    let dirty_close = flush_into_vt(backend, &mut vt, &mut ansi);
    assert!(dirty_close > 0, "closing popover must flush dirty cells");
    assert_eq!(
        closed_snap, baseline_snap,
        "closing popover by flag must leave zero stale cells in CellGrid"
    );
    assert_eq!(
        vt_rows(&vt, 140, 40),
        baseline_rows,
        "closing popover by flag must leave zero stale border/glyph cells in ANSI terminal"
    );

    // Frame 4 -> 5: re-open then close by removing the popover node (matching `Show::new` unmount).
    {
        let mut tx = src_store.tx();
        let cur = tx.store().try_row::<Overlay>(popover_id).unwrap().options();
        tx.edit::<Overlay>(popover_id)
            .options(cur | OverlayFlags::OPEN);
        tx.commit_into(&mut src_changes);
    }
    wire.clear();
    encoder.encode(&src_store, &src_changes, &mut wire);
    replica.submit_nv02_frame(&wire).expect("frame 4 reopen");
    flush_into_vt(replica.backend_mut(), &mut vt, &mut ansi);
    assert!(find_substring_cell(&vt, 140, 40, "Swift").is_some());

    {
        let mut tx = src_store.tx();
        tx.set_children(select_root_id, &[trigger_id]);
        tx.remove(popover_id);
        tx.commit_into(&mut src_changes);
    }
    wire.clear();
    encoder.encode(&src_store, &src_changes, &mut wire);
    replica.submit_nv02_frame(&wire).expect("frame 5 remove");
    assert!(replica.backend().scene().open_overlays().is_empty());

    let (store, backend) = replica.store_and_backend_mut();
    backend.ensure_painted_with_store(store);
    let removed_snap = backend.snapshot_text();
    flush_into_vt(backend, &mut vt, &mut ansi);
    assert_eq!(
        removed_snap, baseline_snap,
        "unmounting popover must leave zero stale cells in CellGrid"
    );
    assert_eq!(
        vt_rows(&vt, 140, 40),
        baseline_rows,
        "unmounting popover must leave zero stale border/glyph cells in ANSI terminal"
    );
}

#[test]
fn anchored_popover_tracks_scrolled_anchor_and_clears_old_border_cells() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (scroller_id, popover_id) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(60.0 * 8.0))
            .height(Length::points(20.0 * 16.0));
        tx.edit::<Visual>(NodeId::ROOT).background(Rgba::rgb(15, 15, 18));
        tx.edit::<Typography>(NodeId::ROOT).color(Rgba::rgb(241, 245, 249));

        let mut scroller = tx.spawn();
        scroller
            .edit::<Layout>()
            .flex_direction(FlexDirection::Column)
            .width(Length::points(60.0 * 8.0))
            .height(Length::points(20.0 * 16.0))
            .padding_top(Length::points(64.0))
            .padding_left(Length::points(160.0));
        scroller.edit::<Visual>().overflow_y(Overflow::Scroll);
        scroller.edit::<Scroll>();
        let sid = scroller.id();

        let mut trigger = tx.spawn();
        trigger
            .edit::<Layout>()
            .flex_shrink(0.0)
            .width(Length::points(96.0))
            .height(Length::points(32.0));
        trigger.edit::<DebugId>().id("scroll-anchor");
        trigger.edit::<TextContent>().text("Anchor");
        let tid = trigger.id();

        let mut tall_spacer = tx.spawn();
        tall_spacer
            .edit::<Layout>()
            .flex_shrink(0.0)
            .width(Length::points(96.0))
            .height(Length::points(640.0));
        let spacer_id = tall_spacer.id();

        let mut popover = tx.spawn();
        popover
            .edit::<Layout>()
            .width(Length::points(128.0))
            .height(Length::points(64.0))
            .padding_top(Length::points(16.0))
            .padding_left(Length::points(8.0));
        popover
            .edit::<Visual>()
            .background(Rgba::rgb(30, 32, 42))
            .border_width(1.0)
            .border_color(Rgba::rgb(120, 130, 150))
            .border_radius(6.0);
        popover
            .edit::<Overlay>()
            .layer(OverlayLayer::Popover)
            .anchor_id("scroll-anchor")
            .placement(OverlayPlacement::BottomStart)
            .offset_px(0.0)
            .viewport_padding_px(0.0)
            .options(OverlayFlags::OPEN | OverlayFlags::SHIFT);
        let pid = popover.id();

        let mut ptxt = tx.spawn();
        ptxt.edit::<Layout>()
            .width(Length::points(96.0))
            .height(Length::points(16.0));
        ptxt.edit::<TextContent>().text("Menu");
        let ptxt_id = ptxt.id();
        tx.set_children(pid, &[ptxt_id]);

        tx.set_children(sid, &[tid, pid, spacer_id]);
        tx.set_children(NodeId::ROOT, &[sid]);
        tx.commit_into(&mut changes);
        (sid, pid)
    };

    let mut backend = TuiBackend::new(60, 20);
    let mut vt = vt100::Parser::new(NonZeroU16::new(20).unwrap(), NonZeroU16::new(60).unwrap(), 0);
    let mut ansi = Vec::new();

    backend.commit(&store, &changes).expect("commit");
    let before_y = backend
        .scene()
        .resolved_overlay(popover_id)
        .expect("resolved before")
        .origin_y;
    flush_into_vt(&mut backend, &mut vt, &mut ansi);
    let (_, menu_row_before) = find_substring_cell(&vt, 60, 20, "Menu").expect("Menu before");

    assert!(backend.scroll_by(&store, scroller_id, 0.0, 32.0));
    let after_y = backend
        .scene()
        .resolved_overlay(popover_id)
        .expect("resolved after")
        .origin_y;
    assert!(
        (after_y - (before_y - 32.0)).abs() <= 1.0,
        "popover must track scrolled anchor: before={before_y}, after={after_y}"
    );
    flush_into_vt(&mut backend, &mut vt, &mut ansi);
    let (_, menu_row_after) = find_substring_cell(&vt, 60, 20, "Menu").expect("Menu after");
    assert_eq!(
        menu_row_after,
        menu_row_before - 2,
        "popover text must move up by 2 rows after 32pt scroll"
    );
    let rows_after = vt_rows(&vt, 60, 20);
    assert!(
        !rows_after[usize::from(menu_row_before + 2)].contains('╰'),
        "old popover bottom border row must have zero stale border cells:\n{}",
        rows_after.join("\n")
    );
}

#[test]
fn sub_cell_scroll_does_not_pull_scrolled_off_row_onto_clip_top() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let scroller_id = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(40.0 * 8.0))
            .height(Length::points(12.0 * 16.0));
        tx.edit::<Visual>(NodeId::ROOT).background(Rgba::rgb(15, 15, 18));
        tx.edit::<Typography>(NodeId::ROOT).color(Rgba::rgb(241, 245, 249));

        // Top spacer pushes scroll viewport to y = 64.0 (row 4 with cell_height = 16.0).
        let mut top_spacer = tx.spawn();
        top_spacer.edit::<Layout>().flex_shrink(0.0).width(Length::points(320.0)).height(Length::points(64.0));
        let top_spacer_id = top_spacer.id();

        let mut scroller = tx.spawn();
        scroller.edit::<Layout>().flex_direction(FlexDirection::Column).flex_shrink(0.0)
            .width(Length::points(320.0)).height(Length::points(64.0));
        scroller.edit::<Visual>().overflow_y(Overflow::Scroll);
        scroller.edit::<Scroll>();
        let sid = scroller.id();

        let mut item_a = tx.spawn();
        item_a.edit::<Layout>().flex_shrink(0.0).width(Length::points(240.0)).height(Length::points(16.0));
        item_a.edit::<TextContent>().text("SCROLL_OFF_WIDE_LABEL");
        let item_a_id = item_a.id();

        let mut item_b = tx.spawn();
        item_b.edit::<Layout>().flex_shrink(0.0).width(Length::points(240.0)).height(Length::points(16.0));
        item_b.edit::<TextContent>().text("NEXT");
        let item_b_id = item_b.id();

        let mut filler = tx.spawn();
        filler.edit::<Layout>().flex_shrink(0.0).width(Length::points(240.0)).height(Length::points(160.0));
        let filler_id = filler.id();

        tx.set_children(sid, &[item_a_id, item_b_id, filler_id]);
        tx.set_children(NodeId::ROOT, &[top_spacer_id, sid]);
        tx.commit_into(&mut changes);
        sid
    };

    let mut backend = TuiBackend::new(40, 12);
    let mut vt = vt100::Parser::new(NonZeroU16::new(12).unwrap(), NonZeroU16::new(40).unwrap(), 0);
    let mut ansi = Vec::new();
    backend.commit(&store, &changes).expect("commit");
    flush_into_vt(&mut backend, &mut vt, &mut ansi);
    assert_eq!(find_substring_cell(&vt, 40, 12, "SCROLL_OFF_WIDE_LABEL"), Some((0, 4)));
    assert_eq!(find_substring_cell(&vt, 40, 12, "NEXT"), Some((0, 5)));

    // Sub-cell scroll dy = 10.0 puts Item A at y = 54..70 (snaps to row 3..4, bottom 70 > 64.5)
    // and Item B at y = 70..86 (snaps to row 4..5). Item A must stay clipped out, never pulled
    // onto row 4 over Item B.
    assert!(backend.scroll_by(&store, scroller_id, 0.0, 10.0));
    flush_into_vt(&mut backend, &mut vt, &mut ansi);
    let rows = vt_rows(&vt, 40, 12);
    assert_eq!(rows[4].trim_end_matches([' ', '┃']), "NEXT", "row 4 must show only NEXT:\n{}", rows.join("\n"));
    assert!(
        !rows.iter().any(|r| r.contains("SCROLL_OFF") || r.contains("WIDE_LABEL")),
        "scrolled-off Item A glyphs must not bleed into viewport:\n{}",
        rows.join("\n")
    );
}
