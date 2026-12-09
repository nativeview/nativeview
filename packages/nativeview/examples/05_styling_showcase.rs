//! Interactive styling-system showcase exercising `class: "..."`, `tw!(...)`, `recipe! extends`,
//! `StylePreset` presets, nested `ScopedTheme`, pasted `css_theme!`, `group-hover:` /
//! `focus-within:` / `open:` zero-rerender states, flagship `Button`/`Badge`/`Card`/`Input`/
//! `Tabs`/`Switch`/`Checkbox` `class:` + `slots:` overrides, and `use_token(...)`.
//!
//! Run headlessly:
//! ```bash
//! cargo run -p nativeview --example 05_styling_showcase --features headless
//! ```
//!
//! Emit standalone Web SSR HTML or Skia offscreen PPM for visual inspection:
//! ```bash
//! cargo run -p nativeview --example 05_styling_showcase --features "headless,web,desktop" -- \
//!     --preset precision --emit-html /tmp/nv-showcase-light.html --emit-ppm /tmp/nv-showcase-light.ppm
//! ```

use nativeview::abi::FrameId;
use nativeview::backends::headless::HeadlessBackend;
use nativeview::engine::{StoreBackend, Viewport};
use nativeview::prelude::*;
use nativeview::tables::tables::AriaTriState;

recipe! {
    /// Custom pill button extending the built-in `ButtonRecipe`.
    pub struct PillButtonRecipe extends ButtonRecipe {
        base: {
            root: "rounded-full px-6",
            label: "tracking-[0.5px]",
        },
    }
}

fn pasted_shadcn_emerald_theme() -> nativeview::style::CssThemePack {
    css_theme! {
        r#"
        :root {
            --radius: 0.75rem;
            --background: #ecfdf5;
            --foreground: #022c22;
            --card: #ffffff;
            --card-foreground: #022c22;
            --primary: #047857;
            --primary-foreground: #ecfdf5;
            --secondary: #d1fae5;
            --secondary-foreground: #064e3b;
            --muted: #d1fae5;
            --muted-foreground: #065f46;
            --border: #6ee7b7;
        }
        .dark {
            --background: #022c22;
            --foreground: #ecfdf5;
            --card: #064e3b;
            --card-foreground: #ecfdf5;
            --primary: #34d399;
            --primary-foreground: #022c22;
            --secondary: #065f46;
            --secondary-foreground: #d1fae5;
            --muted: #065f46;
            --muted-foreground: #a7f3d0;
            --border: #10b981;
        }
        "#
    }
}

#[component]
fn StylingShowcase(initial_preset: StylePreset, initial_dark: bool) -> impl View {
    let preset = LocalSignal::new(initial_preset);
    let dark = Signal::new(initial_dark);
    let panel_open = Signal::new(true);
    let sync_enabled = Signal::new(true);
    let accepted = LocalSignal::new(CheckboxState::Checked);
    let custom_emerald = pasted_shadcn_emerald_theme().dark().clone();

    let pill_recipes = RecipeTheme::default().with_button_recipe(PillButtonRecipe);

    view! {
        ThemeProvider(theme: move || preset.get().theme(dark.get())) {
            ScopedTheme(override_with: move || Some(preset.get().override_for(dark.get()))) {
                RecipeThemeProvider(theme: move || RecipeTheme::for_preset(preset.get())) {
                    Node(
                        test_id: "showcase-root",
                        class: "flex-col gap-5 p-6 w-full min-h-screen bg-background text-foreground",
                    ) {
                        // Top bar: Title + Preset switcher + Light/Dark toggle + use_token badge
                        Node(class: "flex-row flex-wrap items-center justify-between gap-4 pb-2") {
                            Node(class: "flex-col gap-1") {
                                Text("NativeView Styling System", class: "text-2xl font-bold text-foreground")
                                Text(
                                    "Compile-time Tailwind v4 + Uniwind utilities, typed slot recipes, and ScopedTheme isolation.",
                                    class: "text-sm text-muted-foreground",
                                )
                            }
                            Node(class: "flex-row flex-wrap items-center gap-2") {
                                Button(
                                    variant: move || if preset.get() == StylePreset::Precision { ButtonVariant::Primary } else { ButtonVariant::Outline },
                                    size: ButtonSize::Sm,
                                    on_press: move |()| preset.set(StylePreset::Precision),
                                ) { "Precision" }
                                Button(
                                    variant: move || if preset.get() == StylePreset::Shadcn { ButtonVariant::Primary } else { ButtonVariant::Outline },
                                    size: ButtonSize::Sm,
                                    on_press: move |()| preset.set(StylePreset::Shadcn),
                                ) { "Shadcn" }
                                Button(
                                    variant: move || if preset.get() == StylePreset::Editorial { ButtonVariant::Primary } else { ButtonVariant::Outline },
                                    size: ButtonSize::Sm,
                                    on_press: move |()| preset.set(StylePreset::Editorial),
                                ) { "Editorial" }
                                Button(
                                    variant: move || if preset.get() == StylePreset::Soft { ButtonVariant::Primary } else { ButtonVariant::Outline },
                                    size: ButtonSize::Sm,
                                    on_press: move |()| preset.set(StylePreset::Soft),
                                ) { "Soft" }
                                Button(
                                    variant: ButtonVariant::Secondary,
                                    size: ButtonSize::Sm,
                                    on_press: move |()| dark.set(!dark.get()),
                                ) {
                                    Text(move || if dark.get() { "Switch to Light" } else { "Switch to Dark" })
                                }
                                // Escape-hatch `use_token(SemanticColor::Primary)` live swatch badge
                                Node(class: "flex-row items-center gap-2 px-3 py-1 rounded-full bg-card border border-border") {
                                    Node(
                                        style: move || TypedStyle::new()
                                            .width_px(12.0)
                                            .height_px(12.0)
                                            .radius(999.0)
                                            .bg(use_token(SemanticColor::Primary)),
                                    )
                                    Text(
                                        move || format!("Primary {}", use_token(SemanticColor::Primary).hex()),
                                        class: "text-xs font-mono text-foreground",
                                    )
                                }
                            }
                        }
                        Separator(orientation: Orientation::Horizontal)

                        // Row 1: Flagship controls + class:/slots: overrides + RecipeTheme pill button
                        Node(class: "grid grid-cols-2 gap-4 w-full") {
                            Card(test_id: "controls-card", class: "gap-4 p-5") {
                                Node(class: "flex-row items-center justify-between gap-2") {
                                    Text("Flagship Controls & Slot Overrides", class: "text-lg font-semibold text-card-foreground")
                                    Badge(label: "recipe!", variant: BadgeVariant::Accent, subtle: true)
                                }
                                Node(class: "flex-row flex-wrap items-center gap-2") {
                                    Button(variant: ButtonVariant::Primary) { "Primary" }
                                    Button(variant: ButtonVariant::Secondary) { "Secondary" }
                                    Button(variant: ButtonVariant::Outline) { "Outline" }
                                    Button(variant: ButtonVariant::Ghost) { "Ghost" }
                                    Button(variant: ButtonVariant::Destructive) { "Delete" }
                                }
                                RecipeThemeProvider(theme: pill_recipes) {
                                    Node(class: "flex-row flex-wrap items-center gap-2") {
                                        Button(
                                            variant: ButtonVariant::Primary,
                                            slots: ButtonSlots::default().label(tw!("font-bold")),
                                        ) { "Extended Pill Button" }
                                        Badge(label: "Active", variant: BadgeVariant::Success)
                                        Badge(label: "Pending", variant: BadgeVariant::Warning, subtle: true)
                                        Badge(label: "Critical", variant: BadgeVariant::Danger, subtle: true)
                                        Badge(label: "v0.1", variant: BadgeVariant::Hairline)
                                    }
                                }
                                Input(
                                    label: "Workspace Slug",
                                    value: "nativeview-studio",
                                    helper_text: "Inherits active ThemeScope tokens automatically",
                                    slots: InputSlots::default().field(tw!("font-mono")),
                                )
                                Node(class: "flex-row flex-wrap items-center gap-6 pt-1") {
                                    Switch(
                                        checked: sync_enabled,
                                        label: "Real-time Sync",
                                        on_change: move |v| sync_enabled.set(v),
                                    )
                                    Checkbox(
                                        checked: accepted,
                                        label: "Enforce WCAG Contrast",
                                        on_change: move |v| accepted.set(if v { CheckboxState::Checked } else { CheckboxState::Unchecked }),
                                    )
                                }
                            }

                            // Tabs + Interactive group-hover / focus-within / open zero-rerender card
                            Card(test_id: "interactive-card", class: "gap-4 p-5") {
                                Node(class: "flex-row items-center justify-between gap-2") {
                                    Text("Zero-Rerender Interactive States", class: "text-lg font-semibold text-card-foreground")
                                    Badge(label: "0-alloc cascade", variant: BadgeVariant::Neutral, subtle: true)
                                }
                                Node(
                                    test_id: "group-demo-card",
                                    class: "group flex-col gap-3 p-4 rounded-lg bg-surface border border-border hover:border-primary focus-within:ring-2 focus-within:ring-ring open:bg-accent/40",
                                    aria: AriaProps::new().expanded(move || {
                                        Some(if panel_open.get() { AriaTriState::True } else { AriaTriState::False })
                                    }),
                                ) {
                                    Node(class: "flex-row items-center justify-between gap-2") {
                                        Text(
                                            "Hover or focus inside this group card",
                                            class: "text-sm font-semibold text-foreground group-hover:text-primary",
                                        )
                                        Button(
                                            variant: ButtonVariant::Outline,
                                            size: ButtonSize::Sm,
                                            on_press: move |()| panel_open.set(!panel_open.get()),
                                        ) {
                                            Text(move || if panel_open.get() { "State: Open" } else { "State: Closed" })
                                        }
                                    }
                                    Input(
                                        placeholder: "Focus here to trigger focus-within:ring-2 on parent",
                                        value: "",
                                    )
                                }
                                TabsRoot(default_value: "tokens") {
                                    TabList {
                                        TabTrigger(value: "tokens") { "Tokens" }
                                        TabTrigger(value: "recipes") { "Recipes" }
                                        TabTrigger(value: "scopes") { "Scopes" }
                                    }
                                    TabPanel(
                                        value: "tokens",
                                        children: ChildrenFn::new(|| {
                                            Text("44 built-in SemanticColor roles resolved in O(1) with ThemeStyleCache reuse.")
                                                .class(tw!("text-sm text-muted-foreground"))
                                        }),
                                    )
                                    TabPanel(
                                        value: "recipes",
                                        children: ChildrenFn::new(|| {
                                            Text("Multi-part slot recipes compile at build time with O(1) bitmask merge.")
                                                .class(tw!("text-sm text-muted-foreground"))
                                        }),
                                    )
                                    TabPanel(
                                        value: "scopes",
                                        children: ChildrenFn::new(|| {
                                            Text("Nested ScopedTheme subtrees isolate polarity and custom CSS @theme overrides.")
                                                .class(tw!("text-sm text-muted-foreground"))
                                        }),
                                    )
                                }
                            }
                        }

                        // Row 2: Nested ScopedTheme isolation cards
                        Node(class: "grid grid-cols-2 gap-4 w-full") {
                            ScopedTheme(override_with: StylePreset::Shadcn.override_for(true)) {
                                Card(test_id: "isolated-dark-card", class: "gap-3 p-5") {
                                    Node(class: "flex-row items-center justify-between gap-2") {
                                        Text("Isolated Dark ScopedTheme", class: "text-lg font-semibold text-card-foreground")
                                        Badge(label: "Shadcn Dark", variant: BadgeVariant::Accent)
                                    }
                                    Text(
                                        "Stays dark monochrome Zinc even when the outer page is Light — zero prop drilling.",
                                        class: "text-sm text-muted-foreground",
                                    )
                                    Node(class: "flex-row items-center gap-2 pt-1") {
                                        Button(variant: ButtonVariant::Primary, size: ButtonSize::Sm) { "Deploy" }
                                        Button(variant: ButtonVariant::Outline, size: ButtonSize::Sm) { "Inspect" }
                                    }
                                }
                            }

                            ScopedTheme(override_with: custom_emerald) {
                                Card(test_id: "isolated-css-card", class: "gap-3 p-5") {
                                    Node(class: "flex-row items-center justify-between gap-2") {
                                        Text("Pasted shadcn css_theme!", class: "text-lg font-semibold text-card-foreground")
                                        Badge(label: "Midnight Emerald", variant: BadgeVariant::Accent)
                                    }
                                    Text(
                                        "Parsed from standard CSS custom properties at compile time with zero runtime CSS parsing.",
                                        class: "text-sm text-muted-foreground",
                                    )
                                    Node(class: "flex-row items-center gap-2 pt-1") {
                                        Button(variant: ButtonVariant::Primary, size: ButtonSize::Sm) { "Launch" }
                                        Button(variant: ButtonVariant::Secondary, size: ButtonSize::Sm) { "Docs" }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn parse_preset(s: &str) -> StylePreset {
    match s {
        "shadcn" => StylePreset::Shadcn,
        "editorial" => StylePreset::Editorial,
        "soft" => StylePreset::Soft,
        "high-contrast" => StylePreset::HighContrast,
        _ => StylePreset::Precision,
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut preset = StylePreset::Precision;
    let mut dark = false;
    let mut emit_html: Option<String> = None;
    let mut emit_ppm: Option<String> = None;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--dark" => dark = true,
            "--preset" if i + 1 < args.len() => {
                preset = parse_preset(&args[i + 1]);
                i += 1;
            }
            "--emit-html" if i + 1 < args.len() => {
                emit_html = Some(args[i + 1].clone());
                i += 1;
            }
            "--emit-ppm" if i + 1 < args.len() => {
                emit_ppm = Some(args[i + 1].clone());
                i += 1;
            }
            _ => {}
        }
        i += 1;
    }

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        StylingShowcase::builder()
            .initial_preset(preset)
            .initial_dark(dark)
            .build()
    });
    let mut headless = HeadlessBackend::new();
    headless.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: 1200.0, height: 860.0, scale_factor: 1.0 },
    );
    if let Err(err) = surface.commit_to(FrameId(1), &mut headless) {
        eprintln!("headless commit failed: {err:?}");
        std::process::exit(1);
    }

    println!(
        "Mounted StylingShowcase (preset={:?}, dark={dark}): {} live nodes",
        preset,
        surface.store().live_nodes().count()
    );

    if let Some(ref html_path) = emit_html {
        #[cfg(feature = "web")]
        {
            let mut web = nativeview::backends::web::WebBackend::new();
            nativeview::modules::button_web::register(web.table_registry_mut());
            nativeview::modules::toggle_web::register(web.table_registry_mut());
            nativeview::modules::checkbox_web::register(web.table_registry_mut());
            nativeview::modules::web_html_web::register_web_html_systems(web.table_registry_mut());
            web.register_table_system(nativeview::modules::text_input_web::TextInputWebSystem::new());
            let bg_hex = preset.theme_values(dark).color(SemanticColor::Background).hex();
            let doc = web.render_ssr_document(
                surface.store(),
                &nativeview::backends::web::SsrDocumentOptions {
                    title: "NativeView Styling Showcase".to_owned(),
                    head_extra: Some(format!(
                        "<style>html,body{{margin:0;padding:0;width:100%;height:100%;background:{bg_hex};font-family:system-ui,-apple-system,sans-serif;}}body>.nv{{min-height:100%;}}</style>"
                    )),
                    ..Default::default()
                },
            );
            if let Err(err) = std::fs::write(html_path, doc) {
                eprintln!("failed to write {html_path}: {err}");
                std::process::exit(1);
            }
            println!("Wrote Web SSR HTML to {html_path}");
        }
        #[cfg(not(feature = "web"))]
        {
            eprintln!("--emit-html `{html_path}` requires `--features web`");
            std::process::exit(1);
        }
    }

    if let Some(ref ppm_path) = emit_ppm {
        #[cfg(feature = "desktop")]
        {
            use nativeview::backends::skia::gpu::GpuSurfaceBackend;
            use nativeview::backends::skia::{CpuSkiaSurface, PixelBuffer, SkiaBackend};
            let mut skia = SkiaBackend::new();
            nativeview::modules::button_skia::register(skia.table_registry_mut());
            nativeview::modules::toggle_skia::register(skia.table_registry_mut());
            nativeview::modules::checkbox_skia::register(skia.table_registry_mut());
            skia.register_table_system(nativeview::modules::text_input_skia::TextInputSkiaSystem::new());
            skia.set_viewport(
                SurfaceId::ROOT,
                Viewport { width: 1200.0, height: 860.0, scale_factor: 1.0 },
            );
            if let Err(err) = skia.commit(surface.store(), surface.last_changes()) {
                eprintln!("skia commit failed: {err:?}");
                std::process::exit(1);
            }
            let clear = preset.theme_values(dark).color(SemanticColor::Background);
            let mut cpu = match CpuSkiaSurface::new_with_scale(1200, 860, 1.0) {
                Ok(c) => c,
                Err(err) => {
                    eprintln!("skia surface init failed: {err:?}");
                    std::process::exit(1);
                }
            };
            let (scene, registry) = skia.scene_paint_parts();
            if let Err(err) = cpu.render_scene_cached_with_plugins(
                scene,
                1.0,
                clear,
                Some((surface.store(), registry)),
            ) {
                eprintln!("skia render failed: {err:?}");
                std::process::exit(1);
            }
            let mut buf = PixelBuffer::new(1200, 860);
            if let Err(err) = cpu.copy_to_pixel_buffer(&mut buf) {
                eprintln!("skia readback failed: {err:?}");
                std::process::exit(1);
            }
            let mut ppm = Vec::with_capacity(32 + 1200 * 860 * 3);
            ppm.extend_from_slice(b"P6\n1200 860\n255\n");
            for y in 0..860u32 {
                for x in 0..1200u32 {
                    let (r, g, b) = buf.get_rgb(x, y).unwrap_or((0, 0, 0));
                    ppm.push(r);
                    ppm.push(g);
                    ppm.push(b);
                }
            }
            if let Err(err) = std::fs::write(ppm_path, ppm) {
                eprintln!("failed to write {ppm_path}: {err}");
                std::process::exit(1);
            }
            println!("Wrote Skia PPM to {ppm_path}");
        }
        #[cfg(not(feature = "desktop"))]
        {
            eprintln!("--emit-ppm `{ppm_path}` requires `--features desktop`");
            std::process::exit(1);
        }
    }
}
