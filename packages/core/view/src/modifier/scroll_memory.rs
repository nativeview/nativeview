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

    /// Connect a controller that owns its scroll commands and persisted state to
    /// the enclosing history. `read` returns the current offset and maximum offset.
    /// A delayed data source can grow to a pending offset before the seek is issued.
    pub fn bind(
        key: Option<u64>,
        read: impl Fn() -> ((f64, f64), (f64, f64)) + 'static,
        seek: impl Fn(f64, f64) + 'static,
    ) {
        use nativeview_reactive::{LocalSignal, create_effect, on_cleanup, try_use_context, untrack};
        let Some(container) = key else { return };
        let Some(memory) = try_use_context::<Self>() else { return };
        let read = Rc::new(read);
        let seek = Rc::new(seek);
        let pending = LocalSignal::new(None::<((f64, f64), (f64, f64))>);
        let ((x, y), _) = untrack(|| read());
        let initial = ScrollPosition { container, x: x as f32, y: y as f32 };
        let start = read.clone();
        let request = Rc::new(move |x: f32, y: f32| {
            pending.set(Some((untrack(|| start().0), (f64::from(x), f64::from(y)))));
        });
        if let Some(position) = memory.enter(initial, request.clone()) {
            request(position.x, position.y);
        }
        let cleanup = memory.clone();
        on_cleanup(move || cleanup.leave(container));

        // A layout pass can grow a list across multiple frames. Once two consecutive
        // layouts agree, clamp to the available range instead of holding a stale seek.
        let bounds = read.clone();
        let clamp = seek.clone();
        let mut last = None;
        let settle = crate::use_frame_loop(move |_| {
            let Some((origin, target)) = pending.peek() else { return false };
            let (now, limit) = bounds();
            let lim = (limit.0.max(0.0), limit.1.max(0.0));
            let expected = (origin.0.min(lim.0), origin.1.min(lim.1));
            if (now.0 - expected.0).abs() > 0.5 || (now.1 - expected.1).abs() > 0.5 {
                pending.set(None);
                last = None;
                return false;
            }
            if last.replace((expected, target, lim)) != Some((expected, target, lim)) {
                return true;
            }
            last = None;
            pending.set(None);
            clamp(target.0.min(lim.0), target.1.min(lim.1));
            false
        });
        let prev_lim = std::cell::Cell::new(None::<(f64, f64)>);
        create_effect(move || {
            let (now @ (x, y), (max_x, max_y)) = read();
            let lim_x = max_x.max(0.0);
            let lim_y = max_y.max(0.0);
            let last_lim = prev_lim.replace(Some((lim_x, lim_y)));
            if let Some((origin, (tx, ty))) = pending.get() {
                // Dataset shrinks on a same-view route switch can clamp `now` down to `lim`
                // before the new route's items load; treat clamping as non-user movement.
                let expected = (origin.0.min(lim_x), origin.1.min(lim_y));
                let moved_by_user =
                    (now.0 - expected.0).abs() > 0.5 || (now.1 - expected.1).abs() > 0.5;
                let at_target = (now.0 - tx).abs() <= 0.5 && (now.1 - ty).abs() <= 0.5;
                let limit_just_crossed =
                    last_lim.is_some_and(|(px, py)| px < tx || py < ty) && tx <= lim_x && ty <= lim_y;
                if moved_by_user && !(at_target && limit_just_crossed) {
                    // User actively dragged/flung (including straight through `target`): cancel
                    // pending restore without invoking `seek` so we never kill drag/momentum.
                    pending.set(None);
                    if x.is_finite() && y.is_finite() {
                        memory.moved(ScrollPosition { container, x: x as f32, y: y as f32 });
                    }
                } else if tx <= lim_x && ty <= lim_y {
                    pending.set(None);
                    untrack(|| seek(tx, ty));
                } else {
                    if expected != origin {
                        pending.set(Some((expected, (tx, ty))));
                    }
                    settle.start();
                }
            } else if x.is_finite() && y.is_finite() {
                memory.moved(ScrollPosition { container, x: x as f32, y: y as f32 });
            }
        });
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
