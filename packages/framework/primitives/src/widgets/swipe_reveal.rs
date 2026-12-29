//! A row that a finger pulls aside to show what is behind it: [`SwipeReveal`].

use nativeview_gestures::view::{Gesture, GestureModifier};
use nativeview_gestures::{PointerKinds, TreePriority};
use nativeview_interop::traits::{ReducedMotion, use_trait};
use nativeview_physics::{RubberBandSpec, SpringSpec, SpringState};
use nativeview_reactive::{LocalSignal, Memo, StoredValue, create_effect, untrack};
use nativeview_tables::tables::Transform;
use nativeview_view::{FrameLoop, IntoProp, Modifier, table_effect, use_frame_loop};

/// How long a row goes on with the speed it is let go at, in seconds, to find out where people wanted it.
const LOOK_AHEAD_S: f32 = 0.15;

/// How far a row is pulled aside, without gestures or frames.
///
/// Distances are towards the start of the line, so they are the same from left to right and from right to left.
///
/// ```rust
/// use nativeview_primitives::SwipeRevealState;
///
/// let mut row = SwipeRevealState::new(80.0);
/// row.grab();
/// row.drag(50.0);
/// assert_eq!(row.pulled(), 50.0);
/// // Let go past the middle, it opens.
/// assert!(row.release(0.0));
/// while row.step(1.0 / 60.0, false) {}
/// assert_eq!(row.pulled(), 80.0);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SwipeRevealState {
    /// How wide what is behind the row is.
    width: f32,
    motion: SpringState,
    /// Where the row was when a finger took it.
    held_at: Option<f32>,
}

impl SwipeRevealState {
    /// A closed row in front of something this wide.
    #[must_use]
    pub const fn new(width: f32) -> Self {
        Self { width, motion: SpringState::settled(0.0), held_at: None }
    }

    /// What is behind the row has another width now. An open row goes there. Returns whether it has to move.
    pub fn set_width(&mut self, width: f32) -> bool {
        if self.width == width {
            return false;
        }
        self.width = width;
        let is_open = self.is_open();
        if is_open {
            self.motion.target = width;
        }
        is_open
    }

    /// How far the row is pulled aside.
    #[must_use]
    pub const fn pulled(&self) -> f32 {
        self.motion.value
    }

    /// Whether what is behind the row is shown, or will be once the row has come to rest.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.motion.target > 0.0
    }

    /// A finger takes the row, also in the middle of a movement.
    pub fn grab(&mut self) {
        self.held_at = Some(self.motion.value);
        self.motion.velocity = 0.0;
    }

    /// The finger is this far from where it took the row. Past the end, the row resists.
    pub fn drag(&mut self, travel: f32) {
        let Some(held_at) = self.held_at.filter(|_| travel.is_finite()) else {
            return;
        };
        let to = (held_at + travel).max(0.0);
        let past = (to - self.width).max(0.0);
        self.motion.value = to - past + RubberBandSpec::APPLE.forward(past, self.width);
    }

    /// The finger lets go at this speed, in pixels per second. Returns whether the row opens.
    pub fn release(&mut self, velocity: f32) -> bool {
        let velocity = if velocity.is_finite() { velocity } else { 0.0 };
        self.held_at = None;
        let is_open = self.motion.value + velocity * LOOK_AHEAD_S > self.width / 2.0;
        self.motion.velocity = velocity;
        self.motion.target = if is_open { self.width } else { 0.0 };
        is_open
    }

    /// Opens or closes the row, also while a finger holds it.
    pub fn set_open(&mut self, is_open: bool) {
        self.held_at = None;
        self.motion.target = if is_open { self.width } else { 0.0 };
    }

    /// Goes on for `dt` seconds, or to the end if nothing should move. Returns whether there is more to come.
    pub fn step(&mut self, dt: f32, is_instant: bool) -> bool {
        if self.held_at.is_some() {
            return false;
        }
        let is_done = self.motion.step_or_snap(&SpringSpec::stiff(), dt, is_instant);
        // Nothing is on the other side of the row.
        self.motion.value = self.motion.value.max(0.0);
        !is_done
    }
}

/// A row that a finger or a pen pulls towards the start of the line to show what is behind its end. It is `Copy`.
///
/// Attach [`gesture`](Self::gesture) to the row and [`movement`](Self::movement) to what moves. The row follows the
/// finger, keeps its speed when it is let go, and can be taken again on the way. Scrolling up and down goes on as usual.
#[derive(Clone, Copy, PartialEq)]
pub struct SwipeReveal {
    state: StoredValue<SwipeRevealState>,
    pulled: LocalSignal<f32>,
    /// The contact on the row has pulled it, so its end is no press.
    has_pulled: StoredValue<bool>,
    frames: StoredValue<FrameLoop>,
}

/// Makes a [`SwipeReveal`] in front of something this wide. The width can change, for example with the size of the text.
#[must_use]
pub fn use_swipe_reveal<M>(width: impl IntoProp<f32, M>) -> SwipeReveal {
    let width = width.into_prop().into_copy();
    let state = StoredValue::new(SwipeRevealState::new(untrack(|| width.get())));
    let pulled = LocalSignal::new(0.0);
    // A frame knows nothing of the place in the tree that this belongs to.
    let is_instant = Memo::new(use_trait::<ReducedMotion>);
    let frames = use_frame_loop(move |dt| {
        let goes_on = state.with_mut(|state| state.step(dt, untrack(|| is_instant.get())));
        pulled.set(state.with(SwipeRevealState::pulled));
        goes_on
    });
    let row = SwipeReveal { state, pulled, has_pulled: StoredValue::new(false), frames: StoredValue::new(frames) };
    create_effect(move || {
        let width = width.get();
        if state.with_mut(|state| state.set_width(width)) {
            row.go_on();
        }
    });
    row
}

impl SwipeReveal {
    /// How far the row is pulled aside, or 0 if it is gone. The caller runs again when it moves.
    #[must_use]
    pub fn pulled(self) -> f32 {
        self.pulled.try_with(|pulled| *pulled).unwrap_or(0.0)
    }

    /// Whether what is behind the row is shown, or will be once the row has come to rest.
    #[must_use]
    pub fn is_open(self) -> bool {
        self.state.try_with(SwipeRevealState::is_open) == Ok(true)
    }

    /// Opens or closes the row. Nothing happens if it is gone.
    pub fn set_open(self, is_open: bool) {
        if self.state.try_with(|state| state.is_open() != is_open) == Ok(true) {
            self.state.with_mut(|state| state.set_open(is_open));
            self.go_on();
        }
    }

    /// Whether a press on the row means the swipe and not the row: it ended one, or the row was open and closes now.
    #[must_use]
    pub fn takes_press(self) -> bool {
        let has_pulled = self.has_pulled.with_mut(std::mem::take);
        let was_open = self.is_open();
        if !has_pulled {
            self.set_open(false);
        }
        has_pulled || was_open
    }

    /// Follows a finger on the row. `is_rtl` is read when it starts to pull, and `on_start` is called then.
    pub fn gesture(self, is_rtl: impl Fn() -> bool + 'static, on_start: impl Fn() + 'static) -> impl Modifier {
        let sign = StoredValue::new(-1.0_f32);
        let drag = move |travel: f32| {
            self.state.with_mut(|state| state.drag(travel * sign.get()));
            self.pulled.set(self.state.with(SwipeRevealState::pulled));
        };
        let release = move |velocity: f32| {
            self.state.with_mut(|state| state.release(velocity * sign.get()));
            self.go_on();
        };
        let pan = Gesture::pan_horizontal()
            .pointer_kinds(PointerKinds::TOUCH | PointerKinds::PEN)
            .on_begin(move |_| self.has_pulled.set(false))
            .on_start(move |pan| {
                sign.set(if untrack(&is_rtl) { 1.0 } else { -1.0 });
                self.has_pulled.set(true);
                self.state.with_mut(SwipeRevealState::grab);
                on_start();
                drag(pan.translation_x);
            })
            .on_update(move |pan| drag(pan.translation_x))
            .on_end(move |pan| release(pan.velocity_x))
            .on_cancel(move |_| release(0.0));
        GestureModifier::new(TreePriority::Default, pan)
    }

    /// Moves what is in front.
    pub fn movement(self, is_rtl: impl Fn() -> bool + 'static) -> impl Modifier {
        table_effect(
            move || if is_rtl() { self.pulled.get() } else { -self.pulled.get() },
            |tx, node, x: &f32| {
                tx.edit::<Transform>(node).translate_x(*x);
            },
        )
    }

    fn go_on(self) {
        self.frames.with(FrameLoop::start);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: f32 = 1.0 / 120.0;

    fn settle(row: &mut SwipeRevealState) -> f32 {
        for _ in 0..1_000 {
            if !row.step(FRAME, false) {
                return row.pulled();
            }
        }
        panic!("it never comes to rest: {row:?}");
    }

    #[test]
    fn an_open_row_follows_what_is_behind_it() {
        let mut row = SwipeRevealState::new(80.0);
        assert!(!row.set_width(80.0) && !row.set_width(100.0), "a closed row stays where it is");
        row.set_open(true);
        while row.step(1.0 / 60.0, false) {}
        assert_eq!(row.pulled(), 100.0);
        assert!(row.set_width(160.0));
        while row.step(1.0 / 60.0, false) {}
        assert_eq!(row.pulled(), 160.0);
        // Half of it decides now.
        row.grab();
        row.drag(-70.0);
        assert!(row.release(0.0));
        row.grab();
        row.drag(-90.0);
        assert!(!row.release(0.0));
    }

    #[test]
    fn it_follows_the_finger_and_resists_past_the_end() {
        let mut row = SwipeRevealState::new(80.0);
        row.drag(30.0);
        assert_eq!(row.pulled(), 0.0, "nobody holds it");
        row.grab();
        for travel in [10.0, 40.0, 79.0, 12.0] {
            row.drag(travel);
            assert_eq!(row.pulled(), travel);
        }
        row.drag(-40.0);
        assert_eq!(row.pulled(), 0.0, "nothing is on the other side");
        row.drag(200.0);
        assert!(row.pulled() > 80.0 && row.pulled() < 160.0, "{}", row.pulled());
        row.drag(f32::NAN);
        assert!(row.pulled().is_finite());
        assert!(!row.step(FRAME, false), "a held row moves with the finger only");
    }

    #[test]
    fn where_it_goes_depends_on_place_and_speed() {
        for (travel, velocity, is_open) in [
            (39.0, 0.0, false), (41.0, 0.0, true), (10.0, 400.0, true), (70.0, -400.0, false), (60.0, f32::NAN, true),
        ] {
            let mut row = SwipeRevealState::new(80.0);
            row.grab();
            row.drag(travel);
            assert_eq!(row.release(velocity), is_open, "{travel} {velocity}");
            assert_eq!(row.is_open(), is_open);
            assert_eq!(settle(&mut row), if is_open { 80.0 } else { 0.0 });
        }
    }

    #[test]
    fn it_can_be_taken_on_the_way() {
        let mut row = SwipeRevealState::new(80.0);
        row.set_open(true);
        for _ in 0..6 {
            assert!(row.step(FRAME, false));
        }
        let there = row.pulled();
        assert!(there > 0.0 && there < 80.0);
        row.grab();
        row.drag(0.0);
        assert_eq!(row.pulled(), there, "it does not jump under the finger");
        row.drag(-there / 2.0);
        assert!(!row.release(0.0));
        // Turned round without a stop.
        row.step(FRAME, false);
        row.set_open(true);
        assert_eq!(settle(&mut row), 80.0);
        row.set_open(false);
        assert!(!row.step(FRAME, true), "at once if nothing should move");
        assert_eq!(row.pulled(), 0.0);
    }

    #[test]
    fn it_never_shows_the_other_side() {
        let mut row = SwipeRevealState::new(80.0);
        row.grab();
        row.drag(20.0);
        row.release(-4_000.0);
        while row.step(FRAME, false) {
            assert!(row.pulled() >= 0.0);
        }
        assert_eq!(row.pulled(), 0.0);
    }
}
