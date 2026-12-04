//! Criterion micro-benchmarks for `nativeview-hybrid-spec`:
//! - `parse_hybrid_mod` (direct `TokenStream` / `ItemMod` proc-macro hot path)
//! - `parse_hybrid_rust_spec` (bounded-stack file parser path)
//! - `generate_hybrid_rust_body` (Rust emitter hot path)
//! - `HybridFileSpec::file_schema_hash` (deterministic XXH64 schema digest)

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_hybrid_spec::{generate_hybrid_rust_body, parse_hybrid_mod, parse_hybrid_rust_spec};

    const SAMPLE_MOD: &str = r#"
    pub mod ffi {
        #[nv_hybrid_enum]
        #[repr(u8)]
        pub enum ColorScheme {
            Light = 1,
            Dark = 2,
            System = 3,
        }

        #[nv_hybrid_struct]
        #[repr(C)]
        pub struct ThemeSnapshot {
            pub scheme: ColorScheme,
            pub high_contrast: bool,
            pub pad: [u8; 2],
            pub accent_rgba: u32,
        }

        #[nv_hybrid_struct]
        pub struct Entry {
            pub key: String,
            pub value: Vec<u8>,
            pub note: Option<String>,
        }

        #[nv_hybrid_module(name = "Vault", binding = "direct", impl = "host", interface_id = 0x2601)]
        pub trait VaultSpec {
            #[batchable]
            fn put(&self, entry: Entry) -> Result<(), NvModStatus>;
            #[batchable]
            fn get(&self, key: String) -> Result<Option<Entry>, NvModStatus>;
            fn theme(&self) -> Result<ThemeSnapshot, NvModStatus>;
            async fn sync_now(&self) -> Result<u32, NvModStatus>;
            #[event(retained)]
            fn on_theme_changed(&self, snapshot: ThemeSnapshot);
        }
    }
    "#;

    const SAMPLE_FILE: &str = r#"
    #[nativeview_hybrid_spec(namespace = "bench_vault")]
    pub mod ffi {
        #[nv_hybrid_enum]
        #[repr(u8)]
        pub enum ColorScheme {
            Light = 1,
            Dark = 2,
            System = 3,
        }

        #[nv_hybrid_struct]
        #[repr(C)]
        pub struct ThemeSnapshot {
            pub scheme: ColorScheme,
            pub high_contrast: bool,
            pub pad: [u8; 2],
            pub accent_rgba: u32,
        }

        #[nv_hybrid_struct]
        pub struct Entry {
            pub key: String,
            pub value: Vec<u8>,
            pub note: Option<String>,
        }

        #[nv_hybrid_module(name = "Vault", binding = "direct", impl = "host", interface_id = 0x2601)]
        pub trait VaultSpec {
            #[batchable]
            fn put(&self, entry: Entry) -> Result<(), NvModStatus>;
            #[batchable]
            fn get(&self, key: String) -> Result<Option<Entry>, NvModStatus>;
            fn theme(&self) -> Result<ThemeSnapshot, NvModStatus>;
            async fn sync_now(&self) -> Result<u32, NvModStatus>;
            #[event(retained)]
            fn on_theme_changed(&self, snapshot: ThemeSnapshot);
        }
    }
    pub use ffi::*;
    "#;

    fn bench_hybrid_spec(c: &mut Criterion) {
        let attr_tokens: proc_macro2::TokenStream =
            "namespace = \"bench_vault\"".parse().expect("attr");
        let item_mod: syn::ItemMod = syn::parse_str(SAMPLE_MOD).expect("mod");
        let parsed = parse_hybrid_mod(attr_tokens.clone(), &item_mod).expect("parse");

        c.bench_function("parse_hybrid_mod", |b| {
            b.iter(|| {
                black_box(
                    parse_hybrid_mod(black_box(attr_tokens.clone()), black_box(&item_mod))
                        .expect("parse_hybrid_mod"),
                )
            });
        });
        c.bench_function("parse_hybrid_rust_spec", |b| {
            b.iter(|| {
                black_box(parse_hybrid_rust_spec(black_box(SAMPLE_FILE)).expect("parse_file"))
            });
        });
        c.bench_function("generate_hybrid_rust_body", |b| {
            b.iter(|| {
                black_box(generate_hybrid_rust_body(black_box(&parsed)).expect("generate_body"))
            });
        });
        c.bench_function("file_schema_hash", |b| {
            b.iter(|| black_box(black_box(&parsed).file_schema_hash()));
        });
    }

    criterion_group!(benches, bench_hybrid_spec);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
