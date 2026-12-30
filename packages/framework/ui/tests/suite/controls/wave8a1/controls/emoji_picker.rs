//! `EmojiPicker`: roles, search with an IME, skin tones, recent emojis, keyboard and focus.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, InteractionEvent, PointerEventInput, SurfaceId, TimestampUs,
};
use nativeview_interop::traits::ReducedMotion;
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::{Accessibility, AriaRole, FocusRequestToken, Interaction};
use nativeview_text_input::{
    TextInput as TextInputTable, TextInputEvent, TextInputEventBufExt, TextSelection,
};
use nativeview_ui::prelude::*;
use nativeview_view::AnyView;

use super::super::{focus_request, send};
use crate::common::{TextScope, UiHarness, subtree_text};

fn picker(category: Option<EmojiCategory>) -> UiHarness {
    UiHarness::new(move || {
        let handle = use_emoji_picker();
        if let Some(category) = category {
            let _ = handle.write(|s| {
                for shortcode in ["fire", "star"] {
                    if let Some(index) = EMOJI_CATALOG.iter().position(|e| e.shortcode == shortcode)
                    {
                        let _ = s.select_catalog(index);
                    }
                }
                s.set_category(category);
            });
        }
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                EmojiPicker::builder()
                    .test_id("ep")
                    .handle(Some(handle))
                    .build(),
            ))
            .build()
    })
}

/// The cells that asked the host for focus.
fn focused_cells(h: &UiHarness) -> Vec<String> {
    let mut cells = Vec::new();
    for row in h.children_of(h.find("ep-grid")) {
        for cell in h.children_of(row) {
            let request = h
                .surface
                .store()
                .try_row::<Interaction>(cell)
                .map_or(FocusRequestToken::None, |i| i.focus_request());
            if request != FocusRequestToken::None {
                cells.extend(h.raw_str(cell, "testID").map(str::to_owned));
            }
        }
    }
    cells
}

#[test]
fn emoji_picker_ui_tablist_grid_search_ime_skin_tone_recents_and_rtl() {
    let selected: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let selected_cb = Rc::clone(&selected);
    let tones: Rc<RefCell<Vec<SkinTone>>> = Rc::new(RefCell::new(Vec::new()));
    let tones_cb = Rc::clone(&tones);

    let mut h = UiHarness::new(move || {
        let scb = Rc::clone(&selected_cb);
        let tcb = Rc::clone(&tones_cb);
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                EmojiPicker::builder()
                    .test_id("ep")
                    .columns(4)
                    .direction(LayoutDirection::Rtl)
                    .on_select(move |g: String| scb.borrow_mut().push(g))
                    .on_skin_tone_change(move |t: SkinTone| tcb.borrow_mut().push(t))
                    .build(),
            ))
            .build()
    });

    // ARIA roles: tablist, grid, skin-tone radiogroup.
    let tablist = h.find("ep-tablist");
    let grid = h.find("ep-grid");
    let skin_group = h.find("ep-skin-tones");
    assert_eq!(
        h.surface
            .store()
            .try_row::<Accessibility>(tablist)
            .and_then(|a| a.role()),
        Some(AriaRole::TabList)
    );
    assert_eq!(
        h.surface
            .store()
            .try_row::<Accessibility>(grid)
            .and_then(|a| a.role()),
        Some(AriaRole::Grid)
    );
    assert_eq!(
        h.surface
            .store()
            .try_row::<Accessibility>(skin_group)
            .and_then(|a| a.role()),
        Some(AriaRole::RadioGroup)
    );

    // Select skin tone 3 (Medium) via radiogroup.
    h.press("ep-tone-3");
    assert_eq!(*tones.borrow(), vec![SkinTone::Medium]);

    // Realistic IME flow: CompositionStart -> CompositionEnd(committed_slice) + Change(full_buffer),
    // plus CompositionEnd("") cancel proving existing query survives intact.
    let search_id = h.find("ep-search");
    let ts1 = TimestampUs(h.next_ts());
    let mut b_ime = EventBatchBuf::new();
    b_ime.push_composition(
        SurfaceId::ROOT,
        search_id,
        ts1,
        TextInputEvent::CompositionStart,
        "th",
    );
    let _ = h.dispatch_events(b_ime.as_validated());
    h.render();
    let ts2 = TimestampUs(h.next_ts());
    let ts3 = TimestampUs(h.next_ts());
    let mut b_end = EventBatchBuf::new();
    b_end.push_composition(
        SurfaceId::ROOT,
        search_id,
        ts2,
        TextInputEvent::CompositionEnd,
        "up",
    );
    b_end.push_text_change_with_selection(
        SurfaceId::ROOT,
        search_id,
        ts3,
        "thumbs_up",
        TextSelection::collapsed(9),
    );
    let _ = h.dispatch_events(b_end.as_validated());
    h.render();

    // IME cancel/blur (`CompositionEnd("")` with no Change) must preserve "thumbs_up"!
    let ts4 = TimestampUs(h.next_ts());
    let ts5 = TimestampUs(h.next_ts());
    let mut b_cancel = EventBatchBuf::new();
    b_cancel.push_composition(
        SurfaceId::ROOT,
        search_id,
        ts4,
        TextInputEvent::CompositionStart,
        "",
    );
    b_cancel.push_composition(
        SurfaceId::ROOT,
        search_id,
        ts5,
        TextInputEvent::CompositionEnd,
        "",
    );
    let _ = h.dispatch_events(b_cancel.as_validated());
    h.render();

    assert!(h.maybe_find("ep-cell-thumbs_up").is_some());
    // Selecting thumbs_up emits Medium Fitzpatrick-toned glyph and populates MRU recents strip!
    h.press("ep-cell-thumbs_up");
    assert_eq!(*selected.borrow(), vec!["\u{1F44D}\u{1F3FD}"]);

    // Clearing search reveals the recents strip containing the selected emoji.
    h.change_text("ep-search", "");
    assert!(h.maybe_find("ep-recents").is_some());

    for key in ["Enter", " "] {
        let recent = h.children_of(h.children_of(h.find("ep-recents"))[1])[0];
        send(&mut h, |b, [at]| {
            b.push_key_down(nativeview_abi::KeyEventInput {
                surface: SurfaceId::ROOT,
                node: recent,
                timestamp: at,
                key,
                code: "",
                flags: EventFlags::EMPTY,
                key_code: 0,
            });
        });
    }
    assert_eq!(selected.borrow().as_slice(), ["👍🏽", "👍🏽", "👍🏽"]);

    // The logical next cell is to the left in RTL, including with reduced motion.
    let traits = h.traits.clone();
    h.surface
        .in_root_scope(|| traits.set::<ReducedMotion>(true));
    let second = h.children_of(h.children_of(h.find("ep-grid"))[0])[1];
    let expected = h.raw_str(second, "testID").expect("second cell").to_owned();
    h.keydown("ep-grid", "ArrowLeft", false);
    assert_eq!(focused_cells(&h), [expected]);
}

#[test]
fn emoji_picker_custom_columns_search_tablist_arrow_down_skin_tone_rtl_and_recents_leave() {
    let tones: Rc<RefCell<Vec<SkinTone>>> = Rc::new(RefCell::new(Vec::new()));
    let tones_cb = Rc::clone(&tones);

    let mut h = UiHarness::new(move || {
        let handle = use_emoji_picker();
        let _ = handle.write(|s| *s = std::mem::take(s).with_columns(3));
        let tcb = Rc::clone(&tones_cb);
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                EmojiPicker::builder()
                    .test_id("ep")
                    .handle(Some(handle))
                    .direction(LayoutDirection::Rtl)
                    .on_skin_tone_change(move |t: SkinTone| tcb.borrow_mut().push(t))
                    .build(),
            ))
            .build()
    });

    // External handle `columns = 3` is honored in rendered grid rows (not hardcoded prop default 8).
    let grid = h.find("ep-grid");
    let first_row = h.children_of(grid)[0];
    assert_eq!(
        h.children_of(first_row).len(),
        3,
        "grid row width must follow external handle.columns()"
    );

    // During active search, active category tab keeps tab_index = 0 so tablist stays reachable.
    h.change_text("ep-search", "thumbs_up");
    let smileys_tab = h.find("ep-tab-smileys");
    assert_eq!(
        h.surface
            .store()
            .try_row::<Interaction>(smileys_tab)
            .and_then(|i| i.tab_index()),
        Some(0),
        "active tab must stay in Tab order while searching"
    );

    // ArrowDown in search box moves DOM focus to first result cell via FocusRequestToken.
    let cell_id = h.find("ep-cell-thumbs_up");
    let tok_before = h
        .surface
        .store()
        .try_row::<Interaction>(cell_id)
        .map_or(FocusRequestToken::None, |i| i.focus_request());
    h.keydown("ep-search", "ArrowDown", false);
    let tok_after = h
        .surface
        .store()
        .try_row::<Interaction>(cell_id)
        .map_or(FocusRequestToken::None, |i| i.focus_request());
    assert_ne!(
        tok_after, tok_before,
        "ArrowDown in search must request focus on the active grid cell"
    );

    // Escape in grid clears active search query.
    h.keydown("ep-grid", "Escape", false);
    assert!(
        h.surface
            .store()
            .try_row::<TextInputTable>(h.find("ep-search"))
            .is_some_and(|ti| ti.value().is_empty()),
        "Escape in grid must clear search query"
    );

    // RTL skin-tone radiogroup: ArrowLeft moves forward (Default -> Light), End -> Dark, Home -> Default.
    h.keydown("ep-tone-0", "ArrowLeft", false);
    assert_eq!(tones.borrow().last().copied(), Some(SkinTone::Light));
    let tone1 = h.find("ep-tone-1");
    assert_ne!(
        h.surface
            .store()
            .try_row::<Interaction>(tone1)
            .map_or(FocusRequestToken::None, |i| i.focus_request()),
        FocusRequestToken::None
    );
    h.keydown("ep-tone-1", "End", false);
    assert_eq!(tones.borrow().last().copied(), Some(SkinTone::Dark));
    h.keydown("ep-tone-5", "Home", false);
    assert_eq!(tones.borrow().last().copied(), Some(SkinTone::Default));

    // Selecting an emoji populates the recents strip. The preview shows the recent emoji under
    // the pointer, and the active one of the grid again when the pointer leaves.
    h.change_text("ep-search", "rocket");
    h.press("ep-cell-rocket");
    h.change_text("ep-search", "");
    let recent = h.children_of(h.children_of(h.find("ep-recents"))[1])[0];
    let preview =
        |h: &UiHarness| subtree_text(h.surface.store(), h.find("ep-preview"), TextScope::All);
    let hover = |h: &mut UiHarness, event| {
        send(h, |batch, [at]| {
            batch.push_pointer(PointerEventInput {
                flags: EventFlags::NO_BUBBLE,
                ..PointerEventInput::at(SurfaceId::ROOT, recent, at, event, 4.0, 4.0)
            });
        });
    };
    let active = preview(&h);
    assert!(!active.contains(":rocket:"), "{active}");
    hover(&mut h, InteractionEvent::PointerEnter);
    assert!(preview(&h).contains(":rocket:"), "{}", preview(&h));
    hover(&mut h, InteractionEvent::PointerLeave);
    assert_eq!(preview(&h), active);
}

/// The keyboard moves the focus into the grid once. Later results must not take it from the field.
#[test]
fn typing_on_after_a_visit_to_the_grid_keeps_the_focus_in_the_search_field() {
    let mut h = picker(None);
    h.change_text("ep-search", "fire");
    assert!(focused_cells(&h).is_empty());
    h.keydown("ep-search", "ArrowDown", false);
    assert_eq!(focused_cells(&h).len(), 1);

    h.change_text("ep-search", "rocket");
    assert!(h.maybe_find("ep-cell-rocket").is_some());
    assert!(
        focused_cells(&h).is_empty(),
        "results took the focus from the search field"
    );
    h.change_text("ep-search", "");
    assert!(focused_cells(&h).is_empty());

    h.change_text("ep-search", "rocket");
    h.keydown("ep-search", "ArrowDown", false);
    assert_eq!(focused_cells(&h).len(), 1);
}

/// Keys pressed in the grid replace the cell that has the focus, so the focus has to follow.
#[test]
fn escape_and_choosing_a_recent_emoji_keep_the_focus_in_the_grid() {
    let mut h = picker(None);
    h.change_text("ep-search", "rocket");
    h.keydown("ep-grid", "Escape", false);
    let first = h.children_of(h.children_of(h.find("ep-grid"))[0])[0];
    let first = h.raw_str(first, "testID").map(str::to_owned);
    assert_eq!(focused_cells(&h), Vec::from_iter(first));

    let mut h = picker(Some(EmojiCategory::Recent));
    assert_eq!(
        h.children_of(h.children_of(h.find("ep-grid"))[0])[1],
        h.find("ep-cell-fire")
    );
    h.keydown("ep-grid", "ArrowRight", false);
    let before = focus_request(&h, "ep-cell-fire");
    h.keydown("ep-grid", "Enter", false);
    let row = h.children_of(h.find("ep-grid"))[0];
    assert_eq!(h.children_of(row)[0], h.find("ep-cell-fire"));
    assert_ne!(before, FocusRequestToken::None);
    assert_ne!(focus_request(&h, "ep-cell-fire"), FocusRequestToken::None);
}

#[test]
fn no_match_and_empty_recents_have_no_active_cell_and_escape_returns_to_search() {
    let mut h = UiHarness::new(|| {
        let picker = use_emoji_picker();
        picker.set_category(EmojiCategory::Recent);
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                EmojiPicker::builder()
                    .test_id("ep")
                    .handle(Some(picker))
                    .build(),
            ))
            .build()
    });
    assert!(h.maybe_find("ep-empty").is_some());
    h.change_text("ep-search", "rocket");
    h.keydown("ep-search", "ArrowDown", false);
    assert_eq!(focused_cells(&h), ["ep-cell-rocket"]);
    let before = focus_request(&h, "ep-search");
    h.keydown("ep-grid", "Escape", false);
    assert!(h.maybe_find("ep-empty").is_some());
    assert!(h.maybe_find("ep-grid").is_none());
    assert_ne!(focus_request(&h, "ep-search"), before);
    h.change_text("ep-search", "fire");
    assert!(focused_cells(&h).is_empty());
}

#[test]
fn no_search_results_can_be_cleared_without_moving_focus() {
    let mut h = picker(None);
    h.change_text("ep-search", "zzzqqq");
    assert!(h.maybe_find("ep-empty").is_some());
    assert!(h.maybe_find("ep-grid").is_none());
    h.keydown("ep-search", "ArrowDown", false);
    h.keydown("ep-search", "Escape", false);
    assert!(focused_cells(&h).is_empty());
}

fn check_shortcuts(target: &str, keys: &[&str]) {
    let mut h = picker(None);
    let tab_stop = |h: &UiHarness, id: &str| {
        h.surface
            .store()
            .try_row::<Interaction>(h.find(id))
            .and_then(|row| row.tab_index())
    };
    for modifier in [
        EventFlags::MOD_META,
        EventFlags::MOD_ALT,
        EventFlags::MOD_CTRL,
    ] {
        for key in keys {
            h.keydown_with(target, key, modifier);
            let prevented = h.surface.take_default_prevented();
            assert_eq!(
                (
                    prevented,
                    focused_cells(&h),
                    tab_stop(&h, "ep-tab-smileys"),
                    tab_stop(&h, "ep-tone-0")
                ),
                (false, vec![], Some(0), Some(0)),
                "{target} {modifier:?} {key}"
            );
        }
    }
    let key = if target == "ep-search" {
        "ArrowDown"
    } else {
        "ArrowRight"
    };
    h.keydown_with(target, key, EventFlags::MOD_SHIFT);
    assert!(h.surface.take_default_prevented(), "{target} Shift+{key}");
    match target {
        "ep-tab-smileys" => assert_eq!(tab_stop(&h, "ep-tab-people"), Some(0)),
        "ep-tone-0" => assert_eq!(tab_stop(&h, "ep-tone-1"), Some(0)),
        _ => assert_eq!(focused_cells(&h).len(), 1),
    }
}

#[test]
fn modified_category_navigation_preserves_browser_shortcuts() {
    check_shortcuts(
        "ep-tab-smileys",
        &["ArrowLeft", "ArrowRight", "Home", "End"],
    );
}

#[test]
fn modified_grid_navigation_preserves_browser_shortcuts() {
    check_shortcuts(
        "ep-grid",
        &[
            "ArrowRight",
            "ArrowLeft",
            "ArrowDown",
            "ArrowUp",
            "Home",
            "End",
            "PageDown",
            "PageUp",
        ],
    );
}

#[test]
fn modified_tone_navigation_preserves_browser_shortcuts() {
    check_shortcuts(
        "ep-tone-0",
        &[
            "ArrowLeft",
            "ArrowRight",
            "ArrowDown",
            "ArrowUp",
            "Home",
            "End",
        ],
    );
}

#[test]
fn modified_search_navigation_preserves_browser_shortcuts() {
    check_shortcuts("ep-search", &["ArrowDown"]);
}

#[test]
fn tab_arrows_update_the_host_focus_along_with_the_tab_stop() {
    let mut h = picker(None);
    for (from, key, to) in [
        ("ep-tab-smileys", "ArrowRight", "ep-tab-people"),
        ("ep-tab-people", "ArrowLeft", "ep-tab-smileys"),
    ] {
        let before = focus_request(&h, to);
        h.keydown(from, key, false);
        assert_ne!(focus_request(&h, to), before);
        for (tab, stop) in [(from, -1), (to, 0)] {
            assert_eq!(
                h.surface
                    .store()
                    .try_row::<Interaction>(h.find(tab))
                    .and_then(|row| row.tab_index()),
                Some(stop)
            );
        }
    }
}

#[test]
fn an_unserved_focus_request_expires_before_an_unrelated_mount() {
    use nativeview_reactive::LocalSignal;
    use nativeview_ui::parts::RovingFocusRequest;
    use nativeview_view::{Node, Show};

    let slot = Rc::new(std::cell::Cell::new(None));
    let out = Rc::clone(&slot);
    let mut h = UiHarness::new(move || {
        let mounted = LocalSignal::new(false);
        let focus = RovingFocusRequest::new();
        out.set(Some((mounted, focus)));
        Show::new(
            move || mounted.get(),
            move || Node::new().test_id("cell").with(focus.follow(|| true)),
        )
    });
    let (mounted, focus) = slot.get().expect("group");
    h.surface.in_root_scope(|| focus.request());
    h.render();
    h.surface.in_root_scope(|| mounted.set(true));
    h.render();
    assert_eq!(focus_request(&h, "cell"), FocusRequestToken::None);
    h.surface.in_root_scope(|| focus.request());
    h.render();
    assert_ne!(focus_request(&h, "cell"), FocusRequestToken::None);
}
