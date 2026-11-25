//! Research helper (docs/research/wasm-size/architecture.md): renders frame 0 of each bundled app
//! natively into the `WebBackend` DOM mirror and writes the SSR HTML and the frame-0
//! `CommandBuffer` to `$NVE_FRAME0_OUT/<app>.{html,cb}` so their compressed sizes can be compared
//! with the wasm code that produces them (SSR / Wizer trade-off).
#![cfg(all(not(target_arch = "wasm32"), feature = "counter", feature = "studio"))]

use nve_backend_web::WebBackend;
use nve_engine::{NveApp, RenderBackend};

fn dump(name: &str, frame0: &[u8]) {
    let mut backend = WebBackend::new();
    backend.submit_frame(frame0).expect("frame 0 applies");
    let html = backend.render_html();
    assert!(html.len() > 100, "{name}: SSR HTML suspiciously small");
    if let Ok(dir) = std::env::var("NVE_FRAME0_OUT") {
        std::fs::write(format!("{dir}/{name}.html"), &html).unwrap();
        std::fs::write(format!("{dir}/{name}.cb"), frame0).unwrap();
    }
    println!("{name}: frame0 command buffer {} B, SSR html {} B", frame0.len(), html.len());
}

#[test]
fn dump_frame0() {
    let (_, _, counter) = nve_example_counter::create_surface(1).render_frame(1);
    dump("counter", &counter);
    let mut studio = nve_studio_workspace::StudioWorkspaceModule::create(1);
    dump("studio", studio.render(1));
}
