//! [`ScrollMemory`]: scroll offsets of a view, remembered apart from the view.

use std::cell::RefCell;
use std::rc::Rc;

/// Offset of one scroll container.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollPosition {
    /// The container: the same place in the same view, also in another run of the program.
    pub container: u64,
    /// Horizontal offset in logical pixels.
    pub x: f32,
    /// Vertical offset in logical pixels.
    pub y: f32,
}

struct LiveContainer {
    position: ScrollPosition,
    seek: Rc<dyn Fn(f32, f32)>,
}

#[derive(Default)]
struct Inner {
    live: Vec<LiveContainer>,
    awaited: Vec<ScrollPosition>,
}

/// Scroll offsets of all containers below the scope that provides it as context.
///
/// A router keeps one per screen: [`Self::capture`] before leaving a history entry,
/// [`Self::restore`] when coming back. Containers that are not there yet when the offsets are
/// restored, because their data still loads, get theirs when they mount. Every container with
/// [`ScrollProps`](super::ScrollProps) takes part unless it opts out of `restore_scroll`.
#[derive(Clone, Default)]
pub struct ScrollMemory(Rc<RefCell<Inner>>);

impl ScrollMemory {
    /// Creates an empty memory.
    pub fn new() -> Self {
        Self::default()
    }

    /// The offsets of every container, including those still waited for.
    pub fn capture(&self) -> Vec<ScrollPosition> {
        let inner = self.0.borrow();
        inner.live.iter().map(|c| c.position).chain(inner.awaited.iter().copied()).collect()
    }

    /// Moves live containers to `positions` and keeps the rest for containers that mount later.
    pub fn restore(&self, positions: &[ScrollPosition]) {
        let mut seeks = Vec::new();
        {
            let mut inner = self.0.borrow_mut();
            inner.awaited.clear();
            for &position in positions {
                match inner.live.iter_mut().find(|c| c.position.container == position.container) {
                    Some(live) if live.position != position => {
                        live.position = position;
                        seeks.push((Rc::clone(&live.seek), position));
                    }
                    Some(_) => {}
                    None => inner.awaited.push(position),
                }
            }
        }
        for (seek, position) in seeks {
            seek(position.x, position.y);
        }
    }

    /// Adds a container, returning the offset it was waited for with.
    pub(crate) fn enter(
        &self,
        initial: ScrollPosition,
        seek: Rc<dyn Fn(f32, f32)>,
    ) -> Option<ScrollPosition> {
        let mut inner = self.0.borrow_mut();
        let awaited = inner
            .awaited
            .iter()
            .position(|p| p.container == initial.container)
            .map(|i| inner.awaited.swap_remove(i));
        inner.live.retain(|c| c.position.container != initial.container);
        inner.live.push(LiveContainer { position: awaited.unwrap_or(initial), seek });
        awaited
    }

    /// Notes that the user scrolled `position.container`.
    pub(crate) fn moved(&self, position: ScrollPosition) {
        let mut inner = self.0.borrow_mut();
        if let Some(live) =
            inner.live.iter_mut().find(|c| c.position.container == position.container)
        {
            live.position = position;
        }
    }

    pub(crate) fn leave(&self, container: u64) {
        self.0.borrow_mut().live.retain(|c| c.position.container != container);
    }
}
