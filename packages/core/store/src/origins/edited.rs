//! What stands at a place now, when somebody edited the source while the app runs.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{PoisonError, RwLock};

use super::Place;

/// What stands at a place now, where the app was built with something else.
#[derive(Clone, Debug)]
pub struct Edited<C> {
    /// File, as [`core::panic::Location`] names it.
    pub file: String,
    /// Line in the source the app was built from.
    pub line: u32,
    /// Column in that line.
    pub column: u32,
    /// The new code.
    pub code: C,
}

/// The edits of one kind of code. They belong to the process, like the code itself.
///
/// ```rust
/// use nativeview_store::origins::{Edited, Edits};
///
/// static WIDTHS: Edits<f32> = Edits::new();
/// let here = core::panic::Location::caller();
/// let edited = |code| Edited { file: here.file().into(), line: here.line(), column: here.column(), code };
///
/// assert_eq!(WIDTHS.at(here), None);
/// WIDTHS.set(vec![edited(40.0)]);
/// assert_eq!(WIDTHS.at(here), Some(40.0));
/// WIDTHS.set(Vec::new());
/// assert_eq!(WIDTHS.at(here), None);
/// ```
pub struct Edits<C> {
    /// Most of the time nothing is edited, and nobody has to wait for the lock.
    any: AtomicBool,
    /// Few at a time: what somebody changed since the last build.
    all: RwLock<Vec<Edited<C>>>,
}

impl<C> Edits<C> {
    /// Nothing is edited.
    pub const fn new() -> Self {
        Self { any: AtomicBool::new(false), all: RwLock::new(Vec::new()) }
    }

    /// `all` is everything that differs from the source this app was built from. A place that is
    /// missing has again what it was built with.
    pub fn set(&self, all: Vec<Edited<C>>) {
        let any = !all.is_empty();
        *self.all.write().unwrap_or_else(PoisonError::into_inner) = all;
        self.any.store(any, Ordering::Release);
    }

    /// Whether anything is edited.
    #[inline]
    pub fn any(&self) -> bool {
        self.any.load(Ordering::Acquire)
    }

    /// Whether something else stands at `place` than when the app was built.
    pub fn is_edited(&self, place: Place) -> bool {
        self.find(place, |_| ()).is_some()
    }

    /// What stands at `place` now, when it was edited.
    pub fn at(&self, place: Place) -> Option<C>
    where
        C: Clone,
    {
        self.find(place, C::clone)
    }

    fn find<R>(&self, place: Place, read: impl FnOnce(&C) -> R) -> Option<R> {
        if !self.any() {
            return None;
        }
        let all = self.all.read().unwrap_or_else(PoisonError::into_inner);
        let here = |e: &&Edited<C>| {
            e.line == place.line() && e.column == place.column() && is_same_file(&e.file, place.file())
        };
        all.iter().find(here).map(|e| read(&e.code))
    }
}

impl<C> Default for Edits<C> {
    fn default() -> Self {
        Self::new()
    }
}

/// The compiler names files the way its system writes paths. Tools always write `/`.
fn is_same_file(edited: &str, compiled: &str) -> bool {
    let slashes = |b: u8| if b == b'\\' { b'/' } else { b };
    edited.len() == compiled.len() && edited.bytes().map(slashes).eq(compiled.bytes().map(slashes))
}
