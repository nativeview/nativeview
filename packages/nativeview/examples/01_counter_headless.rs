//! Mounts a reactive counter component headlessly, computes Taffy layout, and prints the
//! resulting layout + text tree.
//!
//! Run with:
//! ```bash
//! cargo run -p nativeview --example 01_counter_headless --features headless
//! ```

use nativeview::abi::FrameId;
use nativeview::backends::headless::HeadlessBackend;
use nativeview::engine::{StoreBackend, Viewport};
use nativeview::prelude::*;

#[component]
fn CounterApp() -> impl View {
    let count = Signal::new(0i32);

    view! {
        ThemeProvider {
            Card(
                test_id: "counter-card",
                nv_style: TypedStyle::new()
                    .width_px(320.0)
                    .padding(20.0)
                    .gap(12.0)
                    .radius(12.0),
            ) {
                Text("NativeView Counter")
                Text(move || format!("Count: {}", count.get()))
                Button(
                    test_id: "inc-btn",
                    variant: ButtonVariant::Primary,
                    on_press: move |()| count.set(count.get() + 1),
                ) {
                    Text("Increment")
                }
            }
        }
    }
}

fn main() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, CounterApp::new);
    let mut backend = HeadlessBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 800.0,
            height: 600.0,
            scale_factor: 1.0,
        },
    );

    if let Err(err) = surface.commit_to(FrameId(1), &mut backend) {
        eprintln!("commit failed: {err:?}");
        std::process::exit(1);
    }

    println!("{}", backend.render_ascii_tree(surface.store()));
}
