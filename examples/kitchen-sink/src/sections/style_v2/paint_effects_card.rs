//! Pillar 5b showcase (S8 + S9): Skew transforms (`skew-x-6`, `-skew-y-3`), conic gradients
//! (`bg-conic` wheel + `bg-conic-[from_45deg,...]` hard-stop 4-quadrant swatch), all 5
//! `text-decoration-style` lines, the color, thickness and offset of lines, `mix-blend-*`
//! overlapping discs, and alpha/radial/luminance `mask-*` cards.

use nativeview_store::Length;
use nativeview_style::{tw, StyleSpec, TypedStyle};
use nativeview_tables::tables::TextDecoration;
use nativeview_ui::{use_theme, AttributedText, TextSpan};
use nativeview_view::{component, view, Prop, View};

use crate::i18n_copy::copy;
use crate::sections::DemoStage;

/// An inline run with a line of its own color, thickness and offset.
fn wrapped_link() -> TypedStyle {
    TypedStyle::new()
        .text_decoration(TextDecoration::UNDERLINE)
        .text_decoration_color(use_theme().text.link)
        .text_decoration_thickness(Length::points(2.0))
        .text_underline_offset(Length::points(4.0))
}

#[component]
pub fn PaintEffectsCard(pseudo: Prop<bool>) -> impl View {
    let pseudo = pseudo.into_copy();

    view! {
        DemoStage(
            test_id: "ks-style-v2-paint-effects",
            title: move || Some(copy("5. Skew, Conic Gradients, Decorations, Blend Modes & Masks", pseudo.get())),
            description: move || Some(copy(
                "2D skew transforms, conic color wheel & hard-stop quadrants, 5 text decoration styles, their color, thickness and offset, mix-blend-{multiply,screen,difference}, and mask-{b-from-40%,radial,luminance}.",
                pseudo.get(),
            )),
        ) {
            // 1. Skew badges + Conic gradients
            Node(class: "w-full flex-row flex-wrap items-center gap-4") {
                Node(
                    test_id: "ks-style-v2-skew-x",
                    class: "skew-x-6 px-3 py-1.5 rounded-md bg-primary",
                ) {
                    Text("skew-x-6", class: "text-xs font-mono font-semibold text-primary-foreground")
                }
                Node(
                    test_id: "ks-style-v2-skew-y",
                    class: "-skew-y-3 px-3 py-1.5 rounded-md bg-accent border border-border",
                ) {
                    Text("-skew-y-3", class: "text-xs font-mono font-semibold text-accent-foreground")
                }

                // Smooth conic color wheel
                Node(class: "flex-row items-center gap-2") {
                    Node(
                        test_id: "ks-style-v2-conic-wheel",
                        class: "w-14 h-14 rounded-full bg-conic from-red-500 via-emerald-500 to-blue-500 border border-border",
                    ) {}
                    Text("bg-conic wheel", class: "text-xs font-mono text-muted-foreground")
                }

                // Hard-stop 4-quadrant conic swatch from 45deg
                Node(class: "flex-row items-center gap-2") {
                    Node(
                        test_id: "ks-style-v2-conic-quads",
                        class: "w-14 h-14 rounded-lg bg-conic-[from_45deg,#ef4444_0%,#ef4444_25%,#f59e0b_25%,#f59e0b_50%,#10b981_50%,#10b981_75%,#3b82f6_75%,#3b82f6_100%] border border-border",
                    ) {}
                    Text("bg-conic-[from_45deg]", class: "text-xs font-mono text-muted-foreground")
                }
            }

            // 2. All 5 text-decoration-style rows
            Node(
                test_id: "ks-style-v2-decorations",
                class: "w-full flex-row flex-wrap items-center gap-4 p-3 rounded-lg bg-surface border border-border",
            ) {
                Text("decoration-solid", class: "text-sm font-medium text-foreground underline decoration-solid")
                Text("decoration-double", class: "text-sm font-medium text-foreground underline decoration-double")
                Text("decoration-dotted", class: "text-sm font-medium text-foreground underline decoration-dotted")
                Text("decoration-dashed", class: "text-sm font-medium text-foreground underline decoration-dashed")
                Text("decoration-wavy", class: "text-sm font-medium text-destructive underline decoration-wavy")
            }

            // Color, thickness and offset of the lines
            Node(
                test_id: "ks-style-v2-decoration-lines",
                class: "w-full flex-row flex-wrap items-center gap-4 p-3 rounded-lg bg-surface border border-border",
            ) {
                Text("jumpy color", class: "text-sm font-medium text-foreground underline decoration-red-500 hover:decoration-blue-500")
                Text("jumpy thickness", class: "text-sm font-medium text-foreground underline decoration-4")
                Text("jumpy offset", class: "text-sm font-medium text-foreground underline underline-offset-4")
                Text("jumpy highlight", class: "text-sm font-medium text-foreground underline decoration-yellow-500/50 decoration-[8px] -underline-offset-4")
                Text("double", class: "text-sm font-medium text-foreground underline decoration-double decoration-emerald-500 decoration-2 underline-offset-2")
                Text("dashed", class: "text-sm font-medium text-foreground underline decoration-dashed decoration-blue-500 decoration-2 underline-offset-4")
                Text("dotted", class: "text-sm font-medium text-foreground underline decoration-dotted decoration-blue-500 decoration-2 underline-offset-4")
                Text("wavy", class: "text-sm font-medium text-foreground underline decoration-wavy decoration-destructive decoration-2 underline-offset-4")
                Text("struck out", class: "text-sm font-medium text-foreground line-through decoration-red-500 decoration-2")
                AttributedText(font_size: 14.0, nv_style: TypedStyle::new().width_px(160.0)) {
                    TextSpan(text: "A paragraph with ")
                    TextSpan(text: "a link that wraps onto the next line", nv_style: wrapped_link())
                    TextSpan(text: " inside.")
                }
            }

            // 3. Mix-blend-mode overlapping discs (`multiply`, `screen`, `difference`)
            Node(
                test_id: "ks-style-v2-blend-row",
                class: "w-full grid grid-cols-[repeat(auto-fit,minmax(160px,1fr))] gap-3",
            ) {
                BlendSample(
                    test_id: "ks-style-v2-blend-multiply",
                    label: "mix-blend-multiply",
                    stage_class: tw!("w-full h-16 rounded-md bg-white relative flex-row items-center justify-center overflow-hidden"),
                    red_disc: tw!("w-9 h-9 rounded-full bg-red-500 mix-blend-multiply"),
                    blue_disc: tw!("w-9 h-9 rounded-full bg-blue-500 -ml-3 mix-blend-multiply"),
                    green_disc: tw!("w-9 h-9 rounded-full bg-emerald-500 -ml-3 mix-blend-multiply"),
                )
                BlendSample(
                    test_id: "ks-style-v2-blend-screen",
                    label: "mix-blend-screen",
                    stage_class: tw!("w-full h-16 rounded-md bg-zinc-900 relative flex-row items-center justify-center overflow-hidden"),
                    red_disc: tw!("w-9 h-9 rounded-full bg-red-500 mix-blend-screen"),
                    blue_disc: tw!("w-9 h-9 rounded-full bg-blue-500 -ml-3 mix-blend-screen"),
                    green_disc: tw!("w-9 h-9 rounded-full bg-emerald-500 -ml-3 mix-blend-screen"),
                )
                BlendSample(
                    test_id: "ks-style-v2-blend-difference",
                    label: "mix-blend-difference",
                    stage_class: tw!("w-full h-16 rounded-md bg-zinc-800 relative flex-row items-center justify-center overflow-hidden"),
                    red_disc: tw!("w-9 h-9 rounded-full bg-red-500 mix-blend-difference"),
                    blue_disc: tw!("w-9 h-9 rounded-full bg-blue-500 -ml-3 mix-blend-difference"),
                    green_disc: tw!("w-9 h-9 rounded-full bg-emerald-500 -ml-3 mix-blend-difference"),
                )
            }

            // 4. Mask showcase (`mask-b-from-40%`, `mask-radial`, `mask-luminance`)
            Node(
                test_id: "ks-style-v2-mask-row",
                class: "w-full grid grid-cols-[repeat(auto-fit,minmax(160px,1fr))] gap-3",
            ) {
                Node(class: "flex-col gap-1.5 p-2.5 rounded-lg bg-surface border border-border") {
                    Node(
                        test_id: "ks-style-v2-mask-b",
                        class: "w-full h-16 rounded-md bg-conic from-indigo-500 via-sky-500 to-emerald-500 mask-b-from-40% flex-row items-center justify-center",
                    ) {
                        Text("Fade Bottom", class: "text-xs font-bold text-white")
                    }
                    Text("mask-b-from-40%", class: "text-xs font-mono text-muted-foreground")
                }

                Node(class: "flex-col gap-1.5 p-2.5 rounded-lg bg-surface border border-border") {
                    Node(
                        test_id: "ks-style-v2-mask-radial",
                        class: "w-full h-16 rounded-md bg-conic from-rose-500 via-amber-500 to-violet-500 mask-radial flex-row items-center justify-center",
                    ) {
                        Text("Radial Vignette", class: "text-xs font-bold text-white")
                    }
                    Text("mask-radial", class: "text-xs font-mono text-muted-foreground")
                }

                Node(class: "flex-col gap-1.5 p-2.5 rounded-lg bg-surface border border-border") {
                    Node(
                        test_id: "ks-style-v2-mask-luminance",
                        class: "w-full h-16 rounded-md bg-conic from-emerald-500 via-cyan-500 to-blue-600 mask-luminance mask-b-from-white mask-b-to-black flex-row items-center justify-center",
                    ) {
                        Text("Luminance Fade", class: "text-xs font-bold text-white")
                    }
                    Text("mask-luminance", class: "text-xs font-mono text-muted-foreground")
                }
            }
        }
    }
}

#[component]
fn BlendSample(
    test_id: &'static str,
    label: &'static str,
    stage_class: StyleSpec,
    red_disc: StyleSpec,
    blue_disc: StyleSpec,
    green_disc: StyleSpec,
) -> impl View {
    view! {
        Node(
            test_id: test_id,
            class: "flex-col gap-1.5 p-2.5 rounded-lg bg-surface border border-border",
        ) {
            Node(class: stage_class) {
                Node(class: red_disc) {}
                Node(class: blue_disc) {}
                Node(class: green_disc) {}
            }
            Text(label, class: "text-xs font-mono text-muted-foreground")
        }
    }
}
