//! Interactive Design System & [`ThemeStudio`] showcase card for Kitchen Sink (`OverviewSection`):
//! embeds [`ThemeStudio`] with live `nv1:...` [`ThemePresetCode`] readout, lossless decode
//! verification badge, and toast feedback on copy.

use nativeview_reactive::{Callback, LocalSignal};
use nativeview_ui::{
    use_toast, Badge, BadgeVariant, PresentationPresetKey, ScaledRow, Skin, ThemeMode,
    ThemePresetCode, ThemeStudio, ToastOptions, ToastVariant, UiDensity,
};
use nativeview_view::{component, view, Prop, View};

use crate::i18n_copy::copy;
use crate::sections::DemoStage;

/// Interactive `ThemeStudio` showcase with live `nv1:...` `ThemePresetCode` readout.
#[component]
pub fn ThemeStudioCard(pseudo: Prop<bool>) -> impl View {
    let pseudo = pseudo.into_copy();
    let toast = use_toast();
    let initial = ThemePresetCode {
        skin: Skin::Shadcn,
        mode: ThemeMode::System,
        high_contrast: false,
        density: UiDensity::Comfortable,
        radius_px: 8,
        accent: None,
        presentation: PresentationPresetKey::Adaptive,
    };
    let active_code = LocalSignal::new(initial);
    let last_copied = LocalSignal::new(String::new());

    view! {
        DemoStage(
            test_id: "ks-theme-studio-card",
            title: move || Some(copy("Design System & ThemeStudio", pseudo.get())),
            description: move || Some(copy(
                "Edit preset, appearance, radius, OKLCH accent, density, and PresentationPolicy inside an isolated UiProvider preview with live nv1:... ThemePresetCode export.",
                pseudo.get(),
            )),
        ) {
            ScaledRow(justify: "space-between", align: "center") {
                Node(class: "flex-row flex-wrap items-center gap-2 min-w-0") {
                    Text(
                        "Active Preset Code:",
                        class: "text-xs font-semibold text-muted-foreground",
                    )
                    Text(
                        move || active_code.get().encode(),
                        test_id: "ks-theme-studio-code",
                        class: "text-xs font-mono font-semibold text-foreground break-all select-text",
                    )
                }
                Badge(
                    test_id: "ks-theme-studio-roundtrip",
                    label: move || {
                        let encoded = active_code.get().encode();
                        match ThemePresetCode::decode(&encoded) {
                            Ok(decoded) if decoded.encode() == encoded => {
                                format!("nv1 valid · {}", decoded.presentation.as_str())
                            }
                            _ => "nv1 decode error".to_owned(),
                        }
                    },
                    variant: BadgeVariant::Success,
                )
            }

            Node(
                test_id: "ks-theme-studio-host",
                class: "w-full min-w-0 rounded-lg border border-border bg-background",
            ) {
                ThemeStudio(
                    initial: initial,
                    on_change: Callback::new(move |cfg: ThemePresetCode| {
                        active_code.set(cfg);
                    }),
                    on_copy: Callback::new(move |snippet: String| {
                        last_copied.set(snippet.clone());
                        toast.push(
                            ToastOptions::new("Preset Export Ready")
                                .with_description(snippet)
                                .with_variant(ToastVariant::Success),
                        );
                    }),
                )
            }

            if !last_copied.with(String::is_empty) {
                Text(
                    move || format!("Last exported snippet ({} chars)", last_copied.with(String::len)),
                    test_id: "ks-theme-studio-copy-status",
                    class: "text-xs text-muted-foreground",
                )
            }
        }
    }
}
