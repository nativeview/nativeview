//! A surface whose source is edited while it runs.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::task::Waker;

use nativeview_abi::FrameId;
use nativeview_codec::NvEncode;
use nativeview_reactive::{FlatStateOwned, Signal};
use nativeview_store::{Length, Rgba};
use nativeview_style_live::{call_program, class_program, value_program, Code, Edit, Part};
use nativeview_tables::tables::{Layout, Visual};
use nativeview_view::{ReactiveSurface, View};

use crate::support::{mount, node, Source};

/// Edits belong to the process: one test at a time, and nothing is left behind.
pub struct Session {
    pub surface: ReactiveSurface,
    /// What the app is told: everything that differs from the build.
    pub edits: Vec<Edit>,
    here: Source,
    frame: u64,
    _one: MutexGuard<'static, ()>,
}

impl Session {
    pub fn new<V: View + 'static>(here: Source, root: impl FnOnce() -> V + 'static) -> Self {
        static ONE: Mutex<()> = Mutex::new(());
        let one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        Self { surface: mount(root), edits: Vec::new(), here, frame: 1, _one: one }
    }

    /// Mounts a root that needs a signal, and gives the signal out.
    pub fn with<T: FlatStateOwned, V: View + 'static>(
        here: Source,
        value: T,
        root: impl FnOnce(Signal<T>) -> V + 'static,
    ) -> (Self, Signal<T>) {
        let out = Rc::new(Cell::new(None));
        let slot = Rc::clone(&out);
        let session = Self::new(here, move || {
            let signal = Signal::new(value);
            slot.set(Some(signal));
            root(signal)
        });
        (session, out.take().unwrap())
    }

    pub fn reconcile(&mut self) {
        self.frame += 1;
        self.surface.reconcile(FrameId(self.frame));
    }

    pub fn send(&mut self) -> Result<(), String> {
        self.surface.set_source_edits(&self.edits.encode_to_vec().unwrap())?;
        // As the loop of a host does it: nothing else may be going on.
        assert!(self.surface.has_dirty_work() && self.surface.poll_work(Waker::noop()), "an edit asks for a frame");
        self.reconcile();
        Ok(())
    }

    /// `code` stands where `built` is in the line `marker`.
    #[track_caller]
    pub fn edit(&mut self, marker: &str, built: &str, code: Code) {
        let line = self.here.line_of(marker);
        let text = self.here.text.lines().nth(line as usize - 1).unwrap();
        let column = text.find(built).unwrap_or_else(|| panic!("`{built}` is not in `{text}`")) as u32 + 1;
        self.edits.retain(|e| (e.line, e.column) != (line, column));
        self.edits.push(Edit { file: self.here.file.into(), line, column, code });
        self.send().unwrap();
    }

    #[track_caller]
    pub fn class(&mut self, marker: &str, built: &str, class: &str) {
        self.edit(marker, &format!("\"{built}\""), Code::Style(class_program(class).unwrap()));
    }

    #[track_caller]
    pub fn call(&mut self, marker: &str, built: &str, call: &str) {
        self.edit(marker, built, Code::Style(call_program(call).unwrap()));
    }

    /// The value behind `name`, or a text without expressions in the element `name`.
    #[track_caller]
    pub fn value(&mut self, marker: &str, name: &str, value: &str) {
        self.edit(marker, name, Code::Value(value_program(value).unwrap()));
    }

    /// The text of the element `element`, which has expressions in it.
    #[track_caller]
    pub fn text(&mut self, marker: &str, element: &str, parts: &[Part]) {
        self.edit(marker, element, Code::Text(parts.to_vec()));
    }

    pub fn undo_all(&mut self) {
        self.edits.clear();
        self.send().unwrap();
    }

    pub fn set<T: FlatStateOwned>(&mut self, signal: Signal<T>, value: T) {
        self.surface.run_in_runtime(|| signal.set(value));
        self.reconcile();
    }

    #[track_caller]
    pub fn padding(&self, id: &str) -> Length {
        self.surface.store().row::<Layout>(node(&self.surface, id)).padding_top()
    }

    #[track_caller]
    pub fn width(&self, id: &str) -> Length {
        self.surface.store().row::<Layout>(node(&self.surface, id)).width()
    }

    #[track_caller]
    pub fn opacity(&self, id: &str) -> f32 {
        self.surface.store().row::<Visual>(node(&self.surface, id)).opacity()
    }

    #[track_caller]
    pub fn background(&self, id: &str) -> Rgba {
        self.surface.store().row::<Visual>(node(&self.surface, id)).background()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // The edits of this surface are those of the process.
        let _ = self.surface.set_source_edits(&Vec::<Edit>::new().encode_to_vec().unwrap());
    }
}

pub fn px(v: f32) -> Length {
    Length::points(v)
}
