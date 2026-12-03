//! Scene facts ([INV:scene-facts-registered]): per-frame facts the runtime already derives,
//! published on [`super::NveSceneView::facts`] as a small table of typed slabs so every host reads
//! the runtime's answer instead of re-deriving top-layer / close-request policy per language.
//!
//! A fact is declared once, as a [`SceneFact`] variant: its name (identity `const_id("nve.fact.<name>")`),
//! its [`SceneFactShape`] (one element per node slot, or one scalar), and its [`SceneFactElem`]
//! (element type and validation). `nve codegen abi` emits a typed accessor and the table resolver
//! for all five host `SceneReader`s (C++, Swift, Java, Dart, TypeScript) from [`SceneFact::ALL`];
//! the runtime publishes every variant through one exhaustive `match`, so a fact is either
//! registered, published and readable everywhere, or it does not exist. Adding one needs no
//! `NveSceneView` layout change (the table grows by one entry, `<= NVE_SCENE_FACT_MAX`).

use nve_abi_macros::NveAbi;

use crate::{const_id, Key64};

use super::{NVE_BOX_KIND_NONE, NVE_SCENE_FACT_MAX, NVE_TOP_LAYER_STATE_HIDDEN};

/// One entry of `NveSceneView::facts`: a borrowed slab of `count` elements of `stride` bytes
/// valid until `scene_release`. `align(8)`: 24 bytes on every data model (i686 included).
#[repr(C, align(8))]
#[derive(Debug, Clone, Copy, NveAbi)]
pub struct NveSceneFact {
    /// `const_id("nve.fact.<name>")` of a [`SceneFact`].
    #[nve_abi(offset = 0, c_type = "u64")]
    pub fact_id: Key64,
    /// Bytes per element (the fact's [`SceneFactElem::stride`]).
    #[nve_abi(offset = 8)]
    pub stride: u32,
    /// Element count: `node_capacity` for a per-node fact, `1` for a scalar one.
    #[nve_abi(offset = 12)]
    pub count: u32,
    /// Borrowed `count * stride` bytes (never null when `count > 0`).
    pub data: *const u8,
}

impl Default for NveSceneFact {
    fn default() -> Self {
        Self { fact_id: Key64(0), stride: 0, count: 0, data: core::ptr::null() }
    }
}

/// How many elements a fact holds (the discriminant feeds the schema hash).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SceneFactShape {
    /// One element per node slot (`count == node_capacity`), indexed by `NodeId` index.
    PerNode = 0,
    /// Exactly one element (`count == 1`).
    Scalar = 1,
}

/// Element type of a fact and the ingress validation every reader applies to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SceneFactElem {
    /// `u8` enum discriminant; readers reject values above `max`.
    U8 { max: u8 },
    /// Little-endian `u32` `NodeId`; readers reject anything but `0` (none) or a live id.
    NodeId,
    /// Four little-endian finite `f32`s (`[x, y, w, h]`, 16 bytes); readers reject NaN/Inf.
    F32x4,
    /// Little-endian `u32` (4 bytes per element, every bit pattern valid).
    U32,
}

impl SceneFactElem {
    /// Bytes per element.
    pub const fn stride(self) -> u32 {
        match self {
            Self::U8 { .. } => 1,
            Self::NodeId | Self::U32 => 4,
            Self::F32x4 => 16,
        }
    }
}

/// Declares the registry: the [`SceneFact`] enum (declaration order = table order), its
/// [`SceneFact::ALL`] list and one [`SceneFactSpec`] per variant, the identity derived from the
/// name. `nve new scene-fact <name>` appends one entry; nothing else spells a fact.
macro_rules! scene_facts {
    ($(
        $(#[$meta:meta])*
        $variant:ident { name: $name:literal, shape: $shape:ident, elem: $($elem:ident)::+ $({ $($field:ident: $value:expr),* })?, doc: $doc:literal, }
    ),* $(,)?) => {
        /// Every published scene fact. Variant order is the order of `NveSceneView::facts`.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum SceneFact {
            $($(#[$meta])* $variant,)*
        }

        impl SceneFact {
            /// Every fact, in table order.
            pub const ALL: [Self; [$(Self::$variant),*].len()] = [$(Self::$variant),*];

            /// Per-variant declarations, indexed by discriminant (checked against `ALL` below).
            const SPECS: [SceneFactSpec; Self::ALL.len()] = [$(
                SceneFactSpec {
                    name: $name,
                    id: const_id(concat!("nve.fact.", $name)),
                    shape: SceneFactShape::$shape,
                    elem: SceneFactElem::$($elem)::+ $({ $($field: $value),* })?,
                    doc: $doc,
                },
            )*];
        }
    };
}

scene_facts! {
    /// Per node: `NVE_TOP_LAYER_STATE_*`. `HOISTED` for every effectively-open top-layer root,
    /// `HIDDEN` for every closed overlay root (hosts keep its subtree alive but hidden), `NONE`
    /// otherwise: top-layer membership in O(1), never an ancestor walk.
    TopLayerStates {
        name: "top_layer_states",
        shape: PerNode,
        elem: U8 { max: NVE_TOP_LAYER_STATE_HIDDEN },
        doc: "NVE_TOP_LAYER_STATE_* of node slot `index`: HOISTED open top-layer root, HIDDEN closed overlay root (alive, hidden), else NONE.",
    },
    /// The open overlay the runtime closes for an unconsumed `Escape` / `GoBack` key down
    /// (`LaidOutScene::close_request_target`), or `0`. A host that must answer "will you consume
    /// Back?" before dispatch (Android predictive back, AppKit `cancelOperation:`, Flutter
    /// `PopScope.canPop`, Compose `BackHandler`) consumes iff this is non-zero and forwards the key.
    CloseTarget {
        name: "close_target",
        shape: Scalar,
        elem: NodeId,
        doc: "Overlay the runtime closes for an unconsumed Escape / GoBack key down, or 0: consume Back iff non-zero, and forward the key.",
    },
    /// The topmost open modal overlay (`LaidOutScene::topmost_modal`), or `0`: the inert root.
    /// Everything outside it and outside the overlays painted above it is inert (not targetable,
    /// not focusable, hidden from accessibility; never disabled).
    TopmostModal {
        name: "topmost_modal",
        shape: Scalar,
        elem: NodeId,
        doc: "Topmost open modal overlay, or 0: everything outside it and the overlays above it is inert (never disabled).",
    },
    /// Per node: `NVE_BOX_KIND_*`, the node's own effective `display` under the runtime's full
    /// style cascade (`show_on`, `@media`, `@container`, state rules, closed overlay, hidden
    /// input), like CSS's computed value (not inherited: a hidden root's native view hides its
    /// subtree): `BOX`, `CONTENTS` (no box, children attach to the nearest box ancestor) or `NONE`.
    /// Hosts hide on it; the raw `nve.layout.display` column is only the base row.
    BoxKinds {
        name: "box_kinds",
        shape: PerNode,
        elem: U8 { max: NVE_BOX_KIND_NONE },
        doc: "NVE_BOX_KIND_* of node slot `index`: its own effective display under the full cascade (show_on, @media, @container, state rules): BOX, CONTENTS (no box, children attach to the nearest box ancestor) or NONE (display:none; its native view hides the subtree).",
    },
    /// Per node: `1` when the node can hold focus (`nve_engine::is_focusable_node`: live, shown
    /// — no `display: none` ancestor-or-self under the cascaded style —, enabled, in no closed
    /// overlay, and focusable itself), else `0`. Hosts that own focus (canvas hosts) walk press
    /// focus and validate the focused node against it instead of re-deriving the rule.
    Focusable {
        name: "focusable",
        shape: PerNode,
        elem: U8 { max: 1 },
        doc: "1 when node slot `index` can hold focus (live, shown, enabled, in no closed overlay, focusable itself), else 0.",
    },
    /// Per node: `[dst_x, dst_y, dst_w, dst_h]` (4 little-endian finite `f32`s) computed by
    /// `nve_layout::image_place` for image nodes, or `[0.0; 4]` for non-image nodes.
    ImageDestRect {
        name: "image_dest_rect",
        shape: PerNode,
        elem: F32x4,
        doc: "Destination rect `[x, y, w, h]` (4 little-endian finite f32s) of an image node's ImageFit placement, or `[0, 0, 0, 0]`.",
    },
    /// Per node: monotonic non-zero `u32` generation counter (`1..=u32::MAX`, wrapping past `0` to
    /// `1`) for live `nve.text_input` nodes, bumped only on `TextInput::value` mutation, attach,
    /// or scene epoch reset (`0` for non-`TextInput` / removed nodes), enabling native hosts to
    /// suppress controlled-input echo without re-comparing strings.
    ValueGeneration {
        name: "value_generation",
        shape: PerNode,
        elem: U32,
        doc: "Per-TextInput u32 value generation token (`0` for non-TextInput nodes) for controlled-input echo suppression.",
    },
}

/// Everything the registry declares about one fact: hosts, codegen and the schema hash read it.
#[derive(Debug, Clone, Copy)]
pub struct SceneFactSpec {
    /// Snake-case name (generated accessors are named after it).
    pub name: &'static str,
    /// `const_id("nve.fact.<name>")`.
    pub id: u64,
    pub shape: SceneFactShape,
    pub elem: SceneFactElem,
    /// One-line host-facing description (emitted as the accessor's doc comment).
    pub doc: &'static str,
}

impl SceneFact {
    /// The fact's declaration.
    pub const fn spec(self) -> SceneFactSpec {
        Self::SPECS[self as usize]
    }

    pub const fn name(self) -> &'static str {
        self.spec().name
    }

    pub const fn id(self) -> u64 {
        self.spec().id
    }

    pub const fn shape(self) -> SceneFactShape {
        self.spec().shape
    }

    pub const fn elem(self) -> SceneFactElem {
        self.spec().elem
    }

    pub const fn doc(self) -> &'static str {
        self.spec().doc
    }

    /// The table entry for this fact over `count` elements at `data`.
    pub const fn entry(self, count: u32, data: *const u8) -> NveSceneFact {
        NveSceneFact { fact_id: Key64(self.id()), stride: self.elem().stride(), count, data }
    }
}

const _: () = {
    assert!(SceneFact::ALL.len() as u32 <= NVE_SCENE_FACT_MAX);
    // Identities are distinct and each variant sits at its own `ALL` / `SPECS` position.
    let mut i = 0;
    while i < SceneFact::ALL.len() {
        assert!(SceneFact::ALL[i] as usize == i);
        let mut j = i + 1;
        while j < SceneFact::ALL.len() {
            assert!(SceneFact::ALL[i].id() != SceneFact::ALL[j].id());
            j += 1;
        }
        i += 1;
    }
};

impl SceneFact {
    /// Feeds the fact registry (ids, shapes, element types) into a schema hash, so a host
    /// generated from another registry fails the `NVE_RUNTIME_SCHEMA_HASH` check.
    pub const fn hash_registry_into(h: &mut crate::Xxh64Hasher) {
        let mut i = 0;
        while i < Self::ALL.len() {
            let f = Self::ALL[i];
            h.update_u64(f.id());
            h.update_u64(f.shape() as u64);
            h.update_u64(match f.elem() {
                SceneFactElem::U8 { max } => 0x100 | max as u64,
                SceneFactElem::NodeId => 0x200,
                SceneFactElem::F32x4 => 0x300,
                SceneFactElem::U32 => 0x400,
            });
            i += 1;
        }
    }
}

/// W3C `KeyboardEvent.key` values whose unconsumed, non-composing, non-repeat `KeyDown` is a close
/// request for [`SceneFact::CloseTarget`] ([INV:close-request-single-path]): `Escape`, and
/// `GoBack` (Android Back, tvOS Menu). The one list every host reads: `codegen abi` emits it
/// with the scene facts (C++ / Swift `isCloseRequestKey`, Java / Dart / TS), so no shell spells
/// a close key by hand. Legacy `Esc` (pre-standard Edge) is not a close key.
pub const CLOSE_REQUEST_KEYS: [&str; 2] = [CLOSE_KEY_ESCAPE, CLOSE_KEY_GO_BACK];

/// The `Escape` close-request key ([`CLOSE_REQUEST_KEYS`]).
pub const CLOSE_KEY_ESCAPE: &str = crate::key_names::ESCAPE;
/// The `GoBack` close-request key (Android Back, tvOS Menu; [`CLOSE_REQUEST_KEYS`]).
pub const CLOSE_KEY_GO_BACK: &str = crate::key_names::GO_BACK;

/// Whether `key` is one of [`CLOSE_REQUEST_KEYS`] (exact, case-sensitive).
#[inline]
pub fn is_close_request_key(key: &str) -> bool {
    CLOSE_REQUEST_KEYS.contains(&key)
}
