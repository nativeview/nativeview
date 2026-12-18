# `nativeview-glass`

Liquid Glass material primitive (`GlassSpec`, `NodeGlassExt`, `GlassEffectContainer`) for Native View Engine.

## Overview

Attach Liquid Glass optics to any `Node` with `.glass(...)`, group nearby glass pills inside `GlassEffectContainer` so adjacent shapes merge cleanly, or enable theme-wide glass chrome via `ChromeMaterial` in `nativeview-ui`.

```rust
use nativeview_abi::ColorRgba;
use nativeview_style::TypedStyle;
use nativeview_ui::{
    Button, ButtonVariant, ChromeMaterial, GlassEffectContainer, GlassSpec, NodeGlassExt,
    Sheet, SheetVariant, TabList, TabListVariant, Theme, ThemeProvider, Toolbar, ToolbarVariant,
};
use nativeview_view::{view, Node, Text, View};

fn controls_bar() -> impl View {
    view! {
        ThemeProvider(theme: Theme::DARK.with_chrome_material(ChromeMaterial::Glass)) {
            GlassEffectContainer(spacing: 24.0, merge_group: 1u32) {
                Node::new()
                    .glass(Some(GlassSpec::regular().interactive(true).merge_group(1)))
                    .style(TypedStyle::new().padding_xy(16.0, 10.0).radius(999.0))
                    .child(Text("Play"))
                Node::new()
                    .glass(Some(GlassSpec::tinted(ColorRgba::rgba(56, 189, 248, 84)).merge_group(1)))
                    .style(TypedStyle::new().padding_xy(16.0, 10.0).radius(999.0))
                    .child(Text("Queue"))
            }
        }
    }
}
```

## Platform rendering

| Platform | Implementation |
| :--- | :--- |
| iOS 26+ (UIKit) | `UIGlassEffect` and `UIGlassContainerEffect` (fallback on older iOS) |
| macOS 26+ (AppKit) | `NSGlassEffectView` and `NSGlassEffectContainerView` (fallback on older macOS) |
| SwiftUI (OS 26+) | `.glassEffect(...)` and `GlassEffectContainer` (fallback on older OS) |
| Skia | Shared 3-level Dual-Kawase backdrop blur pyramid + SkSL lens refraction, chromatic edge dispersion, smooth-union sibling merging, and specular rim |
| Android 13+ (Views & Compose) | Shared per-root downsampled `RenderNode` backdrop pyramid + AGSL `RuntimeShader` (blur + tint + rim fallback on Android < 13) |
| Flutter | `BackdropKey` shared backdrop blur + Impeller `FragmentProgram` lens shader (Skia blur + rim fallback) |
| Web | Chromium SVG `feDisplacementMap` lens refraction + `backdrop-filter` blur/saturation + specular rim; CSS `backdrop-filter` + rim on Safari and Firefox |
| Windows (Direct2D) | Shared downsampled backdrop blur pyramid + `CLSID_D2D1DisplacementMap` + specular rim |
| GTK 4 & Qt 6 | Backdrop blur, rounded clip, tint wash, and specular rim |
| Terminal TUI | Frosted cell backdrop blur and corner rim highlight |

## Frosted backdrop presets

For standard frosted panels without lens refraction or shape merging, use `TypedStyle::backdrop_material(BlurMaterial::...)` on core `Visual::backdrop_filter` directly.
