//! What keys mean on a board. In a stage, people go from card to card as in a list, and beside that from stage to stage.

use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_collection_view::prelude::{CellAt, Command, CursorStep, Line, Outcome};
use nativeview_reactive::untrack;
use nativeview_tables::tables::Interaction;
use nativeview_view::{Modifier, TypedEventModifier};

use super::{Board, Lane};
use crate::components::collection::act::{commands, gives_up};
use crate::components::collection::group::Path;
use crate::components::collection::list::{Stop, adds};

/// What screen readers say about the keys.
pub(super) const SHORTCUTS: &str =
    "Alt+ArrowDown Alt+Shift+ArrowLeft Alt+Shift+ArrowRight Alt+Shift+ArrowUp Alt+Shift+ArrowDown";

/// | Keys | What they do |
/// | --- | --- |
/// | ↑ ↓, Page ↑ ↓ | Go to another card of the stage, or to its heading. With Shift, select the cards in between |
/// | ⌘ ↑ ↓, Ctrl ↑ ↓ | Go to the heading of the stage, or to its end |
/// | ← → | Go to the stage beside it |
/// | Home, End | Go to the first or the last stage |
/// | Alt Shift ← → | Move the selected cards to the stage beside it |
/// | Alt Shift ↑ ↓ | Move them up or down, where people set the order |
/// | Alt ↓ | Open the menu of the card or the stage |
/// | Enter | Open the card, or hide or show the stage |
/// | Space | Check the box of the selected cards. Without one, the same as Enter |
/// | ⌫, Delete | Delete the selected cards |
/// | ⌘ Enter, Ctrl Enter | Add a card to the stage |
/// | Escape, Back | Let go of what is dragged, or close the menu |
pub(super) fn keys(board: Board) -> impl Modifier {
    let menus = board.cards.menus;
    let menu = TypedEventModifier::<Interaction> {
        event: InteractionEvent::KeyDown,
        listener: Rc::new(move |cx| {
            let ev = cx.event();
            if ev.is_composing() || ev.in_text_input() || untrack(|| board.frame.table.editing()).is_some() {
                return;
            }
            let is_done = if untrack(|| menus.is_open()) {
                // What means something in the menu never comes here.
                let is_left = gives_up(ev.key()) || ev.key() == "Tab";
                if is_left {
                    menus.close();
                    board.frame.focus();
                }
                is_left
            } else {
                let is_asked = ev.key() == "ArrowDown" && ev.alt() && !ev.shift() && !ev.meta() && !ev.ctrl();
                is_asked && !untrack(|| board.is_busy()) && untrack(|| board.open_menu_here())
            };
            if is_done {
                cx.prevent_default();
                cx.stop_propagation();
            }
        }),
    };
    let is_busy = move || untrack(|| board.is_busy());
    (commands(board.frame, is_busy, move |command| untrack(|| board.run(command))), menu, adds(board.all, is_busy))
}

impl Board {
    /// Whether something else has the keys: a menu, or a drag that has to end first.
    pub(super) fn is_busy(self) -> bool {
        self.cards.menus.is_open() || self.cards.drag.coord.is_dragging()
    }

    /// The stage that the keys go from, and the place in it: 0 is its heading, and the cards come next. After the stages
    /// that are open come the headings of those that people have hidden.
    pub(super) fn place(self) -> Option<(usize, usize)> {
        self.lanes.with(|lanes| {
            if let Some(Stop::New(group)) = self.shared.stop.get() {
                let at = lanes.iter().position(|lane| Some(&lane.path) == group.as_ref())?;
                return Some((at, lanes[at].lines.len() + 1));
            }
            let line = self.all.cursor()?;
            let has = |lane: &Lane| (lane.heading()..lane.lines.end).contains(&line);
            if let Some(at) = lanes.iter().position(has) {
                return Some((at, line - lanes[at].heading()));
            }
            let hidden = self.closed.with(|closed| closed.iter().position(|lane| lane.heading() == line))?;
            Some((lanes.len(), hidden))
        })
    }

    fn run(self, command: Command<'_>) -> Outcome {
        let is_enter = matches!(command, Command::Edit | Command::Press);
        if let Some(Stop::Heading(path)) = self.shared.stop.get().filter(|_| is_enter)
            && path.len() == 1
        {
            if self.lane_of(&path).is_some() { self.hide(&path) } else { self.all.set_open(&path, true) }
            self.shared.has_ring.set(true);
            return Outcome::Done;
        }
        let outcome = match command {
            Command::Go { step, extend: true } if self.shared.stop.with(Option::is_none) => self.extend(step),
            Command::Go { step, .. } => self.step(step),
            Command::Indent => self.send(true),
            Command::Outdent => self.send(false),
            command => return self.all.run(command),
        };
        if outcome != Outcome::Ignored {
            self.shared.has_ring.set(true);
        }
        outcome
    }

    /// How many columns the keys can go to: the stages, and what is hidden as the last.
    fn columns(self) -> usize {
        self.lanes.with(|lanes| lanes.len()) + usize::from(self.has_tray())
    }

    /// The last place in a column.
    fn last(self, column: usize) -> usize {
        self.lanes.with(|lanes| match lanes.get(column) {
            Some(lane) => lane.lines.len() + usize::from(self.can_add(lane)),
            None => self.closed.with(|closed| closed.len().saturating_sub(1)),
        })
    }

    fn step(self, step: CursorStep) -> Outcome {
        let Some(last_column) = self.columns().checked_sub(1) else {
            return Outcome::Ignored;
        };
        let Some((column, place)) = self.place() else {
            self.go_to(0, usize::from(self.last(0) > 0));
            return Outcome::Done;
        };
        let to = match step {
            CursorStep::Before => column.saturating_sub(1),
            CursorStep::After => (column + 1).min(last_column),
            CursorStep::First => 0,
            CursorStep::Last => last_column,
            CursorStep::Up(by) => return self.go_down_to(column, place.saturating_sub(by)),
            CursorStep::Down(by) => return self.go_down_to(column, place.saturating_add(by)),
            CursorStep::Top => return self.go_down_to(column, 0),
            CursorStep::Bottom => return self.go_down_to(column, usize::MAX),
        };
        // Through a short stage, people come back to the place in the next one that they left in the last.
        let wish = self.wish.get().filter(|(at, _)| *at == (column, place)).map_or(place, |(_, wish)| wish);
        let place = self.go_to(to, wish);
        self.wish.set(Some(((to, place), wish)));
        Outcome::Done
    }

    fn go_down_to(self, column: usize, place: usize) -> Outcome {
        self.go_to(column, place);
        Outcome::Done
    }

    /// Goes to a place in a column, or to the last one if it has less. Says where that is.
    pub(super) fn go_to(self, column: usize, place: usize) -> usize {
        let place = place.min(self.last(column));
        let lane = self.lanes.with(|lanes| lanes.get(column).cloned());
        match lane {
            Some(lane) if place > lane.lines.len() => self.shared.stop.set(Some(Stop::New(Some(lane.path)))),
            Some(lane) => self.all.go_to(lane.heading() + place),
            None => {
                let hidden = self.closed.with(|closed| closed.get(place).map(|lane| Rc::clone(&lane.path)));
                self.shared.stop.set(hidden.map(Stop::Heading));
            }
        }
        place
    }

    /// Selects more cards of the stage, or less. The ones of the next stage are not next to these.
    fn extend(self, step: CursorStep) -> Outcome {
        let table = self.frame.table;
        let Some(end) = table.selection(|selection| selection.end()) else {
            return Outcome::Ignored;
        };
        let Some((column, _)) = self.place() else {
            return Outcome::Ignored;
        };
        let lines = self.lanes.with(|lanes| lanes.get(column).map(|lane| lane.lines.clone())).unwrap_or_default();
        let record = |line: usize| {
            let found = table.line(line, |_, found| match found {
                Line::Record { at, .. } => Some(at),
                Line::Heading { .. } => None,
            });
            found.flatten()
        };
        let Some((first, last)) = lines.clone().find_map(record).zip(lines.rev().find_map(record)) else {
            return Outcome::Ignored;
        };
        let to = match step {
            CursorStep::Up(by) => end.record.saturating_sub(by).max(first),
            CursorStep::Down(by) => end.record.saturating_add(by).min(last),
            CursorStep::Top => first,
            CursorStep::Bottom => last,
            // What is selected lies one below the other.
            CursorStep::Before | CursorStep::After | CursorStep::First | CursorStep::Last => return Outcome::Ignored,
        };
        table.extend(CellAt { record: to, field: end.field });
        Outcome::Done
    }

    /// Moves the selected cards to the stage beside theirs.
    fn send(self, forward: bool) -> Outcome {
        let Some((column, _)) = self.place().filter(|_| self.shared.stop.with(Option::is_none)) else {
            return Outcome::Ignored;
        };
        let to = if forward { Some(column + 1) } else { column.checked_sub(1) };
        let to: Option<Path> = to.and_then(|to| self.lanes.with(|lanes| lanes.get(to).map(|lane| Rc::clone(&lane.path))));
        if let Some(to) = to {
            let held = self.frame.table.selected_records();
            self.cards.drag.move_to(&held, &to);
        }
        Outcome::Done
    }
}
