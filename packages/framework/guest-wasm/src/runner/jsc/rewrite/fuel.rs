#![forbid(unsafe_code)]
//! Zero-index-shift WebAssembly fuel-metering code instrumentation and LEB128 helpers.

use wasmparser::{FunctionBody, Operator};

use crate::error::GuestLoadError;

use super::compile_err;

pub(super) const EXPORT_SET_FUEL: &str = "__nv_set_fuel";
pub(super) const EXPORT_GET_FUEL: &str = "__nv_get_fuel";

pub(super) struct ParsedFunction {
    pub(super) body_start: usize,
    pub(super) body_end: usize,
    pub(super) fuel_points: Vec<(usize, u64)>,
}

/// Computes `(byte_offset, op_cost)` splice points at function entry and immediately after
/// every `Operator::Loop` header, attributing each basic block's operator count without
/// over-charging instructions after a loop's closing `end`.
pub(super) fn collect_fuel_points(
    body: &FunctionBody<'_>,
) -> Result<Vec<(usize, u64)>, GuestLoadError> {
    let mut ops = body.get_operators_reader().map_err(compile_err)?;
    let entry_pos = ops.original_position();
    let mut points: Vec<(usize, u64)> = Vec::new();
    let mut cur_pos = entry_pos;
    let mut cur_depth: usize = 0;
    let mut cur_cost: u64 = 0;
    let mut depth: usize = 0;

    while !ops.eof() {
        let op = ops.read().map_err(compile_err)?;
        let after_pos = ops.original_position();
        if depth >= cur_depth {
            cur_cost = cur_cost.saturating_add(1);
        }
        match op {
            Operator::Loop { .. } => {
                points.push((cur_pos, cur_cost.max(1)));
                depth += 1;
                cur_pos = after_pos;
                cur_depth = depth;
                cur_cost = 0;
            }
            Operator::Block { .. }
            | Operator::If { .. }
            | Operator::Try { .. }
            | Operator::TryTable { .. } => {
                depth += 1;
            }
            Operator::End => {
                depth = depth.saturating_sub(1);
            }
            _ => {}
        }
    }
    points.push((cur_pos, cur_cost.max(1)));
    Ok(points)
}

/// Rebuilds the WASM Code section with fuel checks spliced into every existing function body
/// and the two helper bodies (`__nv_set_fuel`, `__nv_get_fuel`) appended at the end.
pub(super) fn build_instrumented_code_section(
    wasm_bytes: &[u8],
    functions: &[ParsedFunction],
    fuel_global_idx: u32,
) -> Vec<u8> {
    let mut section = Vec::new();
    leb_u32((functions.len() + 2) as u32, &mut section);

    let mut body_buf = Vec::new();
    for func in functions {
        body_buf.clear();
        let mut cursor = func.body_start;
        for &(ins_pos, cost) in &func.fuel_points {
            body_buf.extend_from_slice(&wasm_bytes[cursor..ins_pos]);
            emit_fuel_check(fuel_global_idx, cost, &mut body_buf);
            cursor = ins_pos;
        }
        body_buf.extend_from_slice(&wasm_bytes[cursor..func.body_end]);
        leb_u32(body_buf.len() as u32, &mut section);
        section.extend_from_slice(&body_buf);
    }

    // Helper 1: `__nv_set_fuel(v: i64)` -> local.get 0; global.set $fuel; end
    body_buf.clear();
    body_buf.extend_from_slice(&[0x00, 0x20, 0x00, 0x24]);
    leb_u32(fuel_global_idx, &mut body_buf);
    body_buf.push(0x0B);
    leb_u32(body_buf.len() as u32, &mut section);
    section.extend_from_slice(&body_buf);

    // Helper 2: `__nv_get_fuel() -> i64` -> global.get $fuel; end
    body_buf.clear();
    body_buf.extend_from_slice(&[0x00, 0x23]);
    leb_u32(fuel_global_idx, &mut body_buf);
    body_buf.push(0x0B);
    leb_u32(body_buf.len() as u32, &mut section);
    section.extend_from_slice(&body_buf);

    section
}

fn emit_fuel_check(fuel_global_idx: u32, cost: u64, out: &mut Vec<u8>) {
    // global.get $fuel; i64.const <cost>; i64.lt_u; if (empty)
    //   i64.const 0; global.set $fuel; unreachable
    // end
    // global.get $fuel; i64.const <cost>; i64.sub; global.set $fuel
    out.push(0x23);
    leb_u32(fuel_global_idx, out);
    out.push(0x42);
    leb_i64(cost as i64, out);
    out.extend_from_slice(&[0x54, 0x04, 0x40, 0x42, 0x00, 0x24]);
    leb_u32(fuel_global_idx, out);
    out.extend_from_slice(&[0x00, 0x0B, 0x23]);
    leb_u32(fuel_global_idx, out);
    out.push(0x42);
    leb_i64(cost as i64, out);
    out.extend_from_slice(&[0x7D, 0x24]);
    leb_u32(fuel_global_idx, out);
}

pub(super) fn encode_fuel_global(initial_fuel: u64, out: &mut Vec<u8>) {
    out.extend_from_slice(&[0x7E, 0x01, 0x42]);
    leb_i64(initial_fuel as i64, out);
    out.push(0x0B);
}

pub(super) fn encode_fuel_exports(set_fuel_fn_idx: u32, get_fuel_fn_idx: u32, out: &mut Vec<u8>) {
    push_name(EXPORT_SET_FUEL, out);
    out.push(0x00);
    leb_u32(set_fuel_fn_idx, out);
    push_name(EXPORT_GET_FUEL, out);
    out.push(0x00);
    leb_u32(get_fuel_fn_idx, out);
}

pub(super) fn append_vec_section(
    raw_body: &[u8],
    extra_count: u32,
    append: impl FnOnce(&mut Vec<u8>),
) -> Result<Vec<u8>, GuestLoadError> {
    let (old_count, hdr_len) = read_leb_u32(raw_body)?;
    let new_count = old_count
        .checked_add(extra_count)
        .ok_or_else(|| GuestLoadError::Compile("section entry count overflow".into()))?;
    let mut out = Vec::with_capacity(raw_body.len() + 32);
    leb_u32(new_count, &mut out);
    out.extend_from_slice(&raw_body[hdr_len..]);
    append(&mut out);
    Ok(out)
}

fn read_leb_u32(bytes: &[u8]) -> Result<(u32, usize), GuestLoadError> {
    let mut result = 0u32;
    let mut shift = 0u32;
    for (idx, &b) in bytes.iter().enumerate().take(5) {
        result |= u32::from(b & 0x7F) << shift;
        if (b & 0x80) == 0 {
            return Ok((result, idx + 1));
        }
        shift += 7;
    }
    Err(GuestLoadError::Compile(
        "invalid u32 LEB128 in section".into(),
    ))
}

pub(super) fn push_section(id: u8, body: &[u8], out: &mut Vec<u8>) {
    out.push(id);
    leb_u32(body.len() as u32, out);
    out.extend_from_slice(body);
}

pub(super) fn push_name(name: &str, out: &mut Vec<u8>) {
    leb_u32(name.len() as u32, out);
    out.extend_from_slice(name.as_bytes());
}

pub(super) fn leb_u32(mut v: u32, out: &mut Vec<u8>) {
    loop {
        let mut b = (v & 0x7F) as u8;
        v >>= 7;
        if v != 0 {
            b |= 0x80;
        }
        out.push(b);
        if v == 0 {
            break;
        }
    }
}

pub(super) fn leb_u64(mut v: u64, out: &mut Vec<u8>) {
    loop {
        let mut b = (v & 0x7F) as u8;
        v >>= 7;
        if v != 0 {
            b |= 0x80;
        }
        out.push(b);
        if v == 0 {
            break;
        }
    }
}

pub(super) fn leb_i64(mut v: i64, out: &mut Vec<u8>) {
    loop {
        let byte = (v & 0x7F) as u8;
        v >>= 7;
        let done = (v == 0 && (byte & 0x40) == 0) || (v == -1 && (byte & 0x40) != 0);
        out.push(if done { byte } else { byte | 0x80 });
        if done {
            break;
        }
    }
}
