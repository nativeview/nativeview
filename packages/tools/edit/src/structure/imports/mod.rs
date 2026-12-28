//! Component signature lookup, prop/children validation, qualified tag resolution, and ambiguous
//! project component disambiguation for `Insert`, `Wrap`, and `Move`.

mod uses;

use std::path::{Path, PathBuf};

use nativeview_view_syntax::{Lex, LexTables, ViewNode};

use crate::change::Change;
use crate::edit::EditError;
use crate::project::Project;
use crate::signature::{Param, component, params};

use super::format::validate_props_syntax;

pub(crate) use uses::{
    enclosing_inline_mod, plan_missing_prelude_imports, scope_already_imports, scope_declares_item,
};

/// Sorted table of `nativeview_ui` / `nativeview::prelude` components that can be auto-imported
/// when inserted or used as a wrapper.
pub(super) const KNOWN_UI_COMPONENTS: &[&str] = &[
    "Accordion",
    "Alert",
    "AlertDialog",
    "Avatar",
    "Badge",
    "BottomSheet",
    "Breadcrumb",
    "Button",
    "Calendar",
    "Card",
    "CardContent",
    "CardDescription",
    "CardFooter",
    "CardHeader",
    "CardTitle",
    "Checkbox",
    "Col",
    "Collapsible",
    "Combobox",
    "CommandPalette",
    "ContextMenu",
    "DataGrid",
    "DatePicker",
    "Dialog",
    "Disclosure",
    "Divider",
    "Drawer",
    "DropdownMenu",
    "EmptyState",
    "Form",
    "FormField",
    "FormSubmitButton",
    "Gauge",
    "HoldToConfirm",
    "HoverCard",
    "HoverCardGroup",
    "Icon",
    "IconButton",
    "Image",
    "Input",
    "Label",
    "Link",
    "LinkifiedText",
    "Menu",
    "Modal",
    "Navbar",
    "NumberInput",
    "Pagination",
    "PasswordInput",
    "PinInput",
    "Popover",
    "Progress",
    "RadioGroup",
    "RangeSlider",
    "RoundedScreen",
    "Row",
    "ScrollArea",
    "SegmentedControl",
    "Select",
    "Separator",
    "Sheet",
    "SheetDock",
    "Sidebar",
    "SidebarBody",
    "SidebarContent",
    "SidebarFooter",
    "SidebarGroup",
    "SidebarGroupLabel",
    "SidebarHeader",
    "SidebarItem",
    "SidebarLayout",
    "SidebarSearchTrigger",
    "SidebarSubgroup",
    "SidebarTrigger",
    "Skeleton",
    "SkipLink",
    "Slider",
    "Spinner",
    "SplitPane",
    "Stack",
    "Stepper",
    "Switch",
    "TabList",
    "TabPanel",
    "TabTrigger",
    "Table",
    "Tabs",
    "TabsRoot",
    "Tag",
    "TextArea",
    "Textarea",
    "ThemeProvider",
    "TimePicker",
    "Toast",
    "ToastViewport",
    "Toggle",
    "ToggleGroup",
    "ToggleGroupItem",
    "Toolbar",
    "ToolbarGroup",
    "Tooltip",
    "TreeView",
    "UiProvider",
];

#[derive(Debug, Clone)]
pub(crate) struct ComponentInfo {
    pub(crate) params: Vec<Param>,
    #[allow(dead_code)]
    pub(crate) def_path: Option<PathBuf>,
}

/// Looks up a component's `#[component]` signature in `src` or across `project`, supporting
/// qualified tags (`ui::Badge`) and refusing ambiguous unqualified project components unless
/// disambiguated by an import in the current scope.
pub(crate) fn lookup_component_info(
    src: &str,
    project: Option<&Project>,
    current_path: Option<&Path>,
    tag: &str,
) -> Result<Option<ComponentInfo>, EditError> {
    let trimmed = tag.trim();
    let raw_segs: Vec<&str> = trimmed
        .strip_prefix("::")
        .unwrap_or(trimmed)
        .split("::")
        .filter(|s| !s.is_empty())
        .collect();
    let Some(&leaf) = raw_segs.last() else {
        return Ok(None);
    };
    let qualifier = &raw_segs[..raw_segs.len() - 1];
    if qualifier.is_empty() && matches!(leaf, "Node" | "LeafNode" | "Text") {
        return Ok(None);
    }

    // Same-file definition wins for unqualified or `self::Leaf` tags.
    if (qualifier.is_empty() || qualifier == ["self"])
        && let Some(off) = component(src, leaf)
        && let Some(ps) = params(src, off)
    {
        return Ok(Some(ComponentInfo {
            params: ps,
            def_path: current_path.map(Path::to_path_buf),
        }));
    }
    if qualifier == ["self"] {
        return Ok(None);
    }

    let Some(proj) = project else {
        return Ok(None);
    };

    let clean_qual: Vec<&str> = qualifier
        .iter()
        .copied()
        .skip_while(|s| matches!(*s, "crate" | "super" | "self"))
        .collect();

    let mut matches: Vec<(PathBuf, Vec<String>, Vec<Param>)> = Vec::new();
    for (path, doc) in proj.documents() {
        if current_path.is_some_and(|p| p == path.as_path()) {
            continue;
        }
        let Some(off) = component(doc.text(), leaf) else {
            continue;
        };
        let Some(ps) = params(doc.text(), off) else {
            continue;
        };
        let segs = crate::variant::mod_paths::file_module_segments(path);
        if !clean_qual.is_empty()
            && (segs.len() < clean_qual.len()
                || !segs[segs.len() - clean_qual.len()..]
                    .iter()
                    .map(String::as_str)
                    .eq(clean_qual.iter().copied()))
        {
            continue;
        }
        matches.push((path.clone(), segs, ps));
    }

    match matches.len() {
        0 => Ok(None),
        1 => {
            let (path, _, ps) = matches.remove(0);
            Ok(Some(ComponentInfo {
                params: ps,
                def_path: Some(path),
            }))
        }
        _ => {
            if clean_qual.is_empty()
                && let Ok(tables) = LexTables::tokenize(src)
            {
                let lex = tables.lex(src);
                if let Some(imported_mod) = uses::imported_prefix_for(&lex, 0, lex.len(), leaf) {
                    let clean_imp: Vec<&str> = imported_mod
                        .iter()
                        .map(String::as_str)
                        .skip_while(|s| matches!(*s, "crate" | "super" | "self"))
                        .collect();
                    let disambig: Vec<_> = matches
                        .iter()
                        .filter(|(_, segs, _)| {
                            segs.iter()
                                .map(String::as_str)
                                .eq(clean_imp.iter().copied())
                        })
                        .collect();
                    if disambig.len() == 1 {
                        return Ok(Some(ComponentInfo {
                            params: disambig[0].2.clone(),
                            def_path: Some(disambig[0].0.clone()),
                        }));
                    }
                }
            }
            let mods: Vec<String> = matches
                .iter()
                .map(|(_, segs, _)| {
                    if segs.is_empty() {
                        "crate".to_owned()
                    } else {
                        format!("crate::{}", segs.join("::"))
                    }
                })
                .collect();
            Err(EditError::Structure(format!(
                "ambiguous component `{leaf}` defined in multiple modules: {} (use a qualified path)",
                mods.join(", ")
            )))
        }
    }
}

/// Validates props against syntax and (when the component's `#[component]` signature is known)
/// against declared parameter names, required parameters, and optional `children` requirement.
pub(crate) fn validate_element_props(
    src: &str,
    project: Option<&Project>,
    current_path: Option<&Path>,
    tag: &str,
    props: &[(String, String)],
    require_children: bool,
) -> Result<(), EditError> {
    validate_props_syntax(props)?;
    let Some(info) = lookup_component_info(src, project, current_path, tag)? else {
        return Ok(());
    };
    let leaf = tag.trim().rsplit("::").next().unwrap_or(tag);
    if require_children && !info.params.iter().any(|p| p.name == "children") {
        return Err(EditError::Structure(format!(
            "component `{leaf}` does not accept `children`"
        )));
    }
    for (k, _) in props {
        if !info.params.iter().any(|p| p.name == *k) {
            return Err(EditError::Structure(format!(
                "unknown prop `{k}` for component `{leaf}`"
            )));
        }
    }
    for p in &info.params {
        if !p.optional && p.name != "children" && !props.iter().any(|(k, _)| k == &p.name) {
            return Err(EditError::Structure(format!(
                "missing required prop `{}` for component `{leaf}`",
                p.name
            )));
        }
    }
    Ok(())
}

/// Checks whether `target` can accept children (`Inside*` placement).
pub(crate) fn validate_can_insert_inside(
    src: &str,
    project: Option<&Project>,
    current_path: Option<&Path>,
    target: &ViewNode,
) -> Result<(), EditError> {
    match target {
        ViewNode::TextLit(_) => Err(EditError::Structure(
            "cannot insert inside a text literal".into(),
        )),
        ViewNode::Expr(_) => Err(EditError::Structure(
            "cannot insert inside a braced expression".into(),
        )),
        ViewNode::If(_) => Err(EditError::Structure(
            "cannot insert directly inside `if`; target a branch child instead".into(),
        )),
        ViewNode::Match(_) => Err(EditError::Structure(
            "cannot insert directly inside `match`; target an arm child instead".into(),
        )),
        ViewNode::For(_) => Ok(()),
        ViewNode::Element(el) => {
            if el.is_primitive() && matches!(el.tag_name(), "Text" | "LeafNode") {
                return Err(EditError::Structure(format!(
                    "cannot insert inside leaf `{}`",
                    el.tag_name()
                )));
            }
            if !el.is_primitive() {
                let full_tag = el.path_segments.join("::");
                if let Some(info) = lookup_component_info(src, project, current_path, &full_tag)?
                    && !info.params.iter().any(|p| p.name == "children")
                {
                    return Err(EditError::Structure(format!(
                        "component `{}` does not accept `children`",
                        el.tag_name()
                    )));
                }
            }
            Ok(())
        }
    }
}

/// Plans a [`Change`] adding a missing `use` import for an unqualified known project or
/// `nativeview_ui` component `tag`, returning `None` if already in scope or unknown.
pub(crate) fn plan_missing_component_import(
    lex: &Lex<'_>,
    project: Option<&Project>,
    current_path: Option<&Path>,
    tag: &str,
    target_offset: usize,
) -> Option<Change> {
    let trimmed = tag.trim();
    if trimmed.contains("::") || matches!(trimmed, "Node" | "LeafNode" | "Text") {
        return None;
    }
    let inline_mod = enclosing_inline_mod(lex, target_offset);
    let (scope_start, scope_end) = inline_mod.map_or((0, lex.len()), |(o, c)| (o + 1, c));
    if scope_declares_item(lex, scope_start, scope_end, trimmed, true)
        || scope_already_imports(lex, scope_start, scope_end, trimmed)
    {
        return None;
    }

    let module_prefix = resolve_component_import_prefix(lex.src, project, current_path, trimmed)?;
    uses::plan_use_insertion(lex, inline_mod, &module_prefix, &[trimmed])
}

fn resolve_component_import_prefix(
    src: &str,
    project: Option<&Project>,
    current_path: Option<&Path>,
    name: &str,
) -> Option<String> {
    if let Some(proj) = project {
        let mut found: Vec<String> = Vec::new();
        for (path, doc) in proj.documents() {
            if current_path.is_some_and(|p| p == path.as_path()) {
                continue;
            }
            if component(doc.text(), name).is_some() {
                let segs = crate::variant::mod_paths::file_module_segments(path);
                let pref = if segs.is_empty() {
                    "crate".to_owned()
                } else {
                    format!("crate::{}", segs.join("::"))
                };
                if !found.contains(&pref) {
                    found.push(pref);
                }
            }
        }
        if found.len() == 1 {
            return Some(found.remove(0));
        }
        if found.len() > 1 {
            return None;
        }
    }
    if KNOWN_UI_COMPONENTS.binary_search(&name).is_ok() {
        if src.contains("use nativeview_ui::prelude::") {
            return Some("nativeview_ui::prelude".to_owned());
        }
        if src.contains("use nativeview_ui::") {
            return Some("nativeview_ui".to_owned());
        }
        if src.contains("nativeview::prelude") || src.contains("nativeview::") {
            return Some("nativeview::prelude".to_owned());
        }
        return Some("nativeview_ui".to_owned());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::KNOWN_UI_COMPONENTS;

    #[test]
    fn known_ui_components_is_strictly_sorted() {
        for pair in KNOWN_UI_COMPONENTS.windows(2) {
            assert!(
                pair[0] < pair[1],
                "KNOWN_UI_COMPONENTS must stay strictly sorted for binary_search: {:?} >= {:?}",
                pair[0],
                pair[1]
            );
        }
    }
}
