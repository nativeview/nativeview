//! Pure-Rust menu flattening, accessible HTML rendering (`role="menu"`), roving-focus keyboard
//! navigation, and viewport clamping shared between SSR/tests and `wasm32` live popovers.

use nativeview_context_menu::policy::clamp_menu_origin;
use nativeview_context_menu::{
    ContextMenuDeferredView, ContextMenuSpecView, MenuAccessory, MenuActionAttributes,
    MenuElementSize, MenuIconRenderingMode, MenuItemState, MenuNode, MenuSubmenuOptions,
    PreviewConfig, active_level_with_size, build_menu_nodes,
};

pub use crate::html::{render_cascade_panel_html, render_menu_html};

/// Owned resolved menu snapshot for one node (merging `ContextMenuSpec` with any
/// `ContextMenuDeferred` resolutions, preview, accessories, and dismiss revision).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CachedMenuSpec {
    /// Optional menu header title.
    pub title: String,
    /// Preferred element layout size hint for top-level menu items.
    pub preferred_element_size: MenuElementSize,
    /// Top-level items (with resolved deferred items spliced in).
    pub items: Vec<MenuNode>,
    /// Optional lifted preview configuration decoded from `ContextMenuSpec`.
    pub preview: Option<PreviewConfig>,
    /// Companion [`MenuAccessory`] overlays decoded from `ContextMenuSpec`.
    pub accessories: Vec<MenuAccessory>,
    /// Unresolved deferred IDs still waiting for Rust resolution.
    pub pending_deferred_ids: Vec<u32>,
    /// Last deferred revision observed.
    pub deferred_revision: u32,
    /// Last programmatic `dismiss_revision` observed on the `ContextMenu` row.
    pub dismiss_revision: u32,
}

impl CachedMenuSpec {
    /// Builds a resolved menu snapshot from validated store views.
    pub fn from_views(
        spec: ContextMenuSpecView<'_>,
        deferred: Option<ContextMenuDeferredView<'_>>,
    ) -> Self {
        let mut pending = Vec::new();
        let items = build_menu_nodes(spec.items(), deferred, &mut pending);
        Self {
            title: spec.title().to_owned(),
            preferred_element_size: spec.preferred_element_size(),
            items,
            preview: spec.preview(),
            accessories: spec.accessories().iter().map(|a| a.to_owned()).collect(),
            pending_deferred_ids: pending,
            deferred_revision: deferred.map_or(0, |d| d.revision()),
            dismiss_revision: 0,
        }
    }

    /// Attaches the observed row `dismiss_revision` to this snapshot.
    #[inline]
    #[must_use]
    pub const fn with_dismiss_revision(mut self, revision: u32) -> Self {
        self.dismiss_revision = revision;
        self
    }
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
        /// Optional icon tint color as a packed engine `Rgba` word.
        icon_color: Option<u32>,
        /// Icon rendering mode.
        icon_rendering: MenuIconRenderingMode,
        /// Attributes.
        attributes: MenuActionAttributes,
        /// Check state.
        state: MenuItemState,
        /// Whether enclosed in a single-selection group.
        single_selection: bool,
        /// Preferred layout size inherited from enclosing section/menu.
        element_size: MenuElementSize,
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
        /// Optional icon tint color as a packed engine `Rgba` word.
        icon_color: Option<u32>,
        /// Icon rendering mode.
        icon_rendering: MenuIconRenderingMode,
        /// Submenu options.
        options: MenuSubmenuOptions,
        /// Preferred element layout size hint for children.
        preferred_element_size: MenuElementSize,
        /// Nested child items.
        children: &'a [MenuNode],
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
    items: &'a [MenuNode],
    single_selection: bool,
    out: &mut Vec<FlatMenuRow<'a>>,
) {
    flatten_level_sized(items, single_selection, MenuElementSize::Default, out);
}

/// Flattens one menu level's items with an inherited [`MenuElementSize`], expanding
/// `DISPLAY_INLINE` submenus as separated inline sections while preserving each section's
/// `preferred_element_size`.
pub fn flatten_level_sized<'a>(
    items: &'a [MenuNode],
    single_selection: bool,
    inherited_size: MenuElementSize,
    out: &mut Vec<FlatMenuRow<'a>>,
) {
    for item in items {
        match item {
            MenuNode::Action {
                id,
                title,
                subtitle,
                icon,
                icon_color,
                icon_rendering,
                attributes,
                state,
            } => {
                if !attributes.is_hidden() {
                    out.push(FlatMenuRow::Action {
                        id: *id,
                        title,
                        subtitle: subtitle.as_deref(),
                        icon: icon.as_deref(),
                        icon_color: *icon_color,
                        icon_rendering: *icon_rendering,
                        attributes: *attributes,
                        state: *state,
                        single_selection,
                        element_size: inherited_size,
                    });
                }
            }
            MenuNode::Submenu {
                id,
                title,
                subtitle,
                icon,
                icon_color,
                icon_rendering,
                options,
                preferred_element_size,
                children,
            } => {
                if options.is_display_inline() {
                    if !out.is_empty() && !matches!(out.last(), Some(FlatMenuRow::Separator)) {
                        out.push(FlatMenuRow::Separator);
                    }
                    if !title.is_empty() {
                        out.push(FlatMenuRow::Header(title));
                    }
                    let child_size = if *preferred_element_size != MenuElementSize::Default {
                        *preferred_element_size
                    } else {
                        inherited_size
                    };
                    flatten_level_sized(children, options.is_single_selection(), child_size, out);
                    if !out.is_empty() && !matches!(out.last(), Some(FlatMenuRow::Separator)) {
                        out.push(FlatMenuRow::Separator);
                    }
                } else {
                    out.push(FlatMenuRow::SubmenuTrigger {
                        id: *id,
                        title,
                        subtitle: subtitle.as_deref(),
                        icon: icon.as_deref(),
                        icon_color: *icon_color,
                        icon_rendering: *icon_rendering,
                        options: *options,
                        preferred_element_size: *preferred_element_size,
                        children,
                    });
                }
            }
            MenuNode::Separator => {
                if !out.is_empty() && !matches!(out.last(), Some(FlatMenuRow::Separator)) {
                    out.push(FlatMenuRow::Separator);
                }
            }
            MenuNode::Deferred { deferred_id } => {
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
    pub fn active_items<'a>(&self, spec: &'a CachedMenuSpec) -> &'a [MenuNode] {
        active_level_with_size(&spec.items, spec.preferred_element_size, &self.submenu_path).0
    }

    /// Returns flattened rows for the currently active menu panel.
    pub fn active_rows<'a>(&self, spec: &'a CachedMenuSpec) -> Vec<FlatMenuRow<'a>> {
        let (items, size) =
            active_level_with_size(&spec.items, spec.preferred_element_size, &self.submenu_path);
        let mut out = Vec::new();
        flatten_level_sized(items, false, size, &mut out);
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
                if let Some(idx) = self.focused_index {
                    match rows.get(idx) {
                        Some(FlatMenuRow::SubmenuTrigger {
                            id,
                            preferred_element_size,
                            children,
                            ..
                        }) => {
                            let sub_id = *id;
                            let mut child_rows = Vec::new();
                            flatten_level_sized(children, false, *preferred_element_size, &mut child_rows);
                            self.submenu_path.push(sub_id);
                            self.focused_index = child_rows.iter().position(FlatMenuRow::is_focusable);
                            return MenuNavOutcome::Updated;
                        }
                        Some(FlatMenuRow::Action {
                            element_size: sz @ (MenuElementSize::Small | MenuElementSize::Medium),
                            ..
                        }) => {
                            if let Some(next) = ((idx + 1)..rows.len()).find(|&i| {
                                matches!(rows[i], FlatMenuRow::Action { element_size, .. } if element_size == *sz)
                                    && rows[i].is_focusable()
                            }) && rows[idx + 1..=next].iter().all(|r| {
                                matches!(r, FlatMenuRow::Action { element_size, .. } if *element_size == *sz)
                            }) {
                                self.focused_index = Some(next);
                                return MenuNavOutcome::Updated;
                            }
                        }
                        _ => {}
                    }
                }
                MenuNavOutcome::Ignored
            }
            "ArrowLeft" => {
                if let Some(idx) = self.focused_index
                    && let Some(FlatMenuRow::Action {
                        element_size: sz @ (MenuElementSize::Small | MenuElementSize::Medium),
                        ..
                    }) = rows.get(idx)
                    && let Some(prev) = (0..idx).rev().find(|&i| {
                        matches!(rows[i], FlatMenuRow::Action { element_size, .. } if element_size == *sz)
                            && rows[i].is_focusable()
                    })
                    && rows[prev..idx].iter().all(|r| {
                        matches!(r, FlatMenuRow::Action { element_size, .. } if *element_size == *sz)
                    })
                {
                    self.focused_index = Some(prev);
                    return MenuNavOutcome::Updated;
                }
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
