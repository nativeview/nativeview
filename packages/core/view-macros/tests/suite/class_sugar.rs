//! Tests for string-literal `class: "..."` sugar in `view!`.

use nativeview_abi::{ColorRgba, Dimension, FlexAlign, FlexDirection};
use nativeview_style::{tw, IntoStyleSpec, SemanticColor, StyleEnv, StyleSpec, ThemeValues};
use nativeview_view::prelude::*;

/// Minimal test element accepting `.class(impl IntoStyleSpec)` so `view!` `class: "..."`
/// lowering can be verified end-to-end with `nativeview_style::tw!`.
struct StyledBox {
    spec: StyleSpec,
}

impl StyledBox {
    fn builder() -> Self {
        Self {
            spec: StyleSpec::Empty,
        }
    }

    fn class(mut self, spec: impl IntoStyleSpec) -> Self {
        self.spec = self.spec.merge(spec.into_style_spec());
        self
    }
}

#[component]
fn SugarButton(
    #[prop(default)] label: TextProp,
    #[prop(default)] class: StyleSpec,
) -> impl View {
    let _ = (label, class);
    Node::new()
}

#[component]
fn RequiredClassCard(class: StyleSpec) -> impl View {
    let _ = class;
    Node::new()
}

#[test]
fn view_class_string_literal_lowers_to_tw_and_dynamic_expr_passes_through() {
    let literal_box = view! {
        StyledBox(class: "flex-row items-center gap-2 px-4 rounded-lg bg-primary")
    };
    assert!(literal_box.spec.is_theme_dependent());
    let theme = ThemeValues::light();
    let env = StyleEnv::default();
    let resolved = literal_box.spec.resolve(&theme, &env);
    assert_eq!(resolved.layout().flex_direction, FlexDirection::Row);
    assert_eq!(resolved.layout().align_items, FlexAlign::Center);
    assert_eq!(resolved.layout().gap, 8.0);
    assert_eq!(resolved.layout().padding.left, 16.0);
    assert_eq!(resolved.style().background, theme.color(SemanticColor::Primary));

    // Dynamic `class: expr` (including tuples & Option) passes through untouched to `.class(...)`.
    let active = true;
    let dynamic_box = view! {
        StyledBox(class: (
            tw!("flex-col p-[8px]"),
            active.then(|| tw!("bg-[#2563eb]")),
        ))
    };
    let d_resolved = dynamic_box.spec.resolve(&theme, &env);
    assert_eq!(d_resolved.layout().flex_direction, FlexDirection::Column);
    assert_eq!(d_resolved.layout().padding.left, 8.0);
    assert_eq!(d_resolved.style().background, ColorRgba::rgb(0x25, 0x63, 0xeb));

    // `#[component]` taking optional or required `class: StyleSpec` lowers `class: "w-full"`
    // cleanly to `.class(::nativeview_style::tw!("w-full"))`.
    let btn: SugarButton = view! { SugarButton(label: "Save", class: "w-full") };
    let _ = btn;
    let card_builder = view! { RequiredClassCard(class: "w-full h-[40px]") };
    let card: RequiredClassCard = card_builder.build();
    let _ = card;

    // Verify `tw!("w-full")` resolves to 100% width.
    let w_full = tw!("w-full").resolve(&theme, &env);
    assert_eq!(w_full.layout().width, Dimension::Percent(100.0));
}
