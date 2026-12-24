//! Decoding of `#[link_section = "__wasm_bindgen_unstable"]` sections at link time.
//!
//! `wasm-bindgen` embeds binary-encoded `Program` descriptors (defined by
//! `wasm_bindgen_shared::shared_api!`) in every crate that uses `#[wasm_bindgen]`. At link time
//! we decode those sections and emit `globalThis.__wbg_programs = [...]` so the JS runtime shim
//! (`runtime/wbg.js`) can bind every `__wbg_*` / `__wbindgen_*` import, `inline_js` snippet, and
//! exported wrapper without WebAssembly or `wasm-bindgen-cli`.

mod emit;

use std::collections::HashSet;

pub(crate) use emit::{
    WbgChunkSnippet, WbgEmitState, emit_wbg_chunk, emit_wbg_primary, emit_wbg_programs,
};

type LitOrExpr<'a> = &'a str;

trait Decode<'a>: Sized {
    fn decode(data: &mut &'a [u8]) -> Option<Self>;
}

impl<'a> Decode<'a> for bool {
    fn decode(data: &mut &'a [u8]) -> Option<Self> {
        let (&b, rest) = data.split_first()?;
        *data = rest;
        Some(b != 0)
    }
}

impl<'a> Decode<'a> for u32 {
    fn decode(data: &mut &'a [u8]) -> Option<Self> {
        let mut out: u32 = 0;
        let mut shift: u32 = 0;
        loop {
            let (&b, rest) = data.split_first()?;
            *data = rest;
            out |= u32::from(b & 0x7f) << shift;
            if b & 0x80 == 0 {
                return Some(out);
            }
            shift += 7;
            if shift >= 35 {
                return None;
            }
        }
    }
}

impl<'a> Decode<'a> for usize {
    fn decode(data: &mut &'a [u8]) -> Option<Self> {
        u32::decode(data).map(|n| n as usize)
    }
}

impl<'a> Decode<'a> for &'a str {
    fn decode(data: &mut &'a [u8]) -> Option<Self> {
        let len = usize::decode(data)?;
        if data.len() < len {
            return None;
        }
        let (head, rest) = data.split_at(len);
        *data = rest;
        std::str::from_utf8(head).ok()
    }
}

impl<'a> Decode<'a> for String {
    fn decode(data: &mut &'a [u8]) -> Option<Self> {
        <&'a str>::decode(data).map(str::to_owned)
    }
}

impl<'a, T: Decode<'a>> Decode<'a> for Vec<T> {
    fn decode(data: &mut &'a [u8]) -> Option<Self> {
        let len = usize::decode(data)?;
        let mut out = Vec::with_capacity(len.min(4096));
        for _ in 0..len {
            out.push(T::decode(data)?);
        }
        Some(out)
    }
}

impl<'a, T: Decode<'a>> Decode<'a> for Option<T> {
    fn decode(data: &mut &'a [u8]) -> Option<Self> {
        let (&tag, rest) = data.split_first()?;
        *data = rest;
        match tag {
            0 => Some(None),
            1 => Some(Some(T::decode(data)?)),
            _ => None,
        }
    }
}

macro_rules! decode_struct {
    ($name:ident ($($lt:tt)*) $($field:ident: $ty:ty,)*) => {
        #[allow(dead_code)]
        struct $name $($lt)* {
            $($field: $ty,)*
        }

        impl<'a> Decode<'a> for $name $($lt)* {
            fn decode(_data: &mut &'a [u8]) -> Option<Self> {
                Some($name {
                    $($field: Decode::decode(_data)?,)*
                })
            }
        }
    }
}

macro_rules! decode_enum {
    ($name:ident ($($lt:tt)*) $($fields:tt)*) => {
        #[allow(dead_code)]
        enum $name $($lt)* { $($fields)* }

        impl<'a> Decode<'a> for $name $($lt)* {
            fn decode(data: &mut &'a [u8]) -> Option<Self> {
                let (&tag, rest) = data.split_first()?;
                *data = rest;
                decode_enum!(@arms tag data (0u8) () $($fields)*)
            }
        }
    };

    (@arms $tag:ident $data:ident ($cnt:expr) ($($arms:tt)*)) => {
        match $tag {
            $($arms)*
            _ => None,
        }
    };

    (@arms $tag:ident $data:ident ($cnt:expr) ($($arms:tt)*) $variant:ident, $($rest:tt)*) => {
        decode_enum!(
            @arms $tag $data ($cnt + 1)
            ($($arms)* x if x == $cnt => Some(Self::$variant),)
            $($rest)*
        )
    };

    (@arms $tag:ident $data:ident ($cnt:expr) ($($arms:tt)*) $variant:ident($ty:ty), $($rest:tt)*) => {
        decode_enum!(
            @arms $tag $data ($cnt + 1)
            ($($arms)* x if x == $cnt => Some(Self::$variant(Decode::decode($data)?)),)
            $($rest)*
        )
    };
}

macro_rules! decode_api {
    () => ();
    (struct $name:ident<'a> { $($fields:tt)* } $($rest:tt)*) => (
        decode_struct!($name (<'a>) $($fields)*);
        decode_api!($($rest)*);
    );
    (struct $name:ident { $($fields:tt)* } $($rest:tt)*) => (
        decode_struct!($name () $($fields)*);
        decode_api!($($rest)*);
    );
    (enum $name:ident<'a> { $($variants:tt)* } $($rest:tt)*) => (
        decode_enum!($name (<'a>) $($variants)*);
        decode_api!($($rest)*);
    );
    (enum $name:ident { $($variants:tt)* } $($rest:tt)*) => (
        decode_enum!($name () $($variants)*);
        decode_api!($($rest)*);
    );
}

wasm_bindgen_shared::shared_api!(decode_api);

/// Decodes every binary `Program` embedded in `__wasm_bindgen_unstable` sections.
fn decode_sections<'a>(sections: &'a [Vec<u8>]) -> Vec<Program<'a>> {
    let mut programs = Vec::new();
    for raw in sections {
        let mut slice = raw.as_slice();
        while slice.len() >= 4 {
            // Prefix JSON length + bytes (schema version header).
            let prefix_len = u32::from_le_bytes(slice[..4].try_into().expect("4 bytes")) as usize;
            slice = &slice[4..];
            if slice.len() < prefix_len + 4 {
                break;
            }
            slice = &slice[prefix_len..];
            // Payload length + binary-encoded `Program`.
            let payload_len =
                u32::from_le_bytes(slice[..4].try_into().expect("4 bytes")) as usize;
            slice = &slice[4..];
            if slice.len() < payload_len {
                break;
            }
            let mut payload = &slice[..payload_len];
            slice = &slice[payload_len..];
            if let Some(prog) = Program::decode(&mut payload) {
                programs.push(prog);
            }
        }
    }
    programs
}

/// Collects additional link roots required by live `#[wasm_bindgen]` classes and exports
/// (including structs constructed in dependency rlibs whose `#[export_name]` methods had their
/// root linkage demoted).
pub(crate) fn collect_extra_roots(
    sections: &[Vec<u8>],
    table_keys: &HashSet<String>,
    reachable: &HashSet<String>,
    referenced_shims: &HashSet<String>,
) -> Vec<String> {
    if sections.is_empty() {
        return Vec::new();
    }
    let programs = decode_sections(sections);
    let mut live_classes: HashSet<&str> = HashSet::new();
    for prog in &programs {
        for st in &prog.structs {
            let new_base = wasm_bindgen_shared::new_function(st.name);
            let free_base = wasm_bindgen_shared::free_function(st.name);
            if find_export_sym(referenced_shims, &new_base).is_some()
                || find_export_sym(reachable, &free_base).is_some()
            {
                live_classes.insert(st.name);
            }
        }
        for exp in &prog.exports {
            if let Some(c) = exp.class {
                let base = wasm_bindgen_shared::struct_function_export_name(c, exp.function.name);
                if find_export_sym(reachable, &base).is_some() {
                    live_classes.insert(c);
                }
            }
        }
    }
    let mut roots = Vec::new();
    for &c in &live_classes {
        let free_base = wasm_bindgen_shared::free_function(c);
        if let Some(sym) = find_export_sym(table_keys, &free_base) {
            roots.push(sym.to_owned());
        }
    }
    for prog in &programs {
        for exp in &prog.exports {
            let base_sym = if let Some(c) = exp.class {
                if !live_classes.contains(c) {
                    continue;
                }
                wasm_bindgen_shared::struct_function_export_name(c, exp.function.name)
            } else {
                let base = wasm_bindgen_shared::free_function_export_name(exp.function.name);
                if find_export_sym(reachable, &base).is_none() {
                    continue;
                }
                base
            };
            if let Some(sym) = find_export_sym(table_keys, &base_sym) {
                roots.push(sym.to_owned());
            }
            let desc_base = format!("__wbindgen_describe_{base_sym}");
            if let Some(sym) = find_export_sym(table_keys, &desc_base) {
                roots.push(sym.to_owned());
            }
        }
    }
    roots
}

/// Finds an exported JS function whose symbol is either `base` or `<base>_<16hex>`
/// (the per-crate hash suffix `wasm-bindgen` 0.2.130 appends to export names).
fn find_export_sym<'a>(reachable: &'a HashSet<String>, base: &str) -> Option<&'a str> {
    if let Some(exact) = reachable.get(base) {
        return Some(exact.as_str());
    }
    let prefix = format!("{base}_");
    reachable
        .iter()
        .find(|name| {
            name.strip_prefix(&prefix)
                .is_some_and(|rest| rest.len() == 16 && rest.bytes().all(|b| b.is_ascii_hexdigit()))
        })
        .map(String::as_str)
}
