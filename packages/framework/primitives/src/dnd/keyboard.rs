//! Keyboard drag-and-drop command parsing (RTL-aware, multi-axis) and structured ARIA live-region
//! announcements.

use core::fmt::Write as _;

use super::geometry::{DndAxis, DropPosition};

/// Semantic keyboard command resolved from a `KeyDown` event on a sortable item.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum DndKeyCommand {
    /// Key is not a DnD command.
    #[default]
    None = 0,
    /// `Space` or `Enter`: lift focused item when idle, or commit drop when dragging.
    LiftOrDrop = 1,
    /// Move toward the start of the active container (`ArrowUp` vertical; `ArrowLeft` LTR /
    /// `ArrowRight` RTL horizontal/grid).
    MovePrev = 2,
    /// Move toward the end of the active container (`ArrowDown` vertical; `ArrowRight` LTR /
    /// `ArrowLeft` RTL horizontal/grid).
    MoveNext = 3,
    /// Move to the previous sibling container (`ArrowLeft` LTR / `ArrowRight` RTL for vertical
    /// lanes; `ArrowUp` for horizontal strips).
    MoveCrossPrev = 4,
    /// Move to the next sibling container (`ArrowRight` LTR / `ArrowLeft` RTL for vertical lanes;
    /// `ArrowDown` for horizontal strips).
    MoveCrossNext = 5,
    /// `Escape`: cancel the active drag and restore the item's original position.
    Cancel = 6,
}

/// Maps a W3C key string to a [`DndKeyCommand`] respecting container `axis`, `rtl` flow, and
/// whether a keyboard drag is currently `active`.
#[inline]
pub fn parse_dnd_key(key: &str, axis: DndAxis, rtl: bool, active: bool) -> DndKeyCommand {
    match key {
        " " | "Space" | "Spacebar" | "Enter" => DndKeyCommand::LiftOrDrop,
        "Escape" if active => DndKeyCommand::Cancel,
        "ArrowUp" if active => match axis {
            DndAxis::Vertical => DndKeyCommand::MovePrev,
            DndAxis::Horizontal | DndAxis::Grid => DndKeyCommand::MoveCrossPrev,
        },
        "ArrowDown" if active => match axis {
            DndAxis::Vertical => DndKeyCommand::MoveNext,
            DndAxis::Horizontal | DndAxis::Grid => DndKeyCommand::MoveCrossNext,
        },
        "ArrowLeft" if active => match axis {
            DndAxis::Vertical => {
                if rtl {
                    DndKeyCommand::MoveCrossNext
                } else {
                    DndKeyCommand::MoveCrossPrev
                }
            }
            DndAxis::Horizontal | DndAxis::Grid => {
                if rtl {
                    DndKeyCommand::MoveNext
                } else {
                    DndKeyCommand::MovePrev
                }
            }
        },
        "ArrowRight" if active => match axis {
            DndAxis::Vertical => {
                if rtl {
                    DndKeyCommand::MoveCrossPrev
                } else {
                    DndKeyCommand::MoveCrossNext
                }
            }
            DndAxis::Horizontal | DndAxis::Grid => {
                if rtl {
                    DndKeyCommand::MovePrev
                } else {
                    DndKeyCommand::MoveNext
                }
            }
        },
        _ => DndKeyCommand::None,
    }
}

/// Structured drag lifecycle event formatted into an ARIA live-region announcement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DndAnnouncementKind<'a> {
    /// Item was lifted (pointer or keyboard).
    PickedUp {
        /// Human-readable label of the lifted item.
        item: &'a str,
        /// Human-readable label of the source container (may be empty).
        container: &'a str,
        /// Zero-based index inside the source container.
        index: usize,
        /// Total items in the source container.
        total: usize,
    },
    /// Active item moved relative to a sibling target item.
    Moved {
        /// Human-readable label of the dragged item.
        item: &'a str,
        /// Human-readable label of the target item.
        target: &'a str,
        /// Directional drop position (`Before`, `On`, `After`).
        position: DropPosition,
        /// Human-readable label of the target container (may be empty).
        container: &'a str,
        /// Zero-based destination index.
        index: usize,
        /// Total items in the destination container.
        total: usize,
    },
    /// Active item moved into an empty container.
    MovedToEmpty {
        /// Human-readable label of the dragged item.
        item: &'a str,
        /// Human-readable label of the destination container.
        container: &'a str,
    },
    /// Active item was dropped at its final destination.
    Dropped {
        /// Human-readable label of the dropped item.
        item: &'a str,
        /// Human-readable label of the destination container (may be empty).
        container: &'a str,
        /// Zero-based final index.
        index: usize,
        /// Total items in the destination container.
        total: usize,
    },
    /// Active drag was cancelled and restored to its origin.
    Cancelled {
        /// Human-readable label of the dragged item.
        item: &'a str,
        /// Human-readable label of the original container (may be empty).
        container: &'a str,
        /// Original zero-based index.
        index: usize,
    },
}

/// Pluggable formatter turning [`DndAnnouncementKind`] into screen-reader live-region text.
pub trait DndAnnouncements {
    /// Writes a localized announcement for `kind` into `out` (caller clears `out` beforehand).
    fn format(&self, kind: DndAnnouncementKind<'_>, out: &mut String);
}

/// Default English ARIA live-region announcements:
/// - `"Picked up X"` / `"Picked up X in lane Z"`
/// - `"Moved X before Y in lane Z"` / `"Moved X after Y in lane Z"` / `"Moved X onto Y in lane Z"`
/// - `"Moved X into lane Z"`
/// - `"Dropped X"` / `"Dropped X in lane Z"`
/// - `"Drag cancelled"` (restoring original position)
#[derive(Debug, Clone, Copy, Default)]
pub struct DefaultDndAnnouncements;

impl DndAnnouncements for DefaultDndAnnouncements {
    fn format(&self, kind: DndAnnouncementKind<'_>, out: &mut String) {
        match kind {
            DndAnnouncementKind::PickedUp {
                item, container, ..
            } => {
                let _ = write!(out, "Picked up {item}");
                if !container.is_empty() {
                    let _ = write!(out, " in {container}");
                }
            }
            DndAnnouncementKind::Moved {
                item,
                target,
                position,
                container,
                ..
            } => {
                let prep = match position {
                    DropPosition::Before => "before",
                    DropPosition::On => "onto",
                    DropPosition::After => "after",
                };
                let _ = write!(out, "Moved {item} {prep} {target}");
                if !container.is_empty() {
                    let _ = write!(out, " in {container}");
                }
            }
            DndAnnouncementKind::MovedToEmpty { item, container } => {
                if container.is_empty() {
                    let _ = write!(out, "Moved {item}");
                } else {
                    let _ = write!(out, "Moved {item} into {container}");
                }
            }
            DndAnnouncementKind::Dropped {
                item, container, ..
            } => {
                let _ = write!(out, "Dropped {item}");
                if !container.is_empty() {
                    let _ = write!(out, " in {container}");
                }
            }
            DndAnnouncementKind::Cancelled {
                item, container, ..
            } => {
                if item.is_empty() {
                    let _ = write!(out, "Drag cancelled");
                } else if container.is_empty() {
                    let _ = write!(out, "Drag cancelled, {item} returned to original position");
                } else {
                    let _ = write!(out, "Drag cancelled, {item} returned to {container}");
                }
            }
        }
    }
}
