//! Tests for string-literal `class: "..."` sugar in `view!`.

use std::cell::RefCell;

use nativeview_abi::{ColorRgba, Dimension, FlexAlign, FlexDirection, FrameId, SurfaceId};
use nativeview_style::{tw, IntoStyleSpec, SemanticColor, StyleEnv, StyleSpec, ThemeValues};
use nativeview_view::prelude::*;
use nativeview_view::{ChildTarget, MountCx};

thread_local! {
    /// The `class` of the element that was mounted last.
    static CLASS: RefCell<StyleSpec> = const { RefCell::new(StyleSpec::Empty) };
}

/// Mounts `view` and returns the class that reached its element.
fn mounted_class<V: View + 'static>(view: impl Fn() -> V + 'static) -> StyleSpec {
    CLASS.take();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, view);
    surface.reconcile(FrameId(1));
    CLASS.take()
}

/// An element of an app with a `.class(impl IntoStyleSpec)` of its own.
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

impl View for StyledBox {
    fn mount(self, _cx: &mut MountCx<'_>, _target: &mut ChildTarget<'_>) {
        CLASS.set(self.spec);
    }
}

#[component]
fn SugarButton(
    #[prop(default)] label: TextProp,
    #[prop(default)] class: StyleSpec,
) -> impl View {
    CLASS.set(class);
    Text(label)
}

#[component]
fn RequiredClassCard(class: StyleSpec) -> impl View {
    CLASS.set(class);
    Node::new()
}

#[test]
fn view_class_string_literal_lowers_to_tw_and_dynamic_expr_passes_through() {
    let literal = mounted_class(|| {
        view! {
            StyledBox(class: "flex-row items-center gap-2 px-4 rounded-lg bg-primary")
        }
    });
    assert!(literal.is_theme_dependent());
    let theme = ThemeValues::light();
    let env = StyleEnv::default();
    let resolved = literal.resolve(&theme, &env);
    assert_eq!(resolved.layout().flex_direction, FlexDirection::Row);
    assert_eq!(resolved.layout().align_items, FlexAlign::Center);
    assert_eq!(resolved.layout().gap, 8.0);
    assert_eq!(resolved.layout().padding.left, 16.0);
    assert_eq!(resolved.style().background, theme.color(SemanticColor::Primary));

    // Dynamic `class: expr` (including tuples & Option) passes through untouched to `.class(...)`.
    let dynamic = mounted_class(|| {
        let active = true;
        view! {
            StyledBox(class: (
                tw!("flex-col p-[8px]"),
                active.then(|| tw!("bg-[#2563eb]")),
            ))
        }
    });
    let resolved = dynamic.resolve(&theme, &env);
    assert_eq!(resolved.layout().flex_direction, FlexDirection::Column);
    assert_eq!(resolved.layout().padding.left, 8.0);
    assert_eq!(resolved.style().background, ColorRgba::rgb(0x25, 0x63, 0xeb));

    // `#[component]` with an optional or a required `class: StyleSpec` gets the same.
    let button = mounted_class(|| view! { SugarButton(label: "Save", class: "w-full") });
    let card = mounted_class(|| view! { RequiredClassCard(class: "w-full h-[40px]") });
    for class in [&button, &card, &tw!("w-full")] {
        assert_eq!(class.resolve(&theme, &env).layout().width, Dimension::Percent(100.0));
    }
    assert_eq!(card.resolve(&theme, &env).layout().height, Dimension::Points(40.0));
}
