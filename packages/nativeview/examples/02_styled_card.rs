//! Demonstrates responsive `TypedStyle` rules (`MediaQuery`), OKLCH `use_theme()` tokens, and
//! verifying responsive layout changes headlessly across mobile and desktop viewports.
//!
//! Run with:
//! ```bash
//! cargo run -p nativeview --example 02_styled_card --features headless
//! ```

use nativeview::abi::FrameId;
use nativeview::backends::headless::HeadlessBackend;
use nativeview::engine::{StoreBackend, Viewport};
use nativeview::prelude::*;
use nativeview::tables::{MediaEnv, MediaQuery, RowPatch, StylePatchExt};

#[component]
fn ResponsiveProfileCard() -> impl View {
    let container_style = TypedStyle::new()
        .width_pct(100.0)
        .flex_row()
        .align_items(FlexAlign::Center)
        .justify_content(FlexJustify::SpaceBetween)
        .padding(16.0)
        .gap(12.0)
        .at(
            MediaQuery::max_width(500),
            RowPatch::new().flex_col().align_items(FlexAlign::FlexStart),
        );

    view! {
        ThemeProvider {
            Node(test_id: "profile-card", style: container_style) {
                Node(style: TypedStyle::new().gap(4.0)) {
                    Text("Native View Engine")
                    Text("Single-IR cross-platform Rust UI")
                }
                Badge(label: "OKLCH Ready", variant: BadgeVariant::Success)
            }
        }
    }
}

fn main() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, ResponsiveProfileCard::new);
    let mut backend = HeadlessBackend::new();

    for (label, width) in [("Desktop (960px)", 960.0), ("Mobile (375px)", 375.0)] {
        backend.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width,
                height: 600.0,
                scale_factor: 1.0,
            },
        );
        backend.set_media_env(MediaEnv {
            width_pt: width,
            height_pt: 600.0,
            ..MediaEnv::default()
        });
        if let Err(err) = surface.commit_to(FrameId(1), &mut backend) {
            eprintln!("commit failed: {err:?}");
            std::process::exit(1);
        }
        println!("=== {label} ===\n{}", backend.render_ascii_tree(surface.store()));
    }
}
