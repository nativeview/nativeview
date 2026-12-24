//! Accessible `role="menu"` HTML rendering shared between SSR/tests and `wasm32` live popovers.

use nativeview_backend_web::html::{push_text_escaped, write_attr};
use nativeview_context_menu::icons::{CHECK, CHEVRON_BACK, CHEVRON_FORWARD, MIXED};
use nativeview_context_menu::{MenuActionAttributes, MenuElementSize, MenuItemState, submenu_title};

use crate::icons::{render_icon_html, write_glyph};
use crate::menu::{CachedMenuSpec, FlatMenuRow, MenuNavState};

/// Renders accessible `role="menu"` inner HTML for a desktop cascading submenu panel (no Back row).
pub fn render_cascade_panel_html(spec: &CachedMenuSpec, nav: &MenuNavState, out: &mut String) {
    render_rows_html(spec, nav, out);
}

/// Renders accessible `role="menu"` inner HTML for the active panel of `spec` and `nav`.
pub fn render_menu_html(spec: &CachedMenuSpec, nav: &MenuNavState, out: &mut String) {
    if !nav.submenu_path.is_empty() {
        out.push_str("<button type=\"button\" class=\"nv-cm-back\" data-nv-cm-back=\"true\" tabindex=\"-1\">");
        write_glyph("nv-cm-chev", Some(&CHEVRON_BACK), None, out);
        write_label(submenu_title(&spec.items, &nav.submenu_path), None, out);
        out.push_str("</button>");
    } else if !spec.title.is_empty() {
        out.push_str("<div class=\"nv-cm-title\" data-nv-cm-title=\"true\">");
        push_text_escaped(&spec.title, out);
        out.push_str("</div>");
    }
    render_rows_html(spec, nav, out);
}

fn write_label(title: &str, subtitle: Option<&str>, out: &mut String) {
    out.push_str("<span class=\"nv-cm-body\"><span class=\"nv-cm-label\">");
    push_text_escaped(title, out);
    out.push_str("</span>");
    if let Some(sub) = subtitle {
        out.push_str("<span class=\"nv-cm-sub\">");
        push_text_escaped(sub, out);
        out.push_str("</span>");
    }
    out.push_str("</span>");
}

/// Leading cells every full-width row of a panel reserves, so labels line up only as far in as
/// the panel needs.
#[derive(Clone, Copy, Default)]
struct LeadingCells {
    check: bool,
    icon: bool,
}

impl LeadingCells {
    fn of(rows: &[FlatMenuRow<'_>]) -> Self {
        let mut cells = Self::default();
        for row in rows {
            match row {
                FlatMenuRow::Action { icon, state, single_selection, element_size, .. }
                    if !matches!(element_size, MenuElementSize::Small | MenuElementSize::Medium) =>
                {
                    cells.check |= *single_selection || *state != MenuItemState::Off;
                    cells.icon |= icon.is_some();
                }
                FlatMenuRow::SubmenuTrigger { icon, .. } => cells.icon |= icon.is_some(),
                _ => {}
            }
        }
        cells
    }

    fn write(self, state: MenuItemState, icon: Option<&str>, icon_color: Option<u32>, out: &mut String) {
        if self.check {
            let mark = match state {
                MenuItemState::On => Some(&CHECK),
                MenuItemState::Mixed => Some(&MIXED),
                MenuItemState::Off => None,
            };
            write_glyph("nv-cm-check", mark, None, out);
        }
        if self.icon {
            render_icon_html(icon.unwrap_or_default(), icon_color, out);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn write_action_attrs(
    id: u32,
    idx: usize,
    tab: &str,
    attributes: MenuActionAttributes,
    state: MenuItemState,
    single_selection: bool,
    compact: bool,
    icon_only_label: Option<&str>,
    out: &mut String,
) {
    let is_check = single_selection || state != MenuItemState::Off;
    let role = if is_check {
        "menuitemcheckbox"
    } else {
        "menuitem"
    };
    out.push_str(if compact {
        "<button type=\"button\" class=\"nv-cm-item nv-cm-item-compact\""
    } else {
        "<button type=\"button\" class=\"nv-cm-item\""
    });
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
    if let Some(label) = icon_only_label {
        write_attr("aria-label", label, out);
        write_attr("title", label, out);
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
}

/// Returns `true` when `rows[idx]` is a section header immediately preceding a `Small` compact
/// horizontal action strip (suppressed so the action bar sits cleanly below the menu title).
#[inline]
pub(crate) fn is_suppressed_small_header(rows: &[FlatMenuRow<'_>], idx: usize) -> bool {
    matches!(rows.get(idx), Some(FlatMenuRow::Header(_)))
        && matches!(
            rows.get(idx + 1),
            Some(FlatMenuRow::Action {
                element_size: MenuElementSize::Small,
                ..
            })
        )
}

fn render_rows_html(spec: &CachedMenuSpec, nav: &MenuNavState, out: &mut String) {
    let rows = nav.active_rows(spec);
    let cells = LeadingCells::of(&rows);
    let mut idx = 0usize;
    while idx < rows.len() {
        if is_suppressed_small_header(&rows, idx) {
            idx += 1;
            continue;
        }
        if let FlatMenuRow::Action {
            element_size: sz @ (MenuElementSize::Small | MenuElementSize::Medium),
            ..
        } = rows[idx]
        {
            let (cls, size_attr) = match sz {
                MenuElementSize::Small => ("nv-cm-grid nv-cm-grid-small", "small"),
                MenuElementSize::Medium => ("nv-cm-grid nv-cm-grid-medium", "medium"),
                _ => unreachable!(),
            };
            out.push_str("<div class=\"");
            out.push_str(cls);
            out.push_str("\" role=\"group\"");
            write_attr("data-element-size", size_attr, out);
            out.push('>');
            while idx < rows.len() {
                let FlatMenuRow::Action {
                    id,
                    title,
                    icon,
                    icon_color,
                    attributes,
                    state,
                    single_selection,
                    element_size,
                    ..
                } = rows[idx]
                else {
                    break;
                };
                if element_size != sz {
                    break;
                }
                let tab = if nav.focused_index == Some(idx) { "0" } else { "-1" };
                let icon_only = sz == MenuElementSize::Small && icon.is_some();
                write_action_attrs(
                    id, idx, tab, attributes, state, single_selection, true, icon_only.then_some(title), out,
                );
                if let Some(ic) = icon {
                    render_icon_html(ic, icon_color, out);
                }
                if !icon_only {
                    out.push_str("<span class=\"nv-cm-label\">");
                    push_text_escaped(title, out);
                    out.push_str("</span>");
                }
                out.push_str("</button>");
                idx += 1;
            }
            out.push_str("</div>");
            continue;
        }

        let is_focused = nav.focused_index == Some(idx);
        let tab = if is_focused { "0" } else { "-1" };
        match rows[idx] {
            FlatMenuRow::Header(heading) => {
                out.push_str("<div class=\"nv-cm-sec\" role=\"presentation\">");
                push_text_escaped(heading, out);
                out.push_str("</div>");
            }
            FlatMenuRow::Separator => {
                out.push_str("<div class=\"nv-cm-sep\" role=\"separator\"></div>");
            }
            FlatMenuRow::Deferred { deferred_id } => {
                out.push_str("<div class=\"nv-cm-item nv-cm-loading\" role=\"menuitem\" aria-disabled=\"true\" aria-busy=\"true\"");
                write_attr("data-nv-cm-deferred", &deferred_id.to_string(), out);
                out.push_str("><span class=\"nv-cm-spinner\"></span></div>");
            }
            FlatMenuRow::Action {
                id,
                title,
                subtitle,
                icon,
                icon_color,
                attributes,
                state,
                single_selection,
                ..
            } => {
                write_action_attrs(id, idx, tab, attributes, state, single_selection, false, None, out);
                cells.write(state, icon, icon_color, out);
                write_label(title, subtitle, out);
                out.push_str("</button>");
            }
            FlatMenuRow::SubmenuTrigger {
                id,
                title,
                subtitle,
                icon,
                icon_color,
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

                cells.write(MenuItemState::Off, icon, icon_color, out);
                write_label(title, subtitle, out);
                write_glyph("nv-cm-chev", Some(&CHEVRON_FORWARD), None, out);
                out.push_str("</button>");
            }
        }
        idx += 1;
    }
}

#[cfg(test)]
mod tests {
    use nativeview_context_menu::{
        ContextMenu, ContextMenuItem, ContextMenuSpec, ContextMenuValue, MenuAction,
        read_context_menu_spec,
    };
    use nativeview_store::{ChangeSet, NodeId, NodeStore};

    use super::*;

    #[test]
    fn labels_reserve_only_the_leading_cells_their_panel_uses() {
        let spec = |items: Vec<ContextMenuItem>| {
            let mut store = NodeStore::new();
            let mut tx = store.tx();
            let node = tx.create();
            tx.set_children(NodeId::ROOT, &[node]);
            ContextMenuValue { spec: Some(ContextMenuSpec::new(items)), ..Default::default() }.write(&mut tx, node);
            tx.commit_into(&mut ChangeSet::default());
            let row = store.try_row::<ContextMenu>(node).expect("row");
            let cached = CachedMenuSpec::from_views(read_context_menu_spec(&store, row.spec()).expect("spec"), None);
            let mut html = String::new();
            render_menu_html(&cached, &MenuNavState::open(&cached, false), &mut html);
            html
        };
        let plain = spec(vec![MenuAction::new(1, "Reply").into(), MenuAction::new(2, "Copy").into()]);
        assert!(!plain.contains("nv-cm-check") && !plain.contains("nv-cm-icon"));
        let icons = spec(vec![MenuAction::new(1, "Reply").icon("pin").into(), MenuAction::new(2, "Copy").into()]);
        assert_eq!(icons.matches("nv-cm-icon").count(), 2, "a row without an icon keeps its label aligned");
        assert_eq!(icons.matches("<svg").count(), 1);
        let checks = spec(vec![
            MenuAction::new(1, "Mute").state(MenuItemState::On).into(),
            MenuAction::new(2, "Copy").into(),
        ]);
        assert_eq!(checks.matches("nv-cm-check").count(), 2);
    }
}
