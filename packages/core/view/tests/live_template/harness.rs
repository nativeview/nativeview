//! Shared test harness and test components for `tests/live_template`.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::task::Waker;

use nativeview_abi::{FrameId, NodeId, SurfaceId};
use nativeview_codec::NvEncode;
use nativeview_reactive::{Callback, LocalSignal, Signal};
use nativeview_style::VariantCases;
use nativeview_style_live::{Code, Edit, Expr, LiveTemplate, value_program};
use nativeview_tables::tables::{DebugId, TextContent};
use nativeview_view::origins::template::built_site_at;
use nativeview_view::{AnyView, ReactiveSurface, TextProp, View, component, view};

pub struct Harness {
    pub surface: ReactiveSurface,
    pub edits: Vec<Edit>,
    file: &'static str,
    src: &'static str,
    frame: u64,
    _lock: MutexGuard<'static, ()>,
}

impl Harness {
    pub fn new<V: View + 'static>(
        file: &'static str,
        src: &'static str,
        root: impl FnOnce() -> V + 'static,
    ) -> Self {
        static ONE: Mutex<()> = Mutex::new(());
        let lock = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, root);
        surface.reconcile(FrameId(1));
        Self {
            surface,
            edits: Vec::new(),
            file,
            src,
            frame: 1,
            _lock: lock,
        }
    }

    pub fn reconcile(&mut self) {
        self.frame += 1;
        self.surface.reconcile(FrameId(self.frame));
    }

    pub fn send(&mut self) -> Result<(), String> {
        let bytes = self.edits.encode_to_vec().unwrap();
        self.surface.set_source_edits(&bytes)?;
        assert!(
            self.surface.has_dirty_work() && self.surface.poll_work(Waker::noop()),
            "source edit must schedule a reconcile frame"
        );
        self.reconcile();
        Ok(())
    }

    pub fn pos_of(&self, marker: &str, needle: &str) -> (u32, u32) {
        let comment = format!("// @{marker}");
        let (idx, line) = self
            .src
            .lines()
            .enumerate()
            .find(|(_, l)| l.trim_end().ends_with(&comment))
            .unwrap_or_else(|| panic!("missing marker @{marker}"));
        let col = line
            .find(needle)
            .unwrap_or_else(|| panic!("`{needle}` not found on @{marker}: `{line}`"))
            as u32
            + 1;
        (idx as u32 + 1, col)
    }

    pub fn site_meta(&self, marker: &str, needle: &str) -> (u32, u32, u64, u16, u16) {
        let (line, col) = self.pos_of(marker, needle);
        let (hash, slots, statics) = built_site_at(self.file, line, col)
            .unwrap_or_else(|| panic!("no mounted template site at @{marker} ({line}:{col})"));
        (line, col, hash, slots, statics)
    }

    pub fn set_template(&mut self, line: u32, col: u32, tpl: LiveTemplate) -> Result<(), String> {
        self.edits.retain(|e| (e.line, e.column) != (line, col));
        self.edits.push(Edit {
            file: self.file.into(),
            line,
            column: col,
            code: Code::Template(tpl),
        });
        self.send()
    }

    pub fn set_value(&mut self, marker: &str, needle: &str, expr_src: &str) -> Result<(), String> {
        let (line, col) = self.pos_of(marker, needle);
        self.edits.retain(|e| (e.line, e.column) != (line, col));
        self.edits.push(Edit {
            file: self.file.into(),
            line,
            column: col,
            code: Code::Value(value_program(expr_src).unwrap()),
        });
        self.send()
    }

    pub fn set_value_raw(&mut self, marker: &str, needle: &str, expr: Expr) -> Result<(), String> {
        let (line, col) = self.pos_of(marker, needle);
        self.edits.retain(|e| (e.line, e.column) != (line, col));
        self.edits.push(Edit {
            file: self.file.into(),
            line,
            column: col,
            code: Code::Value(expr),
        });
        self.send()
    }

    pub fn undo_all(&mut self) {
        self.edits.clear();
        self.send().unwrap();
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = self
            .surface
            .set_source_edits(&Vec::<Edit>::new().encode_to_vec().unwrap());
    }
}

pub fn visible_texts(surface: &ReactiveSurface) -> Vec<String> {
    let store = surface.store();
    let mut stack = vec![NodeId::ROOT];
    let mut out = Vec::new();
    while let Some(id) = stack.pop() {
        if let Some(row) = store.try_row::<TextContent>(id)
            && !row.text().is_empty()
        {
            out.push(row.text().to_owned());
        }
        stack.extend(store.children(id).iter().rev().copied());
    }
    out
}

pub fn node_by_test_id(surface: &ReactiveSurface, test_id: &str) -> Option<NodeId> {
    let store = surface.store();
    store.live_nodes().find(|&id| {
        store
            .try_row::<DebugId>(id)
            .is_some_and(|r| r.test_id() == test_id)
    })
}

pub fn text_node(surface: &ReactiveSurface, text: &str) -> NodeId {
    let store = surface.store();
    store
        .live_nodes()
        .find(|&id| {
            store
                .try_row::<TextContent>(id)
                .is_some_and(|r| r.text() == text)
        })
        .unwrap_or_else(|| panic!("missing text node `{text}`"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Tone {
    #[default]
    Neutral,
    Accent,
}

impl VariantCases for Tone {
    const ALL: &'static [Self] = &[Self::Neutral, Self::Accent];
    fn case_name(self) -> &'static str {
        match self {
            Self::Neutral => "Neutral",
            Self::Accent => "Accent",
        }
    }
}

#[component]
pub fn DevBadge(label: TextProp, #[prop(default)] tone: Tone, children: AnyView) -> impl View {
    let tag = match tone {
        Tone::Neutral => "neutral",
        Tone::Accent => "accent",
    };
    view! {
        Node(test_id: "dev-badge") {
            Text({format!("[{tag}] {}", label.get())});
            {children}
        }
    }
}

#[component]
pub fn StatefulCounter(
    prefix: String,
    sig_out: Rc<Cell<Option<Signal<i32>>>>,
    local_out: Rc<Cell<Option<LocalSignal<i32>>>>,
) -> impl View {
    let sig = Signal::new(10);
    let loc = LocalSignal::new(1);
    sig_out.set(Some(sig));
    local_out.set(Some(loc));
    view! {
        Text(move || format!("{prefix}:{}/{}", sig.get(), loc.get()))
    }
}

#[component]
pub fn ProfileCard(
    title: TextProp,
    #[prop(default)] tone: Tone,
    on_sig: Callback<Signal<i32>>,
    children: AnyView,
) -> impl View {
    let count = Signal::new(5);
    let _ = on_sig.try_call(count);
    let tag = tone.case_name();
    view! {
        Node(test_id: "profile-card") {
            Text(move || format!("{}:{tag}:{}", title.get(), count.get()));
            {children}
        }
    }
}

#[component]
pub fn GenericCard<T: Copy + core::fmt::Display + 'static>(val: T) -> impl View {
    view! { Text({format!("gen:{val}")}) }
}
