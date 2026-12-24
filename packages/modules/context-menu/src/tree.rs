//! Owned, deferred-resolved menu tree ([`MenuNode`]) and its flattened panel rows
//! ([`MenuRowKind`]), shared by every drawn context-menu leaf (Skia, TUI, web DOM).

use crate::{
    CONTEXT_MENU_MAX_DEPTH, ContextMenuDeferredView, ContextMenuElementRef, ContextMenuItemsView,
    MenuActionAttributes, MenuElementSize, MenuIconRenderingMode, MenuItemState,
    MenuSubmenuOptions,
};

/// One owned menu element, with resolved `ContextMenuDeferred` items spliced in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuNode {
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
        /// Optional icon tint color as a packed engine `Rgba` word.
        icon_color: Option<u32>,
        /// Icon rendering mode.
        icon_rendering: MenuIconRenderingMode,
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
        /// Optional icon tint color as a packed engine `Rgba` word.
        icon_color: Option<u32>,
        /// Icon rendering mode.
        icon_rendering: MenuIconRenderingMode,
        /// Submenu option flags.
        options: MenuSubmenuOptions,
        /// Preferred element layout size hint for children.
        preferred_element_size: MenuElementSize,
        /// Child elements.
        children: Vec<MenuNode>,
    },
    /// Visual separator.
    Separator,
    /// Unresolved deferred placeholder.
    Deferred {
        /// Deferred identifier.
        deferred_id: u32,
    },
}

/// Owned [`MenuNode`] tree of `view` (hidden actions dropped), splicing each `deferred` resolution
/// in place of its placeholder. Unresolved deferred IDs are appended to `pending` once.
pub fn build_menu_nodes(
    view: ContextMenuItemsView<'_>,
    deferred: Option<ContextMenuDeferredView<'_>>,
    pending: &mut Vec<u32>,
) -> Vec<MenuNode> {
    let mut visited = Vec::new();
    build_level(view, deferred, pending, &mut visited, 0)
}

fn build_level(
    view: ContextMenuItemsView<'_>,
    deferred: Option<ContextMenuDeferredView<'_>>,
    pending: &mut Vec<u32>,
    visited: &mut Vec<u32>,
    depth: usize,
) -> Vec<MenuNode> {
    if depth > CONTEXT_MENU_MAX_DEPTH {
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
                icon_color,
                icon_rendering,
                attributes,
                state,
            } => {
                if !attributes.is_hidden() {
                    out.push(MenuNode::Action {
                        id,
                        title: title.to_owned(),
                        subtitle: subtitle.map(str::to_owned),
                        icon: icon.map(str::to_owned),
                        icon_color,
                        icon_rendering,
                        attributes,
                        state,
                    });
                }
            }
            ContextMenuElementRef::Submenu {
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
                let children = build_level(children, deferred, pending, visited, depth + 1);
                out.push(MenuNode::Submenu {
                    id,
                    title: title.to_owned(),
                    subtitle: subtitle.map(str::to_owned),
                    icon: icon.map(str::to_owned),
                    icon_color,
                    icon_rendering,
                    options,
                    preferred_element_size,
                    children,
                });
            }
            ContextMenuElementRef::Separator => out.push(MenuNode::Separator),
            ContextMenuElementRef::Deferred { deferred_id } => {
                if visited.contains(&deferred_id) {
                    continue;
                }
                if let Some(resolved) = deferred.and_then(|d| d.find(deferred_id)) {
                    visited.push(deferred_id);
                    let spliced = build_level(resolved, deferred, pending, visited, depth + 1);
                    visited.pop();
                    out.extend(spliced);
                } else {
                    if !pending.contains(&deferred_id) {
                        pending.push(deferred_id);
                    }
                    out.push(MenuNode::Deferred { deferred_id });
                }
            }
        }
    }
    out
}

/// Children and `preferred_element_size` of submenu `target_id` in `items`, searching through
/// inline sections.
pub fn find_submenu_children_with_size(
    items: &[MenuNode],
    target_id: u32,
) -> Option<(&[MenuNode], MenuElementSize)> {
    items.iter().find_map(|item| match item {
        MenuNode::Submenu {
            id,
            options,
            preferred_element_size,
            children,
            ..
        } => {
            if *id == target_id {
                Some((children.as_slice(), *preferred_element_size))
            } else if options.is_display_inline() {
                find_submenu_children_with_size(children, target_id)
            } else {
                None
            }
        }
        _ => None,
    })
}

/// Children of submenu `target_id` in `items`, searching through inline sections.
pub fn find_submenu_children(items: &[MenuNode], target_id: u32) -> Option<&[MenuNode]> {
    find_submenu_children_with_size(items, target_id).map(|(children, _)| children)
}

/// The level and effective [`MenuElementSize`] reached by following submenu IDs `path` from
/// `root` (stops at the first miss).
pub fn active_level_with_size<'a>(
    root: &'a [MenuNode],
    root_size: MenuElementSize,
    path: &[u32],
) -> (&'a [MenuNode], MenuElementSize) {
    let mut cur = root;
    let mut size = root_size;
    for &sub_id in path {
        match find_submenu_children_with_size(cur, sub_id) {
            Some((next, next_size)) => {
                cur = next;
                size = next_size;
            }
            None => break,
        }
    }
    (cur, size)
}

/// Title of the submenu that `path` leads to (empty for the root level).
#[must_use]
pub fn submenu_title<'a>(root: &'a [MenuNode], path: &[u32]) -> &'a str {
    fn find(items: &[MenuNode], wanted: u32) -> Option<&str> {
        items.iter().find_map(|item| match item {
            MenuNode::Submenu { id, title, .. } if *id == wanted => Some(title.as_str()),
            MenuNode::Submenu { options, children, .. } if options.is_display_inline() => {
                find(children, wanted)
            }
            _ => None,
        })
    }
    path.split_last()
        .and_then(|(last, parents)| find(active_level(root, parents), *last))
        .unwrap_or_default()
}

/// The level reached by following submenu IDs `path` from `root` (stops at the first miss).
pub fn active_level<'a>(root: &'a [MenuNode], path: &[u32]) -> &'a [MenuNode] {
    active_level_with_size(root, MenuElementSize::Default, path).0
}

/// One owned row of an open menu panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuRowKind {
    /// Non-interactive title / inline section header.
    Header(String),
    /// Returns from a nested submenu to its parent menu.
    Back {
        /// Title of the open submenu.
        title: String,
    },
    /// Separator line.
    Separator,
    /// Action leaf.
    Action {
        /// Action ID.
        id: u32,
        /// Title.
        title: String,
        /// Optional subtitle.
        subtitle: Option<String>,
        /// Optional icon name.
        icon: Option<String>,
        /// Optional icon tint color as a packed engine `Rgba` word.
        icon_color: Option<u32>,
        /// Icon rendering mode.
        icon_rendering: MenuIconRenderingMode,
        /// Attributes.
        attributes: MenuActionAttributes,
        /// Check state.
        state: MenuItemState,
        /// Preferred layout size inherited from enclosing section/menu.
        element_size: MenuElementSize,
    },
    /// Nested submenu trigger.
    Submenu {
        /// Submenu ID.
        id: u32,
        /// Submenu title.
        title: String,
        /// Optional icon name.
        icon: Option<String>,
        /// Optional icon tint color as a packed engine `Rgba` word.
        icon_color: Option<u32>,
        /// Icon rendering mode.
        icon_rendering: MenuIconRenderingMode,
        /// Destructive submenu flag.
        destructive: bool,
        /// Preferred element layout size for this submenu's children.
        preferred_element_size: MenuElementSize,
    },
    /// Pending deferred loading row.
    Deferred {
        /// Deferred ID.
        deferred_id: u32,
    },
}

impl MenuRowKind {
    /// Returns `true` when this row can be focused or activated.
    #[inline]
    pub const fn is_interactive(&self) -> bool {
        match self {
            Self::Action { attributes, .. } => !attributes.is_disabled(),
            Self::Submenu { .. } | Self::Back { .. } => true,
            Self::Header(_) | Self::Separator | Self::Deferred { .. } => false,
        }
    }

    /// Returns `true` for a cell of an icon bar (`Small`) or grid (`Medium`), which shares its line
    /// with its neighbours.
    #[inline]
    pub const fn is_compact(&self) -> bool {
        matches!(
            self,
            Self::Action { element_size: MenuElementSize::Small | MenuElementSize::Medium, .. }
        )
    }

    /// The row's label, if it has one.
    #[inline]
    pub fn title(&self) -> Option<&str> {
        match self {
            Self::Header(title)
            | Self::Back { title }
            | Self::Action { title, .. }
            | Self::Submenu { title, .. } => {
                Some(title)
            }
            Self::Separator | Self::Deferred { .. } => None,
        }
    }
}

/// Appends the rows of one menu level to `out`, expanding `DISPLAY_INLINE` submenus as
/// separator-delimited sections (never two separators in a row, none trailing).
pub fn flatten_menu_level(items: &[MenuNode], out: &mut Vec<MenuRowKind>) {
    flatten_menu_level_sized(items, MenuElementSize::Default, out);
}

/// Appends the rows of one menu level to `out` with an inherited [`MenuElementSize`], expanding
/// `DISPLAY_INLINE` submenus as separator-delimited sections while preserving each section's
/// `preferred_element_size`.
pub fn flatten_menu_level_sized(
    items: &[MenuNode],
    inherited_size: MenuElementSize,
    out: &mut Vec<MenuRowKind>,
) {
    fn push_separator(out: &mut Vec<MenuRowKind>) {
        if !out.is_empty() && !matches!(out.last(), Some(MenuRowKind::Separator)) {
            out.push(MenuRowKind::Separator);
        }
    }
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
                    out.push(MenuRowKind::Action {
                        id: *id,
                        title: title.clone(),
                        subtitle: subtitle.clone(),
                        icon: icon.clone(),
                        icon_color: *icon_color,
                        icon_rendering: *icon_rendering,
                        attributes: *attributes,
                        state: *state,
                        element_size: inherited_size,
                    });
                }
            }
            MenuNode::Submenu {
                id,
                title,
                icon,
                icon_color,
                icon_rendering,
                options,
                preferred_element_size,
                children,
                ..
            } => {
                if options.is_display_inline() {
                    push_separator(out);
                    if !title.is_empty() {
                        out.push(MenuRowKind::Header(title.clone()));
                    }
                    let child_size = if *preferred_element_size != MenuElementSize::Default {
                        *preferred_element_size
                    } else {
                        inherited_size
                    };
                    flatten_menu_level_sized(children, child_size, out);
                    push_separator(out);
                } else {
                    out.push(MenuRowKind::Submenu {
                        id: *id,
                        title: title.clone(),
                        icon: icon.clone(),
                        icon_color: *icon_color,
                        icon_rendering: *icon_rendering,
                        destructive: options.is_destructive(),
                        preferred_element_size: *preferred_element_size,
                    });
                }
            }
            MenuNode::Separator => push_separator(out),
            MenuNode::Deferred { deferred_id } => {
                out.push(MenuRowKind::Deferred { deferred_id: *deferred_id });
            }
        }
    }
    while matches!(out.last(), Some(MenuRowKind::Separator)) {
        out.pop();
    }
}
