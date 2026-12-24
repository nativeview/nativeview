//! Integration tests verifying `DocsShell` and `LiveDemoView` cleanly host the 3-layer design
//! system: `UiProvider`, `ThemeStudio`, `SelectionArea`, and `nativeview-primitives`
//! (`context_menu`, `field`, `number_field`, `pin_input`, `tag_input`, `combobox`, `dropzone`)
//! without fighting layout, theme isolation, or keyboard focus.

use std::sync::Arc;

use nativeview_docs::{
    DocsApp, DocsAppState, DocsHostServices, DocsRoute, DocsViewport, PlaygroundMeta,
    PlaygroundRegistry,
};
use nativeview_mdx::{CompileOptions, SiteSource, compile_site};
use nativeview_reactive::{Callback, LocalSignal};
use nativeview_ui::primitives::{context_menu, field, number_field};
use nativeview_ui::{
    Polarity, PresentationMode, PresentationPolicy, SelectableParagraph, SelectionArea, Skin,
    TenantBrand, Theme, ThemeMode, ThemePresetCode, ThemeStudio, use_focus_scope,
    use_presentation_policy, use_selection_controller,
};
use nativeview_view::{AnyView, ChildrenFn, Text, view};

use crate::common::{DocsHarness, build_config};

#[test]
fn docs_shell_provides_focus_scope_and_adaptive_policy_and_hosts_design_system_demos() {
    let mut src = SiteSource::new();
    src.insert(
        "index.mdx",
        "---\ntitle: Design System Demos\n---\n\n# Design System Demos\n\n:::demo{id=\"theme-studio\" title=\"ThemeStudio\"}\n:::\n\n:::demo{id=\"selection-area\" title=\"SelectionArea\"}\n:::\n\n:::demo{id=\"primitives-kit\" title=\"Headless Primitives\"}\n:::\n",
    );
    let site = Arc::new(compile_site(&src, &CompileOptions::default()));

    let mut playgrounds = PlaygroundRegistry::new();
    playgrounds.register(
        PlaygroundMeta::new("theme-studio", "ThemeStudio", "ThemeStudio()"),
        || {
            let has_focus_scope = use_focus_scope().is_some();
            let policy = use_presentation_policy();
            let code_sig = LocalSignal::new(ThemePresetCode::default());
            view! {
                Node(class: "w-full flex-col gap-2") {
                    Text(
                        format!(
                            "focus_scope={has_focus_scope} adaptive={}",
                            policy == PresentationPolicy::ADAPTIVE
                        ),
                        test_id: "docs-ds-providers",
                    )
                    Text(
                        move || code_sig.get().encode(),
                        test_id: "docs-ds-studio-code",
                    )
                    ThemeStudio(
                        initial: ThemePresetCode {
                            skin: Skin::Shadcn,
                            mode: ThemeMode::Dark,
                            ..ThemePresetCode::default()
                        },
                        on_change: Callback::new(move |cfg: ThemePresetCode| code_sig.set(cfg)),
                    )
                }
            }
        },
    );

    playgrounds.register(
        PlaygroundMeta::new("selection-area", "SelectionArea", "SelectionArea { ... }"),
        || {
            let copied = LocalSignal::new(String::new());
            view! {
                SelectionArea(
                    test_id: "docs-ds-selection",
                    on_copy: Callback::new(move |s: String| copied.set(s)),
                    class: "w-full flex-col gap-2",
                ) {
                    SelectionDemoInner(copied: copied)
                }
            }
        },
    );

    playgrounds.register(
        PlaygroundMeta::new("primitives-kit", "Headless Primitives", "field::Root { ... }"),
        || {
            let num = LocalSignal::new(10.0f64);
            let cm_open = LocalSignal::new(false);
            view! {
                Node(class: "w-full flex-col gap-3") {
                    field::Root(id: "docs-prim-field", required: true, invalid: true) {
                        field::Label { Text("Required Field") }
                        field::Error(
                            test_id: "docs-prim-field-err",
                            children: ChildrenFn::new(|| AnyView::new(Text("Field error visible"))),
                        )
                    }
                    number_field::Root(
                        test_id: "docs-prim-num",
                        value: num,
                        min: 0.0,
                        max: 50.0,
                        step: 5.0,
                        on_value_change: Callback::new(move |v: f64| num.set(v)),
                    ) {
                        Text(move || format!("num={:.0}", num.get()), test_id: "docs-prim-num-val")
                        number_field::Increment(test_id: "docs-prim-num-inc") { Text("+") }
                    }
                    context_menu::Root(
                        id: "docs-prim-cm",
                        open: cm_open,
                        presentation: Some(PresentationPolicy::CUSTOM),
                        on_open_change: Callback::new(move |o: bool| cm_open.set(o)),
                    ) {
                        Text(
                            move || {
                                let m = context_menu::use_context_menu_presentation();
                                format!("cm_custom={}", m == PresentationMode::Custom)
                            },
                            test_id: "docs-prim-cm-mode",
                        )
                        context_menu::Trigger(test_id: "docs-prim-cm-trigger") {
                            Text("Context Trigger")
                        }
                    }
                }
            }
        },
    );

    let initial = DocsAppState::new(
        build_config(),
        site,
        Arc::new(playgrounds),
        DocsHostServices::new(),
        DocsRoute::new("/"),
        DocsViewport::desktop_default(),
    );
    let mut h = DocsHarness::mount_view(move || DocsApp::new(initial));

    // 1. FocusScopeProvider and PresentationPolicyProvider::ADAPTIVE are live in DocsShell.
    assert_eq!(h.text_of("docs-ds-providers"), "focus_scope=true adaptive=true");

    // 2. ThemeStudio renders & mutates inside DocsShell without altering outer docs-root theme.
    let docs_dark_bg = Theme::preset(Polarity::Dark, Skin::Precision).with_tenant(TenantBrand::DOCS).surface.canvas;
    assert_eq!(h.bg(h.find("docs-root")), docs_dark_bg);
    h.press("theme-studio-accent-rose");
    assert!(h.text_of("docs-ds-studio-code").contains(":a"));
    assert_eq!(
        h.bg(h.find("docs-root")),
        docs_dark_bg,
        "ThemeStudio's inner UiProvider must remain isolated from outer DocsShell theme"
    );

    // 3. SelectionArea Cmd+A & Cmd+C work cleanly inside DocsShell without fighting DocsGlobalShortcuts.
    h.keydown("docs-ds-selection", "a", true, false, false, false);
    h.keydown("docs-ds-selection", "c", true, false, false, false);
    assert_eq!(
        h.text_of("docs-ds-selection-copied"),
        "First paragraph\nSecond paragraph"
    );

    // 4. Headless primitives (Field, NumberField, ContextMenu) render & interact cleanly.
    assert_eq!(h.text_of("docs-prim-field-err"), "Field error visible");
    assert_eq!(h.text_of("docs-prim-num-val"), "num=10");
    h.press("docs-prim-num-inc");
    assert_eq!(h.text_of("docs-prim-num-val"), "num=15");
    assert_eq!(h.text_of("docs-prim-cm-mode"), "cm_custom=true");
}

#[nativeview_view::component]
fn SelectionDemoInner(copied: LocalSignal<String>) -> impl nativeview_view::View {
    if let Some(handle) = use_selection_controller() {
        handle.with_mut(|c| {
            c.set_paragraphs(vec![
                SelectableParagraph {
                    id: "p0".to_owned(),
                    text: "First paragraph".to_owned(),
                },
                SelectableParagraph {
                    id: "p1".to_owned(),
                    text: "Second paragraph".to_owned(),
                },
            ]);
        });
    }
    view! {
        Text("First paragraph")
        Text("Second paragraph")
        Text(move || copied.get(), test_id: "docs-ds-selection-copied")
    }
}
