//! Declarative Hybrid FFI specification for `nativeview-tv`.
//!
//! 2D spatial focus navigation, TV remote and gamepad input normalization, and title-safe
//! overscan geometry shared across Rust, C++20, Swift 6, Kotlin, Dart, and TypeScript via a
//! single Rust implementation.

#![allow(missing_docs)]

#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "tv")]
pub mod ffi {
    /// Cardinal 2D directional focus movement.
    #[nv_hybrid_enum]
    pub enum FocusDirection {
        /// Move focus upward (`-Y`).
        Up = 0,
        /// Move focus downward (`+Y`).
        Down = 1,
        /// Move focus leftward (`-X`).
        Left = 2,
        /// Move focus rightward (`+X`).
        Right = 3,
    }

    /// High-level TV remote, gamepad, or keyboard action.
    #[nv_hybrid_enum]
    pub enum RemoteAction {
        /// Move focus upward.
        MoveUp = 0,
        /// Move focus downward.
        MoveDown = 1,
        /// Move focus leftward.
        MoveLeft = 2,
        /// Move focus rightward.
        MoveRight = 3,
        /// Primary confirmation, OK, Enter, or A button.
        Select = 4,
        /// Back, Escape, or B button.
        Back = 5,
        /// Toggle media playback.
        PlayPause = 6,
        /// Start media playback.
        Play = 7,
        /// Pause media playback.
        Pause = 8,
        /// Stop media playback.
        Stop = 9,
        /// Fast-forward playback.
        FastForward = 10,
        /// Rewind playback.
        Rewind = 11,
        /// Skip to next track or chapter.
        TrackNext = 12,
        /// Return to previous track or chapter.
        TrackPrevious = 13,
        /// Top-level remote Menu or Start button.
        Menu = 14,
        /// Secondary context menu, Tools, or View button.
        ContextMenu = 15,
        /// Program information button.
        Info = 16,
        /// Electronic program guide button.
        Guide = 17,
        /// Increment channel or page.
        ChannelUp = 18,
        /// Decrement channel or page.
        ChannelDown = 19,
        /// HbbTV or CE-HTML red function key.
        ColorRed = 20,
        /// HbbTV or CE-HTML green function key.
        ColorGreen = 21,
        /// HbbTV or CE-HTML yellow function key.
        ColorYellow = 22,
        /// HbbTV or CE-HTML blue function key.
        ColorBlue = 23,
        /// Exit application key.
        Exit = 24,
        /// Numeric keypad digit 0.
        Digit0 = 25,
        /// Numeric keypad digit 1.
        Digit1 = 26,
        /// Numeric keypad digit 2.
        Digit2 = 27,
        /// Numeric keypad digit 3.
        Digit3 = 28,
        /// Numeric keypad digit 4.
        Digit4 = 29,
        /// Numeric keypad digit 5.
        Digit5 = 30,
        /// Numeric keypad digit 6.
        Digit6 = 31,
        /// Numeric keypad digit 7.
        Digit7 = 32,
        /// Numeric keypad digit 8.
        Digit8 = 33,
        /// Numeric keypad digit 9.
        Digit9 = 34,
    }

    /// TV browser or WebView family selecting the legacy key-code table.
    #[nv_hybrid_enum]
    pub enum WebTvPlatform {
        /// Desktop browsers, CE-HTML, and HbbTV / OIPF key codes.
        Standard = 0,
        /// Samsung Tizen TV input device key codes.
        Tizen = 1,
        /// LG webOS and NetCast TV key codes.
        WebOs = 2,
        /// Android TV, Google TV, and Fire TV WebViews.
        AndroidTv = 3,
        /// Xbox Edge and WebView2 gamepad-as-keyboard codes.
        Xbox = 4,
        /// PlayStation WebKit browser.
        PlayStation = 5,
    }

    /// Active text-editing context determining which keys pass through to editable inputs.
    #[nv_hybrid_enum]
    pub enum TextInputContext {
        /// Focus is not inside a text-editing control.
        None = 0,
        /// Single-line text control where horizontal arrows, Enter, and digits stay inside the input.
        SingleLine = 1,
        /// Multi-line text control where all directional arrows, Enter, and digits stay inside the input.
        MultiLine = 2,
    }

    /// Outcome produced by dispatching a timestamped remote input through spatial focus.
    #[nv_hybrid_tagged_enum]
    pub enum FocusOutcome {
        /// Directional move succeeded and transferred focus to the given node identifier.
        Moved(u32),
        /// Directional move found no reachable target; focus remains unchanged.
        Blocked,
        /// Auto-repeat input was dropped by the repeat throttle.
        Throttled,
        /// Non-directional remote action forwarded to the application.
        Action(RemoteAction),
    }

    /// Axis-aligned 2D layout rectangle in logical surface coordinates.
    #[nv_hybrid_struct]
    pub struct SpatialRect {
        /// Left coordinate in logical pixels.
        pub x: f32,
        /// Top coordinate in logical pixels.
        pub y: f32,
        /// Width in logical pixels.
        pub width: f32,
        /// Height in logical pixels.
        pub height: f32,
    }

    /// Focusable layout node registered with the spatial focus engine.
    #[nv_hybrid_struct]
    pub struct SpatialFocusNode {
        /// Non-zero unique node identifier.
        pub id: u32,
        /// Axis-aligned layout rectangle in logical surface coordinates.
        pub rect: SpatialRect,
        /// Optional focus group identifier (`0` means ungrouped).
        pub group_id: u32,
        /// When true, the node is ineligible to receive focus.
        pub disabled: bool,
        /// When true, confines directional focus inside this node's group or modal scope.
        pub traps_focus: bool,
        /// Explicit upward neighbor node identifier (`0` uses geometric scoring; self pins focus).
        pub next_up: u32,
        /// Explicit downward neighbor node identifier (`0` uses geometric scoring; self pins focus).
        pub next_down: u32,
        /// Explicit leftward neighbor node identifier (`0` uses geometric scoring; self pins focus).
        pub next_left: u32,
        /// Explicit rightward neighbor node identifier (`0` uses geometric scoring; self pins focus).
        pub next_right: u32,
    }

    /// Timestamped remote, gamepad, or keyboard action event.
    #[nv_hybrid_struct]
    pub struct RemoteInput {
        /// Normalized remote action.
        pub action: RemoteAction,
        /// Monotonic event timestamp in microseconds.
        pub timestamp_us: u64,
        /// True when the event is an auto-repeat from a held key or button.
        pub repeat: bool,
    }

    /// Scrollable viewport geometry and safe margin for auto-scroll calculations.
    #[nv_hybrid_struct]
    pub struct ScrollRegion {
        /// Current horizontal scroll offset in logical pixels.
        pub viewport_origin_x: f32,
        /// Current vertical scroll offset in logical pixels.
        pub viewport_origin_y: f32,
        /// Visible viewport width in logical pixels.
        pub viewport_width: f32,
        /// Visible viewport height in logical pixels.
        pub viewport_height: f32,
        /// Total scrollable content width in logical pixels.
        pub content_width: f32,
        /// Total scrollable content height in logical pixels.
        pub content_height: f32,
        /// Safe margin kept around focused elements when scrolling them into view.
        pub margin_px: f32,
    }

    /// Computed scroll offset adjustment bringing a focused node and safe margin into view.
    #[nv_hybrid_struct]
    pub struct ScrollAdjustment {
        /// Clamped horizontal scroll offset target.
        pub target_offset_x: f32,
        /// Clamped vertical scroll offset target.
        pub target_offset_y: f32,
        /// True when the target offset differs from the current viewport origin.
        pub changed: bool,
    }

    /// Title-safe TV overscan insets in logical pixels.
    #[nv_hybrid_struct]
    pub struct TvOverscanInsets {
        /// Top safe-area inset in logical pixels.
        pub top: f32,
        /// Right safe-area inset in logical pixels.
        pub right: f32,
        /// Bottom safe-area inset in logical pixels.
        pub bottom: f32,
        /// Left safe-area inset in logical pixels.
        pub left: f32,
    }

    /// Key-down event snapshot from a TV browser or WebView.
    #[nv_hybrid_struct]
    pub struct WebKeyInput {
        /// W3C `KeyboardEvent.key` value.
        pub key: String,
        /// W3C `KeyboardEvent.code` physical key identifier.
        pub code: String,
        /// Legacy numeric `KeyboardEvent.keyCode`.
        pub key_code: u32,
        /// True when an IME composition session is active.
        pub is_composing: bool,
        /// True when Ctrl, Meta, or Alt is held.
        pub command_modifier: bool,
        /// Active text-editing context determining which keys pass through to inputs.
        pub text_input: TextInputContext,
    }

    /// Polled standard-mapping gamepad state for edge detection and auto-repeat.
    #[nv_hybrid_struct]
    pub struct GamepadFrame {
        /// Bitmask where bit `i` is set when standard button `i` is pressed.
        pub pressed: u32,
        /// Left stick horizontal axis in `[-1.0, 1.0]` (`+x` points right).
        pub axis_x: f32,
        /// Left stick vertical axis in `[-1.0, 1.0]` (`+y` points down).
        pub axis_y: f32,
    }

    /// Stateful 2D TV spatial focus engine, remote/gamepad input normalizer, and overscan calculator.
    #[nv_hybrid_module(
        name = "Tv",
        binding = "direct",
        impl = "rust"
    )]
    pub trait TvSpec {
        /// Enables or disables directional wrap-around at container edges.
        fn set_wrap_axis(&mut self, wrap: bool);

        /// Returns whether directional wrap-around is currently enabled.
        fn wrap_axis(&self) -> bool;

        /// Sets the visible viewport rectangle preferred by initial focus, or clears it when empty.
        fn set_viewport(&mut self, viewport: Option<SpatialRect>);

        /// Registers or updates one or more focusable nodes in the spatial arena.
        fn register_nodes(&mut self, nodes: Vec<SpatialFocusNode>);

        /// Replaces every registered node while preserving focus and group memory for surviving nodes.
        fn replace_nodes(&mut self, nodes: Vec<SpatialFocusNode>);

        /// Removes a node by identifier, clearing active focus and group memory referencing it.
        fn unregister_node(&mut self, id: u32) -> bool;

        /// Clears all nodes, active focus, group memory, repeat throttle, and gamepad state.
        fn clear(&mut self);

        /// Returns the currently focused node identifier, or empty when nothing is focused.
        fn focused(&self) -> Option<u32>;

        /// Sets focus to `id` when registered, enabled, and geometrically valid. Returns true on success.
        fn set_focus(&mut self, id: u32) -> bool;

        /// Clears the currently focused node without erasing group memory.
        fn clear_focus(&mut self);

        /// Moves focus one step in `direction` and returns the newly focused node identifier, or empty if blocked.
        fn move_focus(&mut self, direction: FocusDirection) -> Option<u32>;

        /// Dispatches a timestamped remote input through repeat throttling and spatial focus movement.
        fn handle_input(&mut self, input: RemoteInput) -> FocusOutcome;

        /// Returns the most recently focused node remembered for `group_id`, or empty if not cached.
        fn last_focused_in_group(&self, group_id: u32) -> Option<u32>;

        /// Computes a clamped scroll adjustment bringing `node_id` plus `region.margin_px` into view.
        fn compute_scroll_into_view(
            &self,
            node_id: u32,
            region: ScrollRegion,
        ) -> Option<ScrollAdjustment>;

        /// Computes symmetric title-safe overscan insets for `(width, height)` at `ratio` (default `0.05`).
        fn overscan_for_viewport(&self, width: f32, height: f32, ratio: f32) -> TvOverscanInsets;

        /// Returns the title-safe inner rectangle after applying `insets` to `(width, height)`.
        fn overscan_safe_rect(
            &self,
            insets: TvOverscanInsets,
            width: f32,
            height: f32,
        ) -> SpatialRect;

        /// Detects the TV browser family from a `navigator.userAgent` string.
        fn detect_web_tv_platform(&self, user_agent: String) -> WebTvPlatform;

        /// Normalizes a TV browser key-down event into a `RemoteAction`, or empty when it must pass through.
        fn map_web_tv_key(
            &self,
            platform: WebTvPlatform,
            input: WebKeyInput,
        ) -> Option<RemoteAction>;

        /// Consumes one polled gamepad frame at `now_us` and returns fresh presses and due auto-repeats.
        fn poll_gamepad(&mut self, frame: GamepadFrame, now_us: u64) -> Vec<RemoteInput>;

        /// Resets held gamepad buttons and stick hysteresis state (e.g. on disconnect).
        fn reset_gamepad(&mut self);
    }
}

pub use ffi::*;
