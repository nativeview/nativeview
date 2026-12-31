//! The menu of a column. Everything that a pointer does in the header can be done here with the keyboard.

use std::borrow::Cow;

use nativeview_collection_view::prelude::{FieldType, Order};
use nativeview_reactive::{Callback, Memo, StoredValue, untrack};
use nativeview_style::StyleSpec;
use nativeview_view::{OptProp, OptTextProp, Prop, View, use_node_rect_when};
use nativeview_virtual_list::ScrollAlign;

use super::Sheet;
use super::size::{MAX_WIDTH, MIN_WIDTH};
use crate::components::collection::Phrase;
use crate::parts::{
    MenuItem, MenuPanelConfig, OverlayGeometry, OverlayMotionConfig, OverlayMotionOptions,
    build_menu_panel, use_close_latch, use_overlay_motion_with,
};
use crate::positioning::Rect;

/// How much wider or narrower a column gets with every step.
const STEP: f32 = 24.0;

/// What people often do several times, so that the menu stays open.
const STEPS: [&str; 5] = ["left", "right", "wider", "narrower", "width"];

/// The menu of a field. It keeps the field while it fades out.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct Opened {
    pub(super) field: String,
    pub(super) is_open: bool,
    /// Counts how often people opened the menu of a column, so that it takes the focus also if another one was open.
    times: u32,
}

impl Sheet {
    pub(super) fn open_menu(self, field: &str) {
        let Some(column) = untrack(|| self.column_of(field)) else {
            return;
        };
        self.frame.table.leave();
        // With the keyboard, the column can be out of sight.
        self.grid.scroll_to_cell(0, column, ScrollAlign::Nearest, ScrollAlign::Nearest);
        self.menu.with_mut(|menu| {
            let times = menu.as_ref().map_or(0, |menu| menu.times) + 1;
            *menu = Some(Opened { field: field.to_owned(), is_open: true, times });
        });
    }

    /// Opens the menu of the column with the cursor, or of the first one.
    pub(super) fn open_menu_at_cursor(self) -> bool {
        let column = untrack(|| self.selected.get()).map_or(0, |selected| selected.cursor.field);
        let Some(field) = untrack(|| self.column(column)) else {
            return false;
        };
        self.open_menu(&field.id);
        true
    }

    /// Whether the menu of a column is open.
    pub(super) fn has_menu(self) -> bool {
        self.menu.with_untracked(|menu| menu.as_ref().is_some_and(|menu| menu.is_open))
    }

    pub(super) fn close_menu(self) {
        self.menu.with_mut(|menu| menu.iter_mut().for_each(|menu| menu.is_open = false));
    }
}

/// One menu for all columns. It opens below the header of its column.
pub(super) fn panel(sheet: Sheet) -> impl View {
    let (frame, grid) = (sheet.frame, sheet.grid);
    let id = frame.id(format_args!("menu"));
    // Somebody can hide the column while its menu is open.
    let column = Memo::new(move || sheet.menu.with(|menu| sheet.column_of(&menu.as_ref()?.field)));
    let open = Memo::new(move || {
        column.get().is_some() && sheet.menu.with(|menu| menu.as_ref().is_some_and(|menu| menu.is_open))
    });
    // What people choose changes what they can choose next, but not in a menu that fades out.
    let shown = StoredValue::new(Vec::new());
    let items = Memo::new(move || {
        if open.get() {
            shown.set(items(sheet));
        }
        shown.get()
    });
    let open = Prop::Derived(Box::new(move || open.get())).into_copy();
    let table_rect = use_node_rect_when(sheet.node, move || open.get());
    let last = StoredValue::new(None);
    let anchor = move || {
        let rect = table_rect.get().zip(column.get()).map(|(table, column)| {
            let is_frozen = column < grid.frozen_cols();
            let start = grid.col_offset(column) - if is_frozen { 0.0 } else { grid.scroll_x().get() };
            let (start, width) = (start as f32, grid.col_width(column));
            let x = if sheet.is_rtl { table.width - start - width } else { start };
            Rect::new(table.x + x, table.y, width, grid.row_height(0))
        });
        if rect.is_some() {
            last.set(rect);
        }
        rect.or_else(|| last.get())
    };
    let opened = move || sheet.menu.with(|menu| menu.as_ref().map_or(0, |menu| menu.times));
    let header = OptTextProp::Derived(Box::new(move || {
        column.get().map(|column| Cow::Owned(frame.id(format_args!("head-{column}"))))
    }));
    let mut motion_opts = OverlayMotionOptions::new(OverlayMotionConfig::STANDARD)
        .size_hint(move || {
            let count = items.with(Vec::len);
            (count > 0).then(|| OverlayGeometry::from_size(200.0, count as f32 * 36.0 + 16.0))
        })
        .fallback_geometry(OverlayGeometry::from_size(200.0, 160.0));
    if let Some(surface) = frame.visit_surface(format_args!("menu")) {
        motion_opts = motion_opts.visit_surface(surface);
    }
    build_menu_panel(MenuPanelConfig {
        open,
        motion: use_overlay_motion_with(open, motion_opts),
        items: Prop::Derived(Box::new(move || items.get())).into_copy(),
        menu_level: nativeview_primitives::menu::MenuLevelHandle::new(),
        latch: use_close_latch(open),
        on_select: Some(Callback::new(move |item: String| {
            // First, so that it does not change any more.
            let is_last = !STEPS.contains(&item.as_str());
            if is_last {
                sheet.close_menu();
            }
            choose(sheet, &item);
            if is_last {
                frame.focus();
            }
        })),
        on_open_change: Some(Callback::new(move |is_open: bool| {
            if !is_open {
                sheet.close_menu();
            }
        })),
        keep_mounted: false,
        opened: Some(Prop::Derived(Box::new(opened)).into_copy()),
        anchor_rect: OptProp::Derived(Box::new(anchor)).into_copy(),
        trigger_rect: table_rect,
        overlay_size: OptProp::default().into_copy(),
        viewport: OptProp::default().into_copy(),
        position_options: OptProp::default().into_copy(),
        base_id: id.clone(),
        anchor_id: header.into_copy(),
        trigger_id: frame.id(format_args!("grid")),
        menu_id: id,
        content_slot: StyleSpec::default(),
        item_slot: StyleSpec::default(),
        item_label_slot: StyleSpec::default(),
    })
}

fn items(sheet: Sheet) -> Vec<MenuItem> {
    let (frame, table) = (sheet.frame, sheet.frame.table);
    let Some(field) = sheet.menu.with(|menu| menu.as_ref().and_then(|menu| frame.field(&menu.field))) else {
        return Vec::new();
    };
    let (at, columns) = (sheet.column_of(&field.id), sheet.columns.with(|columns| columns.0.len()));
    let order = table.spec().with(|spec| spec.order_of(&field.id)).map(|(_, order)| order);
    let sort = |id: &str, by: Order| {
        MenuItem::radio(id, frame.say(Phrase::Sort { kind: &field.kind, order: by }), "sort", order == Some(by))
    };
    let item = |id: &str, name: Phrase<'_>| MenuItem::new(id, frame.say(name)).keeps_menu_open(STEPS.contains(&id));
    // Whoever makes it wider step by step is told when that ends.
    let width = at.map(|at| sheet.chosen_width(at));
    let (is_first, is_last) = (at == Some(0), at.is_some_and(|at| at + 1 == columns));
    // Left is left also where the first column is on the right.
    let (at_left, at_right) = if sheet.is_rtl { (is_last, is_first) } else { (is_first, is_last) };
    let mut items = vec![
        sort("sort-up", Order::Ascending),
        sort("sort-down", Order::Descending),
    ];
    if order.is_some() {
        items.push(item("sort-none", Phrase::DoNotSort));
    }
    items.extend([
        MenuItem::separator_id("places"),
        item("left", Phrase::MoveLeft).disabled(at_left),
        item("right", Phrase::MoveRight).disabled(at_right),
        item("wider", Phrase::Wider).disabled(width.is_some_and(|width| width >= MAX_WIDTH)),
        item("narrower", Phrase::Narrower).disabled(width.is_some_and(|width| width <= MIN_WIDTH)),
        item("width", Phrase::UsualWidth).disabled(table.width(&field.id).is_none()),
        MenuItem::separator_id("shown"),
        item("hide", Phrase::Hide).disabled(columns < 2),
    ]);
    let hidden = untrack(|| {
        table.collection().with(|collection| {
            let is_hidden = |id: &str| sheet.column_of(id).is_none();
            let fields = collection.schema().fields().iter();
            let hidden = fields.filter(|field| field.kind != FieldType::Rank && is_hidden(&field.id));
            hidden.map(|field| MenuItem::new(format!("show-{}", field.id), frame.title(field))).collect::<Vec<_>>()
        })
    });
    if !hidden.is_empty() {
        items.push(MenuItem::heading_id("hidden", frame.say(Phrase::ShowAfter)));
        items.extend(hidden);
    }
    items
}

fn choose(sheet: Sheet, item: &str) {
    let table = sheet.frame.table;
    let field = sheet.menu.with_untracked(|menu| menu.as_ref().map(|menu| menu.field.clone()));
    let Some((field, at)) = field.and_then(|field| {
        let at = untrack(|| sheet.column_of(&field))?;
        Some((field, at))
    }) else {
        return;
    };
    let wider = |by: f32| table.resize(&field, Some(super::size::clamp(sheet.width_of(at) + by).round()));
    let follow = || {
        if let Some(at) = untrack(|| sheet.column_of(&field)) {
            sheet.grid.scroll_to_cell(0, at, ScrollAlign::Nearest, ScrollAlign::Nearest);
        }
    };
    match item {
        "sort-up" => table.sort_by(&field, Some(Order::Ascending)),
        "sort-down" => table.sort_by(&field, Some(Order::Descending)),
        "sort-none" => table.sort_by(&field, None),
        "left" | "right" => {
            let to_start = (item == "left") != sheet.is_rtl;
            table.show(&field, if to_start { at.saturating_sub(1) } else { at + 1 });
            follow();
        }
        "wider" => wider(STEP),
        "narrower" => wider(-STEP),
        "width" => table.resize(&field, None),
        "hide" => table.hide(&field),
        item => {
            if let Some(hidden) = item.strip_prefix("show-") {
                table.show(hidden, at + 1);
            }
        }
    }
}
