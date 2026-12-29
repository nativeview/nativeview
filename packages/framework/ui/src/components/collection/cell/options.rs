//! The editor of options and of records that a field refers to: a menu to search and pick from.

use std::rc::Rc;

use nativeview_abi::{FlexAlign, FlexJustify, InteractionEvent};
use nativeview_collection_view::prelude::{FieldType, Named};
use nativeview_primitives::is_ime_composition_event;
use nativeview_query::EntityValue;
use nativeview_reactive::{LocalSignal, Memo, create_effect, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaAutoComplete, AriaHasPopup, AriaLive, AriaRole, AriaTriState, Overflow};
use nativeview_view::{
    AnyView, AriaProps, EventListener, IntoAnyView, KeyedRemount, ModifierList, Node, Show, Text, View,
};
use nativeview_virtual_list::{
    AnchorConfig, AriaConfig, InitialAnchor, ScrollAlign, VirtualList, VirtualListController, VirtualListControllerConfig,
};

use super::value::{check_mark, content, entry};
use super::{CELL_PADDING, cancel, commit, cover, is_edited, takes_focus};
use crate::components::collection::act::gives_up;
use crate::components::collection::parts::line_height;
use crate::components::collection::{CellContext, CollectionFrame, Phrase};
use crate::components::inputs::text::{InputMode, NativeTextInput, TextSelection};
use crate::components::interactive::InteractionProps;
use crate::components::listbox::{listbox_option_style, listbox_popover_mod, listbox_popover_style, step_enabled_index};
use crate::theme::use_theme;

/// People type a letter more instead of reading through more than this.
const LIMIT: usize = 100;
/// So many can be seen at once.
const ROWS: usize = 8;
const ROW_HEIGHT: f32 = 32.0;
const WIDTH: f32 = 232.0;

/// The menu of one cell.
#[derive(Clone)]
struct Menu {
    frame: CollectionFrame,
    cell: CellContext,
    /// What fits the text that people typed.
    found: Memo<Vec<EntityValue>>,
    /// What the cell has.
    picked: Memo<Vec<EntityValue>>,
    /// The one that Enter picks.
    at: LocalSignal<usize>,
    list: VirtualListController,
    is_many: bool,
}

pub(super) fn editor(frame: CollectionFrame, cell: CellContext, anchor: &str) -> impl View + use<> {
    let id = format!("{anchor}-editor");
    let menu = Menu::new(frame, cell.clone());
    cover(cell.table, id.clone())
        .child(
            Node::new()
                .style(|| {
                    let style = TypedStyle::new().flex_row().align_items(FlexAlign::Center).flex_1();
                    style.min_width_px(0.0).padding_xy(CELL_PADDING, 0.0).overflow_clip()
                })
                .child(content(frame, cell)),
        )
        .child(menu.view(&id))
}

impl Menu {
    fn new(frame: CollectionFrame, cell: CellContext) -> Self {
        let (table, kind) = (cell.table, cell.field.kind.clone());
        let options = match &kind {
            FieldType::Choice { options, .. } => {
                Named::new(options.iter().map(|option| (option.id.clone(), option.name.clone())))
            }
            _ => Named::new([]),
        };
        let typed = Memo::new(move || table.editing().map(|edit| edit.text).unwrap_or_default());
        let found = Memo::new({
            let kind = kind.clone();
            move || {
                typed.with(|text| match &kind {
                    FieldType::Reference { table, .. } => {
                        let found = frame.words.names().search(table, text, LIMIT);
                        found.into_iter().map(|(id, _)| EntityValue::Ref(id)).collect()
                    }
                    _ => {
                        let found = options.search(text, LIMIT);
                        found.into_iter().map(|(id, _)| EntityValue::Text(id.clone())).collect::<Vec<_>>()
                    }
                })
            }
        });
        let picked = Memo::new({
            let cell = cell.clone();
            move || cell.field.kind.ids(&cell.value()).cloned().collect::<Vec<_>>()
        });
        // The menu opens where the value is.
        let at = untrack(|| {
            found.with(|found| picked.with(|picked| found.iter().position(|id| Some(id) == picked.first())))
        });
        let at = at.unwrap_or(0);
        let initial_anchor = if at < ROWS { InitialAnchor::Start } else { InitialAnchor::Index(at, ScrollAlign::Center) };
        let at = LocalSignal::new(at);
        // Others can take away what was found.
        create_effect(move || {
            let last = found.with(Vec::len).saturating_sub(1);
            if untrack(|| at.get()) > last {
                at.set(last);
            }
        });
        let list = VirtualListController::new(VirtualListControllerConfig {
            item_count: untrack(|| found.with(Vec::len)),
            anchor: AnchorConfig { initial_anchor, ..AnchorConfig::default() },
            ..VirtualListControllerConfig::default()
        });
        Self { frame, cell, found, picked, at, list, is_many: kind.is_many() }
    }

    fn len(&self) -> usize {
        self.found.with(Vec::len)
    }

    /// Moves the highlight, from the last one on to the first.
    fn step(&self, is_down: bool) {
        let len = untrack(|| self.len());
        let next = step_enabled_index(len, Some(untrack(|| self.at.get())), is_down, true, |_| false);
        if let Some(next) = next {
            self.at.set(next);
            self.list.scroll_to_index(next, ScrollAlign::Nearest);
        }
    }

    fn pick(&self, at: usize) {
        let id = untrack(|| self.found.with(|found| found.get(at).cloned()));
        if let Some(id) = id.filter(|_| is_edited(&self.cell)) {
            self.at.set(at);
            self.cell.table.pick(&id);
            if !self.is_many {
                self.frame.edited(&self.cell.record);
            }
        }
    }

    /// Takes away the one that was picked last.
    fn drop_last(&self) {
        if let Some(last) = untrack(|| self.picked.with(|picked| picked.last().cloned())) {
            self.cell.table.pick(&last);
        }
    }

    fn keys(&self, is_empty: impl Fn() -> bool + 'static) -> EventListener {
        let menu = self.clone();
        Rc::new(move |cx| {
            cx.stop_propagation();
            let event = cx.event();
            if is_ime_composition_event(event) {
                return;
            }
            match event.key() {
                "ArrowDown" => menu.step(true),
                "ArrowUp" => menu.step(false),
                "Enter" => menu.pick(untrack(|| menu.at.get())),
                "Tab" => commit(menu.frame, &menu.cell, false, event.shift()),
                key if gives_up(key) => cancel(menu.frame, &menu.cell),
                "Backspace" if menu.is_many && is_empty() => menu.drop_last(),
                _ => return,
            }
            cx.prevent_default();
        })
    }

    /// The search field and what it finds, next to the node with the id `anchor`.
    fn view(&self, anchor: &str) -> impl View + use<> {
        let (frame, menu, at) = (self.frame, self.clone(), self.at);
        let (table, cell) = (self.cell.table, self.cell.clone());
        let list_id = format!("{anchor}-list");
        let typed = move || table.editing().map(|edit| edit.text).unwrap_or_default();
        let end = untrack(typed).len() as u32;
        let name: Rc<str> = frame.title(&self.cell.field).into();
        let find = move || frame.say(Phrase::Find(&name));
        let is_empty = Memo::new({
            let menu = menu.clone();
            move || menu.len() == 0
        });
        let search = NativeTextInput::builder()
            .id(format!("{anchor}-input"))
            .test_id(format!("{anchor}-input"))
            .value(typed)
            .selection(TextSelection::new(end, end))
            .selection_gen(1_u32)
            .input_mode(InputMode::Search)
            .placeholder(find.clone())
            .placeholder_color(move || Some(use_theme().text.tertiary))
            .autofocus(takes_focus(table))
            .accessibility_role(AriaRole::ComboBox)
            .accessibility_label(find)
            .aria_haspopup(AriaHasPopup::Listbox)
            // Without anything to pick, there is no list.
            .aria_expanded(move || Some(if is_empty.get() { AriaTriState::False } else { AriaTriState::True }))
            .aria_autocomplete(AriaAutoComplete::List)
            .aria_controls({
                let list_id = list_id.clone();
                move || (!is_empty.get()).then(|| list_id.clone())
            })
            .aria_activedescendant({
                let (menu, list_id) = (menu.clone(), list_id.clone());
                move || (at.get() < menu.len()).then(|| format!("{list_id}-{}", at.get()))
            })
            .on_change({
                let menu = menu.clone();
                move |text: String| {
                    table.type_text(text);
                    menu.at.set(0);
                    menu.list.scroll_to_index(0, ScrollAlign::Start);
                }
            })
            .on_submit({
                let menu = menu.clone();
                move |_: String| menu.pick(untrack(|| menu.at.get()))
            })
            .on_key_down(menu.keys(move || untrack(typed).is_empty()))
            .nv_style(move || {
                let theme = use_theme();
                Some(
                    TypedStyle::new()
                        .width_pct(100.0)
                        .min_height_px(line_height(ROW_HEIGHT))
                        .flex_shrink(0.0)
                        .padding_xy(theme.spacing.sm, 0.0)
                        .color(theme.text.primary)
                        .font_size(frame.text_size(&theme)),
                )
            })
            .build();
        let results = Show::new(move || !is_empty.get(), {
            let list_id = list_id.clone();
            move || menu.clone().list(list_id.clone())
        })
        .fallback(move || {
            let says = Text(move || frame.say(Phrase::NothingFound)).test_id(format!("{list_id}-empty"));
            says.aria(AriaProps::new().live(AriaLive::Polite)).style(move || {
                let theme = use_theme();
                TypedStyle::new()
                    .padding_xy(theme.spacing.sm, theme.spacing.sm)
                    .color(theme.text.tertiary)
                    .font_size(frame.text_size(&theme))
            })
        });
        Node::new()
            .test_id(format!("{anchor}-menu"))
            .with(listbox_popover_mod(anchor.to_owned(), || true))
            .with(InteractionProps::new().keep_focus_on_press(true))
            .style(|| {
                let theme = use_theme();
                // The list inside scrolls, not the menu around it.
                listbox_popover_style(&theme).width_px(theme.scaled_control_px(WIDTH)).overflow_y(Overflow::Hidden)
            })
            // People pressed somewhere else. Whatever is there has the focus now.
            .on_custom("close", move |_| {
                if is_edited(&cell) {
                    cell.table.cancel();
                }
            })
            .child(search)
            .child(results)
    }

    fn list(self, id: String) -> impl View {
        let row_height = || line_height(ROW_HEIGHT);
        let height = {
            let menu = self.clone();
            move || row_height() * menu.len().min(ROWS) as f32
        };
        let mut with = ModifierList::new();
        with.push(InteractionProps::new().keep_focus_on_press(true));
        with.push(AriaProps::new().multiselectable(self.is_many));
        // In a low window, there is less room than all of them need. Then they scroll.
        let room = LocalSignal::new(f32::INFINITY);
        let (list, field) = (self.list, self.frame.title(&self.cell.field));
        let len = self.clone();
        let wanted = height.clone();
        let prefix: Rc<str> = id.as_str().into();
        let rows = VirtualList::builder()
            .controller(list)
            .item_count(move || Some(len.len()))
            .fixed_item_size(move || Some(row_height()))
            .viewport_override(move || Some(height().min(room.get())))
            .aria(AriaConfig::new().role(AriaRole::ListBox).label(field).set_semantics(false))
            .test_id(id.clone())
            .with(with)
            .keyboard_navigation(false)
            .render_item(move |at: usize| self.clone().row(&prefix, at))
            .build();
        Node::new()
            .test_id(format!("{id}-room"))
            .style(move || {
                let style = TypedStyle::new().flex_col().width_pct(100.0).height_px(wanted());
                style.min_height_px(0.0).flex_shrink(1.0)
            })
            .on_resize(move |cx| {
                let height = cx.event().height();
                if height > 0.0 {
                    room.set_if_changed(height);
                }
            })
            .child(rows)
    }

    fn row(self, prefix: &str, at: usize) -> AnyView {
        let id = Memo::new({
            let found = self.found;
            move || found.with(|found| found.get(at).cloned())
        });
        let is_picked = Memo::new({
            let picked = self.picked;
            move || id.with(|id| id.as_ref().is_some_and(|id| picked.with(|picked| picked.contains(id))))
        });
        let highlight = self.at;
        let is_highlighted = Memo::new(move || highlight.get() == at);
        let (frame, field) = (self.frame, self.cell.field.clone());
        Node::new()
            .debug_id(format!("{prefix}-{at}"))
            .test_id(format!("{prefix}-{at}"))
            .aria(AriaProps::new().role(AriaRole::Option).selected(move || {
                Some(if is_picked.get() { AriaTriState::True } else { AriaTriState::False })
            }))
            .with(InteractionProps::new().keep_focus_on_press(true))
            .style(move || {
                let theme = use_theme();
                listbox_option_style(&theme, false, false)
                    .width_pct(100.0)
                    .height_pct(100.0)
                    .min_height_px(0.0)
                    .padding_xy(theme.spacing.sm, 0.0)
                    .gap(theme.spacing.sm)
                    .justify_content(FlexJustify::SpaceBetween)
                    .font_size(frame.text_size(&theme))
                    .color(theme.text.primary)
                    .bg(if is_highlighted.get() { theme.state.hover } else { theme.surface.overlay })
            })
            .on_pointer(InteractionEvent::PointerMove, move |_| {
                if untrack(|| highlight.get()) != at {
                    highlight.set(at);
                }
            })
            .on_press(move |cx| {
                cx.stop_propagation();
                self.pick(at);
            })
            .child(KeyedRemount::new(move || id.get(), move |id: &Option<EntityValue>| match id {
                Some(id) => entry(frame, &field, id),
                None => ().into_any_view(),
            }))
            .child(Show::new(move || is_picked.get(), check_mark))
            .into_any_view()
    }
}
