//! What the surface says about a contact that is down, and what recognizers make of it. They see every sample before the
//! app does, so a navigator that watches the edge of the screen could not stop the row under the finger in time. It says
//! with the press that it [decides first](Notice::Deciding), and a control says that the contact [is its
//! own](Notice::Grabbed).

use nativeview_abi::NodeId;
use nativeview_engine::ext::gesture::{GestureState, PointerPhase, PointerSample};
use nativeview_engine::ext::input::capture_owner;
use nativeview_engine::semantics::is_within_subtree;
use nativeview_engine::tracker::{MAX_ACTIVE_POINTERS, PointerKey};
use nativeview_store::NodeStore;

use super::host::{Cx, GestureHost};
use super::pointers::POINTER_BITS;
use super::recognize::Rec;
use super::{GestureEngineState, Input, MAX_ATTACHED_NODES, MAX_INSTANCES};

/// What is said about a contact.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Notice {
    /// The node decides first. Drags wait for it.
    Deciding,
    /// The node does not want the contact.
    Declined,
    /// The node has the contact. No recognizer may use it.
    Taken,
    /// A control in the node has the contact. The gestures of the node that would take it let go.
    Grabbed,
}

/// `notice` about contact `key`, said by or for `node`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Said {
    /// The contact.
    pub key: PointerKey,
    /// The node that decides, or for [`Notice::Grabbed`] the gesture node around the control.
    pub node: NodeId,
    /// What is said.
    pub notice: Notice,
}

/// One contact can be grabbed from every attached node, and the others can each have somebody who decides.
const MAX_NOTICES: usize = MAX_ATTACHED_NODES + MAX_ACTIVE_POINTERS;

/// The notices since the last callback, the last one per contact and node.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Notices([Option<Said>; MAX_NOTICES]);

impl Notices {
    pub(crate) fn push(&mut self, said: Said) {
        let same = |known: &Option<Said>| known.is_some_and(|k| k.key == said.key && k.node == said.node);
        let slot = self.0.iter().position(same).or_else(|| self.0.iter().position(Option::is_none));
        if let Some(slot) = slot {
            self.0[slot] = Some(said);
        }
    }

    pub(crate) fn forget(&mut self, key: PointerKey) {
        for said in &mut self.0 {
            let _old = said.take_if(|said| said.key == key);
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.iter().all(Option::is_none)
    }
}

/// The nodes that decide first about a contact, such as a drawer in a page that can go back.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Deciders([Option<NodeId>; 2]);

impl Deciders {
    fn add(&mut self, node: NodeId) {
        if !self.0.contains(&Some(node))
            && let Some(free) = self.0.iter_mut().find(|slot| slot.is_none())
        {
            *free = Some(node);
        }
    }

    fn remove(&mut self, node: NodeId) {
        for slot in &mut self.0 {
            let _old = slot.take_if(|known| *known == node);
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.iter().all(Option::is_none)
    }
}

impl Rec {
    /// Activates by moving.
    fn is_drag(&self) -> bool {
        match self {
            Self::Pan(pan) => pan.cfg.activate_after_long_press_ms.is_none(),
            Self::Swipe(_) => true,
            _ => false,
        }
    }

    /// Would take the contact from a control inside its node. A tap leaves it where it is, and a pinch needs another one.
    fn takes_one_contact(&self) -> bool {
        matches!(self, Self::Pan(_) | Self::Swipe(_) | Self::LongPress(_))
    }
}

/// The control under a press that takes it by declaration. Its store says so before anybody is asked.
#[derive(Clone, Copy)]
pub(crate) struct Grabber(Option<NodeId>);

impl Grabber {
    pub(crate) fn under(store: &NodeStore, hit: Option<NodeId>) -> Self {
        Self(hit.and_then(|hit| capture_owner(store, hit)))
    }

    /// Whether recognizer `rec` of `node` would take the press from it.
    pub(crate) fn keeps_from(self, store: &NodeStore, node: NodeId, rec: &Rec) -> bool {
        rec.takes_one_contact()
            && self.0.is_some_and(|control| control != node && is_within_subtree(store, control, node))
    }
}

impl GestureEngineState {
    /// Somebody else decides first about a contact of recognizer `i`.
    pub(crate) fn must_wait(&self, i: usize) -> bool {
        self.pool[i].is_some_and(|x| {
            x.rec.is_drag() && self.pointers.iter(x.ptrs).any(|(_, contact)| !contact.deciders.is_empty())
        })
    }

    /// Applies what the surface said since the last callback.
    pub(crate) fn run_notices<H: GestureHost>(&mut self, cx: &mut Cx<'_, H>) {
        for Said { key, node, notice } in self.commands.take_notices().0.into_iter().flatten() {
            let Some(k) = self.pointers.index_of(key) else { continue };
            match notice {
                Notice::Deciding => {
                    if let Some(contact) = self.pointers.get_mut(k) {
                        contact.deciders.add(node);
                    }
                }
                Notice::Declined => {
                    if let Some(contact) = self.pointers.get_mut(k) {
                        contact.deciders.remove(node);
                        self.retry = true;
                    }
                }
                Notice::Taken => self.drop_contact(cx, k, false),
                Notice::Grabbed => self.let_go(cx, k, node),
            }
        }
    }

    /// The recognizers of `node` that would take contact `k` lose it.
    fn let_go<H: GestureHost>(&mut self, cx: &mut Cx<'_, H>, k: usize, node: NodeId) {
        let (Some(n), Some(contact)) = (self.node_index(node), self.pointers.get(k).copied()) else {
            return;
        };
        let bit = 1u16 << k;
        for i in 0..MAX_INSTANCES {
            let Some(x) = self.pool[i].filter(|x| x.node as usize == n && x.ptrs & bit != 0 && x.rec.takes_one_contact())
            else {
                continue;
            };
            if x.ptrs & POINTER_BITS & !bit != 0 {
                // The others go on with it, as when this finger lifts.
                let [at_x, at_y] = contact.pos;
                let lifted = PointerSample {
                    key: contact.key,
                    phase: PointerPhase::Up,
                    button: contact.button,
                    buttons: 0,
                    x: at_x,
                    y: at_y,
                    primary: contact.primary,
                    modifiers: x.modifiers,
                    timestamp: x.ts,
                    ext: None,
                };
                self.feed(cx, i, Input::Up(&lifted));
            } else if x.state != GestureState::Undetermined {
                self.feed(cx, i, Input::Cancel(contact.key));
            }
            if let Some(x) = self.pool[i].as_mut() {
                x.ptrs &= !bit;
                x.spent &= x.ptrs & POINTER_BITS != 0;
            }
        }
    }
}
