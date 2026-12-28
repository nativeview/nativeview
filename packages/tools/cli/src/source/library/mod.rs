//! Three-level library ownership for Studio / DevTools edits targeting `nativeview-ui`:
//! - **Level 1**: App-owned token / theme edits stay in watched app files (no copy).
//! - **Level 2** ([`recipe_copy`]): Class edits inside a `nativeview-ui` `recipe!` copy only the
//!   recipe into `src/ui/recipes/<slot>.rs` using `recipe! { pub struct <R> for ... }`, wire
//!   `RecipeTheme::with_<slot>_recipe(...)` into `UiProvider` / `RecipeThemeProvider` /
//!   `ThemeProvider`, apply the class edit, and record `[ui.copied.*]` in `nativeview.toml` in
//!   one atomic `Project::apply_step`.
//! - **Level 3** ([`component_copy`], [`open_enum`]): Structural/body edits or `AddVariant` on a
//!   library component copy the component via the shared `nv add` pipeline, rewrite app imports,
//!   open closed library enums (e.g. `ButtonVariant`) when adding a variant, record origin
//!   metadata, and apply the edit — all in one atomic `Project::apply_step`.

#[cfg(test)]
mod all_components_variant_tests;
mod component_copy;
mod enum_codegen;
#[cfg(test)]
mod hardening_tests;
mod import_rewrite;
mod open_enum;
mod provider_wire;
mod recipe_copy;
mod root_alias;
#[cfg(test)]
mod round2_tests;
#[cfg(test)]
mod round3_tests;
#[cfg(test)]
mod tests;
mod version_guard;
mod workspace;

use std::ffi::OsStr;
use std::fs;
use std::path::{Component, Path, PathBuf};

use nativeview_cargo::canonicalize_preserving_missing;
use nativeview_edit::{Document, StepId};
use nativeview_engine::devtools::{SourceChange, SourceEdit, SourcePlace, SourceQuestion};
use nativeview_ui::source::{COMPONENT_SOURCES, ComponentSource, RECIPE_SOURCES, RecipeSourceFile};

use self::version_guard::{check_lockfile_ui_version, check_ui_crate_version_match};
pub(crate) use self::workspace::{
    crate_uses_any_symbol, detect_app_root_for, detect_component_app_root,
    detect_provider_app_root, detect_ui_crate_path, diff_project_into_single_step, load_ui_config,
    stage_base_snapshot, stage_file_write, ui_mod_segments,
};

use crate::manifest::NvManifest;

use super::{Sources, component_name_at_call};

/// Result of a Level-2 or Level-3 library ownership edit committed atomically in [`Sources`].
pub(crate) struct LibraryEditResult {
    pub(crate) step_id: StepId,
    pub(crate) paths: Vec<PathBuf>,
    pub(crate) shared: Vec<SourcePlace>,
    pub(crate) label: String,
    pub(crate) customized: Option<String>,
}

/// Single-sourced descriptor matching `packages/framework/ui/src/recipes/theme.rs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RecipeSlotInfo {
    pub(crate) recipe_name: &'static str,
    pub(crate) slot_name: &'static str,
    pub(crate) with_method: &'static str,
    pub(crate) extend_method: &'static str,
}

macro_rules! recipe_slots {
    ($(($recipe:literal, $slot:literal, $with_fn:literal, $extend_fn:literal)),* $(,)?) => {
        pub(crate) const RECIPE_SLOTS: &[RecipeSlotInfo] = &[
            $(
                RecipeSlotInfo {
                    recipe_name: $recipe,
                    slot_name: $slot,
                    with_method: $with_fn,
                    extend_method: $extend_fn,
                },
            )*
        ];
    };
}

recipe_slots! {
    ("ButtonRecipe", "button", "with_button_recipe", "extend_button"),
    ("IconButtonRecipe", "icon_button", "with_icon_button_recipe", "extend_icon_button"),
    ("BadgeRecipe", "badge", "with_badge_recipe", "extend_badge"),
    ("CardRecipe", "card", "with_card_recipe", "extend_card"),
    ("InputRecipe", "input", "with_input_recipe", "extend_input"),
    ("DialogRecipe", "dialog", "with_dialog_recipe", "extend_dialog"),
    ("TabsRecipe", "tabs", "with_tabs_recipe", "extend_tabs"),
    ("SwitchRecipe", "switch", "with_switch_recipe", "extend_switch"),
    ("CheckboxRecipe", "checkbox", "with_checkbox_recipe", "extend_checkbox"),
    ("SliderRecipe", "slider", "with_slider_recipe", "extend_slider"),
    ("RadioGroupRecipe", "radio_group", "with_radio_group_recipe", "extend_radio_group"),
    ("ProgressRecipe", "progress", "with_progress_recipe", "extend_progress"),
    ("GaugeRecipe", "gauge", "with_gauge_recipe", "extend_gauge"),
    ("PinInputRecipe", "pin_input", "with_pin_input_recipe", "extend_pin_input"),
    ("PasswordInputRecipe", "password_input", "with_password_input_recipe", "extend_password_input"),
    ("SkeletonRecipe", "skeleton", "with_skeleton_recipe", "extend_skeleton"),
    ("SpinnerRecipe", "spinner", "with_spinner_recipe", "extend_spinner"),
    ("EmptyStateRecipe", "empty_state", "with_empty_state_recipe", "extend_empty_state"),
    ("AlertDialogRecipe", "alert_dialog", "with_alert_dialog_recipe", "extend_alert_dialog"),
    ("ToggleRecipe", "toggle", "with_toggle_recipe", "extend_toggle"),
    ("HoldToConfirmRecipe", "hold_to_confirm", "with_hold_to_confirm_recipe", "extend_hold_to_confirm"),
    ("AccordionRecipe", "accordion", "with_accordion_recipe", "extend_accordion"),
    ("CollapsibleRecipe", "collapsible", "with_collapsible_recipe", "extend_collapsible"),
    ("TableRecipe", "table", "with_table_recipe", "extend_table"),
    ("DatePickerRecipe", "date_picker", "with_date_picker_recipe", "extend_date_picker"),
    ("SeparatorRecipe", "separator", "with_separator_recipe", "extend_separator"),
    ("NavbarRecipe", "navbar", "with_navbar_recipe", "extend_navbar"),
    ("SidebarRecipe", "sidebar", "with_sidebar_recipe", "extend_sidebar"),
    ("ToolbarRecipe", "toolbar", "with_toolbar_recipe", "extend_toolbar"),
    ("AppShellRecipe", "app_shell", "with_app_shell_recipe", "extend_app_shell"),
    ("BreadcrumbRecipe", "breadcrumb", "with_breadcrumb_recipe", "extend_breadcrumb"),
    ("SkipLinkRecipe", "skip_link", "with_skip_link_recipe", "extend_skip_link"),
    ("SelectRecipe", "select", "with_select_recipe", "extend_select"),
    ("ComboboxRecipe", "combobox", "with_combobox_recipe", "extend_combobox"),
    ("SheetRecipe", "sheet", "with_sheet_recipe", "extend_sheet"),
    ("SheetDockRecipe", "sheet_dock", "with_sheet_dock_recipe", "extend_sheet_dock"),
    ("BottomSheetRecipe", "bottom_sheet", "with_bottom_sheet_recipe", "extend_bottom_sheet"),
    ("PopoverRecipe", "popover", "with_popover_recipe", "extend_popover"),
    ("DropdownMenuRecipe", "dropdown_menu", "with_dropdown_menu_recipe", "extend_dropdown_menu"),
    ("ContextMenuRecipe", "context_menu", "with_context_menu_recipe", "extend_context_menu"),
    ("HoverCardRecipe", "hover_card", "with_hover_card_recipe", "extend_hover_card"),
    ("TooltipRecipe", "tooltip", "with_tooltip_recipe", "extend_tooltip"),
    ("ToastRecipe", "toast", "with_toast_recipe", "extend_toast"),
}

pub(crate) fn find_recipe_slot(recipe_name: &str) -> Option<&'static RecipeSlotInfo> {
    RECIPE_SLOTS.iter().find(|r| r.recipe_name == recipe_name)
}

/// Non-copyable `nativeview-ui` components that are not in `COMPONENT_SOURCES`, paired with their
/// optional `RecipeTheme` recipe name so refusal messages remain actionable.
const NON_COPYABLE_UI_COMPONENTS: &[(&str, Option<&str>)] = &[
    ("IconButton", Some("IconButtonRecipe")),
    ("Combobox", Some("ComboboxRecipe")),
    ("ContextMenu", Some("ContextMenuRecipe")),
    ("BottomSheet", Some("BottomSheetRecipe")),
    ("SheetDock", Some("SheetDockRecipe")),
    ("AppShell", Some("AppShellRecipe")),
    ("Table", Some("TableRecipe")),
    ("DatePicker", Some("DatePickerRecipe")),
    ("DateRangePicker", Some("DatePickerRecipe")),
    ("DataGrid", None),
    ("CommandPalette", None),
    ("TreeView", None),
    ("RotaryDial", None),
    ("FormView", None),
    ("SplitPane", None),
    ("ToastProvider", None),
    ("RangeSlider", Some("SliderRecipe")),
];

pub(crate) fn non_copyable_extra_component(name: &str) -> Option<Option<&'static str>> {
    NON_COPYABLE_UI_COMPONENTS
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, recipe)| *recipe)
}

/// Returns `true` when `path` lies inside a `.nativeview/` metadata/base-snapshot directory.
pub(crate) fn is_nativeview_metadata_path(path: &Path) -> bool {
    path.components()
        .any(|c| matches!(c, Component::Normal(s) if s == OsStr::new(".nativeview")))
}

/// Returns `true` when `path` is an app-editable Rust source file (`.rs`, never inside `.nativeview/`).
pub(crate) fn is_app_rust_file(path: &Path) -> bool {
    path.extension() == Some(OsStr::new("rs")) && !is_nativeview_metadata_path(path)
}

/// Resolved match for a `SourcePlace` inside a non-watched `nativeview-ui` source file.
pub(crate) enum LibraryFileMatch {
    Recipe {
        file: &'static RecipeSourceFile,
        content: String,
        disk_path: Option<PathBuf>,
    },
    Component {
        origin_path: String,
        content: String,
        disk_path: Option<PathBuf>,
    },
}

/// Entrypoint from [`Sources`] for intercepting Level-2 recipe edits, Level-3 library component
/// edits / `AddVariant`, and `AddVariant` on already-copied `for` components.
///
/// Returns `None` when `edit` targets an ordinary app-owned file or component.
pub(crate) fn try_library_edit(
    sources: &mut Sources,
    edit: &SourceEdit,
) -> Option<Result<LibraryEditResult, String>> {
    // 1. Place itself lies inside a non-watched `nativeview-ui` file.
    if let Some(lib_match) = resolve_library_file(sources, &edit.place.file) {
        return Some(match lib_match {
            LibraryFileMatch::Recipe {
                file,
                content,
                disk_path,
            } => {
                if let Err(err) = check_ui_crate_version_match(disk_path.as_deref()) {
                    return Some(Err(err));
                }
                if matches!(
                    edit.change,
                    SourceChange::Classes { .. } | SourceChange::Type { input: None, .. }
                ) {
                    recipe_copy::copy_recipe_and_edit(sources, edit, file, &content)
                } else {
                    Err(format!(
                        "only class edits are supported directly inside library recipe `{}`; copy the component to edit its structure",
                        file.origin_path
                    ))
                }
            }
            LibraryFileMatch::Component {
                origin_path,
                content,
                disk_path,
            } => {
                if let Err(err) = check_ui_crate_version_match(disk_path.as_deref()) {
                    return Some(Err(err));
                }
                component_copy::copy_component_from_place(sources, edit, &origin_path, &content)
            }
        });
    }

    // 2. `AddVariant` whose explicit `edit.component` lies inside non-watched `nativeview-ui`.
    if let SourceChange::AddVariant { name } = &edit.change
        && let Some(comp_place) = &edit.component
        && let Some(LibraryFileMatch::Component {
            origin_path,
            content,
            disk_path,
        }) = resolve_library_file(sources, &comp_place.file)
    {
        if let Err(err) = check_ui_crate_version_match(disk_path.as_deref()) {
            return Some(Err(err));
        }
        return Some(component_copy::copy_component_and_add_variant(
            sources,
            edit,
            comp_place,
            &origin_path,
            &content,
            name,
        ));
    }

    // 3. `AddVariant` targeting a watched app call site of a `nativeview-ui` component (when
    //    `edit.component` is `None`), OR targeting an already-copied app component whose embedded
    //    `recipe!` uses `for <ui_crate>::recipes::<R>`.
    if let SourceChange::AddVariant { name } = &edit.change {
        // 3a. Already-copied app component with `for` recipe?
        if let Some(res) = open_enum::try_open_existing_copied_component(sources, edit, name) {
            return Some(res);
        }
        // 3b. Call site in watched app file referencing a `nativeview-ui` component?
        if edit.component.is_none()
            && let Ok(found) = sources.find(&edit.place)
            && let Some(doc) = sources.project.document(&found.path)
            && let Some(comp_name) = component_name_at_call(doc.text(), found.offset)
        {
            let has_local_def = sources
                .project
                .documents()
                .filter(|(p, _)| is_app_rust_file(p))
                .any(|(_, d)| nativeview_edit::component(d.text(), &comp_name).is_some());
            let app_root_opt = detect_app_root_for(sources, Some(&found.path));
            let uses_from_ui = import_rewrite::file_uses_ui_symbol(doc.text(), &comp_name)
                || app_root_opt.as_deref().is_some_and(|root| {
                    crate_uses_any_symbol(&sources.project, root, &[comp_name.as_str()])
                });
            if !has_local_def && uses_from_ui {
                if let Some(app_root) = app_root_opt
                    && let Err(err) = check_lockfile_ui_version(&app_root)
                {
                    return Some(Err(err));
                }
                return Some(component_copy::copy_component_by_name_and_add_variant(
                    sources,
                    &comp_name,
                    Some((found.path, found.offset)),
                    name,
                ));
            }
        }
    }

    None
}

/// Checks if `file` resolves to a non-watched `nativeview-ui` source file.
pub(crate) fn resolve_library_file(sources: &Sources, file: &str) -> Option<LibraryFileMatch> {
    let norm = file.replace('\\', "/");
    let found_disk = sources
        .roots
        .find(file)
        .map(|p| canonicalize_preserving_missing(&p));
    // If the file is tracked inside the app's watched `Project`, it is editable directly (e.g.
    // monorepo dogfooding or an already-copied local file), never a read-only dependency.
    if let Some(ref p) = found_disk
        && sources.project.contains(p)
    {
        return None;
    }

    let check_path = found_disk
        .as_ref()
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|| norm.clone());

    let looks_like_ui_crate = check_path.contains("/nativeview-ui")
        || check_path.contains("/packages/framework/ui/")
        || check_path.starts_with("packages/framework/ui/");
    if !looks_like_ui_crate {
        return None;
    }

    for rf in RECIPE_SOURCES {
        let suffix = format!("/src/{}", rf.origin_path);
        if check_path.ends_with(&suffix) {
            let content = found_disk
                .as_ref()
                .and_then(|p| fs::read_to_string(p).ok())
                .unwrap_or_else(|| rf.content.to_owned());
            return Some(LibraryFileMatch::Recipe {
                file: rf,
                content,
                disk_path: found_disk,
            });
        }
    }

    if let Some((_, rel)) = check_path.rsplit_once("/src/components/") {
        let origin_path = format!("components/{rel}");
        let content = found_disk
            .as_ref()
            .and_then(|p| fs::read_to_string(p).ok())
            .or_else(|| {
                COMPONENT_SOURCES.iter().find_map(|c| {
                    c.files
                        .iter()
                        .find(|f| f.origin_path == origin_path)
                        .map(|f| f.content.to_owned())
                })
            })?;
        return Some(LibraryFileMatch::Component {
            origin_path,
            content,
            disk_path: found_disk,
        });
    }

    None
}

/// Returns `"Customized · <crate> v<version>"` when the inspected component or recipe place in
/// `asked` matches a file recorded under `[ui.copied.*]` in the app's `nativeview.toml`.
pub(crate) fn customized_label_for(sources: &Sources, asked: &[SourceQuestion]) -> Option<String> {
    let candidate_places: Vec<&SourcePlace> = asked
        .iter()
        .rev()
        .filter_map(|q| q.component.as_ref())
        .chain(asked.iter().rev().map(|q| &q.place))
        .collect();

    for place in candidate_places {
        let Ok(path) = sources.file_of(place) else {
            continue;
        };
        let Some(app_root) = detect_app_root_for(sources, Some(&path)) else {
            continue;
        };
        let Ok(manifest) = NvManifest::load_for_dir(&app_root) else {
            continue;
        };
        let Some(copied) = manifest.ui.map(|u| u.copied) else {
            continue;
        };
        if copied.is_empty() {
            continue;
        }
        let canon_root = canonicalize_preserving_missing(&app_root);
        let Ok(rel) = path.strip_prefix(&canon_root) else {
            continue;
        };
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        for origin in copied.values() {
            if origin.files.iter().any(|f| f == &rel_str) {
                return Some(format!(
                    "Customized \u{00b7} {} v{}",
                    origin.crate_name, origin.version
                ));
            }
        }
    }
    None
}

/// Locates the offset of `place` in an unwatched library file `content` and checks `place.code`.
pub(crate) fn resolve_library_offset(place: &SourcePlace, content: &str) -> Result<usize, String> {
    let doc = Document::new(content);
    let (line, col) = match place.now.filter(|_| place.line == 0) {
        Some((l, c)) => (l, c),
        None => (place.line, place.col),
    };
    let offset = doc
        .offset(line, col)
        .ok_or_else(|| format!("there is no {place} in library source"))?;
    if place.code.is_some() && place.code != super::text::code_at(&doc, offset) {
        return Err(format!("the code of {place} changed in the meantime"));
    }
    Ok(offset)
}

/// Looks up a [`ComponentSource`] by any of its exported component function names (e.g. `"Button"`,
/// `"CardHeader"`, `"TabsRoot"`).
pub(crate) fn find_component_source_by_fn_name(fn_name: &str) -> Option<&'static ComponentSource> {
    for comp in COMPONENT_SOURCES {
        let (_, exports) = crate::add::rewrite::local_component_exports(comp.name);
        if exports.contains(&fn_name) {
            return Some(comp);
        }
    }
    None
}
