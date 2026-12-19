    /// Opaque handle to a stateful headless gesture recognition and pointer-arbitration arena.
    #[nv_hybrid_handle(close = "destroy_arena")]
    pub struct GestureArenaHandle;

    /// How a target node's gesture competes with gestures on its ancestors and descendants.
    #[nv_hybrid_enum]
    pub enum TreePriority {
        /// Innermost target wins ties; first gesture to activate wins.
        Default = 0,
        /// Descendant gestures wait until this gesture fails; activating cancels them.
        High = 1,
        /// Coexists with gestures on other targets instead of competing.
        Simultaneous = 2,
    }

    /// How child gestures inside a composition group relate on the same target.
    #[nv_hybrid_enum]
    pub enum Composition {
        /// Every child may be active at the same time (for example pinch, rotate, and pan).
        Simultaneous = 0,
        /// Left-to-right priority: a later child activates only after earlier children fail.
        Exclusive = 1,
        /// First child to activate wins; the remaining children fail or cancel.
        Race = 2,
        /// Each child may begin only after the previous child activates or completes on the same contacts.
        Sequenced = 3,
    }

    /// Cross-target arbitration relation referencing another gesture's handle identifier.
    #[nv_hybrid_enum]
    pub enum RelationKind {
        /// Both gestures may be active simultaneously.
        SimultaneousWith = 0,
        /// Activates only after the referenced gesture fails; fails if the referenced gesture activates.
        RequireToFail = 1,
        /// The referenced gesture waits for this gesture to fail and fails when this gesture activates.
        Blocks = 2,
    }

    /// Pointer input device kind.
    #[nv_hybrid_enum]
    pub enum PointerKind {
        /// Mouse or trackpad button pointer.
        Mouse = 0,
        /// Stylus or pen pointer.
        Pen = 1,
        /// Touch contact.
        Touch = 2,
    }

    /// Lifecycle phase of a raw pointer contact sample.
    #[nv_hybrid_enum]
    pub enum PointerPhase {
        /// Contact pressed down.
        Down = 0,
        /// Contact moved.
        Move = 1,
        /// Contact released normally.
        Up = 2,
        /// Contact interrupted or cancelled by the host or OS.
        Cancel = 3,
        /// Contact left the surface bounds.
        Leave = 4,
    }

    /// Trackpad continuous gesture kind.
    #[nv_hybrid_enum]
    pub enum TrackpadKind {
        /// Trackpad pinch magnification gesture.
        Magnify = 0,
        /// Trackpad two-finger rotation gesture.
        Rotate = 1,
    }

    /// OS phase of a trackpad gesture sample.
    #[nv_hybrid_enum]
    pub enum TrackpadPhase {
        /// Trackpad gesture began.
        Began = 0,
        /// Trackpad gesture updated with a new delta.
        Changed = 1,
        /// Trackpad gesture ended normally.
        Ended = 2,
        /// Trackpad gesture was cancelled.
        Cancelled = 3,
    }

    /// Emitted lifecycle phase of a recognized gesture outcome.
    #[nv_hybrid_enum]
    pub enum GesturePhase {
        /// Recognizer has not seen a qualifying contact yet.
        Undetermined = 0,
        /// Qualifying contact went down; activation threshold is not met yet.
        Began = 1,
        /// Activation threshold was met and the gesture won arbitration.
        Active = 2,
        /// Ongoing sample updated an active gesture.
        Update = 3,
        /// Gesture completed normally.
        End = 4,
        /// Recognizer failed before activating.
        Failed = 5,
        /// Active gesture was interrupted or cancelled.
        Cancelled = 6,
    }

    /// Current state-machine state of a recognizer slot inside an arena.
    #[nv_hybrid_enum]
    pub enum GestureRecognizerState {
        /// Idle or reset recognizer.
        Undetermined = 0,
        /// Tracking a contact before activation.
        Began = 1,
        /// Active after winning arbitration.
        Active = 2,
        /// Completed normally.
        End = 4,
        /// Failed before activation.
        Failed = 5,
        /// Cancelled after activation.
        Cancelled = 6,
    }

    /// Explicit transition requested on a manual or manually-activated gesture recognizer.
    #[nv_hybrid_enum]
    pub enum GestureCommandAction {
        /// Transition from undetermined to began on a tracked contact.
        Begin = 0,
        /// Request activation subject to composition and arbitration.
        Activate = 1,
        /// Fail a pending recognizer or cancel an active recognizer.
        Fail = 2,
        /// Complete the gesture normally.
        End = 3,
    }

    /// OS gesture threshold policy for an arena (`0` inherits the built-in policy default).
    #[nv_hybrid_struct]
    pub struct GestureSettings {
        /// Touch and pen movement slop in logical dp before a tap becomes a drag.
        pub touch_slop_dp: f32,
        /// Mouse movement slop in logical px before a click becomes a drag.
        pub mouse_drag_slop_px: f32,
        /// Hold duration in milliseconds required to trigger a long press.
        pub long_press_ms: u32,
        /// Maximum inter-tap interval in milliseconds for multi-tap sequences.
        pub double_tap_ms: u32,
        /// Minimum release velocity in logical dp per second for a fling or swipe.
        pub min_fling_dp_s: f32,
        /// Maximum simultaneous tracked contacts (`0` uses the default limit).
        pub max_pointers: u32,
    }

    /// Translation interval `[min, max]` in logical dp (`min <= 0 <= max`) for pan activation or failure.
    #[nv_hybrid_struct]
    pub struct OffsetRange {
        /// Lower bound (must be less than or equal to zero).
        pub min: f32,
        /// Upper bound (must be greater than or equal to zero).
        pub max: f32,
    }

    /// Pointer filter selecting accepted device kinds, mouse buttons, and contact counts.
    #[nv_hybrid_struct]
    pub struct PointerFilter {
        /// Bitmask of accepted pointer kinds (`1` = Mouse, `2` = Pen, `4` = Touch, `7` = All).
        pub pointer_kinds_mask: u32,
        /// Bitmask of accepted mouse buttons (`1` = Primary, `2` = Auxiliary, `4` = Secondary).
        pub button_mask: u32,
        /// Minimum simultaneous contacts required to activate (`1..=10`).
        pub min_pointers: u32,
        /// Maximum simultaneous contacts allowed (`min_pointers..=10`).
        pub max_pointers: u32,
    }

    /// Cross-target relation binding a gesture to another gesture identified by `target_handle_id`.
    #[nv_hybrid_struct]
    pub struct GestureRelation {
        /// Arbitration relation kind.
        pub kind: RelationKind,
        /// Non-zero handle identifier assigned to the target gesture.
        pub target_handle_id: u32,
    }

    /// Configuration for a single, double, or multi-tap recognizer (`0` inherits OS defaults).
    #[nv_hybrid_struct]
    pub struct TapConfig {
        /// Required tap count (`1` for single tap, `2` for double tap).
        pub count: u32,
        /// Maximum press duration per tap in milliseconds (`0` uses default).
        pub max_duration_ms: u32,
        /// Maximum delay between consecutive taps in milliseconds (`0` uses OS double-tap window).
        pub max_delay_ms: u32,
        /// Maximum movement distance per tap in dp (`0` uses OS slop).
        pub max_distance_dp: f32,
        /// Maximum distance between taps in a multi-tap sequence in dp (`0` uses default spacing).
        pub max_spacing_dp: f32,
        /// Contact filter for this recognizer.
        pub filter: PointerFilter,
    }

    /// Configuration for a long-press recognizer (`0` inherits OS defaults).
    #[nv_hybrid_struct]
    pub struct LongPressConfig {
        /// Minimum hold duration in milliseconds (`0` uses OS long-press duration).
        pub min_duration_ms: u32,
        /// Maximum travel in dp before failing (`0` uses OS slop).
        pub max_distance_dp: f32,
        /// Contact filter for this recognizer.
        pub filter: PointerFilter,
    }

    /// Configuration for a single- or multi-contact pan recognizer.
    #[nv_hybrid_struct]
    pub struct PanConfig {
        /// Travel distance in dp to activate (`0` uses OS slop when no active offset is set).
        pub min_distance_dp: f32,
        /// Optional horizontal translation interval; leaving this interval activates the pan.
        pub active_offset_x: Option<OffsetRange>,
        /// Optional vertical translation interval; leaving this interval activates the pan.
        pub active_offset_y: Option<OffsetRange>,
        /// Optional horizontal translation interval; leaving this interval before activation fails the pan.
        pub fail_offset_x: Option<OffsetRange>,
        /// Optional vertical translation interval; leaving this interval before activation fails the pan.
        pub fail_offset_y: Option<OffsetRange>,
        /// Optional hold time in milliseconds required before dragging activates.
        pub activate_after_long_press_ms: Option<u32>,
        /// When true, wait for an explicit `Activate` command instead of activating automatically.
        pub manual_activation: bool,
        /// Contact filter for this recognizer.
        pub filter: PointerFilter,
    }

    /// Configuration for a directional flick/swipe recognizer.
    #[nv_hybrid_struct]
    pub struct SwipeConfig {
        /// Allowed swipe direction bitmask (`1` = Left, `2` = Right, `4` = Up, `8` = Down).
        pub directions_mask: u32,
        /// Minimum release velocity in dp per second (`0` uses default threshold).
        pub min_velocity_dp_s: f32,
        /// Minimum travel distance along the direction in dp (`0` uses OS slop).
        pub min_distance_dp: f32,
        /// Maximum swipe duration in milliseconds (`0` means unlimited).
        pub max_duration_ms: u32,
        /// Contact filter for this recognizer.
        pub filter: PointerFilter,
    }

    /// Configuration for a two-finger or trackpad pinch recognizer.
    #[nv_hybrid_struct]
    pub struct PinchConfig {
        /// Minimum contact separation in dp before measuring scale.
        pub min_span_dp: f32,
        /// Relative scale change required to activate (for example `0.04` for 4 percent).
        pub scale_slop: f32,
        /// Whether trackpad magnify gestures also drive this recognizer.
        pub allow_trackpad: bool,
    }

    /// Configuration for a two-finger or trackpad rotation recognizer.
    #[nv_hybrid_struct]
    pub struct RotateConfig {
        /// Minimum contact separation in dp before measuring angle.
        pub min_span_dp: f32,
        /// Angular change in radians required to activate.
        pub rotation_slop_rad: f32,
        /// Whether trackpad rotate gestures also drive this recognizer.
        pub allow_trackpad: bool,
    }

    /// Configuration for an application-driven manual recognizer.
    #[nv_hybrid_struct]
    pub struct ManualConfig {
        /// Contact filter for this recognizer.
        pub filter: PointerFilter,
    }

    /// Composable gesture specification tree node (leaf recognizer or composition group).
    #[nv_hybrid_tagged_enum]
    pub enum GestureSpecNode {
        /// Single or multi-tap recognizer.
        Tap {
            /// Tap thresholds and pointer filter.
            config: TapConfig,
            /// Optional non-zero handle identifier referenced by cross-target relations.
            handle_id: u32,
            /// Cross-target arbitration relations.
            relations: Vec<GestureRelation>,
        },
        /// Long-press recognizer.
        LongPress {
            /// Long-press thresholds and pointer filter.
            config: LongPressConfig,
            /// Optional non-zero handle identifier referenced by cross-target relations.
            handle_id: u32,
            /// Cross-target arbitration relations.
            relations: Vec<GestureRelation>,
        },
        /// Pan drag recognizer.
        Pan {
            /// Pan thresholds, offset bounds, and pointer filter.
            config: PanConfig,
            /// Optional non-zero handle identifier referenced by cross-target relations.
            handle_id: u32,
            /// Cross-target arbitration relations.
            relations: Vec<GestureRelation>,
        },
        /// Directional swipe recognizer.
        Swipe {
            /// Swipe direction mask, velocity, distance, and pointer filter.
            config: SwipeConfig,
            /// Optional non-zero handle identifier referenced by cross-target relations.
            handle_id: u32,
            /// Cross-target arbitration relations.
            relations: Vec<GestureRelation>,
        },
        /// Two-finger or trackpad pinch recognizer.
        Pinch {
            /// Pinch span, slop, and trackpad settings.
            config: PinchConfig,
            /// Optional non-zero handle identifier referenced by cross-target relations.
            handle_id: u32,
            /// Cross-target arbitration relations.
            relations: Vec<GestureRelation>,
        },
        /// Two-finger or trackpad rotation recognizer.
        Rotate {
            /// Rotation span, slop, and trackpad settings.
            config: RotateConfig,
            /// Optional non-zero handle identifier referenced by cross-target relations.
            handle_id: u32,
            /// Cross-target arbitration relations.
            relations: Vec<GestureRelation>,
        },
        /// Application-driven manual recognizer.
        Manual {
            /// Pointer filter for contacts tracked by this manual recognizer.
            config: ManualConfig,
            /// Optional non-zero handle identifier referenced by cross-target relations.
            handle_id: u32,
            /// Cross-target arbitration relations.
            relations: Vec<GestureRelation>,
        },
        /// Composition group combining child gesture nodes under one arbitration policy.
        Group {
            /// Arbitration policy governing child recognizers.
            composition: Composition,
            /// Ordered child gesture nodes.
            children: Vec<GestureSpecNode>,
            /// Optional non-zero handle identifier referenced by cross-target relations.
            handle_id: u32,
            /// Cross-target arbitration relations.
            relations: Vec<GestureRelation>,
        },
    }
