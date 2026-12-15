//! Pure-Rust menu flattening, accessible HTML rendering (`role="menu"`), roving-focus keyboard
//! navigation, and viewport clamping shared between SSR/tests and `wasm32` live popovers.

use nativeview_backend_web::html::{push_text_escaped, write_attr};
use nativeview_context_menu::policy::clamp_menu_origin;
use nativeview_context_menu::{
    ContextMenuDeferredView, ContextMenuElementRef, ContextMenuItemsView, ContextMenuSpecView,
    MAX_CONTEXT_MENU_DEPTH, MenuActionAttributes, MenuItemState, MenuSubmenuOptions,
};

/// Owned snapshot of one menu element cached per mounted context-menu node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CachedMenuItem {
    /// Action leaf.
    Action {
        /// Stable action identifier.
        id: u32,
        /// Primary label.
        title: String,
        /// Optional subtitle.
        subtitle: Option<String>,
        /// Optional icon name.
        icon: Option<String>,
        /// Action bitflags.
        attributes: MenuActionAttributes,
        /// Tri-state checkmark state.
        state: MenuItemState,
    },
    /// Submenu or inline section.
    Submenu {
        /// Submenu identifier.
        id: u32,
        /// Submenu label or inline section header.
        title: String,
        /// Optional subtitle.
        subtitle: Option<String>,
        /// Optional icon name.
        icon: Option<String>,
        /// Submenu option flags.
        options: MenuSubmenuOptions,
        /// Child elements.
        children: Vec<CachedMenuItem>,
    },
    /// Visual separator.
    Separator,
    /// Unresolved deferred placeholder.
    Deferred {
        /// Deferred identifier.
        deferred_id: u32,
    },
}

/// Owned resolved menu snapshot for one node (merging `ContextMenuSpec` with any
/// `ContextMenuDeferred` resolutions).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CachedMenuSpec {
    /// Optional menu header title.
    pub title: String,
    /// Top-level items (with resolved deferred items spliced in).
    pub items: Vec<CachedMenuItem>,
    /// Unresolved deferred IDs still waiting for Rust resolution.
    pub pending_deferred_ids: Vec<u32>,
    /// Last deferred revision observed.
    pub deferred_revision: u32,
}

impl CachedMenuSpec {
    /// Builds a resolved menu snapshot from validated store views.
    pub fn from_views(
        spec: ContextMenuSpecView<'_>,
        deferred: Option<ContextMenuDeferredView<'_>>,
    ) -> Self {
        let mut pending = Vec::new();
        let mut visited_deferred = Vec::new();
        let items = collect_items(spec.items(), deferred, &mut pending, &mut visited_deferred, 0);
        Self {
            title: spec.title().to_owned(),
            items,
            pending_deferred_ids: pending,
            deferred_revision: deferred.map_or(0, |d| d.revision()),
        }
    }
}

fn collect_items(
    view: ContextMenuItemsView<'_>,
    deferred: Option<ContextMenuDeferredView<'_>>,
    pending: &mut Vec<u32>,
    visited_deferred: &mut Vec<u32>,
    depth: usize,
) -> Vec<CachedMenuItem> {
    if depth > MAX_CONTEXT_MENU_DEPTH {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(view.len());
    for elem in view.iter() {
        match elem {
            ContextMenuElementRef::Action {
                id,
                title,
                subtitle,
                icon,
                attributes,
                state,
            } => {
                if attributes.is_hidden() {
                    continue;
                }
                out.push(CachedMenuItem::Action {
                    id,
                    title: title.to_owned(),
                    subtitle: subtitle.map(str::to_owned),
                    icon: icon.map(str::to_owned),
                    attributes,
                    state,
                });
            }
            ContextMenuElementRef::Submenu {
                id,
                title,
                subtitle,
                icon,
                options,
                children,
            } => {
                let kids = collect_items(children, deferred, pending, visited_deferred, depth + 1);
                out.push(CachedMenuItem::Submenu {
                    id,
                    title: title.to_owned(),
                    subtitle: subtitle.map(str::to_owned),
                    icon: icon.map(str::to_owned),
                    options,
                    children: kids,
                });
            }
            ContextMenuElementRef::Separator => out.push(CachedMenuItem::Separator),
            ContextMenuElementRef::Deferred { deferred_id } => {
                if visited_deferred.contains(&deferred_id) {
                    continue;
                }
                if let Some(resolved) = deferred.and_then(|d| d.find(deferred_id)) {
                    visited_deferred.push(deferred_id);
                    let spliced =
                        collect_items(resolved, deferred, pending, visited_deferred, depth + 1);
                    visited_deferred.pop();
                    out.extend(spliced);
                } else {
                    if !pending.contains(&deferred_id) {
                        pending.push(deferred_id);
                    }
                    out.push(CachedMenuItem::Deferred { deferred_id });
                }
            }
        }
    }
    out
}

/// One flattened interactive entry inside a single open menu panel (after expanding inline
/// sections).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FlatMenuRow<'a> {
    /// Non-interactive inline section heading.
    Header(&'a str),
    /// Non-interactive separator line.
    Separator,
    /// Action row.
    Action {
        /// Action ID.
        id: u32,
        /// Primary label.
        title: &'a str,
        /// Optional subtitle.
        subtitle: Option<&'a str>,
        /// Optional icon.
        icon: Option<&'a str>,
        /// Attributes.
        attributes: MenuActionAttributes,
        /// Check state.
        state: MenuItemState,
        /// Whether enclosed in a single-selection group.
        single_selection: bool,
    },
    /// Nested submenu trigger row.
    SubmenuTrigger {
        /// Submenu ID.
        id: u32,
        /// Submenu title.
        title: &'a str,
        /// Optional subtitle.
        subtitle: Option<&'a str>,
        /// Optional icon.
        icon: Option<&'a str>,
        /// Submenu options.
        options: MenuSubmenuOptions,
        /// Nested child items.
        children: &'a [CachedMenuItem],
    },
    /// Pending deferred placeholder row.
    Deferred {
        /// Deferred ID.
        deferred_id: u32,
    },
}

impl FlatMenuRow<'_> {
    /// Returns `true` when this row can receive roving keyboard focus.
    #[inline]
    pub const fn is_focusable(&self) -> bool {
        match self {
            Self::Action { attributes, .. } => !attributes.is_disabled(),
            Self::SubmenuTrigger { .. } => true,
            Self::Header(_) | Self::Separator | Self::Deferred { .. } => false,
        }
    }
}

/// Flattens one menu level's items, expanding `DISPLAY_INLINE` submenus as separated inline
/// sections.
pub fn flatten_level<'a>(
    items: &'a [CachedMenuItem],
    single_selection: bool,
    out: &mut Vec<FlatMenuRow<'a>>,
) {
    for item in items {
        match item {
            CachedMenuItem::Action {
                id,
                title,
                subtitle,
                icon,
                attributes,
                state,
            } => {
                if !attributes.is_hidden() {
                    out.push(FlatMenuRow::Action {
                        id: *id,
                        title,
                        subtitle: subtitle.as_deref(),
                        icon: icon.as_deref(),
                        attributes: *attributes,
                        state: *state,
                        single_selection,
                    });
                }
            }
            CachedMenuItem::Submenu {
                id,
                title,
                subtitle,
                icon,
                options,
                children,
            } => {
                if options.is_display_inline() {
                    if !out.is_empty() && !matches!(out.last(), Some(FlatMenuRow::Separator)) {
                        out.push(FlatMenuRow::Separator);
                    }
                    if !title.is_empty() {
                        out.push(FlatMenuRow::Header(title));
                    }
                    flatten_level(children, options.is_single_selection(), out);
                    if !out.is_empty() && !matches!(out.last(), Some(FlatMenuRow::Separator)) {
                        out.push(FlatMenuRow::Separator);
                    }
                } else {
                    out.push(FlatMenuRow::SubmenuTrigger {
                        id: *id,
                        title,
                        subtitle: subtitle.as_deref(),
                        icon: icon.as_deref(),
                        options: *options,
                        children,
                    });
                }
            }
            CachedMenuItem::Separator => {
                if !out.is_empty() && !matches!(out.last(), Some(FlatMenuRow::Separator)) {
                    out.push(FlatMenuRow::Separator);
                }
            }
            CachedMenuItem::Deferred { deferred_id } => {
                out.push(FlatMenuRow::Deferred {
                    deferred_id: *deferred_id,
                });
            }
        }
    }
    while matches!(out.last(), Some(FlatMenuRow::Separator)) {
        out.pop();
    }
}

/// Keyboard navigation action emitted by [`MenuNavState::handle_key`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuNavOutcome {
    /// Key was ignored.
    Ignored,
    /// Roving focus moved or submenu opened/closed; re-render and sync focus.
    Updated,
    /// Action activated; `keep_open` reflects `MenuActionAttributes::KEEPS_MENU_PRESENTED`.
    Activate {
        /// Action identifier.
        item_id: u32,
        /// Whether the menu stays open after activation.
        keep_open: bool,
    },
    /// User pressed `Escape` to dismiss the menu.
    Close,
}

/// Roving-focus & submenu navigation state for an open web context menu.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MenuNavState {
    /// Stack of open submenu IDs (`empty` = root panel).
    pub submenu_path: Vec<u32>,
    /// Currently focused flat-row index in the active panel.
    pub focused_index: Option<usize>,
    /// Clamped viewport anchor `(x, y)` in logical px.
    pub anchor_x: i32,
    /// Clamped viewport anchor `y` in logical px.
    pub anchor_y: i32,
}

impl MenuNavState {
    /// Opens a menu at `(x, y)` clamped inside viewport `(view_w, view_h)` and focuses the first
    /// enabled item.
    pub fn open(
        spec: &CachedMenuSpec,
        x: f32,
        y: f32,
        menu_w: f32,
        menu_h: f32,
        view_w: f32,
        view_h: f32,
    ) -> Self {
        let (cx, cy) = clamp_menu_origin(x, y, menu_w, menu_h, view_w, view_h);
        let mut st = Self {
            submenu_path: Vec::new(),
            focused_index: None,
            anchor_x: cx.round() as i32,
            anchor_y: cy.round() as i32,
        };
        let rows = st.active_rows(spec);
        st.focused_index = rows.iter().position(FlatMenuRow::is_focusable);
        st
    }

    /// Re-clamps `focused_index` after live spec or deferred resolution updates.
    pub fn reclamp_focus(&mut self, spec: &CachedMenuSpec) {
        let rows = self.active_rows(spec);
        if self
            .focused_index
            .is_none_or(|i| i >= rows.len() || !rows[i].is_focusable())
        {
            self.focused_index = rows.iter().position(FlatMenuRow::is_focusable);
        }
    }

    /// Resolves the active submenu's items according to `submenu_path`.
    pub fn active_items<'a>(&self, spec: &'a CachedMenuSpec) -> &'a [CachedMenuItem] {
        let mut cur: &[CachedMenuItem] = &spec.items;
        for &sub_id in &self.submenu_path {
            if let Some(next) = find_submenu_children(cur, sub_id) {
                cur = next;
            } else {
                break;
            }
        }
        cur
    }

    /// Returns flattened rows for the currently active menu panel.
    pub fn active_rows<'a>(&self, spec: &'a CachedMenuSpec) -> Vec<FlatMenuRow<'a>> {
        let mut out = Vec::new();
        flatten_level(self.active_items(spec), false, &mut out);
        out
    }

    /// Handles a W3C keyboard `key` string (`ArrowDown`, `ArrowUp`, `ArrowRight`, `ArrowLeft`,
    /// `Home`, `End`, `Enter`, ` `, `Escape`).
    pub fn handle_key(&mut self, spec: &CachedMenuSpec, key: &str) -> MenuNavOutcome {
        let rows = self.active_rows(spec);
        match key {
            "Escape" => MenuNavOutcome::Close,
            "ArrowDown" => {
                self.move_focus(&rows, 1);
                MenuNavOutcome::Updated
            }
            "ArrowUp" => {
                self.move_focus(&rows, -1);
                MenuNavOutcome::Updated
            }
            "Home" => {
                self.focused_index = rows.iter().position(FlatMenuRow::is_focusable);
                MenuNavOutcome::Updated
            }
            "End" => {
                self.focused_index = rows.iter().rposition(FlatMenuRow::is_focusable);
                MenuNavOutcome::Updated
            }
            "ArrowRight" => {
                if let Some(idx) = self.focused_index
                    && let Some(FlatMenuRow::SubmenuTrigger { id, children, .. }) = rows.get(idx)
                {
                    let sub_id = *id;
                    let mut child_rows = Vec::new();
                    flatten_level(children, false, &mut child_rows);
                    self.submenu_path.push(sub_id);
                    self.focused_index = child_rows.iter().position(FlatMenuRow::is_focusable);
                    return MenuNavOutcome::Updated;
                }
                MenuNavOutcome::Ignored
            }
            "ArrowLeft" => {
                if let Some(closed_id) = self.submenu_path.pop() {
                    let parent_rows = self.active_rows(spec);
                    self.focused_index = parent_rows
                        .iter()
                        .position(|r| matches!(r, FlatMenuRow::SubmenuTrigger { id, .. } if *id == closed_id))
                        .or_else(|| parent_rows.iter().position(FlatMenuRow::is_focusable));
                    return MenuNavOutcome::Updated;
                }
                MenuNavOutcome::Ignored
            }
            "Enter" | " " => {
                let Some(idx) = self.focused_index else {
                    return MenuNavOutcome::Ignored;
                };
                match rows.get(idx) {
                    Some(FlatMenuRow::Action { id, attributes, .. }) if !attributes.is_disabled() => {
                        MenuNavOutcome::Activate {
                            item_id: *id,
                            keep_open: attributes.keeps_menu_presented(),
                        }
                    }
                    Some(FlatMenuRow::SubmenuTrigger { id, children, .. }) => {
                        let sub_id = *id;
                        let mut child_rows = Vec::new();
                        flatten_level(children, false, &mut child_rows);
                        self.submenu_path.push(sub_id);
                        self.focused_index = child_rows.iter().position(FlatMenuRow::is_focusable);
                        MenuNavOutcome::Updated
                    }
                    _ => MenuNavOutcome::Ignored,
                }
            }
            _ => MenuNavOutcome::Ignored,
        }
    }

    fn move_focus(&mut self, rows: &[FlatMenuRow<'_>], delta: isize) {
        if rows.is_empty() {
            self.focused_index = None;
            return;
        }
        let len = rows.len();
        let start = match self.focused_index {
            Some(i) => i,
            None => {
                self.focused_index = if delta >= 0 {
                    rows.iter().position(FlatMenuRow::is_focusable)
                } else {
                    rows.iter().rposition(FlatMenuRow::is_focusable)
                };
                return;
            }
        };
        for step in 1..=len {
            let next = if delta >= 0 {
                (start + step) % len
            } else {
                (start + len - (step % len)) % len
            };
            if rows[next].is_focusable() {
                self.focused_index = Some(next);
                return;
            }
        }
    }
}

fn find_submenu_children(items: &[CachedMenuItem], target_id: u32) -> Option<&[CachedMenuItem]> {
    for item in items {
        if let CachedMenuItem::Submenu {
            id,
            options,
            children,
            ..
        } = item
        {
            if *id == target_id {
                return Some(children);
            }
            if options.is_display_inline()
                && let Some(found) = find_submenu_children(children, target_id)
            {
                return Some(found);
            }
        }
    }
    None
}

/// Renders accessible `role="menu"` inner HTML for a desktop cascading submenu panel (no Back row).
pub fn render_cascade_panel_html(spec: &CachedMenuSpec, nav: &MenuNavState, out: &mut String) {
    render_rows_html(spec, nav, out);
}

/// Renders accessible `role="menu"` inner HTML for the active panel of `spec` and `nav`.
pub fn render_menu_html(spec: &CachedMenuSpec, nav: &MenuNavState, out: &mut String) {
    if !nav.submenu_path.is_empty() {
        out.push_str(
            "<button type=\"button\" class=\"nv-cm-back\" data-nv-cm-back=\"true\" tabindex=\"-1\">\u{2039} Back</button>",
        );
    } else if !spec.title.is_empty() {
        out.push_str("<div class=\"nv-cm-title\" data-nv-cm-title=\"true\">");
        push_text_escaped(&spec.title, out);
        out.push_str("</div>");
    }
    render_rows_html(spec, nav, out);
}

fn render_rows_html(spec: &CachedMenuSpec, nav: &MenuNavState, out: &mut String) {

    let rows = nav.active_rows(spec);
    for (idx, row) in rows.iter().enumerate() {
        let is_focused = nav.focused_index == Some(idx);
        let tab = if is_focused { "0" } else { "-1" };
        match row {
            FlatMenuRow::Header(heading) => {
                out.push_str("<div class=\"nv-cm-sec\" role=\"presentation\">");
                push_text_escaped(heading, out);
                out.push_str("</div>");
            }
            FlatMenuRow::Separator => {
                out.push_str("<div class=\"nv-cm-sep\" role=\"separator\"></div>");
            }
            FlatMenuRow::Deferred { deferred_id } => {
                out.push_str("<div class=\"nv-cm-item nv-cm-loading\" role=\"menuitem\" aria-disabled=\"true\"");
                write_attr("data-nv-cm-deferred", &deferred_id.to_string(), out);
                out.push_str(">Loading\u{2026}</div>");
            }
            FlatMenuRow::Action {
                id,
                title,
                subtitle,
                icon,
                attributes,
                state,
                single_selection,
            } => {
                let is_check = *single_selection || *state != MenuItemState::Off;
                let role = if is_check {
                    "menuitemcheckbox"
                } else {
                    "menuitem"
                };
                out.push_str("<button type=\"button\" class=\"nv-cm-item\"");
                write_attr("role", role, out);
                write_attr("tabindex", tab, out);
                write_attr("data-nv-cm-idx", &idx.to_string(), out);
                write_attr("data-nv-cm-id", &id.to_string(), out);
                if is_check {
                    let checked = match state {
                        MenuItemState::Off => "false",
                        MenuItemState::On => "true",
                        MenuItemState::Mixed => "mixed",
                    };
                    write_attr("aria-checked", checked, out);
                }
                if attributes.is_destructive() {
                    write_attr("data-destructive", "true", out);
                }
                if attributes.is_disabled() {
                    write_attr("aria-disabled", "true", out);
                    out.push_str(" disabled");
                }
                if attributes.keeps_menu_presented() {
                    write_attr("data-keeps-open", "true", out);
                }
                out.push('>');

                out.push_str("<span class=\"nv-cm-check\" aria-hidden=\"true\">");
                match state {
                    MenuItemState::On => out.push('\u{2713}'),
                    MenuItemState::Mixed => out.push('\u{2212}'),
                    MenuItemState::Off => {}
                }
                out.push_str("</span>");

                out.push_str("<span class=\"nv-cm-body\"><span class=\"nv-cm-label\">");
                push_text_escaped(title, out);
                out.push_str("</span>");
                if let Some(sub) = subtitle {
                    out.push_str("<span class=\"nv-cm-sub\">");
                    push_text_escaped(sub, out);
                    out.push_str("</span>");
                }
                out.push_str("</span>");

                if let Some(ic) = icon {
                    out.push_str("<span class=\"nv-cm-icon\" aria-hidden=\"true\"");
                    write_attr("data-icon", ic, out);
                    out.push_str("></span>");
                }
                out.push_str("</button>");
            }
            FlatMenuRow::SubmenuTrigger {
                id,
                title,
                subtitle,
                icon,
                options,
                ..
            } => {
                out.push_str("<button type=\"button\" class=\"nv-cm-item nv-cm-sub-trigger\" role=\"menuitem\" aria-haspopup=\"menu\" aria-expanded=\"false\"");
                write_attr("tabindex", tab, out);
                write_attr("data-nv-cm-idx", &idx.to_string(), out);
                write_attr("data-nv-cm-submenu", &id.to_string(), out);
                if options.is_destructive() {
                    write_attr("data-destructive", "true", out);
                }
                out.push('>');

                out.push_str("<span class=\"nv-cm-check\" aria-hidden=\"true\"></span>");
                out.push_str("<span class=\"nv-cm-body\"><span class=\"nv-cm-label\">");
                push_text_escaped(title, out);
                out.push_str("</span>");
                if let Some(sub) = subtitle {
                    out.push_str("<span class=\"nv-cm-sub\">");
                    push_text_escaped(sub, out);
                    out.push_str("</span>");
                }
                out.push_str("</span>");
                if let Some(ic) = icon {
                    out.push_str("<span class=\"nv-cm-icon\" aria-hidden=\"true\"");
                    write_attr("data-icon", ic, out);
                    out.push_str("></span>");
                }
                out.push_str("<span class=\"nv-cm-chev\" aria-hidden=\"true\">\u{25B8}</span></button>");
            }
        }
    }
}
