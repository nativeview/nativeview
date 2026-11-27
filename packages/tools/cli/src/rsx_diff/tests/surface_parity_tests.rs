//! Row-level parity: for every number-accepting attribute, a real `DioxusSurface` rendering the
//! typed `Float` / `Int` attribute value stores exactly the same `Layout` / `Visual` /
//! `Typography` rows as one rendering the CSS string `css_value` lowers it to.

use nve_components::tables::{DebugId, Layout, Typography, Visual};
use nve_dioxus::prelude::*;
use nve_store::{NodeId, NodeStore};

use super::super::attrs::lookup_patchable_attr;
use super::super::eval::TypedAttrValue as V;
use super::super::patch::css_value;

/// The attribute value a parity component renders.
#[derive(Clone)]
enum Val {
    Float(f64),
    Int(i64),
    Css(String),
}

/// One root component per attribute, rendering `view { test_id: "t", <attr>: <val> }`.
macro_rules! parity_components {
    ($($name:literal => $component:ident($attr:tt)),* $(,)?) => {
        $(
            fn $component(val: Val) -> Element {
                match val {
                    Val::Float(v) => rsx! { view { test_id: "t", $attr: v } },
                    Val::Int(v) => rsx! { view { test_id: "t", $attr: v } },
                    Val::Css(v) => rsx! { view { test_id: "t", $attr: v } },
                }
            }
        )*
        const COMPONENTS: &[(&str, fn(Val) -> Element)] = &[$(($name, $component)),*];
    };
}

parity_components! {
    "width" => width(width), "height" => height(height),
    "min-width" => min_width(min_width), "min-height" => min_height(min_height),
    "max-width" => max_width(max_width), "max-height" => max_height(max_height),
    "flex" => flex(flex), "flex-grow" => flex_grow(flex_grow), "flex-shrink" => flex_shrink(flex_shrink),
    "gap" => gap(gap), "row-gap" => row_gap("row-gap"), "column-gap" => column_gap("column-gap"),
    "padding" => padding(padding), "padding-horizontal" => padding_horizontal(padding_horizontal),
    "padding-vertical" => padding_vertical(padding_vertical), "margin" => margin(margin),
    "border-width" => border_width(border_width), "border-radius" => border_radius(border_radius),
    "opacity" => opacity(opacity), "z-index" => z_index(z_index), "font-size" => font_size(font_size),
}

fn rows(component: fn(Val) -> Element, val: Val) -> String {
    let mut surface = DioxusSurface::new_with_props(1, component, val);
    surface.reconcile(1);
    let store: &NodeStore = surface.store();
    let mut stack = vec![NodeId::ROOT];
    let id = std::iter::from_fn(|| {
        let id = stack.pop()?;
        stack.extend_from_slice(store.children(id));
        Some(id)
    })
    .find(|&id| {
        store
            .try_row::<DebugId>(id)
            .is_some_and(|d| d.test_id() == "t")
    })
    .unwrap_or_else(|| panic!("missing test node"));
    let layout = store.try_row::<Layout>(id).map(|l| {
        format!(
            "{:?}",
            (
                [
                    l.width(),
                    l.height(),
                    l.min_width(),
                    l.min_height(),
                    l.max_width(),
                    l.max_height()
                ],
                (l.flex_grow(), l.flex_shrink(), l.row_gap(), l.column_gap()),
                [
                    l.padding_top(),
                    l.padding_right(),
                    l.padding_bottom(),
                    l.padding_left()
                ],
                [
                    l.margin_top(),
                    l.margin_right(),
                    l.margin_bottom(),
                    l.margin_left()
                ],
            )
        )
    });
    let visual = store.try_row::<Visual>(id).map(|v| {
        format!(
            "{:?}",
            (
                v.border_width(),
                v.border_radius(),
                v.opacity(),
                v.z_index()
            )
        )
    });
    let typography = store
        .try_row::<Typography>(id)
        .map(|t| (t.font_size(), t.set()));
    format!("{layout:?} {visual:?} {typography:?}")
}

#[test]
fn typed_number_attributes_and_lowered_css_store_identical_rows() {
    let values = [
        V::Float(8.0),
        V::Float(-4.5),
        V::Float(0.25),
        V::Float(33.3),
        V::Float(2.9),
        V::Float(1e30),
        V::Float(-1e30),
        V::Float(3.4e38),
        V::Int(12),
        V::Int(-7),
        V::Int(i64::MIN),
        V::Int(i64::MAX),
    ];
    for &(name, component) in COMPONENTS {
        let spec = lookup_patchable_attr(name, true).unwrap_or_else(|| panic!("{name}"));
        for value in &values {
            let css =
                css_value(value, value, spec).unwrap_or_else(|e| panic!("{name} {value}: {e}"));
            let typed = match value {
                V::Float(v) => Val::Float(*v),
                V::Int(v) => Val::Int(*v),
                V::String(_) => unreachable!("numbers only"),
            };
            assert_eq!(
                rows(component, typed),
                rows(component, Val::Css(css.clone())),
                "{name}: typed {value} vs lowered {css:?}"
            );
        }
    }
}
