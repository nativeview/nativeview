//! Portable, zero-`unsafe`, zero-linker dev component constructor registry (`origins` feature).
//!
//! Works identically on native targets and `wasm32` without linker sections or `.rlib`
//! dead-stripping:
//! - **Tier 1**: Lazy `AtomicBool` self-registration on first mount inside `#[component_with_origins]`.
//! - **Tier 2**: Explicit feature-gated `register_dev_components()` in `nativeview-primitives`
//!   and `nativeview-ui` (auto-called once by `UiProvider` / `ThemeProvider`).
//! - **Tier 3**: Optional `nativeview_codegen::emit_dev_components_manifest` for app `build.rs`.

use core::fmt;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, LazyLock, PoisonError, RwLock};

use nativeview_reactive::try_use_context;
use nativeview_style::{StyleSpec, TypedStyle, VariantCases};
use nativeview_style_live::{Code, Expr};
use rustc_hash::FxHashMap;

use crate::origins::Place;
use crate::theme::{ThemeScope, with_theme_and_env};
use crate::view::{AnyView, ChildrenFn, View};

/// Static metadata describing one parameter of a dev-registered `#[component]`.
#[derive(Clone, Copy)]
pub struct DevPropSpec {
    /// Parameter identifier in the `#[component]` signature.
    pub name: &'static str,
    /// Human-readable Rust type spelling.
    pub ty: &'static str,
    /// `true` when the prop has a default or is optional (`#[prop(default)]`, `#[prop(optional)]`,
    /// `#[prop(strip_option)]`, or auto-optional `children`).
    pub optional: bool,
    /// `true` when this parameter accepts template `{ children... }`.
    pub is_children: bool,
    /// Returns canonical variant case names for `VariantCases` / `bool` props (empty otherwise).
    pub variant_cases_fn: fn() -> Vec<&'static str>,
}

impl DevPropSpec {
    /// Returns canonical variant case names for this prop, if it is a `VariantCases` enum or `bool`.
    #[inline]
    pub fn variant_cases(&self) -> Vec<&'static str> {
        (self.variant_cases_fn)()
    }
}

impl fmt::Debug for DevPropSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DevPropSpec")
            .field("name", &self.name)
            .field("ty", &self.ty)
            .field("optional", &self.optional)
            .field("is_children", &self.is_children)
            .field("variant_cases", &self.variant_cases())
            .finish()
    }
}

/// Validates literal props and child-slot presence before constructing a dev component.
pub type DevComponentCheckFn =
    fn(props: &[(String, Expr)], has_children: bool) -> Result<(), String>;

/// Constructs a dev component [`AnyView`] from validated literal props and optional live children.
pub type DevComponentBuildFn =
    fn(props: &[(String, Expr)], children: Option<AnyView>) -> Result<AnyView, String>;

/// Registry entry for one concrete `#[component]` constructible from literal props in dev builds.
#[derive(Clone, Copy)]
pub struct DevComponentEntry {
    /// Unqualified component name (e.g. `"Button"`, `"Badge"`, `"Card"`).
    pub name: &'static str,
    /// Defining Rust module path (`module_path!()`).
    pub module_path: &'static str,
    /// Source definition [`Place`] of the `#[component]` function.
    pub defined: Place,
    /// Constructs the component from literal props + optional live children.
    pub build: DevComponentBuildFn,
    /// Validates literal props without mounting or allocating views.
    pub check: DevComponentCheckFn,
    /// Parameter descriptors for DevTools' Insert picker and prop validation.
    pub props: &'static [DevPropSpec],
}

impl fmt::Debug for DevComponentEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DevComponentEntry")
            .field("name", &self.name)
            .field("module_path", &self.module_path)
            .field("defined", &self.defined)
            .field("props", &self.props)
            .finish()
    }
}

static DEV_COMPONENTS: LazyLock<RwLock<FxHashMap<&'static str, Vec<DevComponentEntry>>>> =
    LazyLock::new(|| RwLock::new(FxHashMap::default()));

/// Registers a concrete `#[component]` constructor entry in the global dev registry.
///
/// Idempotent: re-registering the same `(module_path, defined)` replaces the existing entry
/// without creating duplicates.
pub fn register_dev_component(entry: DevComponentEntry) {
    let mut map = DEV_COMPONENTS
        .write()
        .unwrap_or_else(PoisonError::into_inner);
    let bucket = map.entry(entry.name).or_default();
    if let Some(existing) = bucket.iter_mut().find(|e| {
        e.module_path == entry.module_path
            && e.defined.line() == entry.defined.line()
            && e.defined.column() == entry.defined.column()
            && e.defined.file() == entry.defined.file()
    }) {
        *existing = entry;
    } else {
        bucket.push(entry);
    }
}

/// Looks up a registered dev component by unqualified name (`"Badge"`) or module-qualified suffix
/// (`"nativeview_ui::components::inputs::actions::badge::Badge"`, `"my_mod::Card"`).
pub fn lookup_dev_component(name: &str) -> Result<DevComponentEntry, String> {
    let map = DEV_COMPONENTS
        .read()
        .unwrap_or_else(PoisonError::into_inner);
    if let Some((mod_hint, short)) = name.rsplit_once("::") {
        let Some(bucket) = map.get(short) else {
            return Err(format!("unknown dev component `{name}`"));
        };
        let suffix = format!("::{mod_hint}");
        let matches: Vec<DevComponentEntry> = bucket
            .iter()
            .copied()
            .filter(|e| e.module_path == mod_hint || e.module_path.ends_with(&suffix))
            .collect();
        return match matches.as_slice() {
            [only] => Ok(*only),
            [] => Err(format!(
                "unknown dev component `{name}` (registered `{short}` in: {})",
                format_candidates(bucket)
            )),
            _ => Err(format!(
                "ambiguous dev component `{name}` (candidates: {})",
                format_candidates(&matches)
            )),
        };
    }

    let Some(bucket) = map.get(name) else {
        return Err(format!("unknown dev component `{name}`"));
    };
    match bucket.as_slice() {
        [] => Err(format!("unknown dev component `{name}`")),
        [only] => Ok(*only),
        many => {
            // Prefer a unique app-defined component over framework crates, then `nativeview_ui`
            // over `nativeview_primitives`.
            let app_only: Vec<DevComponentEntry> = many
                .iter()
                .copied()
                .filter(|e| !is_framework_module(e.module_path))
                .collect();
            if app_only.len() == 1 {
                return Ok(app_only[0]);
            }
            let ui_only: Vec<DevComponentEntry> = many
                .iter()
                .copied()
                .filter(|e| e.module_path.starts_with("nativeview_ui::"))
                .collect();
            if app_only.is_empty() && ui_only.len() == 1 {
                return Ok(ui_only[0]);
            }
            Err(format!(
                "ambiguous dev component `{name}`; qualify with module path (candidates: {})",
                format_candidates(many)
            ))
        }
    }
}

/// Returns all currently registered dev components sorted deterministically by `(name, module_path)`.
pub fn list_dev_components() -> Vec<DevComponentEntry> {
    let map = DEV_COMPONENTS
        .read()
        .unwrap_or_else(PoisonError::into_inner);
    let mut out: Vec<DevComponentEntry> = map.values().flatten().copied().collect();
    out.sort_by(|a, b| (a.name, a.module_path).cmp(&(b.name, b.module_path)));
    out
}

fn is_framework_module(path: &str) -> bool {
    path == "nativeview_primitives"
        || path.starts_with("nativeview_primitives::")
        || path == "nativeview_ui"
        || path.starts_with("nativeview_ui::")
        || path == "nativeview_view"
        || path.starts_with("nativeview_view::")
}

fn format_candidates(entries: &[DevComponentEntry]) -> String {
    entries
        .iter()
        .map(|e| format!("{}::{}", e.module_path, e.name))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Wraps a constructed dev view into [`AnyView`] without overwriting its recorded source places.
#[doc(hidden)]
#[inline]
pub fn wrap_dev_view<V: View + 'static>(view: V) -> AnyView {
    AnyView::passed_on(view)
}

fn is_style_stmt(expr: &Expr) -> bool {
    match expr {
        Expr::Let(_, _) | Expr::Set(_, _) => true,
        Expr::Block(stmts) => stmts.iter().all(is_style_stmt),
        Expr::If(_, then_br, else_br) => is_style_stmt(then_br) && is_style_stmt(else_br),
        _ => false,
    }
}

fn is_style_mutator(expr: &Expr) -> bool {
    match expr {
        Expr::Set(var, _) => var == nativeview_style_live::STYLE,
        Expr::Block(stmts) => stmts.iter().any(is_style_mutator),
        Expr::If(_, then_br, else_br) => is_style_mutator(then_br) || is_style_mutator(else_br),
        _ => false,
    }
}

fn is_style_program(expr: &Expr) -> bool {
    match expr {
        Expr::Set(var, _) => var == nativeview_style_live::STYLE,
        Expr::Block(stmts) => {
            stmts.is_empty()
                || (stmts.iter().any(is_style_mutator) && stmts.iter().all(is_style_stmt))
        }
        Expr::If(_, then_br, else_br) => is_style_program(then_br) && is_style_program(else_br),
        _ => false,
    }
}

/// Validates that `expr` is either a `TypedStyle` value expression or a structural `style-live`
/// program mutating `STYLE` (rejecting bare strings, ints, bools, and non-style expressions).
pub fn validate_style_expr(expr: &Expr) -> Result<(), String> {
    if expr.value::<TypedStyle>().is_ok() {
        return Ok(());
    }
    if !is_style_program(expr) {
        return Err(format!(
            "expected TypedStyle or style-live program, found {expr:?}"
        ));
    }
    expr.check().map_err(|e| e.to_string())
}

/// Converts a validated `Expr` (either `TypedStyle` value or `class_program`) into a [`StyleSpec`].
pub fn expr_to_style_spec(expr: &Expr) -> Result<StyleSpec, String> {
    if let Ok(ts) = expr.value::<TypedStyle>() {
        return Ok(StyleSpec::Owned(Box::new(ts)));
    }
    validate_style_expr(expr)?;
    let program = expr.clone();
    Ok(StyleSpec::Dynamic(Arc::new(move |theme, env| {
        program
            .apply(TypedStyle::new(), theme, env)
            .unwrap_or_default()
    })))
}

/// Converts a validated `Expr` into a [`TypedStyle`] using the active [`ThemeScope`] when needed.
pub fn expr_to_typed_style(expr: &Expr) -> Result<TypedStyle, String> {
    if let Ok(ts) = expr.value::<TypedStyle>() {
        return Ok(ts);
    }
    validate_style_expr(expr)?;
    let theme_scope = try_use_context::<ThemeScope>();
    with_theme_and_env(theme_scope.as_ref(), |theme, env| {
        expr.apply(TypedStyle::new(), theme, env)
            .map_err(|e| e.to_string())
    })
}

/// Parses a `VariantCases` enum or `bool` from `Expr::Bool` (for `bool`) or `Expr::Str`/`Const`.
pub fn parse_variant_case<T: VariantCases>(expr: &Expr) -> Result<T, String> {
    if T::IS_BOOL {
        return match expr {
            Expr::Bool(b) => {
                let target = if *b { "true" } else { "false" };
                T::ALL
                    .iter()
                    .copied()
                    .find(|c| c.case_name() == target)
                    .ok_or_else(|| format!("invalid bool variant `{b}`"))
            }
            other => Err(format!("expected bool literal, found {other:?}")),
        };
    }
    match expr {
        Expr::Str(s) | Expr::Const(s) => {
            if let Some(found) = T::ALL.iter().copied().find(|c| c.case_name() == s) {
                return Ok(found);
            }
            if let Some((_, suffix)) = s.rsplit_once("::")
                && let Some(found) = T::ALL.iter().copied().find(|c| c.case_name() == suffix)
            {
                return Ok(found);
            }
            let expected = T::ALL
                .iter()
                .map(|c| c.case_name())
                .collect::<Vec<_>>()
                .join(", ");
            Err(format!(
                "unknown variant `{s}` (expected one of: {expected})"
            ))
        }
        other => Err(format!("expected variant literal, found {other:?}")),
    }
}

pub(super) fn unwrap_option_expr(expr: &Expr) -> Result<Option<&Expr>, String> {
    match expr {
        Expr::Const(path) if path == "Option::None" || path == "None" => Ok(None),
        Expr::Call(path, args) if path == "Option::Some" || path == "Some" => {
            if args.len() == 1 {
                Ok(Some(&args[0]))
            } else {
                Err("Option::Some expects exactly 1 argument".to_owned())
            }
        }
        other => Ok(Some(other)),
    }
}

pub(super) fn wrap_children_fn(children: Option<AnyView>) -> ChildrenFn {
    let Some(view) = children else {
        return ChildrenFn::empty();
    };
    let slot = Rc::new(RefCell::new(Some(view)));
    ChildrenFn::new(move || slot.borrow_mut().take().unwrap_or_else(AnyView::empty))
}

pub(super) fn expr_from_code(code: &Code) -> Result<&Expr, String> {
    match code {
        Code::Value(e) | Code::Style(e) => Ok(e),
        Code::Text(_) => Err("interpolated text edit cannot override a component prop".to_owned()),
        Code::Template(_) => Err("template edit cannot override a component prop".to_owned()),
    }
}
