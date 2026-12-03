//! Shared helpers for exporting `#[nve_hybrid_view]` specs across all 6 target frameworks.

use crate::error::CodegenError;
use crate::naming::{kotlin_ident, strip_on_prefix, to_camel_case, to_pascal_case};

/// Kotlin-safe `package` header name with every dotted segment escaped via `kotlin_ident`.
pub(crate) fn android_package_kotlin(file: &HybridFileSpec) -> String {
    file.android_package()
        .split('.')
        .map(kotlin_ident)
        .collect::<Vec<_>>()
        .join(".")
}
use crate::schema::hybrid::{HybridFileSpec, HybridType, HybridViewSpec};

/// Validates a spec file for single-view export.
pub(crate) fn validate_export_view(
    file: &HybridFileSpec,
    view: &HybridViewSpec,
) -> Result<(), CodegenError> {
    file.validate()?;
    if view.name.trim().is_empty() {
        return Err(CodegenError::validation("HybridViewSpec.name must not be empty"));
    }
    Ok(())
}

/// Idiomatic camelCase callback name for a view event (`on_count_change` / `count_change` ->
/// `onCountChange`, `select` -> `onSelect`).
pub(crate) fn event_handler_name(raw: &str) -> String {
    let stripped = strip_on_prefix(raw);
    if stripped.is_empty() {
        return to_camel_case(raw);
    }
    format!("on{}", to_pascal_case(&stripped))
}

/// PascalCase stem of an event name without a leading `on` (`on_count_change` -> `CountChange`).
pub(crate) fn event_stem_pascal(raw: &str) -> String {
    let stripped = strip_on_prefix(raw);
    if stripped.is_empty() {
        to_pascal_case(raw)
    } else {
        to_pascal_case(&stripped)
    }
}

/// Deduplicated wire names an event dispatcher matches against `nve.custom` event names:
/// the declared spec name, the `on`-stripped form, and the camelCase handler name.
pub(crate) fn event_wire_aliases(raw: &str) -> Vec<String> {
    let mut out = Vec::with_capacity(3);
    let mut push = |candidate: String| {
        if !candidate.is_empty() && !out.contains(&candidate) {
            out.push(candidate);
        }
    };
    push(raw.to_owned());
    push(strip_on_prefix(raw));
    push(event_handler_name(raw));
    out
}

/// Resolves the integer discriminant of `EnumName::Variant` in `file`.
pub(crate) fn resolve_enum_discriminant(
    file: &HybridFileSpec,
    enum_name: &str,
    variant: &str,
) -> Option<i64> {
    file.find_enum(enum_name)?
        .variants
        .iter()
        .find(|v| v.name == variant)
        .map(|v| v.value)
}

/// Recursively tests whether `pred` holds for `ty` or any nested container/option type.
pub(crate) fn type_matches(ty: &HybridType, pred: fn(&HybridType) -> bool) -> bool {
    if pred(ty) {
        return true;
    }
    match ty {
        HybridType::Optional(inner)
        | HybridType::Vec(inner)
        | HybridType::FixedArray { elem: inner, .. } => type_matches(inner, pred),
        HybridType::Result { ok, .. } => type_matches(ok, pred),
        _ => false,
    }
}

/// Tests whether `pred` matches any prop, event param, method param, or transitive struct field
/// of `view`.
pub(crate) fn view_type_matches(
    file: &HybridFileSpec,
    view: &HybridViewSpec,
    pred: fn(&HybridType) -> bool,
) -> bool {
    let (_enums, structs) = view.referenced_types(file);
    view.props.iter().any(|p| type_matches(&p.ty, pred))
        || view
            .events
            .iter()
            .any(|e| e.params.iter().any(|p| type_matches(&p.ty, pred)))
        || view
            .methods
            .iter()
            .any(|m| m.params.iter().any(|p| type_matches(&p.ty, pred)))
        || structs
            .iter()
            .any(|s| s.fields.iter().any(|f| type_matches(&f.ty, pred)))
}
