#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    use nativeview_fonts::{inspect_font, validate_font_container};
    use std::hint::black_box;

    let inter_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tools/export-fonts/assets/InterVariable.ttf");
    let bytes = std::fs::read(&inter_path).unwrap_or_else(|_| {
        // Minimal valid SFNT fallback if benchmark runs outside workspace.
        let mut v = Vec::new();
        v.extend_from_slice(&[0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0, 16, 0, 0, 0, 0]);
        v.extend_from_slice(b"head");
        v.extend_from_slice(&0u32.to_be_bytes());
        v.extend_from_slice(&28u32.to_be_bytes());
        v.extend_from_slice(&54u32.to_be_bytes());
        v.resize(82, 0);
        v
    });

    let mut group = criterion::Criterion::default().configure_from_args();
    group.bench_function("fonts/validate_container_zero_alloc", |b| {
        b.iter(|| validate_font_container(black_box(&bytes)).expect("valid container"))
    });
    group.bench_function("fonts/inspect_metadata", |b| {
        b.iter(|| inspect_font(black_box(&bytes)).expect("valid metadata"))
    });
    group.final_summary();
}
