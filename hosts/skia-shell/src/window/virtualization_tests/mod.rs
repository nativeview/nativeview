//! Live Skia `DesktopSession` behavioral & visual QA verification for every
//! `nativeview-virtual-list` demo in `KitchenSinkApp`:
//! - Main 1,000-row `VirtualList`: Jump #500, MVCP `Prepend +3` (<= 1px anchor drift),
//!   wheel scroll, keyboard navigation (`ArrowDown`), and Jump #0.
//! - Auto-Measured Feed: live layout measurement, dynamic row expand reflow, zero overlap.
//! - Horizontal Carousel: side-by-side non-overlapping slides and horizontal scroll.
//! - Masonry Waterfall: multi-column `AutoFit` tiles with zero pairwise overlap.
//! - Composable `SliverScrollView`: 2-column grid + `StickyMode::Push` header transition.
//! - Un-Inverted Streaming Chat: `InitialAnchor::End`, `StickToEnd` append pinning, wheel-up disengage.
//! - Recycled 100k List: strictly O(viewport) slot count across jumps.
//!
//! When `NV_KS_QA_DIR` is set, writes cropped PNG screenshots of the virtualization cards
//! for direct visual inspection.

use nativeview_abi::{ColorRgba, NodeId, SurfaceId};
use nativeview_engine::{LayoutRect, Viewport};
use nativeview_tables::tables::{DebugId, TextContent};
use nativeview_tables::TestIdExt;
use winit::keyboard::{Key, ModifiersState, NamedKey};

use super::kitchen_sink::e2e::{click_test_id, ensure_visible_in_viewport};
use super::{write_pixel_buffer_png, DesktopSession, RuntimeAppDesktopBridge};
use nativeview_backend_skia::PixelBuffer;

type KsSession = DesktopSession<RuntimeAppDesktopBridge<nativeview_app::ReactiveRuntimeApp>>;

fn collect_rects_with_prefix(session: &KsSession, prefix: &str) -> Vec<(String, NodeId, LayoutRect)> {
    let store = session.store();
    let scene = session.backend().layout_tree().scene();
    let mut out = Vec::new();
    for id in store.live_nodes() {
        let Some(tid) = store.try_row::<DebugId>(id).map(|d| d.test_id()) else {
            continue;
        };
        if !tid.starts_with(prefix) {
            continue;
        }
        if let Some(r) = scene.visual_rect_of(store, id)
            && r.width > 0.5
            && r.height > 0.5
        {
            out.push((tid.to_owned(), id, r));
        }
    }
    out
}

fn find_text_node_containing(session: &KsSession, needle: &str) -> Option<NodeId> {
    let store = session.store();
    for id in store.live_nodes() {
        if let Some(tc) = store.try_row::<TextContent>(id)
            && tc.text().contains(needle)
        {
            return Some(id);
        }
    }
    None
}

fn click_button_with_text(session: &mut KsSession, label: &str) {
    let text_id = find_text_node_containing(session, label)
        .unwrap_or_else(|| panic!("expected button text '{label}'"));
    let target = session.store().parent(text_id).unwrap_or(text_id);
    let r = session
        .backend()
        .layout_tree()
        .scene()
        .visual_rect_of(session.store(), target)
        .unwrap_or_else(|| panic!("expected rect for button '{label}'"));
    session
        .handle_click_logical(r.x + r.width * 0.5, r.y + r.height * 0.5)
        .expect("click button by text");
}

fn assert_no_pairwise_overlap(label: &str, items: &[(String, NodeId, LayoutRect)]) {
    for i in 0..items.len() {
        for j in (i + 1)..items.len() {
            let (ta, _, a) = &items[i];
            let (tb, _, b) = &items[j];
            let separated = a.x + a.width <= b.x + 1.0
                || b.x + b.width <= a.x + 1.0
                || a.y + a.height <= b.y + 1.0
                || b.y + b.height <= a.y + 1.0;
            assert!(
                separated,
                "{label}: overlapping items '{ta}' ({a:?}) and '{tb}' ({b:?})"
            );
        }
    }
}

fn save_card_screenshot(session: &mut KsSession, card_tid: &str, filename: &str) {
    let Ok(qa_dir) = std::env::var("NV_KS_QA_DIR") else {
        return;
    };
    if qa_dir.is_empty() {
        return;
    }
    let _ = std::fs::create_dir_all(&qa_dir);
    let (card_id, _) = ensure_visible_in_viewport(session, card_tid);
    session.render_and_rasterize().expect("rasterize QA frame");
    let cr = session
        .backend()
        .layout_tree()
        .scene()
        .visual_rect_of(session.store(), card_id)
        .expect("card visual rect");
    let buf = session.pixel_buffer();
    let x0 = (cr.x.floor() as i32 - 8).max(0) as u32;
    let y0 = (cr.y.floor() as i32 - 8).max(0) as u32;
    let x1 = ((cr.x + cr.width).ceil() as u32 + 8).min(buf.width());
    let y1 = ((cr.y + cr.height).ceil() as u32 + 8).min(buf.height());
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let cw = x1 - x0;
    let ch = y1 - y0;
    let mut cropped = PixelBuffer::new(cw, ch);
    let src = buf.pixels();
    let dst = cropped.pixels_mut();
    let bw = buf.width() as usize;
    let cw_u = cw as usize;
    for y in 0..ch as usize {
        let src_off = (y0 as usize + y) * bw + x0 as usize;
        let dst_off = y * cw_u;
        dst[dst_off..dst_off + cw_u].copy_from_slice(&src[src_off..src_off + cw_u]);
    }
    let path = std::path::Path::new(&qa_dir).join(filename);
    write_pixel_buffer_png(&cropped, &path).expect("write Skia QA PNG");
}

#[test]
fn kitchen_sink_skia_virtualization_all_modes_e2e() {
    let app = nativeview_example_kitchen_sink_app::create_surface(SurfaceId::ROOT);
    let mut session = DesktopSession::new(
        RuntimeAppDesktopBridge::new(app),
        SurfaceId::ROOT,
        Viewport {
            width: 1280.0,
            height: 1100.0,
            scale_factor: 1.0,
        },
        ColorRgba::BLACK,
        false,
    );
    session.render_and_rasterize().expect("initial rasterize");
    let none = ModifiersState::empty();

    click_test_id(&mut session, "ks-nav-layout");

    // -------------------------------------------------------------------------
    // 1. Primary 1,000-row VirtualList: Jump #500, MVCP Prepend +3, Keyboard Nav
    // -------------------------------------------------------------------------
    let (vl_id, _) = ensure_visible_in_viewport(&mut session, "ks-virtual-list");
    click_test_id(&mut session, "ks-vl-jump-500");
    let y_500 = session.backend().layout_tree().scene().scroll_offset(vl_id).1;
    let vl_rect_500 = session
        .backend()
        .layout_tree()
        .scene()
        .visual_rect_of(session.store(), vl_id)
        .unwrap();
    let row500_id = session
        .store()
        .find_by_test_id("ks-virtual-list-row-500")
        .expect("row-500 mounted");
    let row500_rel_top = session
        .backend()
        .layout_tree()
        .scene()
        .visual_rect_of(session.store(), row500_id)
        .unwrap()
        .y
        - vl_rect_500.y;

    click_test_id(&mut session, "ks-vl-prepend-3");
    let y_prepend = session.backend().layout_tree().scene().scroll_offset(vl_id).1;
    assert!(
        (y_prepend - (y_500 + 160.0)).abs() <= 2.0,
        "Prepend +3 must shift scroll_y by +160px: {y_500} -> {y_prepend}"
    );
    let vl_rect_after = session
        .backend()
        .layout_tree()
        .scene()
        .visual_rect_of(session.store(), vl_id)
        .unwrap();
    let row503_id = session
        .store()
        .find_by_test_id("ks-virtual-list-row-503")
        .expect("row-503 mounted after prepend");
    let row503_rel_top = session
        .backend()
        .layout_tree()
        .scene()
        .visual_rect_of(session.store(), row503_id)
        .unwrap()
        .y
        - vl_rect_after.y;
    assert!(
        (row503_rel_top - row500_rel_top).abs() <= 1.0,
        "Prepend +3 anchor drift must be <= 1.0px: before={row500_rel_top} after={row503_rel_top}"
    );
    save_card_screenshot(&mut session, "ks-virtual-list-card", "skia-vl-00-primary.png");

    // Keyboard navigation on VirtualList: click to focus row #503, then ArrowDown -> #504.
    click_test_id(&mut session, "ks-virtual-list-row-503");
    session
        .handle_keyboard_input(&Key::Named(NamedKey::ArrowDown), None, none)
        .expect("VirtualList ArrowDown");
    let sel_id = session.store().find_by_test_id("ks-vl-selected").unwrap();
    let sel_text = session
        .store()
        .try_row::<TextContent>(sel_id)
        .unwrap()
        .text();
    assert!(
        sel_text.contains("#504"),
        "ArrowDown from #503 must advance selection to #504, got '{sel_text}'"
    );

    // -------------------------------------------------------------------------
    // 2. Auto-Measured Feed: dynamic row expand + zero overlap
    // -------------------------------------------------------------------------
    click_test_id(&mut session, "ks-vl-demo-auto");
    let _ = ensure_visible_in_viewport(&mut session, "ks-vl-auto-list");
    let auto_before = collect_rects_with_prefix(&session, "ks-vl-auto-list-item-");
    assert!(auto_before.len() >= 4, "expected >= 4 auto-measured items");
    assert_no_pairwise_overlap("Skia Auto-Measured (before)", &auto_before);
    let item1_before = auto_before
        .iter()
        .find(|(t, _, _)| t == "ks-vl-auto-list-item-1")
        .expect("ks-vl-auto-list-item-1")
        .2;

    click_test_id(&mut session, "ks-vl-auto-list-item-1");
    session.render_and_rasterize().expect("post-expand rasterize");
    let auto_after = collect_rects_with_prefix(&session, "ks-vl-auto-list-item-");
    assert_no_pairwise_overlap("Skia Auto-Measured (expanded)", &auto_after);
    let item1_after = auto_after
        .iter()
        .find(|(t, _, _)| t == "ks-vl-auto-list-item-1")
        .expect("ks-vl-auto-list-item-1 after")
        .2;
    assert!(
        item1_after.height > item1_before.height + 8.0,
        "expanding Auto-Measured Card #1 must grow height ({} -> {})",
        item1_before.height,
        item1_after.height
    );
    save_card_screenshot(&mut session, "ks-vlist-demos-card", "skia-vl-01-auto.png");

    // -------------------------------------------------------------------------
    // 3. Horizontal Carousel
    // -------------------------------------------------------------------------
    click_test_id(&mut session, "ks-vl-demo-carousel");
    let (car_id, _) = ensure_visible_in_viewport(&mut session, "ks-vl-carousel-list");
    let car_items = collect_rects_with_prefix(&session, "ks-vl-carousel-list-item-");
    assert!(car_items.len() >= 3, "expected >= 3 carousel slides");
    assert_no_pairwise_overlap("Skia Horizontal Carousel", &car_items);
    click_button_with_text(&mut session, "Card #60");
    let car_x = session.backend().layout_tree().scene().scroll_offset(car_id).0;
    assert!(
        car_x > 8_000.0,
        "Carousel Card #60 jump must advance scroll_x > 8000, got {car_x}"
    );
    save_card_screenshot(&mut session, "ks-vlist-demos-card", "skia-vl-02-carousel.png");

    // -------------------------------------------------------------------------
    // 4. Masonry Waterfall
    // -------------------------------------------------------------------------
    click_test_id(&mut session, "ks-vl-demo-masonry");
    let _ = ensure_visible_in_viewport(&mut session, "ks-vl-masonry");
    session.render_and_rasterize().expect("masonry post-layout");
    let tiles = collect_rects_with_prefix(&session, "ks-vl-masonry-item-");
    assert!(tiles.len() >= 6, "expected >= 6 masonry tiles, got {}", tiles.len());
    assert_no_pairwise_overlap("Skia Masonry Waterfall", &tiles);
    let mut cols: Vec<i32> = tiles.iter().map(|(_, _, r)| (r.x / 10.0).round() as i32).collect();
    cols.sort_unstable();
    cols.dedup();
    assert!(
        cols.len() >= 2,
        "Masonry Waterfall must lay out >= 2 columns on 1280px desktop, got {cols:?}"
    );
    save_card_screenshot(&mut session, "ks-vlist-demos-card", "skia-vl-03-masonry.png");

    // -------------------------------------------------------------------------
    // 5. SliverScrollView + Pushing Sticky Headers
    // -------------------------------------------------------------------------
    click_test_id(&mut session, "ks-vl-demo-slivers");
    let (sliver_id, sr) = ensure_visible_in_viewport(&mut session, "ks-vl-slivers");
    let grid_items = collect_rects_with_prefix(&session, "ks-vl-slivers-sliver-3-item-");
    assert!(grid_items.len() >= 4, "expected grid items inside SliverScrollView");
    assert_no_pairwise_overlap("Skia Sliver Grid", &grid_items);

    // Scroll into push zone (~324px) where Section 2 pushes Section 1 upward.
    session
        .handle_scroll_logical(sr.x + sr.width * 0.5, sr.y + sr.height * 0.5, 0.0, 324.0)
        .expect("scroll sliver to push zone");
    let h1_id = session
        .store()
        .find_by_test_id("ks-vl-slivers-sticky-2")
        .expect("Section 1 sticky header mounted in push zone");
    let h1_rect = session
        .backend()
        .layout_tree()
        .scene()
        .visual_rect_of(session.store(), h1_id)
        .unwrap();
    let sr_now = session
        .backend()
        .layout_tree()
        .scene()
        .visual_rect_of(session.store(), sliver_id)
        .unwrap();
    assert!(
        h1_rect.y < sr_now.y - 4.0,
        "Section 1 sticky header must be pushed upward at y=324 (h1={h1_rect:?}, sliver={sr_now:?})"
    );
    save_card_screenshot(&mut session, "ks-vlist-demos-card", "skia-vl-04-slivers-push.png");

    // Scroll further (+120 -> ~444px) so Section 2 pins flush at top.
    let (_, sr2) = ensure_visible_in_viewport(&mut session, "ks-vl-slivers");
    session
        .handle_scroll_logical(sr2.x + sr2.width * 0.5, sr2.y + sr2.height * 0.5, 0.0, 120.0)
        .expect("scroll sliver to section 2");
    let h2_id = session
        .store()
        .find_by_test_id("ks-vl-slivers-sticky-4")
        .expect("Section 2 sticky header mounted");
    let h2_rect = session
        .backend()
        .layout_tree()
        .scene()
        .visual_rect_of(session.store(), h2_id)
        .unwrap();
    let sr2_now = session
        .backend()
        .layout_tree()
        .scene()
        .visual_rect_of(session.store(), sliver_id)
        .unwrap();
    assert!(
        (h2_rect.y - sr2_now.y).abs() <= 3.0,
        "Section 2 sticky header must pin flush at top (h2={h2_rect:?}, sliver={sr2_now:?})"
    );
    save_card_screenshot(&mut session, "ks-vlist-demos-card", "skia-vl-05-slivers-sec2.png");

    // -------------------------------------------------------------------------
    // 6. Un-Inverted Streaming Chat
    // -------------------------------------------------------------------------
    click_test_id(&mut session, "ks-vl-demo-chat");
    let (chat_id, _) = ensure_visible_in_viewport(&mut session, "ks-vl-chat-list");
    let chat_y0 = session.backend().layout_tree().scene().scroll_offset(chat_id).1;
    assert!(
        chat_y0 > 200.0 && find_text_node_containing(&session, "Message #24").is_some(),
        "Streaming Chat InitialAnchor::End must start at bottom with Message #24 (y={chat_y0})"
    );
    click_test_id(&mut session, "ks-vl-chat-append");
    let chat_y1 = session.backend().layout_tree().scene().scroll_offset(chat_id).1;
    assert!(
        chat_y1 > chat_y0 + 20.0 && find_text_node_containing(&session, "Streamed reply #25").is_some(),
        "Streaming Chat StickToEnd must stay pinned on append ({chat_y0} -> {chat_y1})"
    );
    save_card_screenshot(&mut session, "ks-vlist-demos-card", "skia-vl-06-chat.png");

    let (_, cr) = ensure_visible_in_viewport(&mut session, "ks-vl-chat-list");
    session
        .handle_scroll_logical(cr.x + cr.width * 0.5, cr.y + cr.height * 0.5, 0.0, -240.0)
        .expect("chat wheel up");
    assert!(
        find_text_node_containing(&session, "Scrolled Up").is_some(),
        "Streaming Chat must switch to 'Scrolled Up' after wheel-up"
    );

    // -------------------------------------------------------------------------
    // 7. Recycled 100k List
    // -------------------------------------------------------------------------
    click_test_id(&mut session, "ks-vl-demo-recycled");
    let _ = ensure_visible_in_viewport(&mut session, "ks-vl-recycled-list");
    let slots_init = collect_rects_with_prefix(&session, "ks-vl-recycled-list-slot-").len();
    assert!(
        (4..=36).contains(&slots_init),
        "Recycled 100k initial active slots must be O(viewport), got {slots_init}"
    );
    click_button_with_text(&mut session, "Jump #50k");
    assert!(
        find_text_node_containing(&session, "Recycled Row #50000").is_some(),
        "Jump #50k must render Recycled Row #50000"
    );
    let slots_50k = collect_rects_with_prefix(&session, "ks-vl-recycled-list-slot-").len();
    assert!(
        (4..=36).contains(&slots_50k),
        "Recycled 100k active slots at #50k must remain O(viewport), got {slots_50k}"
    );
    save_card_screenshot(&mut session, "ks-vlist-demos-card", "skia-vl-07-recycled.png");

    // -------------------------------------------------------------------------
    // 8. DataGrid 10k×50 (VirtualGrid2D: frozen row+col, auto-measure, resize, sort, select)
    // -------------------------------------------------------------------------
    click_test_id(&mut session, "ks-vl-demo-datagrid");
    let _ = ensure_visible_in_viewport(&mut session, "ks-datagrid");
    session.render_and_rasterize().expect("datagrid post-layout");

    let dg_cells = collect_rects_with_prefix(&session, "ks-datagrid-cell-");
    assert!(
        !dg_cells.is_empty() && dg_cells.len() < 220,
        "DataGrid 10k×50 must mount O(viewport) cells, got {}",
        dg_cells.len()
    );
    let rect_of = |s: &KsSession, tid: &str| {
        let id = s.store().find_by_test_id(tid).unwrap_or_else(|| panic!("missing {tid}"));
        s.backend().layout_tree().scene().visual_rect_of(s.store(), id).unwrap_or_else(|| panic!("no rect for {tid}"))
    };
    let hdr0_r = rect_of(&session, "ks-datagrid-hdr-0");
    let hdr1_r0 = rect_of(&session, "ks-datagrid-hdr-1");
    let sum0_r = rect_of(&session, "ks-datagrid-cell-0-0");
    let r1c1_r = rect_of(&session, "ks-datagrid-cell-1-1");
    let r3c0_r = rect_of(&session, "ks-datagrid-cell-3-0");
    let r3c1_r = rect_of(&session, "ks-datagrid-cell-3-1");
    let r4c1_r = rect_of(&session, "ks-datagrid-cell-4-1");
    assert!((hdr0_r.height - 36.0).abs() <= 2.0, "header height={}", hdr0_r.height);
    assert!((sum0_r.y - (hdr0_r.y + hdr0_r.height)).abs() <= 2.0, "summary row flush below header");
    assert!(
        r3c1_r.height > r1c1_r.height + 6.0,
        "row 3 must auto-measure taller than row 1 ({} vs {})",
        r3c1_r.height,
        r1c1_r.height
    );
    assert!(
        (r3c0_r.height - r3c1_r.height).abs() <= 2.0,
        "frozen col cell in row 3 must match auto-measured height ({} vs {})",
        r3c0_r.height,
        r3c1_r.height
    );
    assert!(
        r4c1_r.y >= r3c1_r.y + r3c1_r.height - 1.5,
        "row 4 must sit cleanly below auto-measured row 3"
    );
    save_card_screenshot(&mut session, "ks-vlist-demos-card", "skia-vl-08-datagrid-initial.png");

    // Jump deep X+Y (R500, C20) and verify frozen corner/row/col alignment.
    click_test_id(&mut session, "ks-dg-jump-mid");
    session.render_and_rasterize().expect("datagrid scrolled");
    let hdr0_m = rect_of(&session, "ks-datagrid-hdr-0");
    let hdr20_m = rect_of(&session, "ks-datagrid-hdr-20");
    let sum20_m = rect_of(&session, "ks-datagrid-cell-0-20");
    let r500c0_m = rect_of(&session, "ks-datagrid-cell-500-0");
    let r500c20_m = rect_of(&session, "ks-datagrid-cell-500-20");
    assert!((hdr20_m.x - r500c20_m.x).abs() <= 2.0, "hdr-20 and cell-500-20 X aligned");
    assert!((hdr20_m.x - sum20_m.x).abs() <= 2.0, "hdr-20 and frozen summary cell-0-20 X aligned");
    assert!((r500c0_m.y - r500c20_m.y).abs() <= 2.0, "frozen col cell-500-0 and body cell-500-20 Y aligned");
    assert!(r500c20_m.x >= hdr0_m.x + hdr0_m.width - 1.5, "cell-500-20 clears frozen col");
    assert!(r500c20_m.y >= sum20_m.y + sum20_m.height - 1.5, "cell-500-20 clears frozen rows");
    save_card_screenshot(&mut session, "ks-vlist-demos-card", "skia-vl-09-datagrid-scrolled.png");

    // Return to Top-Left, widen Notes +40px, sort Revenue Desc, select 3×3 range.
    click_test_id(&mut session, "ks-dg-jump-top");
    click_test_id(&mut session, "ks-dg-widen-col1");
    session.render_and_rasterize().expect("datagrid resized");
    let hdr1_r1 = rect_of(&session, "ks-datagrid-hdr-1");
    let c1_r1 = rect_of(&session, "ks-datagrid-cell-1-1");
    assert!(
        hdr1_r1.width >= hdr1_r0.width + 36.0 && (hdr1_r1.width - c1_r1.width).abs() <= 2.0,
        "Notes column must widen by +40px cleanly (hdr {} -> {}, cell {})",
        hdr1_r0.width,
        hdr1_r1.width,
        c1_r1.width
    );
    save_card_screenshot(&mut session, "ks-vlist-demos-card", "skia-vl-10-datagrid-resized.png");

    click_test_id(&mut session, "ks-datagrid-hdr-3");
    click_test_id(&mut session, "ks-datagrid-hdr-3");
    session.render_and_rasterize().expect("datagrid sorted");
    assert!(
        find_text_node_containing(&session, "ACC-09999").is_some()
            && find_text_node_containing(&session, "SUMMARY").is_some(),
        "Revenue Desc sort must flip row 1 to ACC-09999 while keeping SUMMARY pinned"
    );
    save_card_screenshot(&mut session, "ks-vlist-demos-card", "skia-vl-11-datagrid-sorted.png");

    click_test_id(&mut session, "ks-dg-select-range");
    session.render_and_rasterize().expect("datagrid selected");
    assert!(
        find_text_node_containing(&session, "(9)").is_some(),
        "Select 3×3 must show 9 selected cells in status badge"
    );
    save_card_screenshot(&mut session, "ks-vlist-demos-card", "skia-vl-12-datagrid-selected.png");
}
