//! A guest module written byte by byte, whose delays, frames and answers a test decides.

use nativeview_abi::{DispatchResult, NV_GUEST_ABI_VERSION};
use nativeview_tables::tables::core_tables_schema_hash;

fn leb_u32(mut v: u32, out: &mut Vec<u8>) {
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

fn leb_i64(mut v: i64, out: &mut Vec<u8>) {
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

fn wasm_section(id: u8, body: &[u8], out: &mut Vec<u8>) {
    out.push(id);
    leb_u32(body.len() as u32, out);
    out.extend_from_slice(body);
}

/// Builds a WASM guest module importing `nv_host.nv_host_clock_ms(i32) -> i64` that:
/// - Spins for `render_delay_ms` inside `nv_guest_render` (if > 0) and emits the `NV02` wire
///   frame corresponding to its 0-based render index (`frames[idx]`, clamped to empty once
///   exhausted).
/// - Spins for `dispatch_delay_ms` inside `nv_guest_dispatch` (if > 0) and returns `answer`.
pub fn build_scripted_guest_wasm(
    frames: &[Vec<u8>],
    render_delay_ms: u64,
    dispatch_delay_ms: u64,
    answer: DispatchResult,
) -> Vec<u8> {
    let mut wasm = vec![0x00, b'a', b's', b'm', 0x01, 0x00, 0x00, 0x00];

    // Linear memory layout:
    //   0..256:   bump allocator / scratch
    //   256..260: render_count (u32, initially 0)
    //   512..:    packed NV02 frames
    let mut frame_spans: Vec<(u32, u32)> = Vec::with_capacity(frames.len());
    let mut data_segments: Vec<(u32, Vec<u8>)> = Vec::new();
    let mut cursor: u32 = 512;
    for f in frames {
        let len = u32::try_from(f.len()).expect("frame fits u32");
        frame_spans.push((cursor, len));
        data_segments.push((cursor, f.clone()));
        cursor = cursor.checked_add(len).expect("cursor overflow");
        cursor = (cursor + 7) & !7;
    }

    // Type section:
    //  0: (i32) -> i32                  [abi_info, alloc]
    //  1: (i32, i32) -> ()              [free]
    //  2: (i32, i32, i32, i32, i32)->i32 [create]
    //  3: (i32) -> ()                   [destroy]
    //  4: (i32, i64) -> i64             [render, collect_overrides]
    //  5: (i32, i32, i32) -> i32        [dispatch]
    //  6: (i32) -> i64                  [drain_captures, snapshot, nv_host_clock_ms]
    //  7: (i32, i64, i32) -> i64        [tick]
    //  8: (i32, i32, i32, i32) -> i32   [set_props]
    //  9: (i32, i32, i64, i32, i32, i32, i32) -> i32 [direct_msg]
    let types: &[(&[u8], &[u8])] = &[
        (&[0x7F], &[0x7F]),
        (&[0x7F, 0x7F], &[]),
        (&[0x7F, 0x7F, 0x7F, 0x7F, 0x7F], &[0x7F]),
        (&[0x7F], &[]),
        (&[0x7F, 0x7E], &[0x7E]),
        (&[0x7F, 0x7F, 0x7F], &[0x7F]),
        (&[0x7F], &[0x7E]),
        (&[0x7F, 0x7E, 0x7F], &[0x7E]),
        (&[0x7F, 0x7F, 0x7F, 0x7F], &[0x7F]),
        (&[0x7F, 0x7F, 0x7E, 0x7F, 0x7F, 0x7F, 0x7F], &[0x7F]),
    ];
    let mut ts = Vec::new();
    leb_u32(types.len() as u32, &mut ts);
    for (p, r) in types {
        ts.push(0x60);
        leb_u32(p.len() as u32, &mut ts);
        ts.extend_from_slice(p);
        leb_u32(r.len() as u32, &mut ts);
        ts.extend_from_slice(r);
    }
    wasm_section(1, &ts, &mut wasm);

    // Import section: func 0 = nv_host.nv_host_clock_ms (type 6: (i32) -> i64)
    let mut isec = Vec::new();
    leb_u32(1, &mut isec);
    leb_u32(7, &mut isec);
    isec.extend_from_slice(b"nv_host");
    leb_u32(16, &mut isec);
    isec.extend_from_slice(b"nv_host_clock_ms");
    isec.push(0x00); // func import
    leb_u32(6, &mut isec);
    wasm_section(2, &isec, &mut wasm);

    // Function section: 13 defined functions (indices 1..=13)
    let fn_types: &[u32] = &[0, 0, 1, 2, 3, 4, 5, 6, 7, 4, 8, 6, 9];
    let mut fs = Vec::new();
    leb_u32(fn_types.len() as u32, &mut fs);
    for &t in fn_types {
        leb_u32(t, &mut fs);
    }
    wasm_section(3, &fs, &mut wasm);

    // Memory section: 2 pages (128 KiB)
    wasm_section(5, &[0x01, 0x00, 0x02], &mut wasm);

    // Export section
    let exports: &[(&str, u8, u32)] = &[
        ("memory", 0x02, 0),
        ("nv_guest_abi_info", 0x00, 1),
        ("nv_hybrid_alloc", 0x00, 2),
        ("nv_hybrid_free", 0x00, 3),
        ("nv_guest_create", 0x00, 4),
        ("nv_guest_destroy", 0x00, 5),
        ("nv_guest_render", 0x00, 6),
        ("nv_guest_dispatch", 0x00, 7),
        ("nv_guest_drain_captures", 0x00, 8),
        ("nv_guest_tick", 0x00, 9),
        ("nv_guest_collect_overrides", 0x00, 10),
        ("nv_guest_set_props", 0x00, 11),
        ("nv_guest_snapshot", 0x00, 12),
        ("nv_guest_direct_msg", 0x00, 13),
    ];
    let mut es = Vec::new();
    leb_u32(exports.len() as u32, &mut es);
    for &(name, kind, idx) in exports {
        leb_u32(name.len() as u32, &mut es);
        es.extend_from_slice(name.as_bytes());
        es.push(kind);
        leb_u32(idx, &mut es);
    }
    wasm_section(7, &es, &mut wasm);

    // Helper: emit a busy-wait loop on `nv_host_clock_ms(0)` for `delay_ms` using local `start_local` (i64).
    fn emit_delay_loop(delay_ms: u64, start_local: u32, body: &mut Vec<u8>) {
        if delay_ms == 0 {
            return;
        }
        // start = nv_host_clock_ms(0)
        body.extend_from_slice(&[0x41, 0x00, 0x10, 0x00, 0x21]);
        leb_u32(start_local, body);
        // loop
        body.extend_from_slice(&[0x03, 0x40]);
        //   if (nv_host_clock_ms(0) - start) < delay_ms { br 0 }
        body.extend_from_slice(&[0x41, 0x00, 0x10, 0x00, 0x20]);
        leb_u32(start_local, body);
        body.push(0x7D); // i64.sub
        body.push(0x42); // i64.const delay_ms
        leb_i64(delay_ms as i64, body);
        body.push(0x54); // i64.lt_u
        body.extend_from_slice(&[0x0D, 0x00]); // br_if 0
        body.push(0x0B); // end loop
    }

    // 1: nv_guest_abi_info(out_ptr) -> 16
    let mut b_abi = vec![0x00, 0x20, 0x00, 0x41];
    leb_i64(NV_GUEST_ABI_VERSION as i64, &mut b_abi);
    b_abi.extend_from_slice(&[0x36, 0x02, 0x00, 0x20, 0x00, 0x41, 0x00, 0x36, 0x02, 0x04, 0x20, 0x00, 0x42]);
    leb_i64(core_tables_schema_hash() as i64, &mut b_abi);
    b_abi.extend_from_slice(&[0x37, 0x03, 0x08, 0x41, 0x10, 0x0B]);

    // 2: nv_hybrid_alloc(len) -> 32
    let b_alloc = vec![0x00, 0x41, 0x20, 0x0B];
    // 3: nv_hybrid_free(ptr, len)
    let b_free = vec![0x00, 0x0B];
    // 4: nv_guest_create(...) -> 1
    let b_create = vec![0x00, 0x41, 0x01, 0x0B];
    // 5: nv_guest_destroy(handle)
    let b_destroy = vec![0x00, 0x0B];

    // 6: nv_guest_render(handle: i32, frame_id: i64) -> i64
    // Locals: 1x i32 (local 2 = idx), 1x i64 (local 3 = start_ms)
    let mut b_render = vec![0x02, 0x01, 0x7F, 0x01, 0x7E];
    emit_delay_loop(render_delay_ms, 3, &mut b_render);
    // idx = mem[256]
    b_render.extend_from_slice(&[0x41]);
    leb_i64(256, &mut b_render);
    b_render.extend_from_slice(&[0x28, 0x02, 0x00, 0x21, 0x02]);
    // mem[256] = idx + 1
    b_render.extend_from_slice(&[0x41]);
    leb_i64(256, &mut b_render);
    b_render.extend_from_slice(&[0x20, 0x02, 0x41, 0x01, 0x6A, 0x36, 0x02, 0x00]);
    // For each frame i: if idx == i { return ptr | (len << 32); }
    for (i, &(ptr, len)) in frame_spans.iter().enumerate() {
        let packed = u64::from(ptr) | (u64::from(len) << 32);
        b_render.extend_from_slice(&[0x20, 0x02, 0x41]);
        leb_i64(i as i64, &mut b_render);
        b_render.extend_from_slice(&[0x46, 0x04, 0x40, 0x42]);
        leb_i64(packed as i64, &mut b_render);
        b_render.extend_from_slice(&[0x0F, 0x0B]); // return; end if
    }
    b_render.extend_from_slice(&[0x42, 0x00, 0x0B]); // default return 0

    // 7: nv_guest_dispatch(handle: i32, ptr: i32, len: i32) -> i32
    // Locals: 1x i64 (local 3 = start_ms)
    let mut b_dispatch = vec![0x01, 0x01, 0x7E];
    emit_delay_loop(dispatch_delay_ms, 3, &mut b_dispatch);
    b_dispatch.push(0x41);
    leb_i64(i64::from(answer.bits()), &mut b_dispatch);
    b_dispatch.push(0x0B);

    let b_ret0_i64 = vec![0x00, 0x42, 0x00, 0x0B];
    let b_ret0_i32 = vec![0x00, 0x41, 0x00, 0x0B];

    let bodies = [
        b_abi,
        b_alloc,
        b_free,
        b_create,
        b_destroy,
        b_render,
        b_dispatch,
        b_ret0_i64.clone(), // drain_captures
        b_ret0_i64.clone(), // tick
        b_ret0_i64.clone(), // collect_overrides
        b_ret0_i32.clone(), // set_props
        b_ret0_i64,         // snapshot
        b_ret0_i32,         // direct_msg
    ];
    let mut cs = Vec::new();
    leb_u32(bodies.len() as u32, &mut cs);
    for b in &bodies {
        leb_u32(b.len() as u32, &mut cs);
        cs.extend_from_slice(b);
    }
    wasm_section(10, &cs, &mut wasm);

    // Data section
    if !data_segments.is_empty() {
        let mut ds = Vec::new();
        leb_u32(data_segments.len() as u32, &mut ds);
        for (offset, bytes) in &data_segments {
            ds.push(0x00);
            ds.push(0x41);
            leb_i64(*offset as i64, &mut ds);
            ds.push(0x0B);
            leb_u32(bytes.len() as u32, &mut ds);
            ds.extend_from_slice(bytes);
        }
        wasm_section(11, &ds, &mut wasm);
    }

    wasm
}
