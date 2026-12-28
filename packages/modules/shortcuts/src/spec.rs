//! Declarative Hybrid FFI specification for `nativeview-shortcuts`.
//!
//! Priority-scoped keyboard shortcut parsing, matching, conflict detection, and hint formatting
//! shared across Rust, C++20, Swift 6, Kotlin, Dart, and TypeScript via a single Rust
//! implementation.

#![allow(missing_docs)]

#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "shortcuts")]
pub mod ffi {
    /// Platform convention for the primary command modifier and formatted shortcut hints.
    #[nv_hybrid_enum]
    pub enum PlatformKeyStyle {
        /// Apple platforms where primary maps to Meta (`⌘`) and hints use glyphs (`⌘⇧⌥⌃`).
        Apple = 0,
        /// Windows, Linux, and Android where primary maps to Ctrl and hints use labels (`Ctrl+Shift+Alt+`).
        Standard = 1,
    }

    /// Controls whether a shortcut may fire while focus is inside an editable text control.
    #[nv_hybrid_enum]
    pub enum ShortcutInputPolicy {
        /// Suppress shortcut while focus is inside a text input or editable field.
        BlockInTextInput = 0,
        /// Allow shortcut even when focus is inside an editable text control.
        AllowInTextInput = 1,
    }

    /// Controls whether an unmodified `Enter`/`Space` shortcut may steal activation from a focused
    /// interactive control (e.g. `Button`, `Link`, `Switch`, `Checkbox`).
    #[nv_hybrid_enum]
    pub enum ShortcutControlPolicy {
        /// Yield unmodified `Enter`/`Space` to focused interactive controls (default).
        BlockOnInteractiveControl = 0,
        /// Allow shortcut to override even when an interactive control holds focus.
        AllowOnInteractiveControl = 1,
    }

    /// Canonical W3C `KeyboardEvent.code` physical key positions.
    #[nv_hybrid_enum]
    pub enum PhysicalKeyCode {
        /// Unassigned or absent physical key.
        None = 0,
        /// Physical `KeyA` key.
        KeyA = 1,
        /// Physical `KeyB` key.
        KeyB = 2,
        /// Physical `KeyC` key.
        KeyC = 3,
        /// Physical `KeyD` key.
        KeyD = 4,
        /// Physical `KeyE` key.
        KeyE = 5,
        /// Physical `KeyF` key.
        KeyF = 6,
        /// Physical `KeyG` key.
        KeyG = 7,
        /// Physical `KeyH` key.
        KeyH = 8,
        /// Physical `KeyI` key.
        KeyI = 9,
        /// Physical `KeyJ` key.
        KeyJ = 10,
        /// Physical `KeyK` key.
        KeyK = 11,
        /// Physical `KeyL` key.
        KeyL = 12,
        /// Physical `KeyM` key.
        KeyM = 13,
        /// Physical `KeyN` key.
        KeyN = 14,
        /// Physical `KeyO` key.
        KeyO = 15,
        /// Physical `KeyP` key.
        KeyP = 16,
        /// Physical `KeyQ` key.
        KeyQ = 17,
        /// Physical `KeyR` key.
        KeyR = 18,
        /// Physical `KeyS` key.
        KeyS = 19,
        /// Physical `KeyT` key.
        KeyT = 20,
        /// Physical `KeyU` key.
        KeyU = 21,
        /// Physical `KeyV` key.
        KeyV = 22,
        /// Physical `KeyW` key.
        KeyW = 23,
        /// Physical `KeyX` key.
        KeyX = 24,
        /// Physical `KeyY` key.
        KeyY = 25,
        /// Physical `KeyZ` key.
        KeyZ = 26,
        /// Top-row `Digit0` key.
        Digit0 = 27,
        /// Top-row `Digit1` key.
        Digit1 = 28,
        /// Top-row `Digit2` key.
        Digit2 = 29,
        /// Top-row `Digit3` key.
        Digit3 = 30,
        /// Top-row `Digit4` key.
        Digit4 = 31,
        /// Top-row `Digit5` key.
        Digit5 = 32,
        /// Top-row `Digit6` key.
        Digit6 = 33,
        /// Top-row `Digit7` key.
        Digit7 = 34,
        /// Top-row `Digit8` key.
        Digit8 = 35,
        /// Top-row `Digit9` key.
        Digit9 = 36,
        /// `Minus` (`-`) key.
        Minus = 37,
        /// `Equal` (`=`) key.
        Equal = 38,
        /// `BracketLeft` (`[`) key.
        BracketLeft = 39,
        /// `BracketRight` (`]`) key.
        BracketRight = 40,
        /// `Backslash` (`\`) key.
        Backslash = 41,
        /// `Semicolon` (`;`) key.
        Semicolon = 42,
        /// `Quote` (`'`) key.
        Quote = 43,
        /// `Backquote` (`` ` ``) key.
        Backquote = 44,
        /// `Comma` (`,`) key.
        Comma = 45,
        /// `Period` (`.`) key.
        Period = 46,
        /// `Slash` (`/`) key.
        Slash = 47,
        /// ISO `IntlBackslash` key.
        IntlBackslash = 48,
        /// Spacebar (`Space`) key.
        Space = 49,
        /// Main `Enter` or `Return` key.
        Enter = 50,
        /// `Escape` key.
        Escape = 51,
        /// `Tab` key.
        Tab = 52,
        /// `Backspace` key.
        Backspace = 53,
        /// Forward `Delete` key.
        Delete = 54,
        /// `Home` navigation key.
        Home = 55,
        /// `End` navigation key.
        End = 56,
        /// `PageUp` key.
        PageUp = 57,
        /// `PageDown` key.
        PageDown = 58,
        /// `ArrowUp` cursor key.
        ArrowUp = 59,
        /// `ArrowDown` cursor key.
        ArrowDown = 60,
        /// `ArrowLeft` cursor key.
        ArrowLeft = 61,
        /// `ArrowRight` cursor key.
        ArrowRight = 62,
        /// Function key `F1`.
        F1 = 63,
        /// Function key `F2`.
        F2 = 64,
        /// Function key `F3`.
        F3 = 65,
        /// Function key `F4`.
        F4 = 66,
        /// Function key `F5`.
        F5 = 67,
        /// Function key `F6`.
        F6 = 68,
        /// Function key `F7`.
        F7 = 69,
        /// Function key `F8`.
        F8 = 70,
        /// Function key `F9`.
        F9 = 71,
        /// Function key `F10`.
        F10 = 72,
        /// Function key `F11`.
        F11 = 73,
        /// Function key `F12`.
        F12 = 74,
        /// Numeric keypad `0` key.
        Numpad0 = 75,
        /// Numeric keypad `1` key.
        Numpad1 = 76,
        /// Numeric keypad `2` key.
        Numpad2 = 77,
        /// Numeric keypad `3` key.
        Numpad3 = 78,
        /// Numeric keypad `4` key.
        Numpad4 = 79,
        /// Numeric keypad `5` key.
        Numpad5 = 80,
        /// Numeric keypad `6` key.
        Numpad6 = 81,
        /// Numeric keypad `7` key.
        Numpad7 = 82,
        /// Numeric keypad `8` key.
        Numpad8 = 83,
        /// Numeric keypad `9` key.
        Numpad9 = 84,
        /// Numeric keypad `Enter` key.
        NumpadEnter = 85,
        /// Numeric keypad `+` key.
        NumpadAdd = 86,
        /// Numeric keypad `-` key.
        NumpadSubtract = 87,
    }

    /// Canonical named W3C `KeyboardEvent.key` values.
    #[nv_hybrid_enum]
    pub enum NamedShortcutKey {
        /// `Enter` or `Return` key.
        Enter = 1,
        /// `Escape` key.
        Escape = 2,
        /// `Space` key.
        Space = 3,
        /// `Tab` key.
        Tab = 4,
        /// `Backspace` key.
        Backspace = 5,
        /// Forward `Delete` key.
        Delete = 6,
        /// `ArrowUp` key.
        ArrowUp = 7,
        /// `ArrowDown` key.
        ArrowDown = 8,
        /// `ArrowLeft` key.
        ArrowLeft = 9,
        /// `ArrowRight` key.
        ArrowRight = 10,
        /// `Home` key.
        Home = 11,
        /// `End` key.
        End = 12,
        /// `PageUp` key.
        PageUp = 13,
        /// `PageDown` key.
        PageDown = 14,
        /// Function key `F1`.
        F1 = 15,
        /// Function key `F2`.
        F2 = 16,
        /// Function key `F3`.
        F3 = 17,
        /// Function key `F4`.
        F4 = 18,
        /// Function key `F5`.
        F5 = 19,
        /// Function key `F6`.
        F6 = 20,
        /// Function key `F7`.
        F7 = 21,
        /// Function key `F8`.
        F8 = 22,
        /// Function key `F9`.
        F9 = 23,
        /// Function key `F10`.
        F10 = 24,
        /// Function key `F11`.
        F11 = 25,
        /// Function key `F12`.
        F12 = 26,
    }

    /// Trigger distinguishing physical key positions, layout-aware characters, and named keys.
    #[nv_hybrid_tagged_enum]
    pub enum KeyTrigger {
        /// Layout-independent physical key position (e.g. `KeyK` on Cyrillic or Greek layouts).
        Physical(PhysicalKeyCode),
        /// Layout-aware Unicode scalar code point (e.g. `0x3F` for `?` or `0x7A` for `z`).
        LogicalChar(u32),
        /// Named W3C key (e.g. `Escape`, `Enter`, `ArrowDown`, `F5`).
        Named(NamedShortcutKey),
    }

    /// Declarative keyboard shortcut specification.
    #[nv_hybrid_struct]
    pub struct ShortcutSpec {
        /// Modifier bitmask: `1` = Primary, `2` = Ctrl, `4` = Meta, `8` = Shift, `16` = Alt.
        pub mods: u8,
        /// Key trigger (physical position, logical character code point, or named key).
        pub trigger: KeyTrigger,
        /// Controls whether this shortcut may fire while focus is inside an editable text control.
        pub input_policy: ShortcutInputPolicy,
        /// Controls whether unmodified `Enter`/`Space` may fire while an interactive control holds focus.
        pub control_policy: ShortcutControlPolicy,
        /// Whether hosts should call `preventDefault()` when this binding matches.
        pub prevent_default: bool,
        /// Whether held key-repeat events re-fire this binding.
        pub allow_repeat: bool,
    }

    /// Key-down event snapshot passed to shortcut resolution.
    #[nv_hybrid_struct]
    pub struct ShortcutInput {
        /// Logical key value (W3C `KeyboardEvent.key`, e.g. `"k"`, `"Escape"`, `"?"`).
        pub key: String,
        /// Physical key position (W3C `KeyboardEvent.code`, e.g. `"KeyK"`, or empty if unavailable).
        pub code: String,
        /// Whether the Control modifier is held.
        pub ctrl: bool,
        /// Whether the Meta / Command / Super modifier is held.
        pub meta: bool,
        /// Whether the Shift modifier is held.
        pub shift: bool,
        /// Whether the Alt / Option modifier is held.
        pub alt: bool,
        /// Whether this event is an OS auto-repeat from holding a key down.
        pub repeat: bool,
        /// Whether focus is currently inside an editable text input.
        pub in_text_input: bool,
        /// Whether focus is currently on an interactive activation control (button, link, etc.).
        pub in_interactive_control: bool,
        /// Whether an IME composition session is currently active.
        pub is_composing: bool,
        /// Legacy virtual key code (`229` indicates active IME processing).
        pub key_code: u32,
    }

    /// Detected duplicate shortcut binding shadowed by a higher-priority or newer active binding.
    #[nv_hybrid_struct]
    pub struct ShortcutConflict {
        /// Formatted shortcut label using Apple symbols (e.g. `⌘K`).
        pub apple_label: String,
        /// Formatted shortcut label using standard labels (e.g. `Ctrl+K`).
        pub standard_label: String,
        /// Identifier of the winning binding.
        pub winner_binding_id: u32,
        /// Identifier of the scope owning the winning binding.
        pub winner_scope_id: u32,
        /// Priority of the winning scope.
        pub winner_priority: i32,
        /// Identifier of the shadowed binding.
        pub shadowed_binding_id: u32,
        /// Identifier of the scope owning the shadowed binding.
        pub shadowed_scope_id: u32,
        /// Priority of the shadowed scope.
        pub shadowed_priority: i32,
        /// True when both bindings belong to the same scope.
        pub same_scope: bool,
    }

    /// Stateful priority-scoped keyboard shortcut registry, matcher, conflict detector, and hint formatter.
    #[nv_hybrid_module(
        name = "Shortcuts",
        binding = "direct",
        impl = "rust"
    )]
    pub trait ShortcutsSpec {
        /// Pushes a new shortcut scope and returns its non-zero scope identifier.
        fn push_scope(&mut self, priority: i32, active: bool, blocks_lower_scopes: bool) -> u32;

        /// Updates a scope's priority, active state, and modal barrier flag. Returns true when found.
        fn update_scope(
            &mut self,
            scope_id: u32,
            priority: i32,
            active: bool,
            blocks_lower_scopes: bool,
        ) -> bool;

        /// Sets whether a scope currently participates in resolution. Returns true if the flag changed.
        fn set_scope_active(&mut self, scope_id: u32, active: bool) -> bool;

        /// Removes a scope and all bindings registered inside it. Returns true when found.
        fn pop_scope(&mut self, scope_id: u32) -> bool;

        /// Registers a shortcut binding inside `scope_id` and returns its non-zero binding identifier.
        /// Fails with invalid-argument status when `scope_id` does not exist, modifier bits are out of range,
        /// or a logical character code point is not a valid Unicode scalar value.
        fn register(&mut self, scope_id: u32, spec: ShortcutSpec) -> Result<u32, NvModStatus>;

        /// Updates an existing binding's specification. Returns true when the packed rule changed.
        fn update_binding(&mut self, binding_id: u32, spec: ShortcutSpec) -> Result<bool, NvModStatus>;

        /// Unregisters a shortcut binding by identifier. Returns true when found.
        fn unregister(&mut self, binding_id: u32) -> bool;

        /// Removes all scopes and bindings from this registry instance.
        fn clear(&mut self);

        /// Resolves the highest-priority active binding matching `input` under `platform`, or empty on no match.
        fn resolve(&self, input: ShortcutInput, platform: PlatformKeyStyle) -> Option<u32>;

        /// Formats a shortcut specification as a platform-appropriate label (e.g. `⌘K` or `Ctrl+K`).
        fn format_hint(
            &self,
            spec: ShortcutSpec,
            platform: PlatformKeyStyle,
        ) -> Result<String, NvModStatus>;

        /// Validates cross-platform portability constraints (rejects unassigned physical keys, control characters,
        /// and Alt plus ASCII letter logical triggers).
        fn validate_portable(&self, spec: ShortcutSpec) -> Result<(), String>;

        /// Detects duplicate triggers across overlapping active scopes (respecting modal barriers).
        fn detect_conflicts(&self) -> Vec<ShortcutConflict>;

        /// Classifies Apple vs Standard modifier convention from browser platform and user-agent strings.
        fn detect_platform_from_browser(
            &self,
            platform: String,
            user_agent: String,
        ) -> PlatformKeyStyle;

        /// Parses a W3C `KeyboardEvent.code` string into a canonical `PhysicalKeyCode`, or empty if unknown.
        fn parse_physical_code(&self, code: String) -> Option<PhysicalKeyCode>;

        /// Parses a W3C `KeyboardEvent.key` string (with cross-browser aliases) into a `NamedShortcutKey`, or empty if unknown.
        fn parse_named_key(&self, key: String) -> Option<NamedShortcutKey>;
    }
}

pub use ffi::*;
