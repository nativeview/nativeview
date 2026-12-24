//! What asked for a context menu (`pointer::hold` decides it from DOM events).

/// How a context menu was asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuInput {
    /// Secondary click (or `Ctrl`-click).
    Pointer,
    /// Long press with a finger or pen.
    Touch,
    /// Context-menu key or `Shift+F10`.
    Keyboard,
}

impl MenuInput {
    /// Lower-case name, as stylesheets match on it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pointer => "pointer",
            Self::Touch => "touch",
            Self::Keyboard => "keyboard",
        }
    }
}
