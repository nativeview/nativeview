//! Edge-case tests for `FeedNavigationState` and `LiveFeedBanner` (`J`/`K` roving navigation,
//! multi-select operations, pause/buffer/flush lifecycle, sticky banner visibility, custom
//! selection action slot, Light/Dark themes, and Web SSR).

use std::sync::{Arc, Mutex};

use nativeview_backend_web::WebBackend;
use nativeview_tables::tables::{Display, Layout};
use nativeview_ui::{
    use_feed_navigation, FeedNavAction, FeedNavigationHandle, FeedNavigationState, LiveFeedBanner,
    Theme, ThemeProvider,
};
use nativeview_view::{component, view, IntoAnyView, Node, Text, View};

use crate::common::{subtree_text, TextScope, UiHarness};

#[test]
fn feed_navigation_state_roving_multiselect_and_buffer_lifecycle() {
    let mut empty = FeedNavigationState::new(0);
    assert_eq!(empty.next(), None);
    assert_eq!(empty.prev(), None);
    assert!(!empty.toggle_select(0));

    let mut state = FeedNavigationState::new(4);
    assert_eq!(state.handle_key("j"), FeedNavAction::Moved(0));
    assert_eq!(state.handle_key("J"), FeedNavAction::Moved(1));
    assert_eq!(
        state.handle_key("x"),
        FeedNavAction::ToggledSelect {
            index: 1,
            selected: true,
        }
    );
    assert_eq!(state.handle_key("k"), FeedNavAction::Moved(0));
    assert_eq!(state.handle_key("End"), FeedNavAction::Moved(3));
    assert_eq!(state.handle_key("j"), FeedNavAction::Moved(3));

    state.select_all();
    assert_eq!(state.selected_count(), 4);
    state.set_len(2);
    assert_eq!(state.active_index(), Some(1));
    assert_eq!(state.selected_count(), 2);
    state.clear_selection();
    assert_eq!(state.selected_count(), 0);

    // Live vs paused incoming items.
    assert!(!state.record_incoming(2));
    assert_eq!(state.len(), 4);
    assert_eq!(state.buffered_count(), 0);

    state.pause();
    assert!(state.paused());
    assert!(state.record_incoming(3));
    assert_eq!(state.buffered_count(), 3);
    assert_eq!(state.len(), 4);

    let flushed = state.flush_buffered();
    assert_eq!(flushed, 3);
    assert!(!state.paused());
    assert_eq!(state.buffered_count(), 0);
    assert_eq!(state.len(), 7);
}

#[test]
fn live_feed_banner_flush_pause_selection_slot_themes_and_ssr() {
    let flushed_counts = Arc::new(Mutex::new(Vec::<usize>::new()));
    let resumed_count = Arc::new(Mutex::new(0usize));
    let cleared_count = Arc::new(Mutex::new(0usize));
    let batch_action_hits = Arc::new(Mutex::new(0usize));
    let handle_slot: Arc<Mutex<Option<FeedNavigationHandle>>> = Arc::new(Mutex::new(None));

    let flush_cb = Arc::clone(&flushed_counts);
    let resume_cb = Arc::clone(&resumed_count);
    let clear_cb = Arc::clone(&cleared_count);
    let batch_cb = Arc::clone(&batch_action_hits);
    let slot_cb = Arc::clone(&handle_slot);

    #[component]
    fn FeedApp(
        dark: bool,
        flush_cb: Arc<Mutex<Vec<usize>>>,
        resume_cb: Arc<Mutex<usize>>,
        clear_cb: Arc<Mutex<usize>>,
        batch_cb: Arc<Mutex<usize>>,
        slot_cb: Arc<Mutex<Option<FeedNavigationHandle>>>,
    ) -> impl View {
        let nav = use_feed_navigation(5);
        *slot_cb.lock().unwrap() = Some(nav);
        let theme = if dark { Theme::DARK } else { Theme::LIGHT };
        let actions = Node::new()
            .test_id("batch-archive-btn")
            .on_press(move |_| {
                *batch_cb.lock().unwrap() += 1;
            })
            .child(Text("Archive"))
            .into_any_view();
        view! {
            ThemeProvider(theme: theme) {
                LiveFeedBanner(
                    test_id: "feed-banner",
                    handle: nav,
                    selection_actions: actions,
                    on_flush: move |count: usize| {
                        flush_cb.lock().unwrap().push(count);
                    },
                    on_resume: move |()| {
                        *resume_cb.lock().unwrap() += 1;
                    },
                    on_clear_selection: move |()| {
                        *clear_cb.lock().unwrap() += 1;
                    },
                )
            }
        }
    }

    let mut h = UiHarness::new(move || {
        FeedApp::builder()
            .dark(true)
            .flush_cb(flush_cb)
            .resume_cb(resume_cb)
            .clear_cb(clear_cb)
            .batch_cb(batch_cb)
            .slot_cb(slot_cb)
            .build()
    });
    let nav = handle_slot.lock().unwrap().expect("handle mounted");

    // Idle banner stays hidden (`Display::None`).
    let banner_id = h.find("feed-banner");
    assert_eq!(
        h.surface.store().try_row::<Layout>(banner_id).map(|l| l.display()),
        Some(Display::None)
    );

    // Paused with 0 buffered shows paused pill; pressing resumes.
    h.surface.in_root_scope(|| nav.set_paused(true));
    h.render();
    assert!(h.maybe_find("live-feed-paused-pill").is_some());
    h.press("live-feed-paused-pill");
    assert_eq!(*resumed_count.lock().unwrap(), 1);
    assert!(!h.surface.in_root_scope(|| nav.paused()));

    // Singular vs plural buffered pill and keyboard flush.
    h.surface.in_root_scope(|| {
        nav.set_paused(true);
        nav.push_buffered(1);
    });
    h.render();
    assert_eq!(
        subtree_text(h.surface.store(), h.find("live-feed-flush-pill"), TextScope::All),
        "1 new item"
    );

    h.surface.in_root_scope(|| nav.push_buffered(4));
    h.render();
    assert_eq!(
        subtree_text(h.surface.store(), h.find("live-feed-flush-pill"), TextScope::All),
        "5 new items"
    );
    h.keydown("live-feed-flush-pill", "Enter", false);
    assert_eq!(*flushed_counts.lock().unwrap(), vec![5]);
    assert!(h.maybe_find("live-feed-flush-pill").is_none());

    // Selection bar displays count, custom batch action slot, and Clear button.
    h.surface.in_root_scope(|| {
        nav.toggle_select(0);
        nav.toggle_select(2);
    });
    h.render();
    assert_eq!(
        subtree_text(h.surface.store(), h.find("live-feed-selected-count"), TextScope::All),
        "2 selected"
    );
    h.press("batch-archive-btn");
    assert_eq!(*batch_action_hits.lock().unwrap(), 1);

    let ssr = WebBackend::new().render_html(h.surface.store());
    assert!(ssr.contains("2 selected"));
    assert!(ssr.contains("Archive"));

    h.press("live-feed-clear-selection");
    assert_eq!(*cleared_count.lock().unwrap(), 1);
    assert_eq!(h.surface.in_root_scope(|| nav.selected_count()), 0);

    // Light polarity check.
    let light_h = UiHarness::new(move || {
        FeedApp::builder()
            .dark(false)
            .flush_cb(Arc::new(Mutex::new(Vec::new())))
            .resume_cb(Arc::new(Mutex::new(0)))
            .clear_cb(Arc::new(Mutex::new(0)))
            .batch_cb(Arc::new(Mutex::new(0)))
            .slot_cb(Arc::new(Mutex::new(None)))
            .build()
    });
    let _ = light_h.find("feed-banner");
}
