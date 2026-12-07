//! W3C Gamepad "standard" mapping -> [`RemoteAction`] with press-edge detection and
//! hold-to-repeat, fed by any poller (`navigator.getGamepads()`, SDL, GameController).

use crate::action::{FocusDirection, RemoteAction};
use crate::spatial_focus::{RemoteInput, RemoteTimestampUs};

/// Delay before a held button starts auto-repeating.
pub const GAMEPAD_HOLD_DELAY_US: u64 = 400_000;
/// Auto-repeat spacing for a held button.
pub const GAMEPAD_REPEAT_INTERVAL_US: u64 = 120_000;
/// Left-stick deflection that presses a D-Pad direction.
pub const GAMEPAD_AXIS_THRESHOLD: f32 = 0.5;
/// Deflection below which a stick-held direction releases (hysteresis against jitter around
/// [`GAMEPAD_AXIS_THRESHOLD`]).
pub const GAMEPAD_AXIS_RELEASE: f32 = 0.3;

/// Standard-mapping buttons the repeater tracks (`buttons[0..16]`).
const TRACKED_BUTTONS: usize = 16;
const DPAD_UP: u32 = 12;
const DPAD_DOWN: u32 = 13;
const DPAD_LEFT: u32 = 14;
const DPAD_RIGHT: u32 = 15;

/// Dense O(1) lookup table for W3C Standard Gamepad button indices `0..16`.
const STANDARD_BUTTON_MAP: [Option<RemoteAction>; TRACKED_BUTTONS] = [
    Some(RemoteAction::Select),                      // 0: A / Cross
    Some(RemoteAction::Back),                        // 1: B / Circle
    None,                                            // 2: X / Square
    None,                                            // 3: Y / Triangle
    Some(RemoteAction::ChannelDown),                 // 4: LB / L1
    Some(RemoteAction::ChannelUp),                   // 5: RB / R1
    None,                                            // 6: LT / L2
    None,                                            // 7: RT / R2
    Some(RemoteAction::ContextMenu),                 // 8: Back / View / Share
    Some(RemoteAction::Menu),                        // 9: Start / Menu / Options
    None,                                            // 10: L3
    None,                                            // 11: R3
    Some(RemoteAction::Move(FocusDirection::Up)),    // 12: D-Pad Up
    Some(RemoteAction::Move(FocusDirection::Down)),  // 13: D-Pad Down
    Some(RemoteAction::Move(FocusDirection::Left)),  // 14: D-Pad Left
    Some(RemoteAction::Move(FocusDirection::Right)), // 15: D-Pad Right
];

/// Maps a W3C standard-gamepad button index to a remote action.
#[inline]
pub const fn standard_gamepad_button(index: u32) -> Option<RemoteAction> {
    if (index as usize) < TRACKED_BUTTONS {
        STANDARD_BUTTON_MAP[index as usize]
    } else {
        None
    }
}

/// One polled gamepad frame.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct GamepadFrame {
    /// Bit `i` set when standard button `i` is pressed.
    pub pressed: u32,
    /// Left stick horizontal axis (`axes[0]`), `-1.0..=1.0`, +x pointing right.
    pub axis_x: f32,
    /// Left stick vertical axis (`axes[1]`), `-1.0..=1.0`, +y pointing down.
    pub axis_y: f32,
}

impl GamepadFrame {
    /// D-Pad bits pressed by the left stick: only the dominant axis counts (a diagonal never
    /// fires two moves), and a direction the stick already holds (`stick_held`) stays pressed
    /// until it falls below [`GAMEPAD_AXIS_RELEASE`]. A non-finite axis (NaN / infinite from a
    /// glitching driver) reads as centered, so it never masks the other, finite axis.
    #[inline]
    fn stick_mask(&self, stick_held: u32) -> u32 {
        let finite = |v: f32| if v.is_finite() { v } else { 0.0 };
        let (x, y) = (finite(self.axis_x), finite(self.axis_y));
        let (value, neg, pos) = if x.abs() >= y.abs() {
            (x, DPAD_LEFT, DPAD_RIGHT)
        } else {
            (y, DPAD_UP, DPAD_DOWN)
        };
        let bit = if value < 0.0 { 1 << neg } else { 1 << pos };
        let threshold = if stick_held & bit != 0 {
            GAMEPAD_AXIS_RELEASE
        } else {
            GAMEPAD_AXIS_THRESHOLD
        };
        if value.abs() >= threshold { bit } else { 0 }
    }
}

const MAPPED_MASK: u32 = {
    let mut mask = 0u32;
    let mut i = 0;
    while i < TRACKED_BUTTONS as u32 {
        if standard_gamepad_button(i).is_some() {
            mask |= 1 << i;
        }
        i += 1;
    }
    mask
};

#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct RepeatTimestampUs(u64);

/// Edge-detecting, hold-to-repeat state for one gamepad. Zero heap.
#[derive(Debug, Clone, Default)]
pub struct GamepadRepeater {
    held: u32,
    /// D-Pad bits currently pressed by the left stick (hysteresis state).
    stick: u32,
    next_repeat_us: [RepeatTimestampUs; TRACKED_BUTTONS],
}

impl GamepadRepeater {
    /// Creates an idle [`GamepadRepeater`] with no held buttons.
    pub const fn new() -> Self {
        Self {
            held: 0,
            stick: 0,
            next_repeat_us: [RepeatTimestampUs(0); TRACKED_BUTTONS],
        }
    }

    /// Returns `true` while any mapped button is held.
    #[inline]
    pub const fn is_active(&self) -> bool {
        self.held != 0
    }

    /// Consumes one frame, emitting fresh presses and due auto-repeats in button order.
    pub fn update(&mut self, frame: GamepadFrame, now_us: u64, mut emit: impl FnMut(RemoteInput)) {
        self.stick = frame.stick_mask(self.stick);
        let mask = (frame.pressed | self.stick) & MAPPED_MASK;
        let mut bits = mask;
        while bits != 0 {
            let index = bits.trailing_zeros();
            bits &= bits - 1;
            let slot = index as usize;
            let fresh = self.held & (1 << index) == 0;
            let repeat_due = !fresh && now_us >= self.next_repeat_us[slot].0;
            if !(fresh || repeat_due) {
                continue;
            }
            self.next_repeat_us[slot] = RepeatTimestampUs(now_us.saturating_add(if fresh {
                GAMEPAD_HOLD_DELAY_US
            } else {
                GAMEPAD_REPEAT_INTERVAL_US
            }));
            if let Some(action) = standard_gamepad_button(index) {
                emit(RemoteInput {
                    action,
                    repeat: !fresh,
                    timestamp_us: RemoteTimestampUs(now_us),
                });
            }
        }
        self.held = mask;
    }

    /// Forgets held buttons (gamepad disconnected).
    pub fn reset(&mut self) {
        self.held = 0;
        self.stick = 0;
    }
}
