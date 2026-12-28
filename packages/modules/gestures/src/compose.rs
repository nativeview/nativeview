//! The composable gesture builder: [`GestureSpec`] trees (recognizers under `Simultaneous`,
//! `Exclusive`, `Race` and `Sequenced` groups, with cross-node [`GestureHandle`] relations) and
//! [`NodeGestures`], which compiles a node's gestures and their [`TreePriority`] into the
//! [`GestureNodeFlags`] + [`GestureGraphRes`] pair the `nv.gesture` table stores.

use crate::config::{
    CustomConfig, LongPressConfig, ManualConfig, PanConfig, PinchConfig, RotateConfig, SwipeConfig,
    TapConfig,
};
use crate::graph::{
    self, GestureGraphRes, GroupDesc, LeafDesc, MAX_GRAPH_GROUPS, MAX_GRAPH_LEAVES,
    MAX_GRAPH_RELATIONS, NO_PARENT, RelationDesc,
};
use crate::handle::GestureHandle;
use crate::recognizer::Recognizer;
use crate::table::{GestureNodeFlags, GestureTableValue};

macro_rules! u8_enum {
    ($(#[$m:meta])* pub enum $name:ident { $($(#[$vm:meta])* $v:ident = $n:literal,)* }) => {
        $(#[$m])*
        #[repr(u8)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum $name { $($(#[$vm])* $v = $n,)* }

        impl $name {
            /// The variant with discriminant `v`.
            pub const fn from_u8(v: u8) -> Option<Self> {
                match v { $($n => Some(Self::$v),)* _ => None }
            }
        }
    };
}

u8_enum! {
    /// How the children of a group relate (same node).
    pub enum Composition {
        /// Every child may be active at once (pinch + rotate + pan).
        Simultaneous = 0,
        /// Left-to-right priority: a later child activates only once every earlier child failed;
        /// an earlier child activating fails the later ones (double tap before single tap).
        Exclusive = 1,
        /// The first child to activate wins; the others fail or cancel.
        Race = 2,
        /// A child may begin only after the previous one activated (or, for taps and swipes,
        /// completed), on the same contacts (long press, then drag).
        Sequenced = 3,
    }
}

u8_enum! {
    /// How a node's gesture competes with gestures on its ancestors and descendants.
    pub enum TreePriority {
        /// The innermost node wins ties; the first gesture to activate wins.
        Default = 0,
        /// Descendant gestures wait until this one fails; activating cancels them.
        High = 1,
        /// Coexists with gestures on other nodes instead of competing.
        Simultaneous = 2,
    }
}

u8_enum! {
    /// A relation from one gesture to a [`GestureHandle`] (usually on another node).
    pub enum RelationKind {
        /// Both may be active at once.
        SimultaneousWith = 0,
        /// Activates only after the handle's gesture failed; fails when it activates.
        RequireToFail = 1,
        /// The handle's gesture waits for this one to fail and fails when it activates.
        Blocks = 2,
    }
}

#[derive(Debug, Clone, PartialEq)]
enum SpecKind {
    Leaf(Recognizer),
    Group(Composition, Vec<GestureSpec>),
}

/// A recognizer or a composition of gestures, with an optional handle and cross-node relations.
///
/// ```
/// use nativeview_gestures::{GestureSpec, NodeGestures, PanConfig, PinchConfig, RotateConfig, TapConfig};
///
/// let photo = NodeGestures::new()
///     .gesture(GestureSpec::exclusive([
///         GestureSpec::tap(TapConfig::new().count(2)),
///         GestureSpec::tap(TapConfig::new()),
///     ]))
///     .simultaneous_gesture(GestureSpec::simultaneous([
///         GestureSpec::pinch(PinchConfig::new()),
///         GestureSpec::rotate(RotateConfig::new()),
///         GestureSpec::pan(PanConfig::free()),
///     ]))
///     .compile()
///     .unwrap();
/// assert_eq!(photo.view().unwrap().leaf_count(), 5);
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct GestureSpec {
    kind: SpecKind,
    handle: GestureHandle,
    relations: Vec<(RelationKind, GestureHandle)>,
}

impl GestureSpec {
    pub(crate) fn leaf(r: Recognizer) -> Self {
        Self {
            kind: SpecKind::Leaf(r),
            handle: GestureHandle::NONE,
            relations: Vec::new(),
        }
    }

    pub(crate) fn group(op: Composition, children: impl IntoIterator<Item = GestureSpec>) -> Self {
        Self {
            kind: SpecKind::Group(op, children.into_iter().collect()),
            handle: GestureHandle::NONE,
            relations: Vec::new(),
        }
    }

    /// A tap / multi tap.
    pub fn tap(c: TapConfig) -> Self {
        Self::leaf(Recognizer::Tap(c))
    }

    /// A long press.
    pub fn long_press(c: LongPressConfig) -> Self {
        Self::leaf(Recognizer::LongPress(c))
    }

    /// A pan.
    pub fn pan(c: PanConfig) -> Self {
        Self::leaf(Recognizer::Pan(c))
    }

    /// A swipe.
    pub fn swipe(c: SwipeConfig) -> Self {
        Self::leaf(Recognizer::Swipe(c))
    }

    /// A pinch.
    pub fn pinch(c: PinchConfig) -> Self {
        Self::leaf(Recognizer::Pinch(c))
    }

    /// A rotation.
    pub fn rotate(c: RotateConfig) -> Self {
        Self::leaf(Recognizer::Rotate(c))
    }

    /// An app-driven recognizer.
    pub fn manual(c: ManualConfig) -> Self {
        Self::leaf(Recognizer::Manual(c))
    }

    /// A registered custom recognizer.
    pub fn custom(c: CustomConfig) -> Self {
        Self::leaf(Recognizer::Custom(c))
    }

    /// Children that may all be active at once.
    pub fn simultaneous(children: impl IntoIterator<Item = GestureSpec>) -> Self {
        Self::group(Composition::Simultaneous, children)
    }

    /// Children in strict left-to-right priority.
    pub fn exclusive(children: impl IntoIterator<Item = GestureSpec>) -> Self {
        Self::group(Composition::Exclusive, children)
    }

    /// Children where the first to activate wins.
    pub fn race(children: impl IntoIterator<Item = GestureSpec>) -> Self {
        Self::group(Composition::Race, children)
    }

    /// Children that begin one after another on the same contacts.
    pub fn sequenced(children: impl IntoIterator<Item = GestureSpec>) -> Self {
        Self::group(Composition::Sequenced, children)
    }

    /// Names this gesture (a group passes the handle to every leaf without its own).
    #[must_use]
    pub fn handle(mut self, handle: GestureHandle) -> Self {
        self.handle = handle;
        self
    }

    /// May be active together with `other`'s gesture.
    #[must_use]
    pub fn simultaneous_with(self, other: GestureHandle) -> Self {
        self.relate(RelationKind::SimultaneousWith, other)
    }

    /// Activates only after `other`'s gesture failed.
    #[must_use]
    pub fn require_to_fail(self, other: GestureHandle) -> Self {
        self.relate(RelationKind::RequireToFail, other)
    }

    /// `other`'s gesture waits for this one to fail.
    #[must_use]
    pub fn blocks(self, other: GestureHandle) -> Self {
        self.relate(RelationKind::Blocks, other)
    }

    pub(crate) fn relate(mut self, kind: RelationKind, other: GestureHandle) -> Self {
        if !other.is_none() {
            self.relations.push((kind, other));
        }
        self
    }

    /// Compiles this gesture alone (default tree priority, automatic `touch-action`).
    pub fn compile(self) -> Result<GestureTableValue, GraphError> {
        NodeGestures::new().gesture(self).compile()
    }
}

macro_rules! spec_from {
    ($($cfg:ty => $ctor:ident),*) => {$(
        impl From<$cfg> for GestureSpec {
            fn from(c: $cfg) -> Self {
                Self::$ctor(c)
            }
        }
    )*};
}
spec_from!(TapConfig => tap, LongPressConfig => long_press, PanConfig => pan, SwipeConfig => swipe,
    PinchConfig => pinch, RotateConfig => rotate, ManualConfig => manual, CustomConfig => custom);

/// Why a set of gestures does not compile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GraphError {
    /// No gesture.
    Empty,
    /// A group without children.
    EmptyGroup,
    /// More than [`MAX_GRAPH_LEAVES`] recognizers.
    TooManyLeaves,
    /// More than [`MAX_GRAPH_GROUPS`] groups.
    TooManyGroups,
    /// More than [`MAX_GRAPH_RELATIONS`] relations.
    TooManyRelations,
    /// Recognizer `slot` has an out-of-range setting (negative / NaN distance, `0` pointers, ...).
    InvalidRecognizer {
        /// The recognizer's slot.
        slot: u16,
    },
}

/// Every gesture of one node, each with a [`TreePriority`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct NodeGestures {
    entries: Vec<(TreePriority, GestureSpec)>,
    manual_touch_action: bool,
}

impl NodeGestures {
    /// No gestures.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a gesture that competes normally (innermost wins).
    #[must_use]
    pub fn gesture(self, g: impl Into<GestureSpec>) -> Self {
        self.with(TreePriority::Default, g.into())
    }

    /// Adds a gesture that pre-empts descendant gestures.
    #[must_use]
    pub fn high_priority_gesture(self, g: impl Into<GestureSpec>) -> Self {
        self.with(TreePriority::High, g.into())
    }

    /// Adds a gesture that coexists with every other gesture.
    #[must_use]
    pub fn simultaneous_gesture(self, g: impl Into<GestureSpec>) -> Self {
        self.with(TreePriority::Simultaneous, g.into())
    }

    /// The node sets its `touch-action` itself (no [`GestureNodeFlags::AUTO_TOUCH_ACTION`]).
    #[must_use]
    pub fn manual_touch_action(mut self) -> Self {
        self.manual_touch_action = true;
        self
    }

    fn with(mut self, p: TreePriority, g: GestureSpec) -> Self {
        self.entries.push((p, g));
        self
    }

    /// Compiles the node's `nv.gesture` row (write it with `GestureTableValue::write`). Several
    /// gestures share an implicit `Race` root; a `simultaneous_gesture` coexists with its siblings.
    pub fn compile(&self) -> Result<GestureTableValue, GraphError> {
        let mut c = Compiler::default();
        match self.entries.as_slice() {
            [] => return Err(GraphError::Empty),
            [(p, g)] => c.visit(g, NO_PARENT, 0, *p, GestureHandle::NONE, &[])?,
            entries => {
                c.groups.push(GroupDesc {
                    op: Composition::Race,
                    parent: crate::graph::GestureGroupIndex::NONE,
                    position: 0,
                    implicit: true,
                });
                for (i, (p, g)) in entries.iter().enumerate() {
                    c.visit(g, 0, i, *p, GestureHandle::NONE, &[])?;
                }
            }
        }
        if c.groups.len() > MAX_GRAPH_GROUPS {
            return Err(GraphError::TooManyGroups);
        }
        let mut flags = c
            .leaves
            .iter()
            .fold(GestureNodeFlags::empty(), |f, l| f.union(leaf_flags(l)));
        if !self.manual_touch_action {
            flags.insert(GestureNodeFlags::AUTO_TOUCH_ACTION);
        }
        let words = graph::encode(&c.groups, &c.leaves, &c.relations);
        let graph =
            GestureGraphRes::from_words(words).ok_or(GraphError::InvalidRecognizer { slot: 0 })?;
        Ok(GestureTableValue {
            flags,
            graph: Some(graph),
        })
    }
}

/// The leaf's priority bits and, when touch can drive it, its recognizer bits (a mouse- or
/// pen-only gesture claims nothing from touch scrolling).
fn leaf_flags(l: &LeafDesc) -> GestureNodeFlags {
    type F = GestureNodeFlags;
    let touch = l
        .recognizer
        .pointers()
        .kinds
        .contains(crate::PointerKinds::TOUCH);
    let mut f = match l.recognizer {
        _ if !touch => F::empty(),
        Recognizer::Tap(c) if c.count > 1 => F::HAS_MULTI_TAP,
        Recognizer::Tap(_) => F::HAS_TAP,
        Recognizer::LongPress(_) => F::HAS_LONG_PRESS,
        Recognizer::Pan(c) => match c.axes() {
            (true, true) | (false, false) => F::HAS_PAN_X.union(F::HAS_PAN_Y),
            (true, false) => F::HAS_PAN_X,
            (false, true) => F::HAS_PAN_Y,
        },
        Recognizer::Swipe(c) => {
            let x = if c.directions.intersects(crate::SwipeDirection::HORIZONTAL) {
                F::HAS_SWIPE_X
            } else {
                F::empty()
            };
            let y = if c.directions.intersects(crate::SwipeDirection::VERTICAL) {
                F::HAS_SWIPE_Y
            } else {
                F::empty()
            };
            x.union(y)
        }
        Recognizer::Pinch(_) => F::HAS_PINCH,
        Recognizer::Rotate(_) => F::HAS_ROTATE,
        Recognizer::Manual(_) | Recognizer::Custom(_) => F::HAS_MANUAL,
    };
    match l.priority {
        TreePriority::High => f.insert(F::HIGH_PRIORITY),
        TreePriority::Simultaneous => f.insert(F::SIMULTANEOUS_TREE),
        TreePriority::Default => {}
    }
    f
}

#[derive(Default)]
struct Compiler {
    groups: Vec<GroupDesc>,
    leaves: Vec<LeafDesc>,
    relations: Vec<RelationDesc>,
}

impl Compiler {
    fn visit(
        &mut self,
        g: &GestureSpec,
        parent: u8,
        position: usize,
        priority: TreePriority,
        inherited_handle: GestureHandle,
        inherited: &[(RelationKind, GestureHandle)],
    ) -> Result<(), GraphError> {
        let handle = if g.handle.is_none() {
            inherited_handle
        } else {
            g.handle
        };
        let relations: Vec<_> = inherited.iter().chain(&g.relations).copied().collect();
        let position = u8::try_from(position).map_err(|_| GraphError::TooManyLeaves)?;
        match &g.kind {
            SpecKind::Leaf(r) => {
                let slot = self.leaves.len();
                if slot == MAX_GRAPH_LEAVES {
                    return Err(GraphError::TooManyLeaves);
                }
                if !r.is_valid() {
                    return Err(GraphError::InvalidRecognizer { slot: slot as u16 });
                }
                self.leaves.push(LeafDesc {
                    recognizer: *r,
                    priority,
                    parent: crate::graph::GestureGroupIndex(parent),
                    position,
                    handle,
                });
                for (kind, target) in relations {
                    if self.relations.len() == MAX_GRAPH_RELATIONS {
                        return Err(GraphError::TooManyRelations);
                    }
                    self.relations.push(RelationDesc {
                        source: slot as u8,
                        kind,
                        target,
                    });
                }
            }
            SpecKind::Group(_, children) if children.is_empty() => {
                return Err(GraphError::EmptyGroup);
            }
            SpecKind::Group(op, children) => {
                let index = self.groups.len();
                if index == MAX_GRAPH_GROUPS {
                    return Err(GraphError::TooManyGroups);
                }
                self.groups.push(GroupDesc {
                    op: *op,
                    parent: crate::graph::GestureGroupIndex(parent),
                    position,
                    implicit: false,
                });
                for (i, child) in children.iter().enumerate() {
                    self.visit(child, index as u8, i, priority, handle, &relations)?;
                }
            }
        }
        Ok(())
    }
}
