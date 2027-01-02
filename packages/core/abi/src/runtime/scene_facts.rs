//! Scene facts ([INV:scene-facts-registered]): per-frame facts the runtime already derives,
//! published on [`super::NvSceneView::facts`] as a small table of typed slabs so every host reads
//! the runtime's answer instead of re-deriving top-layer / close-request policy per language.
//!
//! A fact is declared once, as a [`SceneFact`] variant: its name (identity `const_id("nv.fact.<name>")`),
//! its [`SceneFactShape`] (one element per node slot, or one scalar), and its [`SceneFactElem`]
//! (element type and validation). `nv codegen abi` emits a typed accessor and the table resolver
//! for all five host `SceneReader`s (C++, Swift, Java, Dart, TypeScript) from [`SceneFact::ALL`];
//! the runtime publishes every variant through one exhaustive `match`, so a fact is either
//! registered, published and readable everywhere, or it does not exist. Adding one needs no
//! `NvSceneView` layout change (the table grows by one entry, `<= NV_SCENE_FACT_MAX`).

use nativeview_abi_macros::NvAbi;

use crate::{const_id, ColorScheme, Key64};

nativeview_abi_macros::abi_consts! {
    pub(super) const SCENE_FACT_CONSTS;

    /// Most entries a reader accepts in `NvSceneView::facts` (scanned once per frame).
    pub const NV_SCENE_FACT_MAX: u32 = 16;
    /// `top_layer_states` scene fact: not a top-layer root.
    pub const NV_TOP_LAYER_STATE_NONE: u8 = 0;
    /// `top_layer_states` scene fact: effectively-open top-layer root (listed in `overlays`).
    pub const NV_TOP_LAYER_STATE_HOISTED: u8 = 1;
    /// `top_layer_states` scene fact: closed overlay root; its subtree stays alive but hidden.
    pub const NV_TOP_LAYER_STATE_HIDDEN: u8 = 2;
    /// `box_kinds` scene fact: the node generates a box (also every inline run of a rendered
    /// paragraph, which the paragraph root lays out). Its children are flex or grid items: `order`
    /// sorts them, and `z-index` applies to them without a `position`.
    pub const NV_BOX_KIND_BOX: u8 = 0;
    /// `box_kinds` scene fact: effective `display: contents` (no box, no native view; its
    /// children attach to the nearest box-generating ancestor).
    pub const NV_BOX_KIND_CONTENTS: u8 = 1;
    /// `box_kinds` scene fact: effectively `display: none` (its native view hides its subtree).
    pub const NV_BOX_KIND_NONE: u8 = 2;
    /// `box_kinds` scene fact: the node generates a box whose children are in normal flow
    /// (`display: block`, `inline`, `inline-block`).
    pub const NV_BOX_KIND_FLOW: u8 = 3;
    /// `layout_direction` scene fact: resolved left-to-right layout direction (`Direction::Ltr`).
    pub const NV_LAYOUT_DIR_LTR: u8 = 0;
    /// `layout_direction` scene fact: resolved right-to-left layout direction (`Direction::Rtl`).
    pub const NV_LAYOUT_DIR_RTL: u8 = 1;
    /// `focusable` scene fact: the node cannot hold focus.
    pub const NV_FOCUSABLE_NONE: u8 = 0;
    /// `focusable` scene fact: the node can hold focus, and its style does not say how that looks.
    /// A toolkit that marks the focus of its views does so.
    pub const NV_FOCUSABLE_HOST_MARK: u8 = 1;
    /// `focusable` scene fact: the node can hold focus, and its style has a rule for `:focus` or
    /// `:focus-visible`. A mark of the toolkit would come on top of it.
    pub const NV_FOCUSABLE_OWN_MARK: u8 = 2;
    /// `color_scheme` scene fact: the app declares no colour scheme (system chrome follows the OS).
    pub const NV_COLOR_SCHEME_NONE: u8 = 0;
    /// `color_scheme` scene fact: the app is light (dark status-bar icons, `ColorScheme::Light`).
    pub const NV_COLOR_SCHEME_LIGHT: u8 = 1;
    /// `color_scheme` scene fact: the app is dark (light status-bar icons, `ColorScheme::Dark`).
    pub const NV_COLOR_SCHEME_DARK: u8 = 2;
    /// Bit 30 of the `focus_moves` scene fact: `focus_target` requested programmatic blur
    /// (`Interaction::blur_request`) rather than focus. Hosts clear focus only when `focus_moves`
    /// changed and their currently focused node matches `focus_target`.
    #[nativeview_abi(hex)]
    pub const NV_FOCUS_MOVES_BLUR: u32 = 0x4000_0000;
}

/// One entry of `NvSceneView::facts`: a borrowed slab of `count` elements of `stride` bytes
/// valid until `scene_release`. `align(8)`: 24 bytes on every data model (i686 included).
#[repr(C, align(8))]
#[derive(Debug, Clone, Copy, NvAbi)]
pub struct NvSceneFact {
    /// `const_id("nv.fact.<name>")` of a [`SceneFact`].
    #[nativeview_abi(offset = 0, c_type = "u64")]
    pub fact_id: Key64,
    /// Bytes per element (the fact's [`SceneFactElem::stride`]).
    #[nativeview_abi(offset = 8)]
    pub stride: u32,
    /// Element count: `node_capacity` for a per-node fact, `1` for a scalar one.
    #[nativeview_abi(offset = 12)]
    pub count: u32,
    /// Borrowed `count * stride` bytes (never null when `count > 0`).
    pub data: *const u8,
}

impl Default for NvSceneFact {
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
    U8 {
        /// Inclusive upper bound accepted during ingress validation.
        max: u8,
    },
    /// Little-endian `u32` `NodeId`; readers reject anything but `0` (none) or a live id.
    NodeId,
    /// Retained generic 16-byte rect/quad slab primitive (`[f32; 4]` little-endian, finite; readers reject NaN/Inf).
    F32x4,
    /// Retained generic 4-byte little-endian `u32` slab primitive (every bit pattern valid).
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
/// name. `nv new scene-fact <name>` appends one entry; nothing else spells a fact.
macro_rules! scene_facts {
    ($(
        $(#[$meta:meta])*
        $variant:ident { name: $name:literal, shape: $shape:ident, elem: $($elem:ident)::+ $({ $($field:ident: $value:expr),* })?, doc: $doc:literal, }
    ),* $(,)?) => {
        /// Every published scene fact. Variant order is the order of `NvSceneView::facts`.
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
                    id: const_id(concat!("nv.fact.", $name)),
                    shape: SceneFactShape::$shape,
                    elem: SceneFactElem::$($elem)::+ $({ $($field: $value),* })?,
                    doc: $doc,
                },
            )*];
        }
    };
}

scene_facts! {
    /// Per node: `NV_TOP_LAYER_STATE_*`. `HOISTED` for every effectively-open top-layer root,
    /// `HIDDEN` for every closed overlay root (hosts keep its subtree alive but hidden), `NONE`
    /// otherwise: top-layer membership in O(1), never an ancestor walk.
    TopLayerStates {
        name: "top_layer_states",
        shape: PerNode,
        elem: U8 { max: NV_TOP_LAYER_STATE_HIDDEN },
        doc: "NV_TOP_LAYER_STATE_* of node slot `index`: HOISTED open top-layer root, HIDDEN closed overlay root (alive, hidden), else NONE.",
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
    /// Per node: `NV_BOX_KIND_*`, the node's own effective `display` under the runtime's full
    /// style cascade (`show_on`, `@media`, `@container`, state rules, closed overlay, hidden
    /// input), like CSS's computed value (not inherited: a hidden root's native view hides its
    /// subtree): `BOX` (its children are flex or grid items), `FLOW` (a box whose children are in
    /// normal flow), `CONTENTS` (no box, children attach to the nearest box ancestor) or `NONE`.
    /// Hosts hide on it; the raw `nv.layout.display` column is only the base row.
    BoxKinds {
        name: "box_kinds",
        shape: PerNode,
        elem: U8 { max: NV_BOX_KIND_FLOW },
        doc: "NV_BOX_KIND_* of node slot `index`: its own effective display under the full cascade (show_on, @media, @container, state rules): BOX (a box with flex or grid items), FLOW (a box with children in normal flow), CONTENTS (no box, children attach to the nearest box ancestor) or NONE (display:none; its native view hides the subtree).",
    },
    /// Per node: `NV_FOCUSABLE_*`. Not `NONE` when the node can hold focus
    /// (`nativeview_engine::is_focusable_node`: live, shown — no `display: none` ancestor-or-self
    /// under the cascaded style —, enabled, in no closed overlay, and focusable itself). Hosts that
    /// own focus (canvas hosts) walk press focus and validate the focused node against it instead
    /// of re-deriving the rule. `OWN_MARK` when the style of the node says how its focus looks: a
    /// toolkit that marks the focus of its views (Android) leaves its own mark out.
    Focusable {
        name: "focusable",
        shape: PerNode,
        elem: U8 { max: NV_FOCUSABLE_OWN_MARK },
        doc: "NV_FOCUSABLE_* of node slot `index`: not NONE when it can hold focus (live, shown, enabled, in no closed overlay, focusable itself), OWN_MARK when its style says how its focus looks, else HOST_MARK.",
    },
    /// Per node: `NV_LAYOUT_DIR_*` (`LTR = 0`, `RTL = 1`), the node's resolved inherited layout
    /// direction (`Layout.direction` through the full style cascade, inheriting from ancestors and
    /// defaulting to `LTR`). Shared by directional SVG mirroring (`nv.svg` `mirror_directional`) and
    /// any host needing per-node resolved layout direction without walking ancestors.
    LayoutDirection {
        name: "layout_direction",
        shape: PerNode,
        elem: U8 { max: NV_LAYOUT_DIR_RTL },
        doc: "NV_LAYOUT_DIR_* (0 = LTR, 1 = RTL) of node slot `index`: resolved inherited Layout.direction under the full cascade.",
    },
    /// Non-zero (`1`) when the runtime has a `KeyDown` default action (e.g. TV `on_back` router)
    /// or a live `KeyDown` listener that may consume Back (`GoBack`) without an open overlay,
    /// else `0`. Hosts that must register a pre-dispatch Back interceptor (Android API 33+
    /// `OnBackInvokedCallback`, Jetpack Compose `BackHandler`) register iff
    /// `close_target != 0 || back_handler != 0` and fall back to system Back on `PASS_THROUGH`.
    BackHandler {
        name: "back_handler",
        shape: Scalar,
        elem: U32,
        doc: "Non-zero (1) when the runtime has a KeyDown default action or live KeyDown listener that may consume Back without an overlay, else 0.",
    },
    /// `NV_COLOR_SCHEME_*`: the app's colour scheme, the outermost `color-scheme` declaration
    /// (the shallowest displayed node declaring `light` or `dark`, first in tree order; see
    /// `nativeview_layout::outermost_color_scheme`), or `NONE` when the app declares none. Hosts
    /// style the system chrome they own from it (status / navigation bar icons, `theme-color`,
    /// title bars) and follow the OS on `NONE`.
    ColorScheme {
        name: "color_scheme",
        shape: Scalar,
        elem: U32,
        doc: "NV_COLOR_SCHEME_* (0 = none declared: follow the OS, 1 = light, 2 = dark): the app's outermost color-scheme declaration, for the system chrome the host owns (status / navigation bars, theme-color, title bars).",
    },
    /// The element that a commit gave the focus to, while it still has it (`LaidOutScene::focus_move`), or `0`:
    /// one that asked for it (`focus_request`, `autofocus`), the next one after the focused element went
    /// away, or—when [`super::NV_FOCUS_MOVES_BLUR`] is set in [`Self::FocusMoves`]—the element that asked to
    /// release focus (`blur_request`) while focus remains cleared.
    FocusTarget {
        name: "focus_target",
        shape: Scalar,
        elem: NodeId,
        doc: "Element a commit gave focus to (or blurred when NV_FOCUS_MOVES_BLUR is set in focus_moves), or 0.",
    },
    /// A number that every focus move (or programmatic blur) of a commit changes; bit 0 is set when
    /// the element asked for focus, and bit 30 (`NV_FOCUS_MOVES_BLUR`) is set when `focus_target`
    /// asked to release focus.
    FocusMoves {
        name: "focus_moves",
        shape: Scalar,
        elem: U32,
        doc: "Changes with every focus move or programmatic blur of a commit; bit 0 = requested focus, NV_FOCUS_MOVES_BLUR = requested blur of focus_target.",
    },
}

/// Everything the registry declares about one fact: hosts, codegen and the schema hash read it.
#[derive(Debug, Clone, Copy)]
pub struct SceneFactSpec {
    /// Snake-case name (generated accessors are named after it).
    pub name: &'static str,
    /// `const_id("nv.fact.<name>")`.
    pub id: u64,
    /// Cardinality shape (per-node array or scalar).
    pub shape: SceneFactShape,
    /// Element encoding and validation rule.
    pub elem: SceneFactElem,
    /// One-line host-facing description (emitted as the accessor's doc comment).
    pub doc: &'static str,
}

impl SceneFact {
    /// The fact's declaration.
    pub const fn spec(self) -> SceneFactSpec {
        Self::SPECS[self as usize]
    }

    /// Returns the fact's snake-case identifier.
    pub const fn name(self) -> &'static str {
        self.spec().name
    }

    /// Returns the fact's deterministic `Key64` hash (`const_id("nv.fact.<name>")`).
    pub const fn id(self) -> u64 {
        self.spec().id
    }

    /// Returns the fact's cardinality [`SceneFactShape`].
    pub const fn shape(self) -> SceneFactShape {
        self.spec().shape
    }

    /// Returns the fact's element encoding [`SceneFactElem`].
    pub const fn elem(self) -> SceneFactElem {
        self.spec().elem
    }

    /// Returns the fact's host-facing description string.
    pub const fn doc(self) -> &'static str {
        self.spec().doc
    }

    /// The table entry for this fact over `count` elements at `data`.
    pub const fn entry(self, count: u32, data: *const u8) -> NvSceneFact {
        NvSceneFact { fact_id: Key64(self.id()), stride: self.elem().stride(), count, data }
    }
}

const _: () = {
    assert!(SceneFact::ALL.len() as u32 <= NV_SCENE_FACT_MAX);
    // `color_scheme` carries `ColorScheme::opt_to_u8`.
    assert!(ColorScheme::opt_to_u8(None) == NV_COLOR_SCHEME_NONE);
    assert!(ColorScheme::opt_to_u8(Some(ColorScheme::Light)) == NV_COLOR_SCHEME_LIGHT);
    assert!(ColorScheme::opt_to_u8(Some(ColorScheme::Dark)) == NV_COLOR_SCHEME_DARK);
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
    /// generated from another registry fails the `NV_RUNTIME_SCHEMA_HASH` check.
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

/// Whether a node of this `NV_BOX_KIND_*` generates a box.
#[inline]
pub const fn box_kind_has_box(kind: u8) -> bool {
    matches!(kind, NV_BOX_KIND_BOX | NV_BOX_KIND_FLOW)
}
