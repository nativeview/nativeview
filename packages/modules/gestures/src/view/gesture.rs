//! [`Gesture`]: a [`GestureSpec`] tree whose recognizers and compositions carry typed callbacks.

use std::marker::PhantomData;
use std::rc::Rc;

use nativeview_abi::NvGestureTouchPhase;

use super::handlers::{GestureEventType, Handlers, Hook};
use crate::compose::{Composition, GestureSpec, RelationKind};
use crate::config::{
    ButtonMask, CustomConfig, LongPressConfig, ManualConfig, OffsetRange, PanConfig, PinchConfig,
    PointerKinds, RotateConfig, SwipeConfig, SwipeDirection, TapConfig,
};
use crate::engine::GestureStateManager;
use crate::events::{
    CustomEvent, GestureEvent, LongPressEvent, PanEvent, PinchEvent, RotateEvent,
    StateChangeEvent, SwipeEvent, TapEvent, TouchSnapshot,
};
use crate::handle::{GestureHandle, RecognizerKindId};
use crate::recognizer::Recognizer;

#[derive(Clone)]
pub(crate) enum Tree {
    Leaf(Recognizer),
    Group(Composition, Vec<Gesture>),
}

/// A recognizer, or a composition of gestures, with the callbacks its events fire. `E` is the
/// event the callbacks receive: [`TapEvent`] for [`Gesture::tap`], [`PanEvent`] for
/// [`Gesture::pan`], ..., and [`GestureEvent`] for compositions (whose callbacks fire for every
/// recognizer under them).
///
/// Lifecycle callbacks follow the recognizer state machine: `on_begin` (`Began`), `on_start`
/// (`Active`), `on_update`, `on_end`, `on_cancel`, and `on_finalize(success)` whenever the
/// recognizer leaves `Began` / `Active` (`End`: `true`; `Failed`, `Cancelled`, or its node
/// unmounting mid-gesture: `false`).
///
/// ```
/// use nativeview_gestures::view::Gesture;
///
/// let double_tap = Gesture::double_tap().on_end(|e| println!("double tap at {}", e.common.x));
/// let single_tap = Gesture::tap().on_end(|_| println!("tap"));
/// let taps = Gesture::exclusive(double_tap, single_tap);
/// let photo = Gesture::simultaneous3(
///     Gesture::pinch().on_update(|e| println!("scale {}", e.scale)),
///     Gesture::rotate().on_update(|e| println!("angle {}", e.rotation_rad)),
///     Gesture::pan().min_pointers(1).on_update(|e| println!("{}", e.translation_x)),
/// );
/// let reorder = Gesture::sequenced(
///     Gesture::long_press().min_duration_ms(350),
///     Gesture::pan().on_finalize(|ok| println!("settle (completed: {ok})")),
/// );
/// # let _ = (taps, photo, reorder);
/// ```
#[must_use]
pub struct Gesture<E: GestureEventType = GestureEvent> {
    pub(crate) tree: Tree,
    pub(crate) handle: GestureHandle,
    pub(crate) relations: Vec<(RelationKind, GestureHandle)>,
    pub(crate) handlers: Handlers,
    _event: PhantomData<fn(&E)>,
}

impl<E: GestureEventType> Clone for Gesture<E> {
    fn clone(&self) -> Self {
        Self {
            tree: self.tree.clone(),
            handle: self.handle,
            relations: self.relations.clone(),
            handlers: self.handlers.clone(),
            _event: PhantomData,
        }
    }
}

/// Anything attachable as a gesture (every [`Gesture`], whatever its event type).
pub trait IntoGesture {
    /// The type-erased gesture.
    fn into_gesture(self) -> Gesture;
}

impl<E: GestureEventType> IntoGesture for Gesture<E> {
    fn into_gesture(self) -> Gesture {
        Gesture {
            tree: self.tree,
            handle: self.handle,
            relations: self.relations,
            handlers: self.handlers,
            _event: PhantomData,
        }
    }
}

impl<E: GestureEventType> Gesture<E> {
    fn new(tree: Tree) -> Self {
        Self {
            tree,
            handle: GestureHandle::NONE,
            relations: Vec::new(),
            handlers: Handlers::default(),
            _event: PhantomData,
        }
    }

    fn leaf(r: Recognizer) -> Self {
        Self::new(Tree::Leaf(r))
    }

    fn hook(mut self, hook: Hook, f: impl Fn(&E) + 'static) -> Self {
        self.handlers.on_event(
            hook,
            Rc::new(move |ev: &GestureEvent, _: &GestureStateManager| {
                if let Some(e) = E::from_event(ev) {
                    f(e);
                }
            }),
        );
        self
    }

    /// A contact qualified and the recognizer began (`Undetermined → Began`).
    pub fn on_begin(self, f: impl Fn(&E) + 'static) -> Self {
        self.hook(Hook::Begin, f)
    }

    /// The gesture activated (`Began → Active`, once).
    pub fn on_start(self, f: impl Fn(&E) + 'static) -> Self {
        self.hook(Hook::Start, f)
    }

    /// Alias of [`Self::on_start`].
    pub fn on_activate(self, f: impl Fn(&E) + 'static) -> Self {
        self.on_start(f)
    }

    /// The active gesture moved (pan, pinch, rotation, custom recognizers).
    pub fn on_update(self, f: impl Fn(&E) + 'static) -> Self {
        self.hook(Hook::Update, f)
    }

    /// The gesture completed (`Active → End`).
    pub fn on_end(self, f: impl Fn(&E) + 'static) -> Self {
        self.hook(Hook::End, f)
    }

    /// Attaches one callback across `on_start`, `on_update`, and `on_end` of a continuous gesture.
    pub(super) fn on_lifecycle(self, f: impl Fn(&E) + 'static) -> Self {
        let f = Rc::new(f);
        let (a, b) = (Rc::clone(&f), Rc::clone(&f));
        self.on_start(move |e| a(e))
            .on_update(move |e| b(e))
            .on_end(move |e| f(e))
    }

    /// The gesture was interrupted (`Cancelled`: another gesture won, a scroll took the
    /// contacts, the OS cancelled them).
    pub fn on_cancel(self, f: impl Fn(&E) + 'static) -> Self {
        self.hook(Hook::Cancel, f)
    }

    /// The recognizer left `Began` / `Active`: `true` after `End`, `false` after `Failed`,
    /// `Cancelled`, or its node unmounting mid-gesture. Always pairs with `on_begin`.
    pub fn on_finalize(mut self, f: impl Fn(bool) + 'static) -> Self {
        self.handlers.on_finalize(Rc::new(f));
        self
    }

    /// Every event of the recognizer, with the [`GestureStateManager`] that drives it (for
    /// gestures that activate on the app's decision, such as a pan with `manual_activation`).
    pub fn on_state(mut self, f: impl Fn(&E, &GestureStateManager) + 'static) -> Self {
        self.handlers.on_event(
            Hook::Any,
            Rc::new(move |ev: &GestureEvent, m: &GestureStateManager| {
                if let Some(e) = E::from_event(ev) {
                    f(e, m);
                }
            }),
        );
        self
    }

    /// Names this gesture so gestures on other nodes can relate to it (a composition passes the
    /// handle to every recognizer without its own).
    pub fn with_handle(mut self, handle: GestureHandle) -> Self {
        self.handle = handle;
        self
    }

    /// May be active together with `other`'s gesture (usually on another node).
    pub fn simultaneous_with(self, other: GestureHandle) -> Self {
        self.relate(RelationKind::SimultaneousWith, other)
    }

    /// Activates only after `other`'s gesture failed.
    pub fn require_to_fail(self, other: GestureHandle) -> Self {
        self.relate(RelationKind::RequireToFail, other)
    }

    /// `other`'s gesture waits for this one to fail.
    pub fn blocks(self, other: GestureHandle) -> Self {
        self.relate(RelationKind::Blocks, other)
    }

    fn relate(mut self, kind: RelationKind, other: GestureHandle) -> Self {
        self.relations.push((kind, other));
        self
    }

    /// `Gesture::simultaneous(self, other)`.
    pub fn simultaneously_with(self, other: impl IntoGesture) -> Gesture {
        Gesture::simultaneous(self, other)
    }

    /// `Gesture::exclusive(self, other)`: `other` waits until this gesture failed.
    pub fn exclusively_before(self, other: impl IntoGesture) -> Gesture {
        Gesture::exclusive(self, other)
    }

    /// `Gesture::sequenced(self, then)`: `then` begins once this gesture activated.
    pub fn sequenced_before(self, then: impl IntoGesture) -> Gesture {
        Gesture::sequenced(self, then)
    }

    /// The plain [`GestureSpec`] (no callbacks).
    pub fn spec(&self) -> GestureSpec {
        let spec = match &self.tree {
            Tree::Leaf(r) => GestureSpec::leaf(*r),
            Tree::Group(op, children) => {
                GestureSpec::group(*op, children.iter().map(Gesture::spec))
            }
        };
        let spec = spec.handle(self.handle);
        self.relations
            .iter()
            .fold(spec, |s, &(kind, h)| s.relate(kind, h))
    }
}

impl Gesture<StateChangeEvent> {
    fn touch_hook(
        mut self,
        phase: NvGestureTouchPhase,
        f: impl Fn(&TouchSnapshot, &GestureStateManager) + 'static,
    ) -> Self {
        self.handlers.on_touches(phase, Rc::new(f));
        self
    }

    /// A contact went down (the first one also begins the recognizer).
    pub fn on_touches_down(
        self,
        f: impl Fn(&TouchSnapshot, &GestureStateManager) + 'static,
    ) -> Self {
        self.touch_hook(NvGestureTouchPhase::Down, f)
    }

    /// A tracked contact moved.
    pub fn on_touches_move(
        self,
        f: impl Fn(&TouchSnapshot, &GestureStateManager) + 'static,
    ) -> Self {
        self.touch_hook(NvGestureTouchPhase::Move, f)
    }

    /// A tracked contact lifted (the snapshot still holds it).
    pub fn on_touches_up(
        self,
        f: impl Fn(&TouchSnapshot, &GestureStateManager) + 'static,
    ) -> Self {
        self.touch_hook(NvGestureTouchPhase::Up, f)
    }

    /// The OS or the host cancelled a tracked contact.
    pub fn on_touches_cancel(
        self,
        f: impl Fn(&TouchSnapshot, &GestureStateManager) + 'static,
    ) -> Self {
        self.touch_hook(NvGestureTouchPhase::Cancel, f)
    }
}

/// Recognizer constructors and compositions.
impl Gesture {
    /// A single tap.
    pub fn tap() -> Gesture<TapEvent> {
        Gesture::leaf(Recognizer::Tap(TapConfig::new()))
    }

    /// A double tap.
    pub fn double_tap() -> Gesture<TapEvent> {
        Gesture::leaf(Recognizer::Tap(TapConfig::new().count(2)))
    }

    /// A long press (activates once the contact rested long enough).
    pub fn long_press() -> Gesture<LongPressEvent> {
        Gesture::leaf(Recognizer::LongPress(LongPressConfig::new()))
    }

    /// A pan in any direction.
    pub fn pan() -> Gesture<PanEvent> {
        Gesture::leaf(Recognizer::Pan(PanConfig::new()))
    }

    /// A horizontal pan (vertical travel fails it, so vertical scrolling stays native).
    pub fn pan_horizontal() -> Gesture<PanEvent> {
        Gesture::leaf(Recognizer::Pan(PanConfig::horizontal()))
    }

    /// A vertical pan (horizontal travel fails it).
    pub fn pan_vertical() -> Gesture<PanEvent> {
        Gesture::leaf(Recognizer::Pan(PanConfig::vertical()))
    }

    /// A swipe (fling) in one of `directions`.
    pub fn swipe(directions: SwipeDirection) -> Gesture<SwipeEvent> {
        Gesture::leaf(Recognizer::Swipe(SwipeConfig::new(directions)))
    }

    /// A pinch (two or more contacts, or a trackpad pinch).
    pub fn pinch() -> Gesture<PinchEvent> {
        Gesture::leaf(Recognizer::Pinch(PinchConfig::new()))
    }

    /// A rotation (two or more contacts, or a trackpad rotation).
    pub fn rotate() -> Gesture<RotateEvent> {
        Gesture::leaf(Recognizer::Rotate(RotateConfig::new()))
    }

    /// A recognizer the app drives from its touch callbacks (`on_touches_*`).
    pub fn manual() -> Gesture<StateChangeEvent> {
        Gesture::leaf(Recognizer::Manual(ManualConfig::default()))
    }

    /// A registered custom recognizer kind (parameters through [`Gesture::params`]).
    pub fn custom(kind_id: RecognizerKindId) -> Gesture<CustomEvent> {
        Gesture::leaf(Recognizer::Custom(CustomConfig {
            kind_id,
            params: [0; 4],
            pointers: Default::default(),
        }))
    }

    fn group(op: Composition, children: impl IntoIterator<Item = Gesture>) -> Gesture {
        Gesture::new(Tree::Group(op, children.into_iter().collect()))
    }

    /// `a` and `b` may be active at once.
    pub fn simultaneous(a: impl IntoGesture, b: impl IntoGesture) -> Gesture {
        Self::simultaneous_all([a.into_gesture(), b.into_gesture()])
    }

    /// `a`, `b` and `c` may be active at once (pinch + rotate + pan).
    pub fn simultaneous3(
        a: impl IntoGesture,
        b: impl IntoGesture,
        c: impl IntoGesture,
    ) -> Gesture {
        Self::simultaneous_all([a.into_gesture(), b.into_gesture(), c.into_gesture()])
    }

    /// Every gesture of `all` may be active at once.
    pub fn simultaneous_all(all: impl IntoIterator<Item = Gesture>) -> Gesture {
        Self::group(Composition::Simultaneous, all)
    }

    /// `second` activates only once `first` failed (double tap before single tap).
    pub fn exclusive(first: impl IntoGesture, second: impl IntoGesture) -> Gesture {
        Self::exclusive_all([first.into_gesture(), second.into_gesture()])
    }

    /// Strict left-to-right priority over `all`.
    pub fn exclusive_all(all: impl IntoIterator<Item = Gesture>) -> Gesture {
        Self::group(Composition::Exclusive, all)
    }

    /// The first of `a` and `b` to activate wins.
    pub fn race(a: impl IntoGesture, b: impl IntoGesture) -> Gesture {
        Self::race_all([a.into_gesture(), b.into_gesture()])
    }

    /// The first gesture of `all` to activate wins.
    pub fn race_all(all: impl IntoIterator<Item = Gesture>) -> Gesture {
        Self::group(Composition::Race, all)
    }

    /// `then` begins on the same contacts once `first` activated (long press, then drag).
    pub fn sequenced(first: impl IntoGesture, then: impl IntoGesture) -> Gesture {
        Self::group(
            Composition::Sequenced,
            [first.into_gesture(), then.into_gesture()],
        )
    }
}

macro_rules! config_methods {
    ($ev:ty, $variant:ident, $cfg:ty { $($(#[$m:meta])* $name:ident($arg:ty $(=> $conv:ident)?)),* $(,)? }) => {
        impl Gesture<$ev> {
            /// Edits the recognizer's configuration.
            pub fn config(mut self, f: impl FnOnce($cfg) -> $cfg) -> Self {
                if let Tree::Leaf(Recognizer::$variant(c)) = &mut self.tree {
                    *c = f(*c);
                }
                self
            }
            $(
                $(#[$m])*
                pub fn $name(self, v: $arg) -> Self {
                    self.config(|c| c.$name(v $(.$conv())?))
                }
            )*
        }
    };
}

macro_rules! pointer_methods {
    ($($ev:ty, $variant:ident, $cfg:ty);*) => {$(
        config_methods!($ev, $variant, $cfg {
            /// Accepted device kinds.
            pointer_kinds(PointerKinds),
            /// Accepted mouse / pen buttons.
            buttons(ButtonMask),
            /// Contacts needed to activate.
            min_pointers(u8),
            /// Contacts allowed.
            max_pointers(u8),
        });
    )*};
}

pointer_methods!(TapEvent, Tap, TapConfig; LongPressEvent, LongPress, LongPressConfig;
    PanEvent, Pan, PanConfig; SwipeEvent, Swipe, SwipeConfig;
    StateChangeEvent, Manual, ManualConfig; CustomEvent, Custom, CustomConfig);

macro_rules! extra_methods {
    ($ev:ty, $variant:ident { $($(#[$m:meta])* $name:ident($arg:ty $(=> $conv:ident)?)),* $(,)? }) => {
        impl Gesture<$ev> {
            $(
                $(#[$m])*
                pub fn $name(mut self, v: $arg) -> Self {
                    if let Tree::Leaf(Recognizer::$variant(c)) = &mut self.tree {
                        *c = c.$name(v $(.$conv())?);
                    }
                    self
                }
            )*
        }
    };
}

extra_methods!(TapEvent, Tap {
    /// Taps in the sequence (`2`: double tap).
    count(u8),
    /// Longest press of each tap (ms).
    max_duration_ms(u32),
    /// Longest pause between taps (ms).
    max_delay_ms(u32),
    /// Farthest a contact may travel (dp).
    max_distance_dp(f32),
});

extra_methods!(LongPressEvent, LongPress {
    /// Press duration that activates (ms).
    min_duration_ms(u32),
    /// Farthest the contact may travel before activating (dp).
    max_distance_dp(f32),
});

extra_methods!(PanEvent, Pan {
    /// Travel that activates (dp).
    min_distance_dp(f32),
    /// Horizontal travel outside this range activates (`-12.0..=12.0`).
    active_offset_x(impl Into<OffsetRange> => into),
    /// Vertical travel outside this range activates.
    active_offset_y(impl Into<OffsetRange> => into),
    /// Horizontal travel outside this range fails the pan.
    fail_offset_x(impl Into<OffsetRange> => into),
    /// Vertical travel outside this range fails the pan (`-6.0..=6.0`).
    fail_offset_y(impl Into<OffsetRange> => into),
    /// Activates only after the contact rested this long (ms).
    activate_after_long_press_ms(u32),
    /// Never activates by itself: the app activates it through [`Gesture::on_state`]'s
    /// [`GestureStateManager`].
    manual_activation(bool),
});

extra_methods!(SwipeEvent, Swipe {
    /// Release velocity that recognizes the swipe (dp/s).
    min_velocity_dp_s(f32),
    /// Travel needed (dp).
    min_distance_dp(f32),
    /// Longest swipe (ms).
    max_duration_ms(u32),
});

impl Gesture<PinchEvent> {
    /// Edits the pinch configuration.
    pub fn config(mut self, f: impl FnOnce(PinchConfig) -> PinchConfig) -> Self {
        if let Tree::Leaf(Recognizer::Pinch(c)) = &mut self.tree {
            *c = f(*c);
        }
        self
    }
}

impl Gesture<RotateEvent> {
    /// Edits the rotation configuration.
    pub fn config(mut self, f: impl FnOnce(RotateConfig) -> RotateConfig) -> Self {
        if let Tree::Leaf(Recognizer::Rotate(c)) = &mut self.tree {
            *c = f(*c);
        }
        self
    }
}

impl Gesture<CustomEvent> {
    /// The recognizer's four parameter words (see the custom kind's docs).
    pub fn params(self, params: [u32; 4]) -> Self {
        self.config(|c| CustomConfig { params, ..c })
    }
}
