//! Compiled source for the code blocks on `docs/content/guides/primitives.mdx`.

use nativeview_reactive::{Callback, Signal};
use nativeview_tables::tables::Visual;
use nativeview_ui::prelude::*;
use nativeview_ui::primitives::use_hover_intent;
use nativeview_view::{AnyView, Node, Text, View, component, table_fn, view};

// region: presentation_modifiers
#[component]
pub fn LampSwitch() -> impl View {
    view! {
        Switch(
            test_id: "lamp",
            with: || table_fn(|tx, node| {
                tx.edit::<Visual>(node).z_index(Some(4));
            }),
            action: ToggleAction::from_modifier(|| {
                table_fn(|tx, node| {
                    tx.edit::<Visual>(node).opacity(1.0);
                })
            }),
        )
    }
}
// endregion: presentation_modifiers

// region: presentation_policy
pub fn app_presentation_policy() -> PresentationPolicy {
    PresentationPolicy::custom()
        .on_ios(PresentationMode::Native)
        .on_macos(PresentationMode::NativePopup)
        .on_compact(PresentationMode::NativePopup)
        .on_skia(PresentationMode::Custom)
}

#[component]
pub fn AdaptiveShell(children: AnyView) -> impl View {
    PresentationPolicyProvider::builder()
        .policy(app_presentation_policy())
        .children(children)
        .build()
}

pub fn resolved_mode_label() -> &'static str {
    match use_presentation_mode(None, PresentationCaps::ALL) {
        PresentationMode::Custom => "Custom",
        PresentationMode::NativePopup => "NativePopup",
        PresentationMode::Native => "Native",
    }
}
// endregion: presentation_policy

// region: hover_intent
#[component]
pub fn HoverPreview() -> impl View {
    let open = Signal::new(false);
    let intent = use_hover_intent(
        move || open.get(),
        || (300, 150),
        Callback::new(move |next| open.set(next)),
    );
    let trigger = intent.bind_trigger(Node::new()).child(Text("Details"));
    view! {
        {trigger}
        if open.get() {
            {intent.bind_content(Node::new()).child(Text("Preview body"))}
        }
    }
}
// endregion: hover_intent

// region: hybrid_view
// Define props/events in src/spec.rs with #[nv_hybrid_view(name = "FilterSheet")],
// build the view tree with `nativeview_primitives`, and run:
//   cargo nv codegen export src/spec.rs --target swiftui,compose,flutter,web,rn --out generated/export
#[component]
pub fn FilterSheet(open: Signal<bool>) -> impl View {
    view! {
        PresentationPolicyProvider(policy: PresentationPolicy::ADAPTIVE) {
            Sheet(
                open: open,
                edge: SheetEdge::Trailing,
                title: "Filters",
                on_open_change: move |next| open.set(next),
            ) {
                Text("Active filters")
            }
        }
    }
}
// endregion: hybrid_view
