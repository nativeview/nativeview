//! Standalone cross-module shared value-set emitters (`nativeview-media-fit`'s `ImageFit` and
//! `ImageSampling`, etc.) for C/C++, Swift, Java, Dart, and TypeScript.

use askama::Template;
use nativeview_abi::table::ValueSetDesc;

use super::render;
use super::spell::{self, dart, swift};
use super::tables::validate_shared_value_sets;
use crate::error::CodegenError;
use crate::schema::export::GeneratedFile;

#[derive(Template)]
#[template(path = "c/nv/generated/shared_values.h", escape = "none")]
struct CSharedValues<'a> {
    guard: String,
    value_sets: &'a [&'static ValueSetDesc],
}

#[derive(Template)]
#[template(path = "swift/NvSharedValues.swift", escape = "none")]
struct SwiftSharedValues<'a> {
    value_sets: &'a [&'static ValueSetDesc],
}

#[derive(Template)]
#[template(path = "java/NvSharedValues.java", escape = "none")]
struct JavaSharedValues<'a> {
    package: &'a str,
    class: &'a str,
    value_sets: &'a [&'static ValueSetDesc],
}

#[derive(Template)]
#[template(path = "dart/shared_values.dart", escape = "none")]
struct DartSharedValues<'a> {
    value_sets: &'a [&'static ValueSetDesc],
}

#[derive(Template)]
#[template(path = "ts/shared_values.ts", escape = "none")]
struct TsSharedValues<'a> {
    value_sets: &'a [&'static ValueSetDesc],
}

/// Emits a standalone `#ifndef`-guarded C/C++ header (`NV_<MODULE>_VALUES_GENERATED_H`) for a
/// shared-value-set module.
pub fn generate_shared_value_sets_c(
    module: &str,
    sets: &[&'static ValueSetDesc],
    relative_path: String,
) -> Result<GeneratedFile, CodegenError> {
    let valid = validate_shared_value_sets(sets)?;
    let guard = format!("NV_{}_VALUES_GENERATED_H", spell::screaming(module));
    render(&CSharedValues { guard, value_sets: &valid }, relative_path)
}

/// Emits standalone Swift value-set enums (`public enum Nv<Set>`) for a shared-value-set module.
pub fn generate_shared_value_sets_swift(
    sets: &[&'static ValueSetDesc],
    relative_path: String,
) -> Result<GeneratedFile, CodegenError> {
    let valid = validate_shared_value_sets(sets)?;
    render(&SwiftSharedValues { value_sets: &valid }, relative_path)
}

/// Emits a standalone Java value-set class (`<package>.<class>`) for a shared-value-set module.
pub fn generate_shared_value_sets_java(
    package: &str,
    class: &str,
    sets: &[&'static ValueSetDesc],
    relative_path: String,
) -> Result<GeneratedFile, CodegenError> {
    let valid = validate_shared_value_sets(sets)?;
    render(&JavaSharedValues { package, class, value_sets: &valid }, relative_path)
}

/// Emits standalone pure-Dart value-set classes (`abstract final class Nv<Set>`) for a
/// shared-value-set module.
pub fn generate_shared_value_sets_dart(
    sets: &[&'static ValueSetDesc],
    relative_path: String,
) -> Result<GeneratedFile, CodegenError> {
    let valid = validate_shared_value_sets(sets)?;
    render(&DartSharedValues { value_sets: &valid }, relative_path)
}

/// Emits standalone TypeScript frozen value-set objects (`export const Nv<Set>`) for a
/// shared-value-set module.
pub fn generate_shared_value_sets_ts(
    sets: &[&'static ValueSetDesc],
    relative_path: String,
) -> Result<GeneratedFile, CodegenError> {
    let valid = validate_shared_value_sets(sets)?;
    render(&TsSharedValues { value_sets: &valid }, relative_path)
}
