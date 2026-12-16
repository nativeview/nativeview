//! Minimal customizable synthetic WASM module builder for deterministic adversarial tests.

#![allow(dead_code)]

use nativeview_abi::NV_GUEST_ABI_VERSION;
use nativeview_tables::tables::core_tables_schema_hash;

pub fn leb_u32(mut v: u32, out: &mut Vec<u8>) {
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

pub fn leb_i64(mut v: i64, out: &mut Vec<u8>) {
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

pub fn wasm_section(id: u8, body: &[u8], out: &mut Vec<u8>) {
    out.push(id);
    leb_u32(body.len() as u32, out);
    out.extend_from_slice(body);
}

/// Customizable synthetic WASM guest module builder for deterministic adversarial tests.
///
/// Imports:
/// - func 0: `nv_host.nv_host_call(i32, i64, i32, i32, i32, i32, i32, i32, i64) -> i32`
/// - func 1: `nv_host.nv_host_log(i32, i32, i32)`
pub struct SyntheticGuestSpec {
    pub abi_version: u32,
    pub schema_hash: u64,
    pub table_initial: Option<u32>,
    pub start_body: Option<Vec<u8>>,
    pub free_body: Vec<u8>,
    pub create_body: Vec<u8>,
    pub tick_body: Vec<u8>,
    pub collect_overrides_body: Vec<u8>,
    pub set_props_body: Vec<u8>,
    pub data_segments: Vec<(u32, Vec<u8>)>,
}

impl Default for SyntheticGuestSpec {
    fn default() -> Self {
        Self {
            abi_version: NV_GUEST_ABI_VERSION,
            schema_hash: core_tables_schema_hash(),
            table_initial: None,
            start_body: None,
            free_body: vec![0x00, 0x0B],
            create_body: vec![0x00, 0x41, 0x01, 0x0B],
            tick_body: vec![0x00, 0x42, 0x00, 0x0B],
            collect_overrides_body: vec![0x00, 0x42, 0x00, 0x0B],
            set_props_body: vec![0x00, 0x41, 0x00, 0x0B],
            data_segments: Vec::new(),
        }
    }
}

impl SyntheticGuestSpec {
    pub fn build(&self) -> Vec<u8> {
        let mut wasm = vec![0x00, b'a', b's', b'm', 0x01, 0x00, 0x00, 0x00];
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
            (&[0x7F, 0x7E, 0x7F, 0x7F, 0x7F, 0x7F, 0x7F, 0x7F, 0x7E], &[0x7F]),
            (&[0x7F, 0x7F, 0x7F], &[]),
            (&[], &[]),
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

        let mut isec = Vec::new();
        leb_u32(2, &mut isec);
        for (name, ty_idx) in [("nv_host_call", 10u32), ("nv_host_log", 11u32)] {
            leb_u32(7, &mut isec);
            isec.extend_from_slice(b"nv_host");
            leb_u32(name.len() as u32, &mut isec);
            isec.extend_from_slice(name.as_bytes());
            isec.push(0x00);
            leb_u32(ty_idx, &mut isec);
        }
        wasm_section(2, &isec, &mut wasm);

        let mut fn_types = vec![0u32, 0, 1, 2, 3, 4, 5, 6, 7, 4, 8, 6, 9];
        if self.start_body.is_some() {
            fn_types.push(12);
        }
        let mut fs = Vec::new();
        leb_u32(fn_types.len() as u32, &mut fs);
        for t in &fn_types {
            leb_u32(*t, &mut fs);
        }
        wasm_section(3, &fs, &mut wasm);

        if let Some(initial) = self.table_initial {
            let mut table = vec![0x01, 0x70, 0x00]; // one unbounded funcref table
            leb_u32(initial, &mut table);
            wasm_section(4, &table, &mut wasm);
        }

        wasm_section(5, &[0x01, 0x00, 0x01], &mut wasm);

        let exports: &[(&str, u8, u32)] = &[
            ("memory", 2, 0),
            ("nv_guest_abi_info", 0, 2),
            ("nv_hybrid_alloc", 0, 3),
            ("nv_hybrid_free", 0, 4),
            ("nv_guest_create", 0, 5),
            ("nv_guest_destroy", 0, 6),
            ("nv_guest_render", 0, 7),
            ("nv_guest_dispatch", 0, 8),
            ("nv_guest_drain_captures", 0, 9),
            ("nv_guest_tick", 0, 10),
            ("nv_guest_collect_overrides", 0, 11),
            ("nv_guest_set_props", 0, 12),
            ("nv_guest_snapshot", 0, 13),
            ("nv_guest_direct_msg", 0, 14),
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

        if self.start_body.is_some() {
            let mut st = Vec::new();
            leb_u32(15, &mut st);
            wasm_section(8, &st, &mut wasm);
        }

        let mut b_abi = vec![0x00, 0x20, 0x00, 0x41];
        leb_i64(self.abi_version as i64, &mut b_abi);
        b_abi.extend_from_slice(&[
            0x36, 0x00, 0x00, 0x20, 0x00, 0x41, 0x00, 0x36, 0x00, 0x04, 0x20, 0x00, 0x42,
        ]);
        leb_i64(self.schema_hash as i64, &mut b_abi);
        b_abi.extend_from_slice(&[0x37, 0x00, 0x08, 0x41, 0x10, 0x0B]);

        let mut b_alloc = vec![0x00, 0x41];
        leb_i64(2048, &mut b_alloc);
        b_alloc.push(0x0B);

        let mut bodies = vec![
            b_abi,
            b_alloc,
            self.free_body.clone(),
            self.create_body.clone(),
            vec![0x00, 0x0B],
            vec![0x00, 0x42, 0x00, 0x0B],
            vec![0x00, 0x41, 0x00, 0x0B],
            vec![0x00, 0x42, 0x00, 0x0B],
            self.tick_body.clone(),
            self.collect_overrides_body.clone(),
            self.set_props_body.clone(),
            vec![0x00, 0x42, 0x00, 0x0B],
            vec![0x00, 0x41, 0x00, 0x0B],
        ];
        if let Some(ref sb) = self.start_body {
            bodies.push(sb.clone());
        }
        let mut cs = Vec::new();
        leb_u32(bodies.len() as u32, &mut cs);
        for b in bodies {
            leb_u32(b.len() as u32, &mut cs);
            cs.extend_from_slice(&b);
        }
        wasm_section(10, &cs, &mut wasm);

        if !self.data_segments.is_empty() {
            let mut ds = Vec::new();
            leb_u32(self.data_segments.len() as u32, &mut ds);
            for (offset, bytes) in &self.data_segments {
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
}
