//! Which constants in the code are references to table slots and static data.
//!
//! The linker marks them (`reloc.CODE`) by byte offset, and `wasm-bindgen` re-encodes the code, so
//! afterwards the marks point nowhere. Without them a size of `1672` looks like table slot `1672`,
//! and one such number in Primary drags the function behind that slot, with everything it calls,
//! out of its lazy chunk. [`attach_code_refs`] saves the marks in a form that survives: by the
//! position of a constant among the constants of its function, and by a hash of those constants
//! for the function itself, since `wasm-bindgen` keeps both.

use std::borrow::Cow;
use std::collections::HashMap;

use nativeview_abi::codec::read_le_u64;
use nativeview_hash::xxh64;
use wasm_encoder::{CustomSection, Encode, Section};
use wasmparser::{FunctionBody, Operator};

use super::SplitError;
use super::ops::{operator_memarg, read_leb_u64};
use super::parse::ParsedModule;
use super::reloc_parse::{
    R_WASM_MEMORY_ADDR_LEB, R_WASM_MEMORY_ADDR_SLEB, R_WASM_TABLE_INDEX_SLEB, is_memory_addr_reloc,
    parse_reloc_section,
};

/// Custom section written by [`attach_code_refs`] and consumed by the splitter.
pub(crate) const CODE_REFS_SECTION: &str = "nv.code_refs";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum CodeRef {
    /// The constant at this position is a table slot.
    Slot { constant: u32 },
    /// The constant at this position is an address in the static data symbol `sym`.
    Data { constant: u32, sym: u32 },
}

/// The marked constants of every linked function, by [`fingerprint`]. Functions with the same
/// constants share one entry holding the marks of all of them.
pub(crate) type CodeRefs = HashMap<u64, Vec<CodeRef>>;

/// Every `i32.const` value and memory-0 access offset of `body` in code order, with the byte
/// position of its operator in the module.
pub(crate) fn constants(body: &FunctionBody<'_>) -> Result<Vec<(u32, usize)>, SplitError> {
    let parse = |e: wasmparser::BinaryReaderError| SplitError::Parse(e.to_string());
    let mut out = Vec::new();
    for item in body.get_operators_reader().map_err(parse)?.into_iter_with_offsets() {
        let (op, at) = item.map_err(parse)?;
        if let Operator::I32Const { value } = op {
            out.push((value as u32, at));
        } else if let Some(memarg) = operator_memarg(&op)
            && memarg.memory == 0
            && let Ok(offset) = u32::try_from(memarg.offset)
        {
            out.push((offset, at));
        }
    }
    Ok(out)
}

pub(crate) fn fingerprint(constants: &[(u32, usize)]) -> u64 {
    let bytes: Vec<u8> = constants.iter().flat_map(|(value, _)| value.to_le_bytes()).collect();
    xxh64(&bytes, 0)
}

/// Appends the marks of `linked` (the linker's output) to `bound` (the same module after
/// `wasm-bindgen`). `bound` comes back unchanged when `linked` carries no usable `reloc.CODE`.
pub fn attach_code_refs(linked: &[u8], mut bound: Vec<u8>) -> Result<Vec<u8>, SplitError> {
    let module = ParsedModule::parse(linked)?;
    if let Some(refs) = collect(&module)? {
        let payload = encode(&refs);
        let section = CustomSection { name: Cow::Borrowed(CODE_REFS_SECTION), data: Cow::Borrowed(&payload) };
        bound.push(section.id());
        section.encode(&mut bound);
    }
    Ok(bound)
}

fn collect(module: &ParsedModule<'_>) -> Result<Option<CodeRefs>, SplitError> {
    let (Some(code), Some(relocs)) =
        (module.code_section_range.as_ref(), module.reloc_code_section.and_then(parse_reloc_section))
    else {
        return Ok(None);
    };
    let bodies: Vec<_> = module.code_bodies.iter().map(FunctionBody::range).collect();
    let mut constants_of = Vec::with_capacity(bodies.len());
    for body in &module.code_bodies {
        constants_of.push(constants(body)?);
    }
    let mut refs_of: Vec<Vec<CodeRef>> = vec![Vec::new(); bodies.len()];
    for entry in &relocs {
        let is_slot = entry.rtype == R_WASM_TABLE_INDEX_SLEB;
        if !is_slot && !is_memory_addr_reloc(entry.rtype) {
            continue;
        }
        if !is_slot && !matches!(entry.rtype, R_WASM_MEMORY_ADDR_LEB | R_WASM_MEMORY_ADDR_SLEB) {
            return Ok(None);
        }
        // The mark sits on the operand; its operator is the last one that starts before it.
        let at = code.start + entry.offset;
        let Some(func) = bodies.partition_point(|b| b.start <= at).checked_sub(1).filter(|&f| at < bodies[f].end)
        else {
            return Ok(None);
        };
        let Some(constant) = constants_of[func].partition_point(|&(_, op)| op < at).checked_sub(1) else {
            return Ok(None);
        };
        let constant = constant as u32;
        refs_of[func].push(if is_slot {
            CodeRef::Slot { constant }
        } else {
            CodeRef::Data { constant, sym: entry.sym_idx }
        });
    }
    let mut refs = CodeRefs::with_capacity(bodies.len());
    for (constants, marks) in constants_of.iter().zip(refs_of) {
        let entry = refs.entry(fingerprint(constants)).or_default();
        for mark in marks {
            if !entry.contains(&mark) {
                entry.push(mark);
            }
        }
    }
    Ok(Some(refs))
}

fn encode(refs: &CodeRefs) -> Vec<u8> {
    let mut entries: Vec<_> = refs.iter().collect();
    entries.sort_unstable_by_key(|(hash, _)| **hash);
    let mut out = Vec::new();
    for (hash, marks) in entries {
        out.extend_from_slice(&hash.to_le_bytes());
        (marks.len() as u32).encode(&mut out);
        for mark in marks {
            // `0` is a slot, `n` the data symbol `n - 1`.
            let (constant, kind) = match *mark {
                CodeRef::Slot { constant } => (constant, 0),
                CodeRef::Data { constant, sym } => (constant, sym + 1),
            };
            constant.encode(&mut out);
            kind.encode(&mut out);
        }
    }
    out
}

pub(crate) fn decode(bytes: &[u8]) -> Option<CodeRefs> {
    let mut refs = CodeRefs::new();
    let mut pos = 0;
    let leb = |pos: &mut usize| -> Option<u32> {
        let (value, next) = read_leb_u64(bytes, *pos)?;
        *pos = next;
        u32::try_from(value).ok()
    };
    while pos < bytes.len() {
        let hash = read_le_u64(bytes, pos)?;
        pos += 8;
        let count = leb(&mut pos)?;
        let mut marks = Vec::new();
        for _ in 0..count {
            let constant = leb(&mut pos)?;
            marks.push(match leb(&mut pos)?.checked_sub(1) {
                None => CodeRef::Slot { constant },
                Some(sym) => CodeRef::Data { constant, sym },
            });
        }
        refs.insert(hash, marks);
    }
    Some(refs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_survive_encoding() {
        let refs = CodeRefs::from([
            (7, vec![CodeRef::Slot { constant: 3 }, CodeRef::Data { constant: 200, sym: 0 }]),
            (u64::MAX, Vec::new()),
            (0, vec![CodeRef::Data { constant: 0, sym: 70_000 }]),
        ]);
        assert_eq!(decode(&encode(&refs)), Some(refs));
    }

    #[test]
    fn a_damaged_section_is_no_section() {
        let bytes = encode(&CodeRefs::from([(7, vec![CodeRef::Slot { constant: 3 }])]));
        for len in 1..bytes.len() {
            assert_eq!(decode(&bytes[..len]), None, "cut at {len}");
        }
    }
}
