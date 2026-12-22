//! Regression tests verifying Slice S7 store-native `TokenTable` semantic color bindings are
//! resolved into published `NvSceneView` `Visual` and `Typography` tables for foreign native hosts
//! (SwiftUI, Android/Compose, Flutter, C++), update on O(1) root/scoped palette flips with exact
//! dirty-node reporting, and yield to `StyleCascade` (`:hover`) overrides.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use nativeview_abi::table::{
    NvTableView, NV_ROW_INDEX_NO_PAGE, NV_ROW_INDEX_PAGE_BITS, NV_ROW_INDEX_PAGE_LEN,
};
use nativeview_abi::{
    ColorRgba, EventBatchBuf, EventFlags, FrameId, InteractionEvent, NodeId, NvSceneView,
    RawPointerInput, SurfaceId, TimestampUs, ValidatedEvents, NV_POINTER_TYPE_MOUSE,
};
use nativeview_engine::Viewport;
use nativeview_store::{
    ChangeSet, Length, NodeStore, NvTable, Rgba, RowPatch, SemanticColorBindings,
    SemanticColorSlot, TableSlot, TokenPaletteId, SEMANTIC_COLOR_COUNT,
};
use nativeview_tables::interaction::{InteractionState, StateStyleRule};
use nativeview_tables::tables::{Interaction, Layout, StateRules, Typography, Visual};
use nativeview_tables::StylePatchExt;
use nv_runtime::{AppFrame, RuntimeApp, RuntimeBuilder};

const LIGHT_BG: ColorRgba = ColorRgba::rgb(248, 250, 252);
const LIGHT_FG: ColorRgba = ColorRgba::rgb(15, 23, 42);
const LIGHT_BORDER: ColorRgba = ColorRgba::rgb(203, 213, 225);
const LIGHT_RING: ColorRgba = ColorRgba::rgb(37, 99, 235);

const DARK_BG: ColorRgba = ColorRgba::rgb(15, 23, 42);
const DARK_FG: ColorRgba = ColorRgba::rgb(241, 245, 249);
const DARK_BORDER: ColorRgba = ColorRgba::rgb(51, 65, 85);
const DARK_RING: ColorRgba = ColorRgba::rgb(96, 165, 250);

const SCOPED_BG: ColorRgba = ColorRgba::rgb(124, 58, 237);
const SCOPED_FG: ColorRgba = ColorRgba::rgb(255, 255, 255);
const HOVER_BG: Rgba = Rgba::rgb(220, 38, 38);

fn palette_with(
    bg: ColorRgba,
    fg: ColorRgba,
    border: ColorRgba,
    ring: ColorRgba,
) -> [ColorRgba; SEMANTIC_COLOR_COUNT] {
    let mut colors = [ColorRgba::TRANSPARENT; SEMANTIC_COLOR_COUNT];
    colors[0] = bg;
    colors[1] = fg;
    colors[2] = border;
    colors[3] = ring;
    colors
}

fn find_table(view: &NvSceneView, slot: TableSlot) -> Option<&NvTableView> {
    if view.table_count == 0 || view.tables.is_null() {
        return None;
    }
    // SAFETY: `view` is borrowed from a live `SceneReadGuard` with `table_count` contiguous views.
    let tables = unsafe { std::slice::from_raw_parts(view.tables, view.table_count as usize) };
    tables.iter().find(|t| t.slot == slot.0 as u32)
}

fn node_has_table_bit(view: &NvSceneView, id: NodeId, slot: TableSlot) -> bool {
    let idx = id.index();
    if idx >= view.node_capacity as usize || view.rows.is_null() {
        return false;
    }
    // SAFETY: `idx < view.node_capacity` and `view.rows` is valid for `node_capacity` rows.
    let row = unsafe { &*view.rows.add(idx) };
    let s = slot.0 as usize;
    (row.table_set[s >> 5] & (1u32 << (s & 31))) != 0
}

fn read_table_words<T: NvTable>(view: &NvSceneView, id: NodeId) -> Option<&[u32]> {
    if !node_has_table_bit(view, id, T::slot()) {
        return None;
    }
    let tv = find_table(view, T::slot())?;
    let (w, idx) = (tv.words as usize, id.index());
    if tv.owners.is_null() {
        if idx >= tv.row_count as usize || tv.rows.is_null() {
            return None;
        }
        // SAFETY: dense table exposes `row_count * words` contiguous `u32` words for the guard's lifetime.
        let rows = unsafe { std::slice::from_raw_parts(tv.rows, tv.row_count as usize * w) };
        return Some(&rows[idx * w..(idx + 1) * w]);
    }
    let dir_slot = idx >> NV_ROW_INDEX_PAGE_BITS;
    if dir_slot >= tv.row_index_dir_len as usize || tv.row_index_dir.is_null() {
        return None;
    }
    // SAFETY: sparse row-index directory has `row_index_dir_len` entries under the active read guard.
    let dir = unsafe { std::slice::from_raw_parts(tv.row_index_dir, tv.row_index_dir_len as usize) };
    let page = dir[dir_slot];
    if page == NV_ROW_INDEX_NO_PAGE || tv.row_index_pages.is_null() {
        return None;
    }
    let page_len = NV_ROW_INDEX_PAGE_LEN as usize;
    // SAFETY: sparse row-index pages slab has `row_index_page_count * page_len` entries.
    let pages = unsafe {
        std::slice::from_raw_parts(tv.row_index_pages, tv.row_index_page_count as usize * page_len)
    };
    let r = pages
        .get((page as usize) * page_len + (idx & (page_len - 1)))?
        .checked_sub(1)? as usize;
    if r >= tv.row_count as usize || tv.rows.is_null() {
        return None;
    }
    // SAFETY: `r < tv.row_count` and `tv.rows` holds `row_count * words` contiguous `u32` words.
    let rows = unsafe { std::slice::from_raw_parts(tv.rows, tv.row_count as usize * w) };
    Some(&rows[r * w..(r + 1) * w])
}

fn read_dirty_indices(view: &NvSceneView) -> Vec<u32> {
    if view.dirty_count == 0 || view.dirty_indices.is_null() {
        return Vec::new();
    }
    // SAFETY: `dirty_indices` points to `dirty_count` node indices under the read guard.
    unsafe { std::slice::from_raw_parts(view.dirty_indices, view.dirty_count as usize) }.to_vec()
}

struct SemanticApp {
    store: NodeStore,
    changes: ChangeSet,
    dark_flag: Arc<AtomicBool>,
    applied_dark: bool,
    initial_rendered: bool,
}

impl RuntimeApp for SemanticApp {
    fn direct_store(&self) -> Option<&NodeStore> {
        Some(&self.store)
    }

    fn direct_store_mut(&mut self) -> Option<&mut NodeStore> {
        Some(&mut self.store)
    }

    fn dispatch_events(&mut self, _events: ValidatedEvents<'_>) -> bool {
        self.dark_flag.load(Ordering::Relaxed) != self.applied_dark
    }

    fn render_frame(&mut self, _frame: FrameId) -> AppFrame<'_> {
        let want_dark = self.dark_flag.load(Ordering::Relaxed);
        if !self.initial_rendered {
            self.initial_rendered = true;
            return AppFrame::Direct { changes: &self.changes };
        }
        if want_dark != self.applied_dark {
            self.applied_dark = want_dark;
            let mut tx = self.store.tx();
            if want_dark {
                tx.set_root_token_palette(palette_with(DARK_BG, DARK_FG, DARK_BORDER, DARK_RING));
            } else {
                tx.set_root_token_palette(palette_with(LIGHT_BG, LIGHT_FG, LIGHT_BORDER, LIGHT_RING));
            }
            tx.commit_into(&mut self.changes);
            assert!(self.changes.tokens_changed);
            assert!(!self.changes.needs_layout());
            AppFrame::Direct { changes: &self.changes }
        } else {
            AppFrame::Clean
        }
    }
}

#[test]
fn published_scene_resolves_semantic_tokens_updates_on_o1_flip_and_respects_scoped_and_hover() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    let (card, scoped_child, hover_btn) = {
        let mut tx = store.tx();
        tx.set_root_token_palette(palette_with(LIGHT_BG, LIGHT_FG, LIGHT_BORDER, LIGHT_RING));

        // Pure semantic-bound card: NO Responsive/Interaction rows, NO explicit Typography row.
        let card = tx.create();
        tx.edit::<Layout>(card).width(Length::points(120.0)).height(Length::points(60.0));
        tx.set_semantic_colors(
            card,
            SemanticColorBindings {
                background: SemanticColorSlot::role(0),
                text_color: SemanticColorSlot::role(1),
                border_color: SemanticColorSlot::role(2),
                outline_color: SemanticColorSlot::role(3),
            },
        );

        // Nested ScopedTheme anchor + semantic child.
        let scoped_anchor = tx.create();
        tx.edit::<Layout>(scoped_anchor)
            .width(Length::points(120.0))
            .height(Length::points(60.0));
        let scoped_pid = tx.alloc_scoped_token_palette(
            Some(TokenPaletteId::ROOT),
            Some("accent"),
            palette_with(SCOPED_BG, SCOPED_FG, LIGHT_BORDER, LIGHT_RING),
        );
        tx.bind_node_token_palette(scoped_anchor, scoped_pid);

        let scoped_child = tx.create();
        tx.edit::<Layout>(scoped_child)
            .width(Length::points(100.0))
            .height(Length::points(40.0));
        tx.set_semantic_colors(
            scoped_child,
            SemanticColorBindings {
                background: SemanticColorSlot::role(0),
                text_color: SemanticColorSlot::role(1),
                ..SemanticColorBindings::EMPTY
            },
        );
        tx.set_children(scoped_anchor, &[scoped_child]);

        // Semantic button with a `:hover` state rule that must take precedence over semantic bg.
        let hover_btn = tx.create();
        tx.edit::<Layout>(hover_btn)
            .width(Length::points(120.0))
            .height(Length::points(60.0));
        tx.set_semantic_colors(
            hover_btn,
            SemanticColorBindings {
                background: SemanticColorSlot::role(0),
                ..SemanticColorBindings::EMPTY
            },
        );
        let hover_patch = RowPatch::new().bg(ColorRgba::from(HOVER_BG));
        tx.set_resource(
            hover_btn,
            Interaction::STATE_RULES,
            Some(&StateRules::new(vec![StateStyleRule::new(
                InteractionState::HOVER,
                hover_patch,
            )])),
        );

        tx.set_children(NodeId::ROOT, &[card, scoped_anchor, hover_btn]);
        tx.commit_into(&mut changes);
        (card, scoped_child, hover_btn)
    };

    let dark_flag = Arc::new(AtomicBool::new(false));
    let app = SemanticApp {
        store,
        changes,
        dark_flag: Arc::clone(&dark_flag),
        applied_dark: false,
        initial_rendered: false,
    };

    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 })
        .app(Box::new(app))
        .build();

    assert!(rt.tick(0.0).expect("initial tick"));

    // 1. Initial Light palette: foreign hosts read resolved concrete Rgba values.
    {
        let g = rt.acquire_scene().expect("acquire light scene");
        let v = g.view();
        let card_vis = read_table_words::<Visual>(v, card).expect("card visual");
        assert_eq!(Visual::BACKGROUND.get(card_vis), Rgba::from(LIGHT_BG));
        assert_eq!(Visual::BORDER_COLOR.get(card_vis), Rgba::from(LIGHT_BORDER));
        assert_eq!(Visual::OUTLINE_COLOR.get(card_vis), Rgba::from(LIGHT_RING));
        let card_typo = read_table_words::<Typography>(v, card).expect("card typography");
        assert_eq!(Typography::COLOR.get(card_typo), Rgba::from(LIGHT_FG));

        // Nested scoped child resolves against the scoped palette.
        let sc_vis = read_table_words::<Visual>(v, scoped_child).expect("scoped visual");
        assert_eq!(Visual::BACKGROUND.get(sc_vis), Rgba::from(SCOPED_BG));
        let sc_typo = read_table_words::<Typography>(v, scoped_child).expect("scoped typography");
        assert_eq!(Typography::COLOR.get(sc_typo), Rgba::from(SCOPED_FG));

        // Unhovered button resolves to root Light bg.
        let btn_vis = read_table_words::<Visual>(v, hover_btn).expect("btn visual");
        assert_eq!(Visual::BACKGROUND.get(btn_vis), Rgba::from(LIGHT_BG));
    }

    // 2. O(1) root palette flip to Dark: zero per-node store writes, yet NvSceneView updates and
    //    reports `card` and `hover_btn` dirty while `scoped_child` keeps its scoped palette.
    dark_flag.store(true, Ordering::Relaxed);
    let mut flip_evs = EventBatchBuf::new();
    flip_evs.push_focus(SurfaceId::ROOT, card, TimestampUs(500));
    let _ = rt.dispatch_events_with_outcome(flip_evs.as_validated()).expect("flip dispatch");
    assert!(rt.tick(0.016).expect("dark flip tick"));

    {
        let g = rt.acquire_scene().expect("acquire dark scene");
        let v = g.view();
        let card_vis = read_table_words::<Visual>(v, card).expect("card visual dark");
        assert_eq!(Visual::BACKGROUND.get(card_vis), Rgba::from(DARK_BG));
        assert_eq!(Visual::BORDER_COLOR.get(card_vis), Rgba::from(DARK_BORDER));
        assert_eq!(Visual::OUTLINE_COLOR.get(card_vis), Rgba::from(DARK_RING));
        let card_typo = read_table_words::<Typography>(v, card).expect("card typo dark");
        assert_eq!(Typography::COLOR.get(card_typo), Rgba::from(DARK_FG));

        let dirty = read_dirty_indices(v);
        assert!(dirty.contains(&(card.index() as u32)), "card must be dirty on root flip: {dirty:?}");
        assert!(
            dirty.contains(&(hover_btn.index() as u32)),
            "hover_btn must be dirty on root flip: {dirty:?}"
        );

        // Nested scoped child still has its scoped palette colors.
        let sc_vis = read_table_words::<Visual>(v, scoped_child).expect("scoped visual dark");
        assert_eq!(Visual::BACKGROUND.get(sc_vis), Rgba::from(SCOPED_BG));
        let sc_typo = read_table_words::<Typography>(v, scoped_child).expect("scoped typo dark");
        assert_eq!(Typography::COLOR.get(sc_typo), Rgba::from(SCOPED_FG));
    }

    // 3. Hovering `hover_btn` overrides semantic background with `HOVER_BG`.
    let btn_center = {
        let g = rt.acquire_scene().expect("acquire rect");
        let v = g.view();
        // SAFETY: `hover_btn.index() < node_capacity` and `rects` is live under guard.
        let r = unsafe { *v.rects.add(hover_btn.index()) };
        (r.x + r.width * 0.5, r.y + r.height * 0.5)
    };
    let mut evs = EventBatchBuf::new();
    evs.push_pointer_raw(RawPointerInput {
        surface: SurfaceId::ROOT,
        timestamp: TimestampUs(1_000),
        event: InteractionEvent::PointerMove,
        x: btn_center.0,
        y: btn_center.1,
        pointer_id: 1,
        buttons: 0,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        flags: EventFlags::EMPTY,
    });
    assert!(rt.dispatch_events_with_outcome(evs.as_validated()).expect("hover").scene_dirty);
    assert!(rt.tick(0.032).expect("tick hover"));

    {
        let g = rt.acquire_scene().expect("acquire hovered scene");
        let v = g.view();
        let btn_vis = read_table_words::<Visual>(v, hover_btn).expect("hovered visual");
        assert_eq!(Visual::BACKGROUND.get(btn_vis), HOVER_BG);
    }
}

#[test]
fn published_scene_resolves_semantic_color_patches_live_across_palette_flip_and_scoped_theme() {
    use nativeview_tables::media::{MediaQuery, ResponsiveRule};
    use nativeview_tables::tables::{Responsive, ResponsiveRules};

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    let (btn, scoped_btn) = {
        let mut tx = store.tx();
        tx.set_root_token_palette(palette_with(LIGHT_BG, LIGHT_FG, LIGHT_BORDER, LIGHT_RING));

        // Node with NO base SemanticColorBindings — only StateRules + ResponsiveRules carrying
        // `WordOpKind::SemanticColor` (`focus:bg-role3/50` + `min-w-300:text-role1`).
        let btn = tx.create();
        tx.edit::<Layout>(btn).width(Length::points(120.0)).height(Length::points(40.0));
        tx.edit::<Interaction>(btn).focusable(true);
        let mut focus_patch = RowPatch::new();
        focus_patch.set_semantic_color(Visual::BACKGROUND, SemanticColorSlot::role_alpha(3, 0.5));
        tx.set_resource(
            btn,
            Interaction::STATE_RULES,
            Some(&StateRules::new(vec![StateStyleRule::new(
                InteractionState::FOCUS,
                focus_patch,
            )])),
        );
        let mut media_patch = RowPatch::new();
        media_patch.set_semantic_color(Typography::COLOR, SemanticColorSlot::role(1));
        tx.edit::<Responsive>(btn).rules(Some(&ResponsiveRules::new(vec![ResponsiveRule {
            query: MediaQuery::min_width(300),
            patch: media_patch,
        }])));

        // ScopedTheme subtree with a node carrying a semantic-color `@media` patch.
        let scoped_anchor = tx.create();
        tx.edit::<Layout>(scoped_anchor)
            .width(Length::points(120.0))
            .height(Length::points(40.0));
        let spid = tx.alloc_scoped_token_palette(
            Some(TokenPaletteId::ROOT),
            Some("scoped"),
            palette_with(SCOPED_BG, SCOPED_FG, LIGHT_BORDER, LIGHT_RING),
        );
        tx.bind_node_token_palette(scoped_anchor, spid);

        let scoped_btn = tx.create();
        tx.edit::<Layout>(scoped_btn)
            .width(Length::points(100.0))
            .height(Length::points(30.0));
        let mut scoped_patch = RowPatch::new();
        scoped_patch
            .set_semantic_color(Visual::BACKGROUND, SemanticColorSlot::role(0))
            .set_semantic_color(Typography::COLOR, SemanticColorSlot::role(1));
        tx.edit::<Responsive>(scoped_btn).rules(Some(&ResponsiveRules::new(vec![
            ResponsiveRule {
                query: MediaQuery::min_width(300),
                patch: scoped_patch,
            },
        ])));
        tx.set_children(scoped_anchor, &[scoped_btn]);

        tx.set_children(NodeId::ROOT, &[btn, scoped_anchor]);
        tx.commit_into(&mut changes);
        (btn, scoped_btn)
    };

    let dark_flag = Arc::new(AtomicBool::new(false));
    let app = SemanticApp {
        store,
        changes,
        dark_flag: Arc::clone(&dark_flag),
        applied_dark: false,
        initial_rendered: false,
    };

    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 })
        .app(Box::new(app))
        .build();

    assert!(rt.tick(0.0).expect("initial tick"));

    // Focus `btn` so both its `focus:bg` and `min-w-300:text` semantic patches are active.
    let mut focus_ev = EventBatchBuf::new();
    focus_ev.push_focus(SurfaceId::ROOT, btn, TimestampUs(10));
    assert!(rt.dispatch_events_with_outcome(focus_ev.as_validated()).expect("focus").scene_dirty);
    assert!(rt.tick(0.016).expect("focus tick"));

    let light_ring_50 = SemanticColorSlot::role_alpha(3, 0.5)
        .resolve(&palette_with(LIGHT_BG, LIGHT_FG, LIGHT_BORDER, LIGHT_RING))
        .unwrap();
    let dark_ring_50 = SemanticColorSlot::role_alpha(3, 0.5)
        .resolve(&palette_with(DARK_BG, DARK_FG, DARK_BORDER, DARK_RING))
        .unwrap();

    // 1. Light palette: `btn` resolves against Light root; `scoped_btn` resolves against ScopedTheme.
    {
        let g = rt.acquire_scene().expect("light scene");
        let v = g.view();
        let vis = read_table_words::<Visual>(v, btn).expect("btn visual light");
        assert_eq!(Visual::BACKGROUND.get(vis), Rgba::from(light_ring_50));
        let typo = read_table_words::<Typography>(v, btn).expect("btn typo light");
        assert_eq!(Typography::COLOR.get(typo), Rgba::from(LIGHT_FG));

        let s_vis = read_table_words::<Visual>(v, scoped_btn).expect("scoped visual");
        assert_eq!(Visual::BACKGROUND.get(s_vis), Rgba::from(SCOPED_BG));
        let s_typo = read_table_words::<Typography>(v, scoped_btn).expect("scoped typo");
        assert_eq!(Typography::COLOR.get(s_typo), Rgba::from(SCOPED_FG));
    }

    // 2. O(1) root palette flip to Dark: `btn`'s active semantic patches re-resolve live to Dark
    //    with zero node writes, while `scoped_btn` keeps its ScopedTheme colors!
    dark_flag.store(true, Ordering::Relaxed);
    let mut ping = EventBatchBuf::new();
    ping.push_focus(SurfaceId::ROOT, btn, TimestampUs(20));
    let _ = rt.dispatch_events_with_outcome(ping.as_validated()).expect("flip dispatch");
    assert!(rt.tick(0.032).expect("dark tick"));

    {
        let g = rt.acquire_scene().expect("dark scene");
        let v = g.view();
        let vis = read_table_words::<Visual>(v, btn).expect("btn visual dark");
        assert_eq!(Visual::BACKGROUND.get(vis), Rgba::from(dark_ring_50));
        let typo = read_table_words::<Typography>(v, btn).expect("btn typo dark");
        assert_eq!(Typography::COLOR.get(typo), Rgba::from(DARK_FG));

        let s_vis = read_table_words::<Visual>(v, scoped_btn).expect("scoped visual dark");
        assert_eq!(Visual::BACKGROUND.get(s_vis), Rgba::from(SCOPED_BG));
        let s_typo = read_table_words::<Typography>(v, scoped_btn).expect("scoped typo dark");
        assert_eq!(Typography::COLOR.get(s_typo), Rgba::from(SCOPED_FG));
    }
}
