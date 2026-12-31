//! The focus moves of a commit (`LaidOutScene::focus_move`): an element that asks for the focus with `autofocus` or
//! `focus_request`, and the next element after the focused one went away. Hosts with a focus of their own follow them.

use nativeview_engine::Viewport;
use nativeview_layout::{LaidOutScene, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Transaction};
use nativeview_tables::interaction::FocusModality;
use nativeview_tables::tables::{
    Accessibility, AriaRole, Display, FocusRequestToken, Interaction, Layout, Overlay, OverlayFlags, OverlayLayer,
    register_core_tables,
};
use nativeview_test_support::count_allocs;

struct Page {
    scene: LaidOutScene<TaffyStoreLayout>,
    store: NodeStore,
    changes: ChangeSet,
}

impl Page {
    /// Three buttons beside each other.
    fn new() -> (Self, [NodeId; 3]) {
        register_core_tables();
        let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
        scene.set_viewport(Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 });
        let mut page = Self { scene, store: NodeStore::new(), changes: ChangeSet::default() };
        let buttons = page.commit(|tx| {
            let buttons = [button(tx), button(tx), button(tx)];
            tx.set_children(NodeId::ROOT, &buttons);
            buttons
        });
        assert_eq!(page.scene.focus_move(), (None, 0), "nothing asked for the focus");
        (page, buttons)
    }

    fn commit<R>(&mut self, edit: impl FnOnce(&mut Transaction<'_>) -> R) -> R {
        let mut tx = self.store.tx();
        let result = edit(&mut tx);
        tx.commit_into(&mut self.changes);
        let _ = self.scene.commit_frame(&self.store, &self.changes);
        result
    }

    fn focused(&self) -> Option<NodeId> {
        self.scene.interaction_tracker().focused()
    }

    fn press(&mut self, id: NodeId) {
        let _ = self.scene.set_focus_in_store(&self.store, Some(id), FocusModality::Pointer);
    }

    /// The element of the last move and whether it asked for the focus. The number must be another one than `before`.
    fn moved(&self, before: u32) -> (Option<NodeId>, bool) {
        let (target, moves) = self.scene.focus_move();
        assert_ne!(moves, before, "a move changes the number");
        (target, moves % 2 == 1)
    }

    fn moves(&self) -> u32 {
        self.scene.focus_move().1
    }
}

fn button(tx: &mut Transaction<'_>) -> NodeId {
    let id = tx.create();
    tx.edit::<Layout>(id).width(Length::points(80.0)).height(Length::points(30.0));
    tx.edit::<Interaction>(id).focusable(true).tab_index(Some(0));
    id
}

#[test]
fn an_element_with_autofocus_gets_the_focus_when_it_comes_into_the_page() {
    let (mut page, [a, b, c]) = Page::new();
    page.press(a);
    let field = page.commit(|tx| {
        let field = button(tx);
        tx.edit::<Interaction>(field).autofocus(true);
        tx.set_children(NodeId::ROOT, &[a, field, b, c]);
        field
    });
    assert_eq!(page.focused(), Some(field));
    assert_eq!(page.moved(0), (Some(field), true));

    // Once: neither another change of the element nor of the page brings the focus back.
    page.press(b);
    let moves = page.moves();
    page.commit(|tx| {
        tx.edit::<Interaction>(field).is_group(true);
    });
    page.commit(|tx| {
        tx.edit::<Layout>(c).width(Length::points(90.0));
    });
    assert_eq!((page.focused(), page.scene.focus_move()), (Some(b), (None, moves)), "people moved the focus on");

    // Off and on again asks again.
    page.commit(|tx| {
        tx.edit::<Interaction>(field).autofocus(false);
    });
    assert_eq!(page.focused(), Some(b));
    page.commit(|tx| {
        tx.edit::<Interaction>(field).autofocus(true);
    });
    assert_eq!((page.focused(), page.moved(moves)), (Some(field), (Some(field), true)));
}

#[test]
fn a_disabled_element_gets_its_autofocus_when_it_is_enabled() {
    let (mut page, [a, b, _]) = Page::new();
    page.press(a);
    page.commit(|tx| {
        tx.edit::<Interaction>(b).disabled(true).autofocus(true);
    });
    assert_eq!((page.focused(), page.scene.focus_move()), (Some(a), (None, 0)));
    page.commit(|tx| {
        tx.edit::<Interaction>(b).disabled(false);
    });
    assert_eq!((page.focused(), page.moved(0)), (Some(b), (Some(b), true)));
}

#[test]
fn an_element_that_is_not_shown_gets_no_autofocus() {
    let (mut page, [a, b, _]) = Page::new();
    page.press(a);
    page.commit(|tx| {
        tx.edit::<Layout>(b).display(Display::None);
        tx.edit::<Interaction>(b).autofocus(true);
    });
    assert_eq!((page.focused(), page.scene.focus_move()), (Some(a), (None, 0)));
}

#[test]
fn a_request_wins_over_an_autofocus_in_the_same_commit() {
    for request_first in [true, false] {
        let (mut page, [a, b, c]) = Page::new();
        page.press(c);
        page.commit(|tx| {
            if request_first {
                tx.edit::<Interaction>(a).focus_request(FocusRequestToken::A);
                tx.edit::<Interaction>(b).autofocus(true);
            } else {
                tx.edit::<Interaction>(a).autofocus(true);
                tx.edit::<Interaction>(b).focus_request(FocusRequestToken::A);
            }
        });
        let asked = if request_first { a } else { b };
        assert_eq!((page.focused(), page.moved(0)), (Some(asked), (Some(asked), true)));
    }
}

#[test]
fn both_ways_of_asking_work_on_one_element() {
    let (mut page, [a, b, _]) = Page::new();
    page.commit(|tx| {
        tx.edit::<Interaction>(a).autofocus(true).focus_request(FocusRequestToken::A);
    });
    assert_eq!(page.focused(), Some(a));
    page.press(b);
    page.commit(|tx| {
        tx.edit::<Interaction>(a).focus_request(FocusRequestToken::B);
    });
    assert_eq!(page.focused(), Some(a), "a new request beside an old autofocus");
    page.press(b);
    page.commit(|tx| {
        tx.edit::<Interaction>(a).autofocus(false);
    });
    assert_eq!(page.focused(), Some(b), "taking the autofocus away asks for nothing");
    page.commit(|tx| {
        tx.edit::<Interaction>(a).autofocus(true);
    });
    assert_eq!(page.focused(), Some(a), "a new autofocus beside an old request");
}

#[test]
fn an_open_modal_keeps_the_focus_inside() {
    let (mut page, [a, b, c]) = Page::new();
    page.press(a);
    let (first, field) = page.commit(|tx| {
        let modal = tx.create();
        tx.edit::<Overlay>(modal).layer(OverlayLayer::Modal).options(OverlayFlags::OPEN | OverlayFlags::CLOSE_ON_ESCAPE);
        let (first, field) = (button(tx), button(tx));
        tx.edit::<Interaction>(field).autofocus(true);
        tx.set_children(modal, &[first, field]);
        tx.set_children(NodeId::ROOT, &[a, b, c, modal]);
        (first, field)
    });
    assert_eq!((page.focused(), page.moved(0)), (Some(field), (Some(field), true)));

    let moves = page.moves();
    page.commit(|tx| {
        tx.edit::<Interaction>(b).autofocus(true);
    });
    assert_eq!((page.focused(), page.moves()), (Some(field), moves), "not out of the modal");
    page.commit(|tx| {
        tx.edit::<Interaction>(first).focus_request(FocusRequestToken::A);
    });
    assert_eq!((page.focused(), page.moved(moves)), (Some(first), (Some(first), true)));
}

#[test]
fn the_next_element_gets_the_focus_without_asking() {
    let (mut page, [a, b, c]) = Page::new();
    page.press(b);
    page.commit(|tx| {
        tx.remove(b);
    });
    let next = page.focused().expect("the focus goes to a neighbour");
    assert!(next == a || next == c);
    assert_eq!(page.moved(0), (Some(next), false));

    // The number changes with every move, also of the same kind.
    let moves = page.moves();
    page.commit(|tx| {
        tx.edit::<Interaction>(next).disabled(true);
    });
    let last = page.focused().expect("the last one");
    assert_eq!(page.moved(moves), (Some(last), false));

    // Nothing is left: no element, and no move.
    let moves = page.moves();
    page.commit(|tx| {
        tx.edit::<Interaction>(last).disabled(true);
    });
    assert_eq!((page.focused(), page.scene.focus_move()), (None, (None, moves)));
}

#[test]
fn a_request_for_the_focused_element_is_no_move() {
    let (mut page, [a, ..]) = Page::new();
    page.press(a);
    page.commit(|tx| {
        tx.edit::<Interaction>(a).focus_request(FocusRequestToken::A);
    });
    page.commit(|tx| {
        tx.edit::<Interaction>(a).autofocus(true);
    });
    assert_eq!((page.focused(), page.scene.focus_move()), (Some(a), (None, 0)));
}

#[test]
fn a_step_in_a_group_with_a_roving_tab_index_is_asked_for() {
    let (mut page, [a, b, c]) = Page::new();
    let items = page.commit(|tx| {
        let list = tx.create();
        tx.edit::<Accessibility>(list).role(Some(AriaRole::TabList));
        let items = [button(tx), button(tx)];
        tx.edit::<Interaction>(items[1]).tab_index(Some(-1));
        tx.set_children(list, &items);
        tx.set_children(NodeId::ROOT, &[a, b, c, list]);
        items
    });
    page.press(items[0]);
    page.commit(|tx| {
        tx.edit::<Interaction>(items[0]).tab_index(Some(-1));
        tx.edit::<Interaction>(items[1]).tab_index(Some(0));
    });
    assert_eq!((page.focused(), page.moved(0)), (Some(items[1]), (Some(items[1]), true)));
}

/// A popover that stays in the page while it is closed: its field gets the focus each time it opens.
#[test]
fn a_popover_gives_the_focus_to_its_autofocus_when_it_opens() {
    let (mut page, [a, b, c]) = Page::new();
    page.press(a);
    let show = |tx: &mut Transaction<'_>, popover, on: bool| {
        let options = if on { OverlayFlags::OPEN | OverlayFlags::LIGHT_DISMISS } else { OverlayFlags::LIGHT_DISMISS };
        tx.edit::<Overlay>(popover).layer(OverlayLayer::Popover).options(options);
    };
    let (popover, first, field) = page.commit(|tx| {
        let popover = tx.create();
        show(tx, popover, false);
        let (first, field) = (button(tx), button(tx));
        tx.edit::<Interaction>(field).autofocus(true);
        tx.set_children(popover, &[first, field]);
        tx.set_children(NodeId::ROOT, &[a, b, c, popover]);
        (popover, first, field)
    });
    assert_eq!((page.focused(), page.scene.focus_move()), (Some(a), (None, 0)), "it is closed");
    for _ in 0..2 {
        let moves = page.moves();
        page.commit(|tx| show(tx, popover, true));
        assert_eq!((page.focused(), page.moved(moves)), (Some(field), (Some(field), true)));
        // Another change of the open popover brings nothing back.
        page.press(first);
        page.commit(|tx| {
            tx.edit::<Overlay>(popover).options(OverlayFlags::OPEN);
        });
        assert_eq!(page.focused(), Some(first));
        page.commit(|tx| show(tx, popover, false));
        page.press(a);
    }
}

/// `focus_request` on a dialog, as a router does it: the field in it that has `autofocus` is meant.
#[test]
fn a_request_for_a_container_goes_to_the_autofocus_inside() {
    let (mut page, [a, b, c]) = Page::new();
    page.press(a);
    let field = page.commit(|tx| {
        let dialog = tx.create();
        let interaction = tx.edit::<Interaction>(dialog).focusable(true).tab_index(Some(-1));
        interaction.autofocus(true).focus_request(FocusRequestToken::A);
        let field = button(tx);
        tx.edit::<Interaction>(field).autofocus(true);
        tx.set_children(dialog, &[field]);
        tx.set_children(NodeId::ROOT, &[a, b, c, dialog]);
        field
    });
    assert_eq!((page.focused(), page.moved(0)), (Some(field), (Some(field), true)));
}

/// Whichever of the two is written last.
#[test]
fn an_autofocus_wins_over_the_one_around_it() {
    for is_field_first in [true, false] {
        let (mut page, [a, b, c]) = Page::new();
        page.press(a);
        let field = page.commit(|tx| {
            let (dialog, field) = (tx.create(), button(tx));
            for id in if is_field_first { [field, dialog] } else { [dialog, field] } {
                tx.edit::<Interaction>(id).focusable(true).autofocus(true);
            }
            tx.set_children(dialog, &[field]);
            tx.set_children(NodeId::ROOT, &[a, b, c, dialog]);
            field
        });
        assert_eq!((page.focused(), page.moved(0)), (Some(field), (Some(field), true)), "{is_field_first}");
    }
}

/// On a touch screen, nothing has the focus when a tap opens a dialog. Closing it must not open a keyboard.
#[test]
fn a_dialog_that_closes_gives_nothing_the_focus_that_did_not_have_it() {
    for had_focus in [false, true] {
        let (mut page, [a, b, c]) = Page::new();
        if had_focus {
            page.press(b);
        }
        let (modal, inside) = page.commit(|tx| {
            let modal = tx.create();
            tx.edit::<Overlay>(modal).layer(OverlayLayer::Modal).options(OverlayFlags::OPEN);
            let inside = button(tx);
            tx.set_children(modal, &[inside]);
            tx.set_children(NodeId::ROOT, &[a, b, c, modal]);
            (modal, inside)
        });
        assert_eq!((page.focused(), page.moved(0)), (Some(inside), (Some(inside), false)));
        let moves = page.moves();
        page.commit(|tx| {
            tx.edit::<Overlay>(modal).options(OverlayFlags::empty());
        });
        if had_focus {
            assert_eq!((page.focused(), page.moved(moves)), (Some(b), (Some(b), false)));
        } else {
            assert_eq!((page.focused(), page.scene.focus_move()), (None, (None, moves)));
        }
    }
}

/// Where people tap, a dialog asks for the focus itself, so that its first field opens no keyboard. A field that asks for it as
/// well gets it, whichever of the two is written last, and also when the dialog was in the page before it opened.
#[test]
fn a_dialog_can_keep_the_focus_until_a_field_in_it_asks() {
    for (field_asks, was_closed) in [(false, false), (false, true), (true, false), (true, true)] {
        let (mut page, [a, b, c]) = Page::new();
        page.press(a);
        let (modal, field) = page.commit(|tx| {
            let modal = tx.create();
            tx.edit::<Overlay>(modal).layer(OverlayLayer::Modal).options(if was_closed { OverlayFlags::empty() } else { OverlayFlags::OPEN });
            let field = button(tx);
            tx.edit::<Interaction>(field).captures_text_keys(true).autofocus(field_asks);
            tx.edit::<Interaction>(modal).focusable(true).tab_index(Some(-1)).autofocus(true);
            tx.set_children(modal, &[field]);
            tx.set_children(NodeId::ROOT, &[a, b, c, modal]);
            (modal, field)
        });
        if was_closed {
            assert_eq!(page.focused(), Some(a), "it is closed");
            page.commit(|tx| {
                tx.edit::<Overlay>(modal).options(OverlayFlags::OPEN);
            });
        }
        assert_eq!(page.focused(), Some(if field_asks { field } else { modal }), "{field_asks} {was_closed}");
    }
}

/// The tapped button goes away with its page, and the next page has a field: a phone must not open the keyboard for it. Whoever
/// uses the keyboard, or was writing, keeps their place.
#[test]
fn a_tap_never_ends_in_a_field_that_nobody_chose() {
    for (modality, was_writing, takes_field) in
        [(FocusModality::Pointer, false, false), (FocusModality::Pointer, true, true), (FocusModality::Keyboard, false, true), (FocusModality::Keyboard, true, true)]
    {
        let (mut page, [a, b, c]) = Page::new();
        page.commit(|tx| {
            tx.edit::<Interaction>(a).captures_text_keys(was_writing);
        });
        let _ = page.scene.set_focus_in_store(&page.store, Some(a), modality);
        let field = page.commit(|tx| {
            let field = button(tx);
            tx.edit::<Interaction>(field).captures_text_keys(true);
            for id in [a, b, c] {
                tx.remove(id);
            }
            tx.set_children(NodeId::ROOT, &[field]);
            field
        });
        assert_eq!(page.focused(), takes_field.then_some(field), "{modality:?} {was_writing}");
    }
}

#[test]
fn a_new_page_in_the_same_scene_never_repeats_a_number() {
    let (mut page, [a, ..]) = Page::new();
    page.commit(|tx| {
        tx.edit::<Interaction>(a).autofocus(true);
    });
    let moves = page.moves();
    page.scene.reset();
    assert_eq!(page.scene.focus_move(), (None, moves), "nothing has the focus");
    page.press(a);
    assert_eq!(page.scene.focus_move(), (None, moves), "a press is no move of the engine");
    page.scene.reset();
    let _ = page.scene.commit_frame(&page.store, &page.changes);
    assert_eq!((page.focused(), page.moved(moves)), (Some(a), (Some(a), true)));
}

#[test]
fn focus_moves_allocate_nothing() {
    let (mut page, [a, b, _]) = Page::new();
    let step = |page: &mut Page, on: bool| {
        page.commit(|tx| {
            tx.edit::<Interaction>(a).autofocus(on);
            tx.edit::<Interaction>(b).autofocus(!on);
        });
        assert_eq!(page.focused(), Some(if on { a } else { b }));
    };
    for on in [true, false, true, false] {
        step(&mut page, on);
    }
    let (_, allocs) = count_allocs(|| {
        step(&mut page, true);
        step(&mut page, false);
    });
    assert_eq!(allocs, 0);
}

#[test]
fn programmatic_blur_request_clears_focus_and_publishes_blur_bit() {
    use nativeview_abi::NV_FOCUS_MOVES_BLUR;

    let (mut page, [a, b, _]) = Page::new();
    page.press(a);
    assert_eq!(page.focused(), Some(a));

    // Blurring an unfocused sibling does not disturb focus on `a`.
    page.commit(|tx| {
        tx.edit::<Interaction>(b).blur_request(FocusRequestToken::A);
    });
    assert_eq!(page.focused(), Some(a));
    assert_eq!(page.scene.focus_move(), (None, 0));

    // Advancing `blur_request` on the focused node clears focus and sets NV_FOCUS_MOVES_BLUR
    // with `focus_target == Some(a)` so native hosts only blur if they still focus `a`.
    page.commit(|tx| {
        tx.edit::<Interaction>(a).blur_request(FocusRequestToken::A);
    });
    assert_eq!(page.focused(), None);
    let (target, moves1) = page.scene.focus_move();
    assert_eq!(target, Some(a));
    assert_ne!(moves1 & NV_FOCUS_MOVES_BLUR, 0);
    assert_ne!(moves1 & 1, 0);

    // Once the user moves focus to `b`, the stale blur target drops to `None`.
    page.press(b);
    assert_eq!(page.focused(), Some(b));
    assert_eq!(page.scene.focus_move(), (None, moves1));

    // Re-focusing `a` and advancing `blur_request` (`A -> B`) blurs again with a fresh counter.
    page.press(a);
    page.commit(|tx| {
        tx.edit::<Interaction>(a).blur_request(FocusRequestToken::B);
    });
    assert_eq!(page.focused(), None);
    let (target2, moves2) = page.scene.focus_move();
    assert_eq!(target2, Some(a));
    assert_ne!(moves2, moves1);
    assert_ne!(moves2 & NV_FOCUS_MOVES_BLUR, 0);

    // A simultaneous `focus_request` on `b` wins over `blur_request` on `a`.
    page.press(a);
    page.commit(|tx| {
        tx.edit::<Interaction>(a).blur_request(FocusRequestToken::C);
        tx.edit::<Interaction>(b).focus_request(FocusRequestToken::A);
    });
    assert_eq!(page.focused(), Some(b));
    let (target3, moves3) = page.scene.focus_move();
    assert_eq!(target3, Some(b));
    assert_eq!(moves3 & NV_FOCUS_MOVES_BLUR, 0);
    assert_ne!(moves3 & 1, 0);
}
