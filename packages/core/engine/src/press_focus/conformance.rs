//! Conformance cases of the press that moves the focus ([INV:press-focus-conformance]). `nv codegen abi` evaluates every case
//! with the reference ([`press_focus_target`], [`FocusPress`]) and emits the scenes and the samples with the computed answers
//! as `.generated.` vectors that the C++, Swift, Java and Dart host suites run against their ports. Only the questions are
//! written here; every answer is computed.
//!
//! Slot 1 is the root in every scene.

use nativeview_abi::runtime::{NvGestureSettings, PointerOutcomeFlags};
use nativeview_abi::{DurationMs, InteractionEvent, NodeId, TimestampUs};
use nativeview_store::{ChangeSet, NodeStore};
use nativeview_tables::tables::{Interaction, Layout, Overlay, OverlayFlags, register_core_tables};

use super::{FocusPress, FocusPressSample, press_focus_target};
use crate::focus_query::is_focusable_node;
use crate::semantics::StaticSemanticOracle;
use crate::tracker::PointerType;

/// One node of a scene.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FocusNode {
    /// The parent (`NodeId::NULL`: none).
    pub parent: NodeId,
    /// `Interaction::captures_text_keys`: a text field.
    pub is_field: bool,
    /// `Interaction::focusable`.
    pub is_focusable: bool,
    /// `Interaction::keep_focus_on_press`.
    pub keeps_focus: bool,
    /// `Interaction::disabled`.
    pub is_disabled: bool,
    /// `display: none`.
    pub is_hidden: bool,
    /// The root of an open overlay.
    pub is_popover: bool,
}

/// One scene, and presses in it.
#[derive(Debug, Clone)]
pub struct FocusTargetCase {
    /// Human-readable conformance case name.
    pub name: &'static str,
    /// Nodes of slots `1..`, each after its parent.
    pub nodes: Vec<FocusNode>,
    /// What is pressed (`NodeId::NULL`: nothing), and what has the focus then (`NodeId::NULL`: nothing).
    pub presses: Vec<(NodeId, NodeId)>,
}

/// The reference answers of one [`FocusTargetCase`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FocusTargetVerdict {
    /// For each node, whether it takes the focus (the `focusable` scene fact).
    pub focusable: Vec<bool>,
    /// For each press, what has the focus after it (`NodeId::NULL`: nothing).
    pub targets: Vec<NodeId>,
}

impl FocusTargetCase {
    fn new(name: &'static str) -> Self {
        Self { name, nodes: vec![FocusNode::new(NodeId::NULL)], presses: Vec::new() }
    }

    /// Adds a node and returns its id.
    fn add(&mut self, node: FocusNode) -> NodeId {
        self.nodes.push(node);
        NodeId::new(self.nodes.len() as u32, 0)
    }

    /// Presses each of `hits` while `focused` has the focus.
    fn press(mut self, focused: NodeId, hits: &[NodeId]) -> Self {
        self.presses.extend(hits.iter().map(|&hit| (hit, focused)));
        self
    }

    /// Runs the reference over this case.
    pub fn evaluate(&self) -> FocusTargetVerdict {
        let store = self.store();
        let some = |id: NodeId| (!id.is_null()).then_some(id);
        let ids = (1..=self.nodes.len() as u32).map(|slot| NodeId::new(slot, 0));
        FocusTargetVerdict {
            focusable: ids.map(|id| is_focusable_node(&store, &StaticSemanticOracle, id)).collect(),
            targets: (self.presses.iter())
                .map(|&(hit, focused)| press_focus_target(&store, &StaticSemanticOracle, some(hit), some(focused)))
                .map(|target| target.unwrap_or(NodeId::NULL))
                .collect(),
        }
    }

    fn store(&self) -> NodeStore {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let ids: Vec<NodeId> = (0..self.nodes.len()).map(|at| if at == 0 { NodeId::ROOT } else { tx.create() }).collect();
        for (at, (&id, node)) in ids.iter().zip(&self.nodes).enumerate() {
            assert_eq!(id, NodeId::new(at as u32 + 1, 0), "{}: ids follow the order of the nodes", self.name);
            tx.edit::<Interaction>(id)
                .captures_text_keys(node.is_field)
                .focusable(node.is_focusable)
                .keep_focus_on_press(node.keeps_focus)
                .disabled(node.is_disabled);
            if node.is_hidden {
                tx.edit::<Layout>(id).display(nativeview_tables::tables::Display::None);
            }
            if node.is_popover {
                tx.edit::<Overlay>(id).options(OverlayFlags::OPEN);
            }
            let children = ids.iter().zip(&self.nodes).filter(|(_, child)| child.parent == id);
            tx.set_children(id, &children.map(|(&child, _)| child).collect::<Vec<_>>());
        }
        tx.commit_into(&mut ChangeSet::default());
        store
    }
}

impl FocusNode {
    fn new(parent: NodeId) -> Self {
        Self {
            parent,
            is_field: false,
            is_focusable: false,
            keeps_focus: false,
            is_disabled: false,
            is_hidden: false,
            is_popover: false,
        }
    }

    fn field(parent: NodeId) -> Self {
        Self { is_field: true, ..Self::new(parent) }
    }

    fn focusable(parent: NodeId) -> Self {
        Self { is_focusable: true, ..Self::new(parent) }
    }

    fn keeper(parent: NodeId) -> Self {
        Self { keeps_focus: true, ..Self::new(parent) }
    }
}

/// Every scene.
pub fn focus_target_cases() -> Vec<FocusTargetCase> {
    vec![page(), keepers(), off(), popovers(), deep(), whole_page_keeps()]
}

/// A form: an empty place, another field, a button with a label, and a row with a focus of its own.
fn page() -> FocusTargetCase {
    let mut case = FocusTargetCase::new("empty places, fields and focusable nodes of a page");
    let form = case.add(FocusNode::new(NodeId::ROOT));
    let wrapper = case.add(FocusNode::new(form));
    let field = case.add(FocusNode::field(wrapper));
    let clear = case.add(FocusNode::new(field));
    let other = case.add(FocusNode::field(form));
    let button = case.add(FocusNode::focusable(form));
    let label = case.add(FocusNode::new(button));
    let row = case.add(FocusNode::focusable(form));
    let row_button = case.add(FocusNode::focusable(row));
    let row_text = case.add(FocusNode::new(row));
    let gone = NodeId::new(form.index_u32(), 7);
    let never = NodeId::new(1_000, 0);
    let hits = [
        NodeId::NULL, NodeId::ROOT, form, wrapper, field, clear, other, button, label, row, row_button, row_text, gone, never,
    ];
    case.press(field, &hits).press(NodeId::NULL, &hits).press(button, &hits)
}

/// Toolbars: what keeps the focus never takes it, but what takes it in there does.
fn keepers() -> FocusTargetCase {
    let mut case = FocusTargetCase::new("nodes that keep the focus, and labels and fields in them");
    let field = case.add(FocusNode::field(NodeId::ROOT));
    let button = case.add(FocusNode { is_focusable: true, ..FocusNode::keeper(NodeId::ROOT) });
    let label = case.add(FocusNode::new(button));
    let bar = case.add(FocusNode::keeper(NodeId::ROOT));
    let gap = case.add(FocusNode::new(bar));
    let search = case.add(FocusNode::field(bar));
    let row = case.add(FocusNode::focusable(NodeId::ROOT));
    let pin = case.add(FocusNode::keeper(row));
    let pin_icon = case.add(FocusNode::new(pin));
    let hits = [button, label, bar, gap, search, row, pin, pin_icon];
    case.press(field, &hits).press(NodeId::NULL, &hits).press(search, &hits)
}

/// Something disabled or hidden does not take the focus, and what is around it does.
fn off() -> FocusTargetCase {
    let mut case = FocusTargetCase::new("disabled and hidden nodes");
    let field = case.add(FocusNode::field(NodeId::ROOT));
    let disabled = case.add(FocusNode { is_disabled: true, ..FocusNode::field(NodeId::ROOT) });
    let group = case.add(FocusNode { is_disabled: true, ..FocusNode::new(NodeId::ROOT) });
    let in_group = case.add(FocusNode::field(group));
    let row = case.add(FocusNode::focusable(NodeId::ROOT));
    let button = case.add(FocusNode { is_disabled: true, ..FocusNode::focusable(row) });
    let keeper = case.add(FocusNode { is_disabled: true, ..FocusNode::keeper(row) });
    let hidden = case.add(FocusNode { is_hidden: true, ..FocusNode::field(row) });
    case.press(field, &[disabled, group, in_group, button, keeper, hidden])
}

/// The options of a field leave it alone. Another popover is a place like any other, and belongs to what it is in.
fn popovers() -> FocusTargetCase {
    let mut case = FocusTargetCase::new("popovers of a field");
    let wrapper = case.add(FocusNode::new(NodeId::ROOT));
    let field = case.add(FocusNode::field(wrapper));
    let options = case.add(FocusNode { is_popover: true, ..FocusNode::keeper(wrapper) });
    let option = case.add(FocusNode::new(options));
    let calendar = case.add(FocusNode { is_popover: true, ..FocusNode::new(wrapper) });
    let day = case.add(FocusNode::focusable(calendar));
    let title = case.add(FocusNode::new(calendar));
    let card = case.add(FocusNode::focusable(NodeId::ROOT));
    let menu = case.add(FocusNode { is_popover: true, ..FocusNode::new(card) });
    case.press(field, &[options, option, calendar, day, title, menu])
}

/// Something focusable far above what is pressed.
fn deep() -> FocusTargetCase {
    let mut case = FocusTargetCase::new("60 boxes below something focusable");
    let field = case.add(FocusNode::field(NodeId::ROOT));
    let card = case.add(FocusNode::focusable(NodeId::ROOT));
    let inner = (0..60).fold(card, |parent, _| case.add(FocusNode::new(parent)));
    case.press(field, &[inner])
}

/// A page that keeps the focus, except for what takes it.
fn whole_page_keeps() -> FocusTargetCase {
    let mut case = FocusTargetCase::new("a root that keeps the focus");
    case.nodes[0].keeps_focus = true;
    let field = case.add(FocusNode::field(NodeId::ROOT));
    let place = case.add(FocusNode::new(NodeId::ROOT));
    let other = case.add(FocusNode::field(NodeId::ROOT));
    case.press(field, &[NodeId::NULL, NodeId::ROOT, place, other])
}

/// Samples of a gesture, with the answers of the core to them.
#[derive(Debug, Clone)]
pub struct FocusPressCase {
    /// Human-readable conformance case name.
    pub name: &'static str,
    /// Slop and time of a long press.
    pub settings: NvGestureSettings,
    /// The samples, in order.
    pub samples: Vec<(FocusPressSample, PointerOutcomeFlags)>,
}

impl FocusPressCase {
    fn new(name: &'static str) -> Self {
        Self { name, settings: NvGestureSettings::DEFAULT, samples: Vec::new() }
    }

    /// Adds a sample of a finger.
    fn finger(self, event: InteractionEvent, id: u32, x: f32, y: f32, ms: u64) -> Self {
        self.sample(event, id, PointerType::Touch, 0, [x, y], ms)
    }

    fn sample(mut self, event: InteractionEvent, id: u32, kind: PointerType, button: u8, at: [f32; 2], ms: u64) -> Self {
        // As on Android, where the clock runs since the device started.
        let timestamp = TimestampUs(90_000_000 + ms * 1_000);
        self.samples.push((FocusPressSample { event, id, kind, button, at, timestamp }, PointerOutcomeFlags::TARGETED));
        self
    }

    /// The core answers the last sample with `outcome`.
    fn answer(mut self, outcome: PointerOutcomeFlags) -> Self {
        if let Some(last) = self.samples.last_mut() {
            last.1 = outcome;
        }
        self
    }

    /// Runs the reference over this case: for each sample, whether the focus moves before and after the app hears of it.
    pub fn evaluate(&self) -> Vec<(bool, bool)> {
        let mut press = FocusPress::default();
        self.samples
            .iter()
            .map(|(sample, outcome)| (press.before(sample, &self.settings), press.after(sample, *outcome)))
            .collect()
    }
}

/// Every gesture.
pub fn focus_press_cases() -> Vec<FocusPressCase> {
    use InteractionEvent::{PointerCancel as Cancel, PointerDown as Down, PointerMove as Move, PointerUp as Up};
    use PointerType::{Mouse, Pen};
    let none = PointerOutcomeFlags::empty();
    let claimed = PointerOutcomeFlags::TARGETED | PointerOutcomeFlags::CLAIMED;
    let consumed = PointerOutcomeFlags::CONSUMED;
    let barrier = PointerOutcomeFlags::MODAL_BARRIER;
    let slow = NvGestureSettings { touch_slop_dp: 24.0, long_press_ms: DurationMs(1_000), ..NvGestureSettings::DEFAULT };
    vec![
        FocusPressCase::new("a tap, and the next one with the same finger")
            .finger(Down, 0, 100.0, 200.0, 0).finger(Move, 0, 103.0, 204.0, 20).finger(Up, 0, 103.0, 204.0, 60)
            .finger(Down, 0, 100.0, 200.0, 90).finger(Up, 0, 100.0, 200.0, 140),
        FocusPressCase::new("a tap on a native control, of which the core does not hear")
            .finger(Down, 3, 10.0, 10.0, 0).answer(none).finger(Up, 3, 10.0, 10.0, 80).answer(none),
        FocusPressCase::new("the slop is still a tap, and more is a drag, also back to where it began")
            .finger(Down, 0, 0.0, 0.0, 0).finger(Move, 0, 0.0, 8.0, 10).finger(Up, 0, 0.0, 8.0, 20)
            .finger(Down, 1, 0.0, 0.0, 30).finger(Move, 1, 0.0, 8.5, 40).finger(Move, 1, 0.0, 0.0, 50).finger(Up, 1, 0.0, 0.0, 60)
            .finger(Down, 2, 0.0, 0.0, 70).finger(Up, 2, -5.0, 6.0, 80).finger(Down, 3, 0.0, 0.0, 90).finger(Up, 3, -6.0, 6.0, 99),
        FocusPressCase::new("scrolling: the core takes the finger")
            .finger(Down, 0, 50.0, 300.0, 0).finger(Move, 0, 50.0, 280.0, 16).answer(consumed)
            .finger(Move, 0, 50.0, 300.0, 32).answer(consumed).finger(Up, 0, 50.0, 300.0, 48).answer(consumed),
        FocusPressCase::new("a finger the core takes without a move, for a menu")
            .finger(Down, 0, 50.0, 50.0, 0).finger(Move, 0, 50.0, 50.0, 100).answer(consumed).finger(Up, 0, 50.0, 50.0, 200),
        FocusPressCase::new("scrolling: the OS takes the finger")
            .finger(Down, 0, 50.0, 300.0, 0).finger(Cancel, 0, 0.0, 0.0, 30).finger(Down, 1, 50.0, 300.0, 400).finger(Up, 1, 50.0, 300.0, 450),
        FocusPressCase::new("a long press, and one that is just not")
            .finger(Down, 0, 5.0, 5.0, 0).finger(Up, 0, 5.0, 5.0, 500)
            .finger(Down, 0, 5.0, 5.0, 600).finger(Up, 0, 5.0, 5.0, 1_099),
        FocusPressCase { settings: slow, ..FocusPressCase::new("the settings of the OS") }
            .finger(Down, 0, 0.0, 0.0, 0).finger(Move, 0, 24.0, 0.0, 100).finger(Up, 0, 24.0, 0.0, 999)
            .finger(Down, 0, 0.0, 0.0, 2_000).finger(Up, 0, 0.0, 0.0, 3_000),
        FocusPressCase::new("two fingers are no press, whichever lifts first")
            .finger(Down, 0, 0.0, 0.0, 0).finger(Down, 1, 90.0, 0.0, 20).finger(Up, 1, 90.0, 0.0, 40).finger(Up, 0, 0.0, 0.0, 60)
            .finger(Down, 0, 0.0, 0.0, 100).finger(Down, 1, 90.0, 0.0, 120).finger(Up, 0, 0.0, 0.0, 140).finger(Up, 1, 90.0, 0.0, 160)
            .finger(Down, 2, 0.0, 0.0, 200).finger(Up, 2, 0.0, 0.0, 240),
        FocusPressCase::new("fingers that take turns are no press until all are up")
            .finger(Down, 0, 0.0, 0.0, 0).finger(Down, 1, 90.0, 0.0, 20).finger(Up, 0, 0.0, 0.0, 40)
            .finger(Down, 2, 30.0, 0.0, 60).finger(Up, 2, 30.0, 0.0, 80).finger(Up, 1, 90.0, 0.0, 100)
            .finger(Down, 3, 30.0, 0.0, 120).finger(Up, 3, 30.0, 0.0, 150),
        FocusPressCase::new("a finger whose release was lost")
            .finger(Down, 0, 0.0, 0.0, 0).finger(Down, 0, 0.0, 0.0, 900).finger(Up, 0, 0.0, 0.0, 950),
        FocusPressCase::new("a release without a press")
            .finger(Up, 0, 0.0, 0.0, 0).finger(Move, 0, 0.0, 0.0, 10).finger(Cancel, 0, 0.0, 0.0, 20),
        FocusPressCase::new("a modal does not let the press through")
            .finger(Down, 0, 0.0, 0.0, 0).answer(barrier).finger(Up, 0, 0.0, 0.0, 60).answer(barrier),
        FocusPressCase::new("what captures the finger at once gets a tap, and what captures it later a gesture")
            .finger(Down, 0, 0.0, 0.0, 0).answer(claimed).finger(Move, 0, 1.0, 0.0, 20).answer(claimed).finger(Up, 0, 1.0, 0.0, 40).answer(claimed)
            .finger(Down, 1, 0.0, 0.0, 100).finger(Move, 1, 3.0, 0.0, 120).answer(claimed).finger(Up, 1, 3.0, 0.0, 140).answer(claimed),
        FocusPressCase::new("a pen is like a finger")
            .sample(Down, 9, Pen, 0, [0.0, 0.0], 0).sample(Up, 9, Pen, 0, [2.0, 0.0], 100),
        FocusPressCase::new("a mouse presses on the way down, with its primary button")
            .sample(Down, 1, Mouse, 0, [0.0, 0.0], 0).sample(Move, 1, Mouse, 0, [80.0, 0.0], 50).sample(Up, 1, Mouse, 0, [80.0, 0.0], 900)
            .sample(Down, 1, Mouse, 2, [0.0, 0.0], 1_000).sample(Up, 1, Mouse, 2, [0.0, 0.0], 1_050)
            .sample(Down, 1, Mouse, 1, [0.0, 0.0], 1_100).sample(Up, 1, Mouse, 1, [0.0, 0.0], 1_150),
        FocusPressCase::new("a mouse on a modal, on a scrollbar, and on what captures it")
            .sample(Down, 1, Mouse, 0, [0.0, 0.0], 0).answer(barrier).sample(Up, 1, Mouse, 0, [0.0, 0.0], 50).answer(barrier)
            .sample(Down, 1, Mouse, 0, [0.0, 0.0], 100).answer(consumed).sample(Up, 1, Mouse, 0, [0.0, 0.0], 150).answer(consumed)
            .sample(Down, 1, Mouse, 0, [0.0, 0.0], 200).answer(claimed).sample(Up, 1, Mouse, 0, [0.0, 0.0], 250).answer(claimed),
        FocusPressCase::new("a finger while the button of a mouse is down")
            .sample(Down, 1, Mouse, 0, [0.0, 0.0], 0).finger(Down, 2, 9.0, 9.0, 10).finger(Up, 2, 9.0, 9.0, 60)
            .sample(Up, 1, Mouse, 0, [0.0, 0.0], 90),
    ]
}

#[cfg(test)]
mod tests;
