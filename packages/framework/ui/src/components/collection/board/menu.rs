//! What people can do with a card or a stage of a board in its menu.

use nativeview_view::View;

use super::Board;
use crate::components::collection::cards::drag::stage_of;
use crate::components::collection::cards::menu::{self, What};
use crate::components::collection::list::Stop;
use crate::components::collection::{Phrase, group};
use crate::parts::MenuItem;

impl Board {
    /// Opens the menu of the card or the stage that the keys go from.
    pub(super) fn open_menu_here(self) -> bool {
        let what = match self.shared.stop.get() {
            Some(Stop::Heading(path)) if path.len() == 1 => What::Lane(path),
            Some(_) => return false,
            None => return self.all.open_menu_here(),
        };
        self.cards.menus.open(what);
        true
    }
}

/// The menu of a card or a stage.
pub(super) fn panel(board: Board) -> impl View {
    menu::panel(board.cards.menus, board.node, "lanes", move |what| items(board, what), move |what, item| {
        choose(board, what, item);
    })
}

/// Nothing if what it is about is not there any more.
fn items(board: Board, what: &What) -> Vec<MenuItem> {
    let (frame, drag) = (board.frame, board.cards.drag);
    match what {
        What::Lane(path) => {
            let Some(at) = board.lane_of(path) else {
                return Vec::new();
            };
            let can_add = board.lanes.with(|lanes| lanes.get(at).is_some_and(|lane| board.can_add(lane)));
            let add = can_add.then(|| MenuItem::new("add", frame.say(Phrase::NewRecord)));
            add.into_iter().chain([MenuItem::new("hide", frame.say(Phrase::Hide))]).collect()
        }
        What::Card(record, group) => {
            let step = |up: bool| frame.say(if up { Phrase::MoveUp } else { Phrase::MoveDown });
            menu::of_card(board.cards, record, group, step, |all| {
                if !drag.can_move() {
                    return Vec::new();
                }
                let stage = stage_of(group);
                let stages = board.paths().into_iter().enumerate().map(|(at, path)| {
                    let item = MenuItem::radio(format!("to-{at}"), group::name_of(frame, &path), "stage", path == stage);
                    item.disabled(!drag.can_move_to(all, &path))
                });
                [MenuItem::heading_id("stages", frame.say(Phrase::MoveTo))].into_iter().chain(stages).collect()
            })
        }
    }
}

fn choose(board: Board, what: &What, item: &str) {
    match (what, item) {
        (What::Lane(path), "add") => board.all.add(path),
        (What::Lane(path), "hide") => board.hide(path),
        (What::Lane(_), _) => {}
        (What::Card(record, group), item) if !menu::choose(board.cards, record, group, item) => {
            let to = item.strip_prefix("to-").and_then(|at| at.parse::<usize>().ok());
            if let Some(to) = to.and_then(|at| board.paths().into_iter().nth(at)) {
                let held = board.cards.drag.take(record, group);
                board.cards.drag.move_to(&held, &to);
            }
        }
        (What::Card(..), _) => {}
    }
}
