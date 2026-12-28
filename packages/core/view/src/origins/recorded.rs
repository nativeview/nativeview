//! What the view layer records about elements and components.

use core::cmp::Ordering;
use core::hash::{Hash, Hasher};
use core::panic::Location;

use nativeview_engine::devtools::{ComponentUse, FieldPlaces, NodeOrigin, SourcePlace};
use nativeview_store::origins::OriginResolver;
use nativeview_store::{NodeId, NodeStore};

use super::WrittenBy;
use crate::context::{ChildTarget, MountCx};
use crate::devtools::ComponentFrame;
use crate::view::View;

pub use nativeview_store::origins::{Entered, Place, Writer, enter, writer};

/// Place of an element and of the operations on it.
#[derive(Default)]
pub(crate) struct ElementOrigin {
    place: Option<Place>,
    /// One per operation on the element, in order.
    ops: Vec<Place>,
    /// The element was not written as one, so its operations have no place of their own.
    added: bool,
}

impl ElementOrigin {
    #[track_caller]
    pub(crate) fn here() -> Self {
        Self {
            place: Some(Location::caller()),
            ..Self::default()
        }
    }

    /// An element that was not written as one: a string among the children, or a box that a control
    /// needs. Everything on it leads to `by`.
    pub(crate) fn added(by: WrittenBy) -> Self {
        Self {
            place: by.place(),
            added: true,
            ..Self::default()
        }
    }

    #[track_caller]
    pub(crate) fn op(&mut self) {
        if self.added {
            self.op_of_element();
        } else {
            self.ops.push(Location::caller());
        }
    }

    /// An operation that belongs to the element itself, such as the content of a `Text`.
    #[track_caller]
    pub(crate) fn op_of_element(&mut self) {
        self.ops.push(self.place.unwrap_or(Location::caller()));
    }

    /// Makes the element the writer.
    pub(crate) fn enter(&self) -> Option<Entered> {
        self.place.map(enter_at)
    }

    /// Places of the operations, in order.
    pub(crate) fn op_places(&self) -> impl Iterator<Item = Place> + '_ {
        self.ops.iter().copied()
    }
}

/// Makes `place` the writer.
pub(crate) fn enter_at(place: Place) -> Entered {
    enter(Writer::At(place))
}

/// A view given as an expression in `view!`. What has no place of its own gets that of the
/// expression.
#[doc(hidden)]
pub struct Placed<V> {
    pub(crate) view: V,
    place: Place,
}

/// `{view}` in `view!`, written at `place`.
#[doc(hidden)]
pub fn placed<V: View>(view: V, place: Place) -> Placed<V> {
    Placed { view, place }
}

impl<V: View> View for Placed<V> {
    const IS_STATIC: bool = V::IS_STATIC;

    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let _at = enter_at(self.place);
        self.view.mount(cx, target);
    }
}

/// Where one use of a component with `N` inputs stands, and where each of them was given.
///
/// It is a field of the component, which has to stay what it is in other builds: it can be copied,
/// and two components are the same when their inputs are.
#[derive(Debug, Clone, Copy)]
pub struct ComponentOrigin<const N: usize> {
    /// The use in the source of the parent.
    used: Option<Place>,
    /// `None` for an input that has its default.
    inputs: [Option<Place>; N],
}

impl<const N: usize> ComponentOrigin<N> {
    /// A component used at the caller, which gives the inputs `given`.
    #[track_caller]
    pub fn here(given: &[usize]) -> Self {
        let mut origin = Self {
            used: Some(Location::caller()),
            inputs: [None; N],
        };
        for &input in given {
            origin.inputs[input] = origin.used;
        }
        origin
    }

    /// The caller gives `input`.
    #[track_caller]
    pub fn give(&mut self, input: usize) {
        self.inputs[input] = Some(Location::caller());
    }

    /// The place where this component use was constructed, if recorded.
    #[inline]
    pub fn used(self) -> Option<Place> {
        self.used
    }

    /// Source places where each of the `N` inputs was given (`None` when using its default).
    #[inline]
    pub fn inputs(self) -> [Option<Place>; N] {
        self.inputs
    }
}

impl<const N: usize> Default for ComponentOrigin<N> {
    fn default() -> Self {
        Self {
            used: None,
            inputs: [None; N],
        }
    }
}

impl<const N: usize> PartialEq for ComponentOrigin<N> {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl<const N: usize> Eq for ComponentOrigin<N> {}

impl<const N: usize> PartialOrd for ComponentOrigin<N> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl<const N: usize> Ord for ComponentOrigin<N> {
    fn cmp(&self, _: &Self) -> Ordering {
        Ordering::Equal
    }
}

impl<const N: usize> Hash for ComponentOrigin<N> {
    fn hash<H: Hasher>(&self, _: &mut H) {}
}

/// Places of a mounted component.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComponentPlaces {
    /// The `#[component]` function.
    pub defined: Place,
    /// The use in the source of the parent.
    pub used: Option<Place>,
    /// Name of each input that was given, and where.
    pub inputs: Vec<(&'static str, Place)>,
}

impl ComponentPlaces {
    pub(crate) fn new<const N: usize>(
        defined: Place,
        origin: ComponentOrigin<N>,
        names: [&'static str; N],
    ) -> Self {
        let inputs = names.into_iter().zip(origin.inputs);
        Self {
            defined,
            used: origin.used,
            inputs: inputs
                .filter_map(|(name, place)| Some((name, place?)))
                .collect(),
        }
    }
}

/// A constructor that is passed on as a function (`.map(Divider::new)`) is called by the standard
/// library, which is no place to go to.
fn in_source(place: Place) -> Option<SourcePlace> {
    (!place.file().starts_with("/rustc/")).then(|| place.into())
}

/// Adds the places of `frame` to `component`.
pub(crate) fn component_use(mut component: ComponentUse, frame: &ComponentFrame) -> ComponentUse {
    if let Some(places) = &frame.places {
        component.defined = Some(places.defined.into());
        component.used = places.used.and_then(in_source);
        component.inputs = places
            .inputs
            .iter()
            .filter_map(|&(name, place)| Some((name.to_owned(), in_source(place)?)))
            .collect();
    }
    component
}

/// Adds the places of `node`, and of its fields when `fields` is set, to `origin`.
pub(crate) fn node_origin(
    mut origin: NodeOrigin,
    store: &NodeStore,
    node: NodeId,
    fields: bool,
) -> NodeOrigin {
    origin.place = store.created_at(node).map(SourcePlace::from);
    if fields {
        origin.fields = OriginResolver::default()
            .values(store, node)
            .into_iter()
            .map(|(table, field, value)| FieldPlaces {
                table: table.0,
                field: field.to_owned(),
                places: core::iter::once(value.place)
                    .chain(value.others)
                    .map(SourcePlace::from)
                    .collect(),
            })
            .collect();
    }
    origin
}
