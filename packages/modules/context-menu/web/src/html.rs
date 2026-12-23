//! Accessible `role="menu"` HTML rendering shared between SSR/tests and `wasm32` live popovers.

use nativeview_backend_web::html::{push_text_escaped, write_attr};
use nativeview_context_menu::{MenuActionAttributes, MenuElementSize, MenuItemState};

use crate::icons::render_icon_html;
use crate::menu::{CachedMenuSpec, FlatMenuRow, MenuNavState};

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

#[allow(clippy::too_many_arguments)]
fn write_action_attrs(
    id: u32,
    idx: usize,
    tab: &str,
    attributes: MenuActionAttributes,
    state: MenuItemState,
    single_selection: bool,
    compact: bool,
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

fn render_rows_html(spec: &CachedMenuSpec, nav: &MenuNavState, out: &mut String) {
    let rows = nav.active_rows(spec);
    let mut idx = 0usize;
    while idx < rows.len() {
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
                    icon_rendering,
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
                write_action_attrs(id, idx, tab, attributes, state, single_selection, true, out);
                if state != MenuItemState::Off {
                    out.push_str("<span class=\"nv-cm-check-badge\" aria-hidden=\"true\">");
                    out.push(if state == MenuItemState::On { '\u{2713}' } else { '\u{2212}' });
                    out.push_str("</span>");
                }
                if let Some(ic) = icon {
                    render_icon_html(ic, icon_color, icon_rendering, out);
                }
                out.push_str("<span class=\"nv-cm-label\">");
                push_text_escaped(title, out);
                out.push_str("</span></button>");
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
                out.push_str("<div class=\"nv-cm-item nv-cm-loading\" role=\"menuitem\" aria-disabled=\"true\"");
                write_attr("data-nv-cm-deferred", &deferred_id.to_string(), out);
                out.push_str(">Loading\u{2026}</div>");
            }
            FlatMenuRow::Action {
                id,
                title,
                subtitle,
                icon,
                icon_color,
                icon_rendering,
                attributes,
                state,
                single_selection,
                ..
            } => {
                write_action_attrs(id, idx, tab, attributes, state, single_selection, false, out);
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
                    render_icon_html(ic, icon_color, icon_rendering, out);
                }
                out.push_str("</button>");
            }
            FlatMenuRow::SubmenuTrigger {
                id,
                title,
                subtitle,
                icon,
                icon_color,
                icon_rendering,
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
                    render_icon_html(ic, icon_color, icon_rendering, out);
                }
                out.push_str("<span class=\"nv-cm-chev\" aria-hidden=\"true\">\u{25B8}</span></button>");
            }
        }
        idx += 1;
    }
}
