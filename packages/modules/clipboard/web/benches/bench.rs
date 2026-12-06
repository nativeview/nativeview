//! Criterion benchmark of the clipboard web leaf's per-call Rust work: the shared
//! `ClipboardContract` (`validate_clipboard_text`) the generated binding runs before every
//! `writeText` / `writeTextAsync` crosses into JS. The JS crossing itself is measured on real
//! `wasm-bindgen` output by `nativeview-codegen`'s `hybrid_web_host_glue`.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_clipboard::{ClipboardContract, ClipboardRules};

    fn bench_contract(c: &mut Criterion) {
        let short = "clipboard payload";
        let long = "x".repeat(64 * 1024);
        c.bench_function("clipboard_web_contract_write_text_16b", |b| {
            b.iter(|| black_box(ClipboardRules::write_text(black_box(short), |t| { black_box(t); Ok(()) })).is_ok());
        });
        c.bench_function("clipboard_web_contract_write_text_64kib", |b| {
            b.iter(|| black_box(ClipboardRules::write_text(black_box(&long), |t| { black_box(t); Ok(()) })).is_ok());
        });
    }

    criterion_group!(benches, bench_contract);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default().configure_from_args().final_summary();
}
