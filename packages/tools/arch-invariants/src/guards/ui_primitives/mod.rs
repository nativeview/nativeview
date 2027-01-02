//! `[INV:ui-composes-primitives]`: a styled component of `packages/framework/ui` that is a kind of
//! a headless `nativeview_primitives::<widget>` composes that widget instead of reimplementing its
//! ARIA, focus and state logic, and `packages/framework/docs/src/primitives/` holds no shadow
//! primitives.
//!
//! - **Widgets** are the modules below `primitives/src/widgets/` whose namespace exports a
//!   component; a directory of nothing but modules is a grouping (`forms/`, `overlays/`, a group
//!   added tomorrow) and is descended into.
//! - **Matching** is by the head noun of every exported `pub fn` component and of the file (or
//!   component directory) name: `BottomSheet` is a `sheet`, `DropZone` a `dropzone`, plus
//!   [`ALIASES`].
//! - **Composing** is a use, in production code, of an item of `nativeview_primitives::<widget>`
//!   itself: an unused import, a re-export, `#[cfg(test)]` code or another primitive's helper is
//!   not. Composing a UI component of the same widget that composes it counts too (`BottomSheet`
//!   renders `Sheet`), and a `Native*` component may instead emit the `LeafNode` of the widget's OS
//!   control module.
//!
//! Existing bypasses are the shrink-only [`UI_BYPASSES_PRIMITIVES_ALLOWLIST`] and
//! [`DOCS_SHADOW_PRIMITIVES_ALLOWLIST`].

pub mod baseline;
mod uses;

use std::collections::{BTreeMap, BTreeSet};

use crate::placement::identifier_words;
use crate::ratchet::Baseline;
use crate::source::parallel;
use crate::{RepoIndex, Violation};

pub use baseline::{DOCS_SHADOW_PRIMITIVES_ALLOWLIST, UI_BYPASSES_PRIMITIVES_ALLOWLIST, UI_PRIMITIVES_BASELINE_FILE};
use uses::RustUses;

const INVARIANT: &str = "[INV:ui-composes-primitives]";
const UI_TABLE: Baseline =
    Baseline { file: UI_PRIMITIVES_BASELINE_FILE, constant: "UI_BYPASSES_PRIMITIVES_ALLOWLIST", invariant: INVARIANT };
const DOCS_TABLE: Baseline =
    Baseline { file: UI_PRIMITIVES_BASELINE_FILE, constant: "DOCS_SHADOW_PRIMITIVES_ALLOWLIST", invariant: INVARIANT };

pub const PRIMITIVES_SRC_DIR: &str = "packages/framework/primitives/src";
pub const UI_COMPONENTS_DIR: &str = "packages/framework/ui/src/components";
pub const DOCS_PRIMITIVES_DIR: &str = "packages/framework/docs/src/primitives";

const PRIMITIVES_CRATE: &str = "nativeview_primitives";

/// UI names of a widget that do not end in the widget's own name.
const ALIASES: &[(&str, &str)] = &[("disclosure", "accordion"), ("dropdown", "menu"), ("radio", "radio_group")];

/// Widgets whose OS control module has another name.
const NATIVE_MODULES: &[(&str, &str)] = &[("switch", "toggle")];

/// `(path, source)` of one file.
pub type SourceFile = (String, String);

fn parse_all(files: &[SourceFile]) -> BTreeMap<&str, RustUses<'_>> {
    parallel::flat_map(files, |(rel, text), _| vec![(rel.as_str(), RustUses::parse(rel, text))]).into_iter().collect()
}

/// The headless widgets of `nativeview-primitives`.
#[derive(Debug, Default)]
pub struct Widgets {
    names: BTreeSet<String>,
    groups: BTreeSet<String>,
    /// Items the crate root re-exports from a widget (`nativeview_primitives::use_rotary_dial`).
    root_items: BTreeMap<String, String>,
}

impl Widgets {
    /// From the production files below [`PRIMITIVES_SRC_DIR`].
    pub fn collect(files: &[SourceFile]) -> Self {
        let parsed: BTreeMap<&str, RustUses<'_>> = parse_all(files)
            .into_iter()
            .filter_map(|(rel, uses)| Some((rel.strip_prefix(PRIMITIVES_SRC_DIR)?.strip_prefix('/')?, uses)))
            .collect();
        let mut widgets = Self::default();
        widgets.descend("widgets/", &parsed);
        if let Some(root) = parsed.get("lib.rs") {
            for import in root.imports.iter().filter(|i| i.is_pub && i.path.contains(&"widgets")) {
                let path = import.path.iter().skip_while(|s| **s != "widgets").copied();
                let full: Vec<&str> = std::iter::once(PRIMITIVES_CRATE).chain(path).collect();
                if let Some(widget) = widgets.widget_of(&full).map(str::to_string) {
                    widgets.root_items.insert(import.binding.to_string(), widget);
                }
            }
        }
        widgets
    }

    fn descend(&mut self, dir: &str, parsed: &BTreeMap<&str, RustUses<'_>>) {
        let below = || parsed.iter().filter_map(|(rel, uses)| Some((rel.strip_prefix(dir)?, uses)));
        let modules: BTreeSet<&str> = below().map(|(rest, _)| rest.split(['/', '.']).next().unwrap_or(rest)).collect();
        for module in modules.into_iter().filter(|m| *m != "mod") {
            let subdir = format!("{module}/");
            let own = below().filter(|(rest, _)| rest.strip_suffix(".rs") == Some(module) || rest.strip_prefix(&subdir) == Some("mod.rs"));
            let components: BTreeSet<&str> = below()
                .filter(|(rest, _)| rest.strip_suffix(".rs") == Some(module) || rest.starts_with(&subdir))
                .flat_map(|(_, uses)| uses.components.iter().copied())
                .collect();
            let exports_component = own.into_iter().any(|(_, uses)| {
                !uses.components.is_empty() || uses.imports.iter().any(|i| i.is_pub && components.contains(i.path.last().unwrap_or(&"")))
            });
            if exports_component {
                self.names.insert(module.to_string());
            } else if !components.is_empty() {
                self.groups.insert(module.to_string());
                self.descend(&format!("{dir}{subdir}"), parsed);
            }
        }
    }

    pub fn names(&self) -> &BTreeSet<String> {
        &self.names
    }

    /// The widget an item path (`nativeview_primitives::dialog::Root`) belongs to; `None` for the
    /// bare module and for any other path.
    fn widget_of(&self, path: &[&str]) -> Option<&str> {
        let mut rest = path.strip_prefix(&[PRIMITIVES_CRATE][..])?;
        if let Some(below) = rest.strip_prefix(&["widgets"][..]) {
            rest = below;
            while let Some((first, below)) = rest.split_first()
                && self.groups.contains(*first)
            {
                rest = below;
            }
        }
        let (first, items) = rest.split_first()?;
        match self.names.get(*first) {
            Some(widget) => (!items.is_empty()).then_some(widget),
            None => self.root_items.get(*first).map(String::as_str),
        }
    }

    /// The widget `name` (`BottomSheet`, `range_slider`) is a kind of: the longest widget name or
    /// alias its words end in, whatever the word breaks (`DropZone` is a `dropzone`).
    pub fn matching(&self, name: &str) -> Option<&str> {
        let words = identifier_words(name);
        (0..words.len()).find_map(|at| {
            let head = words[at..].concat();
            let widget = ALIASES.iter().find(|(alias, _)| *alias == head).map(|(_, widget)| *widget);
            self.names.iter().map(String::as_str).find(|n| Some(*n) == widget || n.replace('_', "") == head)
        })
    }
}

/// One UI file that is a kind of `widget`.
struct Unit<'a> {
    rel: &'a str,
    widget: &'a str,
    /// Its components of this widget.
    components: Vec<&'a str>,
    /// Its own code, plus the rest of its directory when that is the component's.
    scope: Vec<&'a RustUses<'a>>,
}

impl Unit<'_> {
    fn uses(&self, mut accept: impl FnMut(&[&str]) -> bool) -> bool {
        self.scope.iter().flat_map(|uses| &uses.paths).any(|path| accept(path))
    }

    /// Every component is a `Native*` one and the code emits the OS control module's leaf, itself or with the shared
    /// `parts::build_native_toggle_leaf`.
    fn is_native_leaf(&self) -> bool {
        let module = NATIVE_MODULES.iter().find(|(widget, _)| *widget == self.widget).map_or(self.widget, |(_, module)| module);
        let module_crate = format!("nativeview_{module}");
        !self.components.is_empty()
            && self.components.iter().all(|c| c.starts_with("Native"))
            && self.uses(|path| path.len() > 1 && path[0] == module_crate)
            && self.uses(|path| path.contains(&"LeafNode") || path.contains(&"build_native_toggle_leaf"))
    }

    /// Renders one of `composing`'s components, imported from this crate.
    fn renders_any(&self, composing: &BTreeSet<(&str, &str)>) -> bool {
        self.uses(|path| {
            matches!(path[0], "crate" | "super" | "self")
                && path.iter().any(|segment| composing.contains(&(self.widget, *segment)) && !self.components.contains(segment))
        })
    }
}

/// The directory holding `rel`, with a trailing `/`, and its file stem; a `mod.rs` is its directory.
fn module_name(rel: &str) -> (&str, &str) {
    let (dir, file) = rel.rsplit_once('/').unwrap_or(("", rel));
    match file.strip_suffix(".rs").unwrap_or(file) {
        "mod" => (dir, dir.rsplit('/').next().unwrap_or(dir)),
        stem => ("", stem),
    }
}

fn units<'a>(widgets: &'a Widgets, parsed: &'a BTreeMap<&'a str, RustUses<'a>>) -> Vec<Unit<'a>> {
    let mut units = Vec::new();
    for (&rel, uses) in parsed {
        let (dir, stem) = module_name(rel);
        let by_name = widgets.matching(stem);
        let mut matched: BTreeMap<&str, Vec<&str>> = by_name.map(|widget| (widget, Vec::new())).into_iter().collect();
        for &component in &uses.components {
            if let Some(widget) = widgets.matching(component) {
                matched.entry(widget).or_default().push(component);
            }
        }
        for (widget, components) in matched {
            let scope = if !dir.is_empty() && by_name == Some(widget) {
                let subtree = format!("{dir}/");
                parsed.iter().filter(|(rel, _)| rel.starts_with(&subtree)).map(|(_, uses)| uses).collect()
            } else {
                vec![uses]
            };
            units.push(Unit { rel, widget, components, scope });
        }
    }
    units
}

/// Findings of the guard and what it looked at.
#[derive(Debug, Default)]
pub struct UiPrimitivesReport {
    /// Headless widgets found.
    pub widgets: usize,
    /// UI files matched to a widget.
    pub matched: usize,
    pub violations: Vec<Violation>,
}

/// The check over production files of `nativeview-primitives` and the UI components, the paths of
/// the docs primitives, and both allowlists.
pub fn check_ui_composes_primitives_in(
    primitive_files: &[SourceFile],
    ui_files: &[SourceFile],
    docs_files: &[String],
    ui_allowlist: &[(&str, &str)],
    docs_allowlist: &[&str],
) -> UiPrimitivesReport {
    let widgets = Widgets::collect(primitive_files);
    let parsed = parse_all(ui_files);
    let units = units(&widgets, &parsed);
    let matched = units.len();

    // Rendering a composing component composes: repeat until nothing new does, so two bypasses
    // rendering each other never vouch for one another.
    let (mut composing, mut bypassing): (Vec<Unit<'_>>, Vec<Unit<'_>>) =
        units.into_iter().partition(|unit| unit.uses(|path| widgets.widget_of(path) == Some(unit.widget)));
    let mut rendered: BTreeSet<(&str, &str)> = BTreeSet::new();
    loop {
        rendered.extend(composing.drain(..).flat_map(|unit| unit.components.into_iter().map(move |c| (unit.widget, c))));
        (composing, bypassing) = bypassing.into_iter().partition(|unit| unit.renders_any(&rendered));
        if composing.is_empty() {
            break;
        }
    }
    bypassing.retain(|unit| !unit.is_native_leaf());

    let live: BTreeSet<(&str, &str)> = bypassing.iter().map(|unit| (unit.rel, unit.widget)).collect();
    let mut violations = UI_TABLE.check(ui_allowlist, |row| live.contains(row));
    violations.extend(live.iter().filter(|row| !ui_allowlist.contains(row)).map(|(rel, widget)| {
        Violation::new(
            *rel,
            0,
            format!("({rel:?}, {widget:?}),"),
            format!("hand-rolls the headless `{widget}` widget: compose `{PRIMITIVES_CRATE}::{widget}` instead of its ARIA and state logic ({INVARIANT})"),
        )
    }));

    let docs: BTreeSet<&str> = docs_files.iter().map(String::as_str).collect();
    violations.extend(DOCS_TABLE.check(docs_allowlist, |row| docs.contains(row)));
    violations.extend(docs.iter().filter(|rel| !docs_allowlist.contains(rel)).map(|rel| {
        Violation::new(*rel, 0, *rel, format!("shadow primitive: compose `nativeview-primitives` / `nativeview-ui` instead ({INVARIANT})"))
    }));
    UiPrimitivesReport { widgets: widgets.names.len(), matched, violations }
}

/// Live `[INV:ui-composes-primitives]` guard over `idx`.
pub fn check_ui_composes_primitives(idx: &RepoIndex) -> UiPrimitivesReport {
    let read = |dir: &str| -> Vec<SourceFile> {
        idx.rs_files_under(dir)
            .into_iter()
            .filter(|rel| idx.is_production_source(rel))
            .filter_map(|rel| idx.read_text(&rel).map(|text| (rel, text)))
            .collect()
    };
    check_ui_composes_primitives_in(
        &read(PRIMITIVES_SRC_DIR),
        &read(UI_COMPONENTS_DIR),
        &idx.rs_files_under(DOCS_PRIMITIVES_DIR),
        UI_BYPASSES_PRIMITIVES_ALLOWLIST,
        DOCS_SHADOW_PRIMITIVES_ALLOWLIST,
    )
}
