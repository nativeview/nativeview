//! The menus of a board. What people do with a card by dragging it can be done here with a tap, with keys, and by screen
//! readers.

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_abi::ColorRgba;
use nativeview_collection_view::prelude::Line;
use nativeview_query::EntityId;
use nativeview_reactive::{Callback, LocalSignal, Memo, StoredValue, create_effect, untrack};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_view::{
    IntoAnyView, Node, OptProp, OptTextProp, Prop, Show, View, use_node_rect_when, use_node_ref, use_style_env,
};

use super::Board;
use super::drag::stage_of;
use crate::components::collection::group::Path;
use crate::components::collection::list::Stop;
use crate::components::collection::{CollectionFrame, Phrase, group, parts};
use crate::parts::{
    MenuItem, MenuPanelConfig, OverlayMotionConfig, build_menu_panel, use_close_latch, use_overlay_motion,
};
use crate::positioning::Rect;
use crate::theme::use_theme;

/// What a menu is about.
#[derive(Clone, PartialEq)]
pub(super) enum What {
    /// A stage.
    Lane(Path),
    /// A card in this group.
    Card(EntityId, Path),
}

#[derive(Clone, PartialEq)]
struct Opened {
    what: What,
    is_open: bool,
    /// Counts how often a menu was opened, so that it takes the focus also if another one was open.
    times: u32,
}

/// The one menu that all stages and cards share. It keeps what it is about while it fades out.
#[derive(Clone, Copy)]
pub(in crate::components::collection) struct Menus {
    frame: CollectionFrame,
    opened: LocalSignal<Option<Opened>>,
    /// The button it opens at.
    at: LocalSignal<Option<Rect>>,
    /// What this button is called.
    button: LocalSignal<String>,
}

impl Menus {
    pub(super) fn new(frame: CollectionFrame) -> Self {
        let button = LocalSignal::new(String::new());
        Self { frame, opened: LocalSignal::new(None), at: LocalSignal::new(None), button }
    }

    pub(super) fn is_open(self) -> bool {
        self.opened.with(|menu| menu.as_ref().is_some_and(|menu| menu.is_open))
    }

    pub(super) fn open(self, what: What) {
        self.frame.table.leave();
        self.opened.with_mut(|menu| {
            let times = menu.as_ref().map_or(0, |menu| menu.times) + 1;
            *menu = Some(Opened { what, is_open: true, times });
        });
    }

    pub(super) fn close(self) {
        self.opened.with_mut(|menu| menu.iter_mut().for_each(|menu| menu.is_open = false));
    }

    fn is_about(self, what: &What) -> bool {
        self.opened.with(|menu| menu.as_ref().is_some_and(|menu| menu.is_open && menu.what == *what))
    }

    /// The button that opens the menu of something. The menu stands at the button, whoever opens it.
    pub(super) fn button(
        self,
        what: What,
        id: impl Fn() -> String + Copy + 'static,
        name: impl Fn() -> String + 'static,
    ) -> impl View {
        let node = use_node_ref();
        let is_open = Memo::new({
            let what = what.clone();
            move || self.is_about(&what)
        });
        let rect = use_node_rect_when(node, move || is_open.get());
        create_effect(move || {
            if let Some(rect) = rect.get().filter(|_| is_open.get()) {
                self.at.set(Some(Rect::new(rect.x, rect.y, rect.width, rect.height)));
                self.button.set_if_changed(id());
            }
        });
        let frame = self.frame;
        let label = move || frame.say(Phrase::OptionsOf(&name()));
        parts::button(move || Some(id()), label, parts::line_icon(parts::MORE, 16.0), move || self.open(what.clone()))
            .node_ref(node)
    }

    /// The button on a card. With a mouse it is there while the pointer is over the card, or the keys are on it. It covers
    /// what is below it with the color of the card, `ground`.
    pub(in crate::components::collection) fn of_card<N, H>(
        self,
        record: &EntityId,
        group: &Path,
        line: Memo<usize>,
        name: N,
        ground: Memo<ColorRgba>,
        is_near: H,
    ) -> impl View + use<N, H>
    where
        N: Fn() -> String + Clone + 'static,
        H: Fn() -> bool + 'static,
    {
        let what = What::Card(record.clone(), Rc::clone(group));
        let is_shown = Memo::new({
            let what = what.clone();
            move || use_style_env().coarse_pointer || is_near() || self.is_about(&what)
        });
        let frame = self.frame;
        Show::new(move || is_shown.get(), move || {
            Node::new()
                .style(move || {
                    let style = TypedStyle::new().position_absolute().inset_top_px(8.0);
                    parts::at_end(style, 8.0).bg(ground.get()).radius(use_theme().radius.sm)
                })
                .child(self.button(what.clone(), move || frame.id(format_args!("options-{}", line.get())), name.clone()))
        })
    }
}

impl Board {
    /// Opens the menu of the card or the stage that the keys go from.
    pub(super) fn open_menu_here(self) -> bool {
        let what = match self.shared.stop.get() {
            Some(Stop::Heading(path)) if path.len() == 1 => What::Lane(path),
            Some(_) => return false,
            None => {
                let card = self.all.cursor().and_then(|line| {
                    self.frame.table.line(line, |shown, found| match found {
                        Line::Record { id, .. } => Some(What::Card(id.clone(), shown.outline.path(shown.view, line).into())),
                        Line::Heading { .. } => None,
                    })
                });
                let Some(card) = card.flatten() else {
                    return false;
                };
                card
            }
        };
        self.cards.menus.open(what);
        true
    }
}

/// The menu of a card or a stage.
pub(super) fn panel(board: Board) -> impl View {
    let (frame, menus) = (board.frame, board.cards.menus);
    let id = frame.id(format_args!("menu"));
    // What people choose changes what they can choose next, but not in a menu that fades out.
    let shown = StoredValue::new(Vec::new());
    let items = Memo::new(move || {
        if menus.is_open() {
            shown.set(items(board));
        }
        shown.get()
    });
    // What it is about can go while it is open, as when somebody else deletes the card.
    let is_open = Memo::new(move || menus.is_open() && !items.with(Vec::is_empty));
    let open = Prop::Derived(Box::new(move || is_open.get())).into_copy();
    let opened = move || menus.opened.with(|menu| menu.as_ref().map_or(0, |menu| menu.times));
    build_menu_panel(MenuPanelConfig {
        open,
        motion: use_overlay_motion(open, || false, OverlayMotionConfig::STANDARD),
        items: Prop::Derived(Box::new(move || items.get())).into_copy(),
        menu_level: nativeview_primitives::menu::MenuLevelHandle::new(),
        latch: use_close_latch(open),
        on_select: Some(Callback::new(move |item: String| {
            let what = menus.opened.with_untracked(|menu| menu.as_ref().map(|menu| menu.what.clone()));
            // First, so that it does not change any more.
            menus.close();
            if let Some(what) = what {
                untrack(|| choose(board, &what, &item));
            }
            frame.focus();
        })),
        on_open_change: Some(Callback::new(move |is_open: bool| {
            if !is_open {
                menus.close();
            }
        })),
        keep_mounted: false,
        opened: Some(Prop::Derived(Box::new(opened)).into_copy()),
        anchor_rect: OptProp::Derived(Box::new(move || menus.at.get())).into_copy(),
        trigger_rect: use_node_rect_when(board.node, move || is_open.get()),
        overlay_size: OptProp::default().into_copy(),
        viewport: OptProp::default().into_copy(),
        position_options: OptProp::default().into_copy(),
        base_id: id.clone(),
        anchor_id: OptTextProp::Derived(Box::new(move || Some(Cow::Owned(menus.button.get())))).into_copy(),
        trigger_id: frame.id(format_args!("lanes")),
        menu_id: id,
        content_slot: StyleSpec::default(),
        item_slot: StyleSpec::default(),
        item_label_slot: StyleSpec::default(),
    })
    .into_any_view()
}

/// Nothing if what it is about is not there any more.
fn items(board: Board) -> Vec<MenuItem> {
    let (frame, table) = (board.frame, board.frame.table);
    let item = |id: &str, name: Phrase<'_>| MenuItem::new(id, frame.say(name));
    match board.cards.menus.opened.with(|menu| menu.as_ref().map(|menu| menu.what.clone())) {
        Some(What::Lane(path)) => {
            let Some(at) = board.lane_of(&path) else {
                return Vec::new();
            };
            let can_add = board.lanes.with(|lanes| lanes.get(at).is_some_and(|lane| board.can_add(lane)));
            let add = can_add.then(|| item("add", Phrase::NewRecord));
            add.into_iter().chain([item("hide", Phrase::Hide)]).collect()
        }
        Some(What::Card(record, group)) => {
            let drag = board.cards.drag;
            let Some(card) = drag.card_of(&record, &group) else {
                return Vec::new();
            };
            let mut items = Vec::new();
            if frame.on_open.is_some() {
                items.push(item("open", Phrase::Open));
            }
            if card.has_children {
                items.push(item("below", Phrase::Below));
            }
            if drag.can_move() {
                // What people choose here means all that are selected with the card.
                let all = drag.all_with(&card);
                if drag.is_by_hand() {
                    items.extend([("up", Phrase::MoveUp), ("down", Phrase::MoveDown)].map(|(id, name)| {
                        item(id, name).disabled(!table.can_step(&all, id == "up"))
                    }));
                }
                items.push(MenuItem::heading_id("stages", frame.say(Phrase::MoveTo)));
                let stage = stage_of(&group);
                items.extend(board.paths().into_iter().enumerate().map(|(at, path)| {
                    let name = group::name_of(frame, &path);
                    let item = MenuItem::radio(format!("to-{at}"), name, "stage", path == stage);
                    item.disabled(!drag.can_move_to(&all, &path))
                }));
            }
            if table.rules(|rules| rules.delete) {
                items.push(MenuItem::separator_id("end"));
                items.push(item("delete", Phrase::Delete).destructive(true));
            }
            items
        }
        _ => Vec::new(),
    }
}

fn choose(board: Board, what: &What, item: &str) {
    let table = board.frame.table;
    match (what, item) {
        (What::Lane(path), "add") => board.all.add(path),
        (What::Lane(path), "hide") => board.hide(path),
        (What::Card(record, _), "open") => {
            board.frame.open(record);
        }
        (What::Card(record, _), "below") => {
            let is_open = table.read(|shown| shown.outline.is_record_open(record)).unwrap_or(false);
            table.set_record_open(record, !is_open);
        }
        (What::Card(record, group), item) => {
            // As when people take the card in the hand: the others that are selected go with it.
            let held = board.cards.drag.take(record, group);
            match item {
                "up" => drop(table.raise()),
                "down" => drop(table.lower()),
                "delete" => drop(table.delete()),
                item => {
                    let to = item.strip_prefix("to-").and_then(|at| at.parse::<usize>().ok());
                    if let Some(to) = to.and_then(|at| board.paths().into_iter().nth(at)) {
                        board.cards.drag.move_to(&held, &to);
                    }
                }
            }
        }
        _ => {}
    }
}
