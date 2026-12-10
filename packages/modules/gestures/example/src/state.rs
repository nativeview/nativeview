//! Pure showcase state: the transform canvas, the swipe-to-dismiss deck, the reorder strip and
//! the bounded gesture log. No view code, so the headless tests assert on the same rules the
//! panels apply.

use nativeview_abi::NvGesturePhase;
use nativeview_gestures::GestureEvent;

/// Smallest scale the transform canvas allows.
pub const MIN_SCALE: f32 = 0.35;
/// Largest scale the transform canvas allows.
pub const MAX_SCALE: f32 = 4.0;

/// A 2D transform (`scale`, clockwise `angle_deg`, offset `dx`, `dy` in dp).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform {
    pub scale: f32,
    pub angle_deg: f32,
    pub dx: f32,
    pub dy: f32,
}

impl Transform {
    pub const IDENTITY: Self = Self {
        scale: 1.0,
        angle_deg: 0.0,
        dx: 0.0,
        dy: 0.0,
    };

    /// `scale 1.25× · angle -12° · offset 40, -8`.
    #[must_use]
    pub fn readout(&self) -> String {
        format!(
            "scale {:.2}× · angle {:.0}° · offset {:.0}, {:.0}",
            self.scale,
            normalize_deg(self.angle_deg),
            self.dx,
            self.dy
        )
    }
}

impl Default for Transform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

/// `deg` in `(-180, 180]`, with `-0` shown as `0`.
#[must_use]
pub fn normalize_deg(deg: f32) -> f32 {
    let mut d = deg % 360.0;
    if d > 180.0 {
        d -= 360.0;
    } else if d <= -180.0 {
        d += 360.0;
    }
    if d.abs() < 0.5 { 0.0 } else { d }
}

/// The transform canvas: a committed transform plus the live contribution of each running
/// recognizer (pinch, rotation, pan), folded in when that recognizer finalizes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CanvasState {
    pub base: Transform,
    pub pinch: f32,
    pub rotation_deg: f32,
    pub pan: [f32; 2],
    pub hud: bool,
    pub taps: u32,
    pub double_taps: u32,
}

impl Default for CanvasState {
    fn default() -> Self {
        Self {
            base: Transform::IDENTITY,
            pinch: 1.0,
            rotation_deg: 0.0,
            pan: [0.0; 2],
            hud: true,
            taps: 0,
            double_taps: 0,
        }
    }
}

impl CanvasState {
    /// The transform the art shows right now.
    #[must_use]
    pub fn current(&self) -> Transform {
        Transform {
            scale: (self.base.scale * self.pinch).clamp(MIN_SCALE, MAX_SCALE),
            angle_deg: self.base.angle_deg + self.rotation_deg,
            dx: self.base.dx + self.pan[0],
            dy: self.base.dy + self.pan[1],
        }
    }

    /// Folds the finished pinch into the committed transform.
    pub fn commit_pinch(&mut self) {
        self.base.scale = (self.base.scale * self.pinch).clamp(MIN_SCALE, MAX_SCALE);
        self.pinch = 1.0;
    }

    /// Folds the finished rotation into the committed transform.
    pub fn commit_rotation(&mut self) {
        self.base.angle_deg += self.rotation_deg;
        self.rotation_deg = 0.0;
    }

    /// Folds the finished pan into the committed transform.
    pub fn commit_pan(&mut self) {
        self.base.dx += self.pan[0];
        self.base.dy += self.pan[1];
        self.pan = [0.0; 2];
    }

    /// Double tap: back to identity (the counters stay).
    pub fn reset(&mut self) {
        *self = Self {
            hud: self.hud,
            taps: self.taps,
            double_taps: self.double_taps + 1,
            ..Self::default()
        };
    }

    /// Single tap: shows or hides the HUD.
    pub fn tap(&mut self) {
        self.taps += 1;
        self.hud = !self.hud;
    }
}

/// One card of the swipe-to-dismiss deck.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeckCard {
    pub title: &'static str,
    pub detail: &'static str,
}

/// The deck's six cards.
pub const DECK: [DeckCard; 6] = [
    DeckCard { title: "Flight to Lisbon", detail: "Gate B14 · boarding 09:40" },
    DeckCard { title: "Design review", detail: "Tomorrow · 3 comments" },
    DeckCard { title: "Package delivered", detail: "Front desk · 2 items" },
    DeckCard { title: "Weekly report", detail: "Draft ready to share" },
    DeckCard { title: "Gym session", detail: "Leg day · 18:30" },
    DeckCard { title: "Library loan due", detail: "Return by Friday" },
];

/// Horizontal travel that dismisses a card on release (dp).
pub const DISMISS_DISTANCE_DP: f32 = 110.0;
/// Release velocity that dismisses a card regardless of travel (dp/s).
pub const DISMISS_VELOCITY_DP_S: f32 = 700.0;

/// Whether a released drag of `translation_x` at `velocity_x` dismisses the card, and to which
/// side (`-1` left, `1` right).
#[must_use]
pub fn dismiss_side(translation_x: f32, velocity_x: f32) -> Option<i8> {
    let fling = velocity_x.abs() >= DISMISS_VELOCITY_DP_S && velocity_x.signum() == translation_x.signum();
    (translation_x.abs() >= DISMISS_DISTANCE_DP || fling).then_some(if translation_x < 0.0 { -1 } else { 1 })
}

/// The deck: which cards are still shown and the live drag offset of each.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct DeckState {
    /// Bit `i`: card `i` was dismissed.
    pub dismissed: u8,
    pub drag: [f32; DECK.len()],
    pub last: Option<(usize, i8)>,
}

impl DeckState {
    #[must_use]
    pub fn is_dismissed(&self, i: usize) -> bool {
        self.dismissed & (1 << i) != 0
    }

    #[must_use]
    pub fn remaining(&self) -> usize {
        DECK.len() - self.dismissed.count_ones() as usize
    }

    pub fn dismiss(&mut self, i: usize, side: i8) {
        if !self.is_dismissed(i) {
            self.dismissed |= 1 << i;
            self.last = Some((i, side));
        }
        self.drag[i] = 0.0;
    }

    #[must_use]
    pub fn status(&self) -> String {
        let last = match self.last {
            Some((i, side)) => format!("{} {}", DECK[i].title, if side < 0 { "← left" } else { "→ right" }),
            None => "none yet".to_owned(),
        };
        format!("{} of {} cards · last dismissed: {last}", self.remaining(), DECK.len())
    }
}

/// The reorder strip's items.
pub const REORDER_ITEMS: [&str; 5] = ["Inbox", "Today", "Upcoming", "Projects", "Archive"];
/// Row pitch of the reorder strip (height + gap, dp).
pub const REORDER_PITCH: f32 = 48.0;
/// Press duration that lifts a row (ms).
pub const LIFT_MS: u32 = 350;

/// The reorder strip: the order of the items and the row being dragged.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReorderState {
    /// `order[slot]` = item index.
    pub order: [usize; REORDER_ITEMS.len()],
    /// The lifted item and its drag offset (dp).
    pub lifted: Option<(usize, f32)>,
    pub moves: u32,
}

impl Default for ReorderState {
    fn default() -> Self {
        Self {
            order: [0, 1, 2, 3, 4],
            lifted: None,
            moves: 0,
        }
    }
}

impl ReorderState {
    #[must_use]
    pub fn slot_of(&self, item: usize) -> usize {
        self.order.iter().position(|&i| i == item).unwrap_or(item)
    }

    /// The slot the lifted item would land in.
    #[must_use]
    pub fn target_slot(&self) -> Option<usize> {
        let (item, dy) = self.lifted?;
        let from = self.slot_of(item) as f32;
        Some(((from + dy / REORDER_PITCH).round()).clamp(0.0, (REORDER_ITEMS.len() - 1) as f32) as usize)
    }

    /// Where `item` is drawn right now (dp from the top): the lifted row follows the drag, the
    /// rows it passed make room.
    #[must_use]
    pub fn offset_of(&self, item: usize) -> f32 {
        let slot = self.slot_of(item);
        let base = slot as f32 * REORDER_PITCH;
        let (Some((lifted, dy)), Some(to)) = (self.lifted, self.target_slot()) else {
            return base;
        };
        if item == lifted {
            return base + dy;
        }
        let from = self.slot_of(lifted);
        let shift = if from < to && slot > from && slot <= to {
            -1.0
        } else if to < from && slot >= to && slot < from {
            1.0
        } else {
            0.0
        };
        base + shift * REORDER_PITCH
    }

    /// Lifts `item` unless another row is already lifted (one row moves at a time; a second
    /// finger's long press on another row does nothing).
    pub fn lift(&mut self, item: usize) {
        if self.lifted.is_none() {
            self.lifted = Some((item, 0.0));
        }
    }

    /// Drags the lifted row when it is `item`.
    pub fn drag(&mut self, item: usize, dy: f32) {
        if let Some((_, d)) = self.lifted.as_mut().filter(|(i, _)| *i == item) {
            *d = dy;
        }
    }

    /// Drops the lifted row into its target slot when it is `item` (another row's gesture
    /// ending leaves it lifted).
    pub fn settle(&mut self, item: usize) {
        if self.lifted.is_none_or(|(i, _)| i != item) {
            return;
        }
        let Some(to) = self.target_slot() else {
            self.lifted = None;
            return;
        };
        let from = self.slot_of(item);
        if from != to {
            let mut v: Vec<usize> = self.order.to_vec();
            let moved = v.remove(from);
            v.insert(to, moved);
            self.order.copy_from_slice(&v);
            self.moves += 1;
        }
        self.lifted = None;
    }

    /// `Inbox · Today · …` in the current order.
    #[must_use]
    pub fn order_label(&self) -> String {
        self.order.iter().map(|&i| REORDER_ITEMS[i]).collect::<Vec<_>>().join(" · ")
    }
}

/// Distance the manual pad's contacts travel before it activates (dp).
pub const MANUAL_THRESHOLD_DP: f32 = 60.0;

/// The manual threshold pad.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PadState {
    pub start: Option<[f32; 2]>,
    pub progress: f32,
    pub contacts: usize,
    pub phase: Option<NvGesturePhase>,
    pub activations: u32,
    pub two_finger_taps: u32,
}

impl PadState {
    #[must_use]
    pub fn status(&self) -> String {
        format!(
            "{} · {} contact{} · {:.0}% of {MANUAL_THRESHOLD_DP:.0} dp · activated ×{}",
            self.phase.map_or("Idle", phase_name),
            self.contacts,
            if self.contacts == 1 { "" } else { "s" },
            self.progress * 100.0,
            self.activations
        )
    }
}

/// The edge-swipe strip.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct EdgeState {
    pub inward_dp: f32,
    pub active: bool,
    pub recognized: u32,
}

impl EdgeState {
    #[must_use]
    pub fn status(&self) -> String {
        if self.active {
            format!("tracking {:.0} dp inward", self.inward_dp)
        } else {
            format!("recognized ×{}", self.recognized)
        }
    }
}

#[must_use]
pub fn phase_name(p: NvGesturePhase) -> &'static str {
    match p {
        NvGesturePhase::Undetermined => "Undetermined",
        NvGesturePhase::Began => "Began",
        NvGesturePhase::Active => "Active",
        NvGesturePhase::Update => "Update",
        NvGesturePhase::End => "End",
        NvGesturePhase::Failed => "Failed",
        NvGesturePhase::Cancelled => "Cancelled",
    }
}

/// One row of the gesture log; consecutive updates of the same recognizer collapse into one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LogEntry {
    pub source: &'static str,
    pub kind: &'static str,
    pub phase: NvGesturePhase,
    pub pointer_count: u8,
    pub velocity: f32,
    pub unit: &'static str,
    pub repeats: u32,
}

impl LogEntry {
    /// `Canvas · Pinch · Update ×12 · 2 ptr · 0.84 /s`.
    #[must_use]
    pub fn line(&self) -> String {
        let repeats = if self.repeats > 1 { format!(" ×{}", self.repeats) } else { String::new() };
        let velocity = if self.unit.is_empty() {
            String::new()
        } else {
            format!(" · {:.0} {}", self.velocity, self.unit)
        };
        format!(
            "{} · {} · {}{repeats} · {} ptr{velocity}",
            self.source,
            self.kind,
            phase_name(self.phase),
            self.pointer_count
        )
    }
}

/// Rows the gesture log keeps.
pub const LOG_CAPACITY: usize = 8;

/// The bounded gesture log, newest first.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GestureLog {
    pub entries: Vec<LogEntry>,
    pub total: u32,
}

impl GestureLog {
    /// Records `ev` from `source`; `kind` overrides the recognizer name (custom recognizers).
    pub fn record(&mut self, source: &'static str, kind: Option<&'static str>, ev: &GestureEvent) {
        let (name, velocity, unit) = describe(ev);
        let entry = LogEntry {
            source,
            kind: kind.unwrap_or(name),
            phase: ev.common().phase,
            pointer_count: ev.common().pointer_count,
            velocity,
            unit,
            repeats: 1,
        };
        self.total += 1;
        if let Some(head) = self.entries.first_mut()
            && entry.phase == NvGesturePhase::Update
            && head.phase == NvGesturePhase::Update
            && head.source == entry.source
            && head.kind == entry.kind
        {
            *head = LogEntry { repeats: head.repeats + 1, ..entry };
            return;
        }
        self.entries.insert(0, entry);
        self.entries.truncate(LOG_CAPACITY);
    }
}

/// The recognizer name, the velocity and its unit of `ev`.
fn describe(ev: &GestureEvent) -> (&'static str, f32, &'static str) {
    match ev {
        GestureEvent::Tap(_) => ("Tap", 0.0, ""),
        GestureEvent::LongPress(_) => ("LongPress", 0.0, ""),
        GestureEvent::Pan(p) => ("Pan", p.velocity_x.hypot(p.velocity_y), "dp/s"),
        GestureEvent::Swipe(s) => ("Swipe", s.velocity_x.hypot(s.velocity_y), "dp/s"),
        GestureEvent::Pinch(p) => ("Pinch", p.velocity * 100.0, "%/s"),
        GestureEvent::Rotate(r) => ("Rotate", r.velocity_rad_s.to_degrees(), "°/s"),
        GestureEvent::StateChange(_) => ("Manual", 0.0, ""),
        GestureEvent::Custom(_) => ("Custom", 0.0, ""),
    }
}
