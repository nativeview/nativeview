//! What keys and clicks mean in a table: [`Command`] and [`EditOn`].

use crate::selection::CursorStep;

/// A key that is pressed, with the keys held meanwhile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Key<'a> {
    /// Its name as browsers call it: `ArrowUp`, `Enter`, `a`, `A`.
    pub name: &'a str,
    /// Shift is held.
    pub shift: bool,
    /// The key for shortcuts is held: Command on Apple devices, Control elsewhere.
    pub primary: bool,
    /// Another key that makes a shortcut is held: Option or Alt, or Control on Apple devices.
    pub other: bool,
}

/// What a person wants from a table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command<'a> {
    /// Go to another cell, or select everything on the way there too.
    Go {
        /// Where to.
        step: CursorStep,
        /// Whether to select what is on the way.
        extend: bool,
    },
    /// Go to the next cell to fill in.
    Next {
        /// Backwards.
        back: bool,
    },
    /// Edit the cell, starting from what is in it.
    Edit,
    /// Edit the cell, starting with this text.
    Type(&'a str),
    /// Check or uncheck the cell, or open its record.
    Press,
    /// Empty the selected cells.
    Clear,
    /// Copy them.
    Copy,
    /// Copy them and empty them.
    Cut,
    /// Put in what was copied.
    Paste,
    /// Continue the first of the selected records in those below.
    FillDown,
    /// Select everything.
    SelectAll,
    /// Select only one cell again.
    Collapse,
    /// Show what is below a record or in a group, or hide it.
    SetOpen(bool),
    /// Put the selected records below the one in front of them.
    Indent,
    /// Put them beside the one they are below.
    Outdent,
    /// Put them in front of the record before them, where people set the order.
    Raise,
    /// Put them behind the record after them.
    Lower,
    /// Take back the last step.
    Undo,
    /// Do it again.
    Redo,
}

impl<'a> Key<'a> {
    /// What the key means, if a table has a meaning for it.
    ///
    /// `page` is how many records fit on the screen. With `is_rtl`, the first column is on the right.
    #[must_use]
    pub fn command(self, page: usize, is_rtl: bool) -> Option<Command<'a>> {
        // Names of keys that write nothing have several ASCII letters. One sign can be several `char`s.
        let text = Some(self.name).filter(|name| !name.is_empty() && !is_name(name));
        if self.other {
            // The arrows alone always go to another cell, also where something can be opened.
            if let ("ArrowLeft" | "ArrowRight", false) = (self.name, self.primary) {
                let is_deeper = (self.name == "ArrowRight") != is_rtl;
                return Some(match (self.shift, is_deeper) {
                    (false, open) => Command::SetOpen(open),
                    (true, true) => Command::Indent,
                    (true, false) => Command::Outdent,
                });
            }
            match (self.name, self.primary, self.shift) {
                ("ArrowUp", false, true) => return Some(Command::Raise),
                ("ArrowDown", false, true) => return Some(Command::Lower),
                _ => {}
            }
            // Many keyboards need Option or AltGr for `@`. With a letter or a digit it is a shortcut.
            return text.filter(|text| !text.is_ascii() || !text.contains(char::is_alphanumeric)).map(Command::Type);
        }
        let go = |step| Some(Command::Go { step, extend: self.shift });
        let sideways = |to_left: bool| match (to_left != is_rtl, self.primary) {
            (true, false) => go(CursorStep::Before),
            (false, false) => go(CursorStep::After),
            (true, true) => go(CursorStep::First),
            (false, true) => go(CursorStep::Last),
        };
        match (self.name, self.primary, self.shift) {
            ("ArrowUp", false, _) => go(CursorStep::Up(1)),
            ("ArrowDown", false, _) => go(CursorStep::Down(1)),
            ("ArrowUp" | "Home", true, _) => go(CursorStep::Top),
            ("ArrowDown" | "End", true, _) => go(CursorStep::Bottom),
            ("ArrowLeft", ..) => sideways(true),
            ("ArrowRight", ..) => sideways(false),
            ("PageUp", false, _) => go(CursorStep::Up(page.max(1))),
            ("PageDown", false, _) => go(CursorStep::Down(page.max(1))),
            ("Home", false, _) => go(CursorStep::First),
            ("End", false, _) => go(CursorStep::Last),
            ("Tab", false, back) => Some(Command::Next { back }),
            ("Enter" | "F2", false, false) => Some(Command::Edit),
            ("Escape", false, false) => Some(Command::Collapse),
            ("Backspace" | "Delete", false, false) => Some(Command::Clear),
            (" ", false, false) => Some(Command::Press),
            ("a" | "A", true, false) => Some(Command::SelectAll),
            ("c" | "C", true, false) => Some(Command::Copy),
            ("x" | "X", true, false) => Some(Command::Cut),
            ("v" | "V", true, false) => Some(Command::Paste),
            ("d" | "D", true, false) => Some(Command::FillDown),
            ("z" | "Z", true, false) => Some(Command::Undo),
            ("z" | "Z", true, true) | ("y" | "Y", true, false) => Some(Command::Redo),
            (" ", ..) | (_, true, _) => None,
            _ => text.map(Command::Type),
        }
    }
}

fn is_name(key: &str) -> bool {
    let mut chars = key.chars();
    chars.next().is_some_and(|first| first.is_ascii_uppercase())
        && chars.next().is_some_and(|second| second.is_ascii_alphanumeric())
}

/// What starts an edit. Apps choose it for a table, and for single columns.
///
/// ```rust
/// use nativeview_collection::EditOn;
///
/// // A form-like table: every click edits.
/// let quick = EditOn { click: true, ..EditOn::default() };
/// // Only on purpose: typing by accident changes nothing.
/// let careful = EditOn { typing: false, ..EditOn::default() };
/// assert!(quick.is_possible() && careful.is_possible() && !EditOn::NEVER.is_possible());
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[allow(clippy::struct_excessive_bools, reason = "each of them is a way of its own to start an edit")]
pub struct EditOn {
    /// A click on the cell.
    pub click: bool,
    /// Two clicks on the cell.
    pub double_click: bool,
    /// Enter, or F2.
    pub enter: bool,
    /// Typing a letter or a digit, which replaces what is in the cell.
    pub typing: bool,
}

impl Default for EditOn {
    fn default() -> Self {
        Self { click: false, double_click: true, enter: true, typing: true }
    }
}

impl EditOn {
    /// Nothing does: the cells can only be read. That includes pasting, emptying and filling them.
    pub const NEVER: Self = Self { click: false, double_click: false, enter: false, typing: false };

    /// Whether the cells can be changed at all.
    #[must_use]
    pub fn is_possible(self) -> bool {
        self != Self::NEVER
    }

    /// Whether a click does it, or two.
    #[must_use]
    pub const fn is_by_pointer(self) -> bool {
        self.click || self.double_click
    }
}
