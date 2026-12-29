//! Named value-set extraction, validation, and shared cross-module merging for word tables.

use std::collections::BTreeSet;

use nativeview_abi::table::{FieldDesc, OptEncoding, ValueSetDesc};

use crate::error::CodegenError;

use super::super::spell;
use super::{TableModel, is_ident, table_error};

/// Distinct named value sets (`WordEnum` variants, flag bits, `EventSet` listener bits) the
/// `tables` carry, in first-use order. Sets sharing a name must be identical; names must spell
/// identifiers, every emitted `NV_<SET>_<VALUE>` constant must be unique across all sets and
/// clear of the `NV_TABLE_*` namespace, and every value must fit its field once encoded.
pub fn value_sets(tables: &[TableModel<'_>]) -> Result<Vec<&'static ValueSetDesc>, CodegenError> {
    value_sets_with_core(tables, &[], true)
}

/// Like [`value_sets`], validating `tables` against already-emitted `shared_sets` (core
/// `NvTables` value sets plus any registered cross-module shared value sets, e.g. `nativeview-media-fit`).
pub fn value_sets_with_core(
    tables: &[TableModel<'_>],
    shared_sets: &[&'static ValueSetDesc],
    omit_shared: bool,
) -> Result<Vec<&'static ValueSetDesc>, CodegenError> {
    let mut out: Vec<&'static ValueSetDesc> = Vec::new();
    let mut constants = BTreeSet::new();
    for shared in shared_sets {
        let prefix = spell::screaming(shared.name);
        for &(name, _) in shared.values {
            constants.insert(format!("{prefix}_{}", spell::screaming(name)));
        }
    }
    for t in tables {
        let fields = t
            .desc
            .fields
            .iter()
            .filter_map(|f| f.values.map(|set| (set, Some(f))));
        for (set, field) in t
            .desc
            .events
            .map(|set| (set, None))
            .into_iter()
            .chain(fields)
        {
            let fail =
                |why: String| table_error(t.desc, &format!("value set `{}`: {why}", set.name));
            if let Some(f) = field
                && let Some(&(name, _)) = set.values.iter().find(|&&(_, v)| !fits(f, v))
            {
                return Err(fail(format!("value `{name}` exceeds field `{}`", f.name)));
            }
            if let Some(shared) = shared_sets.iter().find(|s| s.name == set.name) {
                if *shared != set {
                    return Err(fail("defined twice differently".into()));
                }
                if !omit_shared && out.iter().all(|s| s.name != set.name) {
                    out.push(set);
                }
                continue;
            }
            if let Some(seen) = out.iter().find(|s| s.name == set.name) {
                if *seen != set {
                    return Err(fail("defined twice differently".into()));
                }
                continue;
            }
            check_set(set, &mut constants).map_err(fail)?;
            out.push(set);
        }
    }
    Ok(out)
}

/// Validates and deduplicates standalone shared value sets (such as `nativeview-media-fit`'s `ImageFit`
/// and `ImageSampling`), rejecting empty/invalid names, duplicate constant spellings, or
/// conflicting redefinitions.
pub fn validate_shared_value_sets(
    sets: &[&'static ValueSetDesc],
) -> Result<Vec<&'static ValueSetDesc>, CodegenError> {
    let mut out: Vec<&'static ValueSetDesc> = Vec::with_capacity(sets.len());
    let mut constants = BTreeSet::new();
    for &set in sets {
        let fail = |why: String| {
            CodegenError::validation(format!("shared value set `{}`: {why}", set.name))
        };
        if let Some(seen) = out.iter().find(|s| s.name == set.name) {
            if *seen != set {
                return Err(fail("defined twice differently".into()));
            }
            continue;
        }
        check_set(set, &mut constants).map_err(fail)?;
        out.push(set);
    }
    Ok(out)
}

/// Merges core table value sets with registered cross-module shared value sets, allowing exact
/// identical definitions during transitions and rejecting conflicting definitions or C constant
/// collisions.
pub fn merge_shared_value_sets(
    core_sets: &[&'static ValueSetDesc],
    extra_shared: &[&'static ValueSetDesc],
) -> Result<Vec<&'static ValueSetDesc>, CodegenError> {
    let mut merged: Vec<&'static ValueSetDesc> =
        Vec::with_capacity(core_sets.len() + extra_shared.len());
    merged.extend_from_slice(core_sets);
    merged.extend_from_slice(extra_shared);
    validate_shared_value_sets(&merged)
}

/// `v` stored with `f`'s `Option` encoding fits `f.bits` (a wide value word holds any `u32`).
fn fits(f: &FieldDesc, v: u32) -> bool {
    let stored = match f.opt_encoding {
        OptEncoding::PlusOne => u64::from(v) + 1,
        OptEncoding::Bit0Present => (u64::from(v) << 1) | 1,
        OptEncoding::WideBit => return true,
        OptEncoding::Required | OptEncoding::ZeroNiche | OptEncoding::TagXor => u64::from(v),
    };
    f.bits >= 32 || stored >> f.bits == 0
}

fn check_set(set: &ValueSetDesc, constants: &mut BTreeSet<String>) -> Result<(), String> {
    let prefix = spell::screaming(set.name);
    if !is_ident(set.name)
        || set.values.is_empty()
        || prefix == "TABLE"
        || prefix.starts_with("TABLE_")
    {
        return Err("needs an identifier name outside `TABLE*` and at least one value".into());
    }
    let (mut swift, mut dart, mut values) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
    for &(name, value) in set.values {
        let constant = format!("{prefix}_{}", spell::screaming(name));
        if !is_ident(name) || !constants.insert(constant.clone()) {
            return Err(format!("bad or duplicate name `{name}` (NV_{constant})"));
        }
        if !swift.insert(spell::swift::variant(name))
            || !dart.insert(spell::dart::variant(name))
        {
            return Err(format!(
                "name `{name}` collides with another member once escaped"
            ));
        }
        if !values.insert(value) {
            return Err(format!("duplicate value {value} (`{name}`)"));
        }
        if set.flags && !value.is_power_of_two() {
            return Err(format!("flag `{name}` is not a single bit"));
        }
    }
    Ok(())
}
