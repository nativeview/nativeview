//! Edge-case tests for `StageBoard` (`StageBoardState`, empty/single-column boards, skipping empty
//! columns, 2D keyboard navigation, card activation, custom card renderer, Light/Dark, Web SSR).

use std::sync::{Arc, Mutex};

use nativeview_abi::{FlexAlign, FlexDirection, NodeId};
use nativeview_backend_web::WebBackend;
use nativeview_tables::tables::{Accessibility, AriaRole, DebugId, Interaction, Layout};
use nativeview_ui::{
    StageBoard, StageBoardAction, StageBoardState, StageCard, StageCardRenderContext, StageColumn,
    StageCoord, StageTone, Theme, ThemeProvider,
};
use nativeview_view::{component, view, IntoAnyView, Node, Text, View};

use crate::common::{subtree_text, TextScope, UiHarness};

#[test]
fn stage_board_state_handles_empty_single_and_sparse_columns() {
    let mut empty = StageBoardState::new(Vec::new());
    assert_eq!(empty.active(), None);
    assert_eq!(empty.handle_key("ArrowRight"), StageBoardAction::None);
    assert_eq!(empty.handle_key("Enter"), StageBoardAction::None);

    let mut single = StageBoardState::new(vec![StageColumn::new(
        "only",
        "Only",
        vec![StageCard::new("c1", "First"), StageCard::new("c2", "Second")],
    )]);
    assert_eq!(single.active(), Some(StageCoord { col: 0, row: 0 }));
    assert_eq!(single.handle_key("ArrowUp"), StageBoardAction::None);
    assert_eq!(
        single.handle_key("ArrowDown"),
        StageBoardAction::Moved(StageCoord { col: 0, row: 1 })
    );
    assert_eq!(single.handle_key("ArrowDown"), StageBoardAction::None);
    assert_eq!(single.handle_key("ArrowLeft"), StageBoardAction::None);
    assert_eq!(single.handle_key("ArrowRight"), StageBoardAction::None);

    // Sparse board with empty middle column: ArrowRight skips col 1 and clamps row 2 -> row 0.
    let mut sparse = StageBoardState::new(vec![
        StageColumn::new(
            "todo",
            "Queued",
            vec![
                StageCard::new("a1", "A1"),
                StageCard::new("a2", "A2"),
                StageCard::new("a3", "A3"),
            ],
        ),
        StageColumn::new("mid", "In Review", Vec::new()),
        StageColumn::new("done", "Done", vec![StageCard::new("d1", "D1")]),
    ]);
    assert!(sparse.select(0, 2).is_some());
    assert_eq!(
        sparse.handle_key("ArrowRight"),
        StageBoardAction::Moved(StageCoord { col: 2, row: 0 })
    );
    assert_eq!(
        sparse.handle_key("Enter"),
        StageBoardAction::Activated {
            coord: StageCoord { col: 2, row: 0 },
            card_id: "d1".to_owned(),
        }
    );

    // Move card from col 2 into empty col 1.
    assert!(sparse.move_card("d1", 1));
    assert_eq!(sparse.active(), Some(StageCoord { col: 1, row: 0 }));
    assert!(!sparse.move_card("d1", 99));
}

#[test]
fn stage_board_view_2d_keyboard_selection_empty_state_custom_card_and_ssr() {
    let selected = Arc::new(Mutex::new(Vec::<String>::new()));
    let activated = Arc::new(Mutex::new(Vec::<String>::new()));
    let sel_cb = Arc::clone(&selected);
    let act_cb = Arc::clone(&activated);

    #[component]
    fn BoardApp(
        dark: bool,
        sel_cb: Arc<Mutex<Vec<String>>>,
        act_cb: Arc<Mutex<Vec<String>>>,
    ) -> impl View {
        let cols = vec![
            StageColumn::new(
                "backlog",
                "Backlog",
                vec![
                    StageCard::new("t1", "Build pipeline")
                        .with_subtitle("CI runner")
                        .with_badge("P1", StageTone::Danger),
                    StageCard::new("t2", "Cache artifacts"),
                ],
            )
            .with_tone(StageTone::Accent),
            StageColumn::new("blocked", "Blocked", Vec::new())
                .with_tone(StageTone::Warning)
                .with_empty_label("Nothing blocked"),
            StageColumn::new(
                "done",
                "Done",
                vec![StageCard::new("t3", "Release notes").with_badge("Shipped", StageTone::Success)],
            )
            .with_tone(StageTone::Success),
        ];
        let theme = if dark { Theme::DARK } else { Theme::LIGHT };
        view! {
            ThemeProvider(theme: theme) {
                StageBoard(
                    test_id: "board-main",
                    columns: cols,
                    on_select: move |(_coord, card): (StageCoord, StageCard)| {
                        sel_cb.lock().unwrap().push(card.id);
                    },
                    on_activate: move |(_coord, card): (StageCoord, StageCard)| {
                        act_cb.lock().unwrap().push(card.id);
                    },
                )
            }
        }
    }

    let mut h = UiHarness::new(move || {
        BoardApp::builder()
            .dark(true)
            .sel_cb(sel_cb)
            .act_cb(act_cb)
            .build()
    });

    let board_id = h.find("board-main");
    assert_eq!(
        h.surface
            .store()
            .try_row::<Accessibility>(board_id)
            .and_then(|a| a.role()),
        Some(AriaRole::Grid)
    );
    assert_eq!(subtree_text(h.surface.store(), h.find("stage-col-count-0"), TextScope::All), "2");
    assert_eq!(subtree_text(h.surface.store(), h.find("stage-col-count-1"), TextScope::All), "0");
    assert_eq!(
        subtree_text(h.surface.store(), h.find("stage-col-empty-1"), TextScope::All),
        "Nothing blocked"
    );

    // Roving tabindex starts on (0, 0).
    assert_eq!(
        h.surface
            .store()
            .try_row::<Interaction>(h.find("stage-card-0-0"))
            .and_then(|i| i.tab_index()),
        Some(0)
    );
    assert_eq!(
        h.surface
            .store()
            .try_row::<Interaction>(h.find("stage-card-0-1"))
            .and_then(|i| i.tab_index()),
        Some(-1)
    );

    // 2D keyboard navigation: Down -> Right (skips empty col 1) -> Enter activates t3.
    h.keydown("board-main", "ArrowDown", false);
    h.keydown("board-main", "ArrowRight", false);
    h.keydown("board-main", "Enter", false);

    assert_eq!(*selected.lock().unwrap(), vec!["t2".to_owned(), "t3".to_owned()]);
    assert_eq!(*activated.lock().unwrap(), vec!["t3".to_owned()]);

    // Click card directly.
    h.press("stage-card-0-0");
    assert_eq!(activated.lock().unwrap().last().map(String::as_str), Some("t1"));

    let ssr = WebBackend::new().render_html(h.surface.store());
    assert!(ssr.contains("Build pipeline"));
    assert!(ssr.contains("Nothing blocked"));

    // Custom card renderer and Light theme check.
    let custom_hits = Arc::new(Mutex::new(0usize));
    let custom_cb = Arc::clone(&custom_hits);
    let mut custom_h = UiHarness::new(move || {
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                StageBoard(
                    test_id: "board-custom",
                    columns: vec![StageColumn::new("c", "Custom", vec![StageCard::new("x", "Card X")])],
                    render_card: move |rc: StageCardRenderContext| {
                        let tid = format!("custom-{}", rc.card.id);
                        Node::new()
                            .test_id(tid)
                            .on_press(move |_| {
                                let _ = rc.activate.try_call(());
                            })
                            .child(Text(rc.card.title))
                            .into_any_view()
                    },
                    on_activate: move |_: (StageCoord, StageCard)| {
                        *custom_cb.lock().unwrap() += 1;
                    },
                )
            }
        }
    });
    custom_h.press("custom-x");
    assert_eq!(*custom_hits.lock().unwrap(), 1);
}

fn find_descendant_by_slot(h: &UiHarness, root: NodeId, slot: &str) -> Option<NodeId> {
    let store = h.surface.store();
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        if store
            .try_row::<DebugId>(id)
            .is_some_and(|d| d.slot() == slot)
        {
            return Some(id);
        }
        stack.extend_from_slice(store.children(id));
    }
    None
}

#[test]
fn stage_board_column_width_clamps_at_140_and_badge_does_not_stretch() {
    let make_cols = || {
        vec![StageColumn::new(
            "stage-1",
            "Queued",
            vec![
                StageCard::new("c1", "With badge").with_badge("Active", StageTone::Accent),
                StageCard::new("c2", "No badge"),
            ],
        )]
    };

    // Compact custom width (156.0) is honored without forcing a 180px floor.
    let compact = UiHarness::new({
        let cols = make_cols();
        move || {
            view! {
                ThemeProvider(theme: Theme::LIGHT) {
                    StageBoard(test_id: "board-compact", columns: cols, column_width: 156.0)
                }
            }
        }
    });
    let col_id = compact.find("stage-col-0");
    let col_layout = compact
        .surface
        .store()
        .try_row::<Layout>(col_id)
        .expect("column layout row");
    assert_eq!(col_layout.min_width().value(), 156.0);

    // Card with a badge wraps it inside a row container so it sizes intrinsically.
    let card_with_badge = compact.find("stage-card-0-0");
    let badge_row = find_descendant_by_slot(&compact, card_with_badge, "stage-card-badge-row")
        .expect("stage-card-badge-row present when badge is Some");
    let badge_row_layout = compact
        .surface
        .store()
        .try_row::<Layout>(badge_row)
        .expect("badge row layout");
    assert_eq!(badge_row_layout.flex_direction(), FlexDirection::Row);
    assert_eq!(badge_row_layout.align_items(), FlexAlign::Center);
    assert_eq!(
        subtree_text(compact.surface.store(), badge_row, TextScope::All),
        "Active"
    );

    // Card without a badge omits the badge row completely (zero wasted space).
    let card_without_badge = compact.find("stage-card-0-1");
    assert!(
        find_descendant_by_slot(&compact, card_without_badge, "stage-card-badge-row").is_none(),
        "badge row must not render when card.badge is None"
    );

    // Values below 140.0 clamp to 140.0.
    let clamped = UiHarness::new({
        let cols = make_cols();
        move || {
            view! {
                ThemeProvider(theme: Theme::LIGHT) {
                    StageBoard(test_id: "board-clamped", columns: cols, column_width: 96.0)
                }
            }
        }
    });
    let clamped_layout = clamped
        .surface
        .store()
        .try_row::<Layout>(clamped.find("stage-col-0"))
        .expect("clamped column layout");
    assert_eq!(clamped_layout.min_width().value(), 140.0);

    // Default column width remains 272.0.
    let default_board = UiHarness::new({
        let cols = make_cols();
        move || {
            view! {
                ThemeProvider(theme: Theme::LIGHT) {
                    StageBoard(test_id: "board-default", columns: cols)
                }
            }
        }
    });
    let default_layout = default_board
        .surface
        .store()
        .try_row::<Layout>(default_board.find("stage-col-0"))
        .expect("default column layout");
    assert_eq!(default_layout.min_width().value(), 272.0);
}
