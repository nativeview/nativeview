    /// Raw pointer contact sample fed into a gesture arena.
    #[nv_hybrid_struct]
    pub struct PointerInput {
        /// Device kind of the contact.
        pub pointer_kind: PointerKind,
        /// Host-assigned contact identifier.
        pub pointer_id: u32,
        /// Lifecycle phase of this contact sample.
        pub phase: PointerPhase,
        /// W3C button index for mouse or pen events (`0` for primary/touch).
        pub button: u32,
        /// Bitmask of currently pressed buttons.
        pub buttons: u32,
        /// Surface X coordinate in logical dp.
        pub x: f32,
        /// Surface Y coordinate in logical dp.
        pub y: f32,
        /// Whether this contact is the primary pointer.
        pub primary: bool,
        /// Modifier key bitmask.
        pub modifiers_mask: u32,
        /// Monotonic event timestamp in microseconds.
        pub timestamp_us: u64,
        /// Optional hit-tested target identifier under this contact.
        pub hit_target: Option<u32>,
        /// Whether the host has an active or undecided scroll gesture on this contact.
        pub scroll_pending: bool,
    }

    /// Trackpad continuous magnify or rotate sample fed into a gesture arena.
    #[nv_hybrid_struct]
    pub struct TrackpadInput {
        /// Trackpad gesture kind (`Magnify` or `Rotate`).
        pub kind: TrackpadKind,
        /// OS trackpad gesture phase.
        pub phase: TrackpadPhase,
        /// Focal X coordinate in logical dp.
        pub x: f32,
        /// Focal Y coordinate in logical dp.
        pub y: f32,
        /// Scale multiplier for `Magnify`, or clockwise radians for `Rotate`.
        pub delta: f32,
        /// Modifier key bitmask.
        pub modifiers_mask: u32,
        /// Monotonic event timestamp in microseconds.
        pub timestamp_us: u64,
        /// Optional hit-tested target identifier under the focal point.
        pub hit_target: Option<u32>,
    }

    /// Typed gesture recognition outcome emitted by the headless pointer arbiter.
    #[nv_hybrid_tagged_enum]
    pub enum GestureOutcome {
        /// Recognized tap or multi-tap event.
        Tap {
            /// Target identifier owning the recognizer.
            target: u32,
            /// Zero-based recognizer leaf slot index on `target`.
            slot: u32,
            /// Emitted gesture lifecycle phase.
            phase: GesturePhase,
            /// Focal X coordinate in logical dp.
            x: f32,
            /// Focal Y coordinate in logical dp.
            y: f32,
            /// Number of tracked contacts.
            pointer_count: u32,
            /// Event timestamp in microseconds.
            timestamp_us: u64,
            /// Taps recognized so far.
            tap_count: u32,
            /// Device kind of the tapping contact.
            pointer_kind: PointerKind,
            /// W3C button index.
            button: u32,
        },
        /// Recognized long-press event.
        LongPress {
            /// Target identifier owning the recognizer.
            target: u32,
            /// Zero-based recognizer leaf slot index on `target`.
            slot: u32,
            /// Emitted gesture lifecycle phase.
            phase: GesturePhase,
            /// Focal X coordinate in logical dp.
            x: f32,
            /// Focal Y coordinate in logical dp.
            y: f32,
            /// Number of tracked contacts.
            pointer_count: u32,
            /// Event timestamp in microseconds.
            timestamp_us: u64,
            /// Elapsed hold duration in milliseconds.
            duration_ms: u32,
            /// Device kind of the pressing contact.
            pointer_kind: PointerKind,
        },
        /// Recognized pan drag event.
        Pan {
            /// Target identifier owning the recognizer.
            target: u32,
            /// Zero-based recognizer leaf slot index on `target`.
            slot: u32,
            /// Emitted gesture lifecycle phase.
            phase: GesturePhase,
            /// Contact centroid X coordinate in logical dp.
            x: f32,
            /// Contact centroid Y coordinate in logical dp.
            y: f32,
            /// Number of tracked contacts.
            pointer_count: u32,
            /// Event timestamp in microseconds.
            timestamp_us: u64,
            /// Cumulative horizontal translation since activation in dp.
            translation_x: f32,
            /// Cumulative vertical translation since activation in dp.
            translation_y: f32,
            /// Incremental horizontal delta since the previous pan event in dp.
            delta_x: f32,
            /// Incremental vertical delta since the previous pan event in dp.
            delta_y: f32,
            /// Instantaneous horizontal velocity in dp per second.
            velocity_x: f32,
            /// Instantaneous vertical velocity in dp per second.
            velocity_y: f32,
        },
        /// Recognized directional swipe event.
        Swipe {
            /// Target identifier owning the recognizer.
            target: u32,
            /// Zero-based recognizer leaf slot index on `target`.
            slot: u32,
            /// Emitted gesture lifecycle phase.
            phase: GesturePhase,
            /// Focal X coordinate in logical dp.
            x: f32,
            /// Focal Y coordinate in logical dp.
            y: f32,
            /// Number of tracked contacts.
            pointer_count: u32,
            /// Event timestamp in microseconds.
            timestamp_us: u64,
            /// Recognized direction bitmask (`1` = Left, `2` = Right, `4` = Up, `8` = Down).
            direction_bits: u32,
            /// Release horizontal velocity in dp per second.
            velocity_x: f32,
            /// Release vertical velocity in dp per second.
            velocity_y: f32,
        },
        /// Recognized pinch scale event.
        Pinch {
            /// Target identifier owning the recognizer.
            target: u32,
            /// Zero-based recognizer leaf slot index on `target`.
            slot: u32,
            /// Emitted gesture lifecycle phase.
            phase: GesturePhase,
            /// Focal X coordinate in logical dp.
            x: f32,
            /// Focal Y coordinate in logical dp.
            y: f32,
            /// Number of tracked contacts (`0` for trackpad pinch).
            pointer_count: u32,
            /// Event timestamp in microseconds.
            timestamp_us: u64,
            /// Cumulative scale factor since pinch activation (`1.0` is unchanged).
            scale: f32,
            /// Incremental scale multiplier since the previous event.
            scale_delta: f32,
            /// Scale change rate per second.
            velocity: f32,
        },
        /// Recognized rotation angle event.
        Rotate {
            /// Target identifier owning the recognizer.
            target: u32,
            /// Zero-based recognizer leaf slot index on `target`.
            slot: u32,
            /// Emitted gesture lifecycle phase.
            phase: GesturePhase,
            /// Focal X coordinate in logical dp.
            x: f32,
            /// Focal Y coordinate in logical dp.
            y: f32,
            /// Number of tracked contacts (`0` for trackpad rotation).
            pointer_count: u32,
            /// Event timestamp in microseconds.
            timestamp_us: u64,
            /// Cumulative clockwise rotation in radians since activation.
            rotation_rad: f32,
            /// Incremental clockwise rotation in radians since the previous event.
            rotation_delta_rad: f32,
            /// Angular velocity in radians per second.
            velocity_rad_s: f32,
        },
        /// Manual recognizer state transition or touch update.
        StateChange {
            /// Target identifier owning the recognizer.
            target: u32,
            /// Zero-based recognizer leaf slot index on `target`.
            slot: u32,
            /// Emitted gesture lifecycle phase.
            phase: GesturePhase,
            /// Contact centroid X coordinate in logical dp.
            x: f32,
            /// Contact centroid Y coordinate in logical dp.
            y: f32,
            /// Number of tracked contacts.
            pointer_count: u32,
            /// Event timestamp in microseconds.
            timestamp_us: u64,
            /// Recognizer phase prior to this transition.
            from_phase: GesturePhase,
            /// Recognizer phase after this transition.
            to_phase: GesturePhase,
            /// Handle identifier attached to the manual recognizer.
            handle_id: u32,
        },
    }

    /// Frame-clock scheduling demand reported by a gesture arena.
    #[nv_hybrid_tagged_enum]
    pub enum FrameDemand {
        /// No deadlines or pending work; host timers may remain idle.
        Idle,
        /// Host should invoke `tick` on the next animation frame.
        NextFrame,
        /// Host should invoke `tick` after the specified delay in milliseconds.
        AfterMs {
            /// Delay in milliseconds until the earliest pending deadline fires.
            delay_ms: u64,
        },
    }

    /// Result of feeding one pointer sample, trackpad sample, frame tick, or manual command into an arena.
    #[nv_hybrid_struct]
    pub struct GestureStepResult {
        /// Ordered gesture outcomes recognized during this step.
        pub outcomes: Vec<GestureOutcome>,
        /// Next frame-clock tick demand after this step.
        pub next_demand: FrameDemand,
        /// True when a winning gesture asked the host to cancel an active scroll drag.
        pub cancelled_scroll: bool,
        /// True when a winning gesture asked the host to cancel a pending context menu.
        pub cancelled_context_menu: bool,
        /// Pointer identifiers claimed by active gestures (host should cancel app pointer streams for them).
        pub taken_over_pointers: Vec<u32>,
    }

    /// Headless multi-touch and trackpad gesture recognition and pointer-arbitration arena service.
    #[nv_hybrid_module(name = "Gestures", binding = "direct", impl = "rust")]
    pub trait GesturesSpec {
        /// Creates a new headless gesture arbiter arena sized to `(viewport_w, viewport_h)` logical dp.
        fn create_arena(&self, viewport_w: f32, viewport_h: f32) -> Result<GestureArenaHandle, NvModStatus>;

        /// Destroys a gesture arena handle and releases its targets and recognizer state.
        fn destroy_arena(&self, arena: GestureArenaHandle) -> Result<(), NvModStatus>;

        /// Returns the count of currently open gesture arena handles.
        fn live_arena_count(&self) -> u32;

        /// Updates the logical viewport dimensions of `arena`.
        fn set_viewport(&self, arena: GestureArenaHandle, width: f32, height: f32) -> Result<(), NvModStatus>;

        /// Installs OS gesture thresholds for `arena` (`0` fields inherit defaults).
        fn set_settings(&self, arena: GestureArenaHandle, settings: GestureSettings) -> Result<(), NvModStatus>;

        /// Clears all active contacts, recognizers, and pending deadlines in `arena` without emitting events.
        fn reset_arena(&self, arena: GestureArenaHandle) -> Result<(), NvModStatus>;

        /// Adds a gesture target node under `parent_target` (or root when empty), compiles `spec`, and returns its target identifier.
        fn add_target(
            &self,
            arena: GestureArenaHandle,
            parent_target: Option<u32>,
            priority: TreePriority,
            spec: GestureSpecNode,
        ) -> Result<u32, NvModStatus>;

        /// Replaces the compiled gesture specification on an existing `target` node.
        fn set_target_gestures(
            &self,
            arena: GestureArenaHandle,
            target: u32,
            priority: TreePriority,
            spec: GestureSpecNode,
        ) -> Result<(), NvModStatus>;

        /// Removes `target` from `arena` and detaches any recognizers running on it.
        fn remove_target(&self, arena: GestureArenaHandle, target: u32) -> Result<(), NvModStatus>;

        /// Feeds one raw pointer contact sample into `arena` and returns all recognized outcomes and arbitration decisions.
        fn on_pointer(
            &self,
            arena: GestureArenaHandle,
            sample: PointerInput,
        ) -> Result<GestureStepResult, NvModStatus>;

        /// Feeds one OS trackpad magnify or rotate sample into `arena` and returns all recognized outcomes.
        fn on_trackpad(
            &self,
            arena: GestureArenaHandle,
            sample: TrackpadInput,
        ) -> Result<GestureStepResult, NvModStatus>;

        /// Fires any recognizer deadlines due at frame-clock timestamp `now_ms` and returns emitted outcomes.
        fn tick(&self, arena: GestureArenaHandle, now_ms: u64) -> Result<GestureStepResult, NvModStatus>;

        /// Applies an explicit manual state transition command to recognizer `slot` on `target`.
        fn send_command(
            &self,
            arena: GestureArenaHandle,
            target: u32,
            slot: u32,
            action: GestureCommandAction,
        ) -> Result<GestureStepResult, NvModStatus>;

        /// Notifies `arena` that the host (for example native scroll) took over the specified pointer contact.
        fn on_host_takeover(
            &self,
            arena: GestureArenaHandle,
            pointer_kind: PointerKind,
            pointer_id: u32,
        ) -> Result<(), NvModStatus>;

        /// Returns the current state of recognizer `slot` on `target`.
        fn state_of(
            &self,
            arena: GestureArenaHandle,
            target: u32,
            slot: u32,
        ) -> Result<GestureRecognizerState, NvModStatus>;

        /// Returns the arena's next frame-clock tick demand at `now_ms`.
        fn demand(&self, arena: GestureArenaHandle, now_ms: u64) -> Result<FrameDemand, NvModStatus>;

        /// Returns true when `arena` holds no active contacts, attached targets, or pending deadlines.
        fn is_idle(&self, arena: GestureArenaHandle) -> Result<bool, NvModStatus>;
    }
