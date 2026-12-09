//! Compile-time Styling System showcase card for Kitchen Sink (`OverviewSection`):
//! demonstrates `ScopedTheme` + `StylePreset`, `RecipeThemeProvider`, `recipe!`, `class:`,
//! `slots:`, `group` + `group-hover:`, `focus-within:`, `transition-*`, and `use_token`.

use nativeview_reactive::LocalSignal;
use nativeview_style::{recipe, tw, SemanticColor, SlotRecipe};
use nativeview_ui::{
    use_theme, Badge, BadgeVariant, Button, ButtonSize, ButtonSlots, ButtonVariant, Card,
    CardSlots, CardVariant, Input, RecipeTheme, RecipeThemeProvider, ScaledRow, StylePreset,
};
use nativeview_view::{component, use_token, view, Prop, ScopedTheme, View};

use crate::i18n_copy::copy;

recipe! {
    /// Multi-part recipe for the interactive token swatch chip.
    struct SwatchRecipe {
        slots: { root, dot, label },
        base: {
            root: "flex-row items-center gap-2 px-2.5 py-1.5 rounded-md border border-border bg-surface transition-colors duration-150",
            dot: "w-3 h-3 rounded-full shrink-0",
            label: "text-xs font-semibold text-foreground",
        },
        variants: {
            tone: SwatchTone {
                Primary => { dot: "bg-primary", },
                Accent => { dot: "bg-accent border border-accent-foreground", },
                Success => { dot: "bg-success", },
                Destructive => { dot: "bg-destructive", },
            },
        },
        default_variants: {
            tone: Primary,
        },
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SwatchTone {
    Primary,
    Accent,
    Success,
    Destructive,
}

#[component]
fn TokenSwatch(tone: SwatchTone, label: &'static str) -> impl View {
    let slots = SwatchRecipe.resolve_slots(&SwatchRecipeProps { tone });
    view! {
        Node(class: slots.root) {
            Node(class: slots.dot) {}
            Text(label, class: slots.label)
        }
    }
}

/// Interactive showcase for `ScopedTheme`, `StylePreset`, `RecipeThemeProvider`, `recipe!`,
/// `class:` / `slots:`, `group-hover:`, `focus-within:`, and `use_token`.
#[component]
pub fn StylingShowcaseCard(pseudo: Prop<bool>) -> impl View {
    let pseudo = pseudo.into_copy();
    let active_preset = LocalSignal::new(StylePreset::Precision);
    let focus_draft = LocalSignal::new(String::new());

    view! {
        Card(
            test_id: "ks-styling-showcase",
            variant: CardVariant::Outlined,
            class: "p-4 gap-3",
        ) {
            ScaledRow(justify: "space-between", align: "center") {
                Text(
                    move || copy("ScopedTheme, StylePreset & Recipes", pseudo.get()),
                    class: "text-lg font-bold text-foreground",
                )
                Badge(
                    test_id: "ks-styling-active-preset",
                    label: move || format!("Preset: {}", active_preset.get().label()),
                    variant: BadgeVariant::Accent,
                )
            }

            // StylePreset selector bar
            Node(
                test_id: "ks-styling-preset-bar",
                class: "flex-row flex-wrap items-center gap-1.5",
            ) {
                for preset in StylePreset::ALL {
                    Button(
                        test_id: format!("ks-style-preset-{}", preset.id()),
                        variant: move || {
                            if active_preset.get() == preset {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Outline
                            }
                        },
                        size: ButtonSize::Sm,
                        on_press: move |()| active_preset.set(preset),
                    ) {
                        Text(preset.label())
                    }
                }
            }

            // Scoped subtree: switches both ThemeValues (ScopedTheme) and component recipes (RecipeThemeProvider)
            // without affecting the outer Kitchen Sink shell.
            {ScopedTheme::with_override(move || {
                active_preset.get().override_for(use_theme().is_dark())
            })
            .children(view! {
                RecipeThemeProvider(theme: move || RecipeTheme::for_preset(active_preset.get())) {
                    Card(
                        test_id: "ks-styling-scoped-preview",
                        variant: CardVariant::Elevated,
                        class: "w-full p-4 gap-3 bg-card border border-border",
                        slots: CardSlots {
                            root: tw!("transition-colors duration-150"),
                            ..Default::default()
                        },
                    ) {
                            // `group` + `group-hover:` card header
                            Node(
                                test_id: "ks-styling-group-banner",
                                class: "group w-full flex-row flex-wrap items-center justify-between gap-2 px-3 py-2 rounded-md bg-subtle border border-border hover:bg-primary transition-colors duration-150",
                            ) {
                                Text(
                                    "Hover this banner (group-hover:)",
                                    class: "text-sm font-semibold text-foreground group-hover:text-primary-foreground",
                                )
                                Text(
                                    move || {
                                        let c = use_token(SemanticColor::Primary);
                                        format!("primary #{:02x}{:02x}{:02x}", c.r, c.g, c.b)
                                    },
                                    test_id: "ks-styling-token-readout",
                                    class: "text-xs font-mono text-muted-foreground group-hover:text-primary-foreground",
                                )
                            }

                            // Recipe token swatches + slot-overridden Button
                            Node(class: "flex-row flex-wrap items-center gap-2") {
                                TokenSwatch(tone: SwatchTone::Primary, label: "Primary")
                                TokenSwatch(tone: SwatchTone::Accent, label: "Accent")
                                TokenSwatch(tone: SwatchTone::Success, label: "Success")
                                TokenSwatch(tone: SwatchTone::Destructive, label: "Destructive")
                                Button(
                                    test_id: "ks-styling-slot-btn",
                                    variant: ButtonVariant::Primary,
                                    size: ButtonSize::Sm,
                                    slots: ButtonSlots {
                                        label: tw!("uppercase tracking-wide"),
                                        ..Default::default()
                                    },
                                ) {
                                    Text("Slot Action")
                                }
                            }

                            // `focus-within:` container around an Input
                            Node(
                                test_id: "ks-styling-focus-within",
                                class: "w-full flex-col gap-1.5 p-2.5 rounded-md bg-surface border border-border focus-within:border-ring focus-within:ring-2 focus-within:ring-ring transition-colors duration-150",
                            ) {
                                Text(
                                    "FOCUS-WITHIN CONTAINER",
                                    class: "text-xs font-bold uppercase text-muted-foreground",
                                )
                                Input(
                                    test_id: "ks-styling-focus-input",
                                    value: focus_draft,
                                    placeholder: "Focus input to highlight enclosing container...",
                                    accessibility_label: "Focus-within demonstration input",
                                    on_change: move |v: String| focus_draft.set(v),
                                )
                            }
                    }
                }
            })}
        }
    }
}
