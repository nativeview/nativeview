//! The evaluated case data every runner consumes: plain values (raw node ids, surface DIPs, packed
//! colours), rendered as-is by `nv codegen abi` for the C++ and Java runners.

/// One evaluated case: the frames a replay app serves and the checks to run in order.
#[derive(Debug, Clone, PartialEq)]
pub struct CaseVector {
    /// `<family>/<scenario>`, unique.
    pub name: &'static str,
    /// Surface size in DIPs (scale factor 1).
    pub viewport: (f32, f32),
    /// `NV02` frames: a keyframe, then deltas.
    pub frames: Vec<Vec<u8>>,
    pub checks: Vec<Check>,
}

/// An axis-aligned rect in surface DIPs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    /// Within `tol` DIPs on every edge (native toolkits round view geometry to pixels).
    #[must_use]
    pub fn near(&self, other: &Rect, tol: f32) -> bool {
        (self.x - other.x).abs() <= tol
            && (self.y - other.y).abs() <= tol
            && (self.width - other.width).abs() <= tol
            && (self.height - other.height).abs() <= tol
    }

    #[must_use]
    pub fn center(&self) -> (f32, f32) {
        (self.x + self.width * 0.5, self.y + self.height * 0.5)
    }
}

/// Frame tolerance in DIPs.
pub const FRAME_TOLERANCE: f32 = 1.0;
/// Per-channel pixel tolerance (anti-aliasing, colour management).
pub const PIXEL_TOLERANCE: u8 = 8;

/// Interaction events the runners compare (others, e.g. pointer moves a host may add, are ignored).
pub const WATCHED_EVENTS: &[nativeview_abi::InteractionEvent] = &[
    nativeview_abi::InteractionEvent::Press,
    nativeview_abi::InteractionEvent::KeyDown,
    nativeview_abi::InteractionEvent::KeyUp,
];

/// One app-received interaction event: `(raw node id, NvInteractionEvent)`.
pub type Event = (u32, u32);

/// Accessible semantics observed on one node by a host probe.
#[derive(Debug, Clone, PartialEq)]
pub struct A11y {
    /// `AriaRole` discriminant (`u8::MAX` if unmapped).
    pub role: u8,
    pub label: String,
    /// `AriaTriState` discriminant when the node exposes checked/toggled state.
    pub checked: Option<u8>,
    /// Numeric value (`aria-valuenow`) when the node exposes a range/progress value.
    pub value_now: Option<f32>,
}

/// One step of a case.
#[derive(Debug, Clone, PartialEq)]
pub enum Check {
    /// Deliver frame `i` (the first delivery attaches the replay app).
    Frame(u32),
    /// The node's native object spans `rect` (reference layout).
    ExpectFrame { node: u32, rect: Rect },
    /// The node has no visible native object (removed, or `display: none`).
    ExpectAbsent { node: u32 },
    /// The deepest node whose box contains `(x, y)` (reference hit test).
    ExpectHit { x: f32, y: f32, node: u32 },
    /// Primary pointer down + up at `(x, y)`.
    Click { x: f32, y: f32 },
    /// Focus `node`, then key down + up of W3C `key`.
    Key { node: u32, key: &'static str },
    /// The watched events the app received since the previous `ExpectEvents`, in order.
    ExpectEvents(Vec<Event>),
    /// The node's accessible role (`AriaRole` discriminant) and name.
    ExpectA11y { node: u32, role: u8, label: &'static str },
    /// The node's accessible checked/toggled state (`AriaTriState` discriminant).
    ExpectA11yChecked { node: u32, checked: u8 },
    /// The node's accessible numeric value (`aria-valuenow`, within `0.01` tolerance).
    ExpectA11yValue { node: u32, value: f32 },
    /// The opaque colour at `(x, y)`, packed `0xRRGGBBAA`.
    ExpectPixel { x: f32, y: f32, rgba: u32 },
    /// Moves native focus to `node` without synthesizing a key press.
    Focus { node: u32 },
    /// Currently focused raw node id (`0`: none).
    ExpectFocus { node: u32 },
    /// Custom `"close"` events received since the previous `ExpectCloseEvents`, as raw node ids.
    ExpectCloseEvents(Vec<u32>),
    /// Scrolls scroll container `node` by `(dx, dy)` DIPs (clamped natively by the host).
    Scroll { node: u32, dx: f32, dy: f32 },
    /// Expected scroll offset `(x, y)` of scroll container `node` (within `FRAME_TOLERANCE`).
    ExpectScrollOffset { node: u32, x: f32, y: f32 },
}

impl Check {
    /// Stable kind name (the generated runners switch on the same names).
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Frame(_) => "frame",
            Self::ExpectFrame { .. } => "expect_frame",
            Self::ExpectAbsent { .. } => "expect_absent",
            Self::ExpectHit { .. } => "expect_hit",
            Self::Click { .. } => "click",
            Self::Key { .. } => "key",
            Self::ExpectEvents(_) => "expect_events",
            Self::ExpectA11y { .. } => "expect_a11y",
            Self::ExpectA11yChecked { .. } => "expect_a11y_checked",
            Self::ExpectA11yValue { .. } => "expect_a11y_value",
            Self::ExpectPixel { .. } => "expect_pixel",
            Self::Focus { .. } => "focus",
            Self::ExpectFocus { .. } => "expect_focus",
            Self::ExpectCloseEvents(_) => "expect_close_events",
            Self::Scroll { .. } => "scroll",
            Self::ExpectScrollOffset { .. } => "expect_scroll_offset",
        }
    }
}

/// `true` when every channel of `got` is within [`PIXEL_TOLERANCE`] of `want` (both `0xRRGGBBAA`).
#[must_use]
pub fn pixel_near(got: u32, want: u32) -> bool {
    (0..4).all(|i| {
        let (a, b) = ((got >> (i * 8)) & 0xFF, (want >> (i * 8)) & 0xFF);
        a.abs_diff(b) <= u32::from(PIXEL_TOLERANCE)
    })
}
