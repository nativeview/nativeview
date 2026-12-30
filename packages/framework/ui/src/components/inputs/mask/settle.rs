//! Settle a blurred mask before a later `Press` in the same host batch.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{InteractionEvent, Key64};
use nativeview_engine::ext::input::{Disposition, InputInterceptor, InputKinds, InputPriority};
use nativeview_reactive::{ScopeId, current_scope_id, on_node_cleanup_in_scope};
use nativeview_store::NodeId;
use nativeview_view::{Modifier, MountCx, ViewInputCtx};

const REGISTRY_KEY: u64 = Key64::of("nv.ui.input_mask.press_settle").0;
const INTERCEPTOR_KEY: u64 = Key64::of("nv.ui.input_mask.press_interceptor").0;

struct Armed {
    scope: ScopeId,
    settle: Rc<dyn Fn()>,
}

/// Surface registry of masks waiting to settle before a later `Press`.
#[derive(Default)]
pub struct Registry {
    armed: RefCell<Vec<Armed>>,
}

impl Registry {
    fn arm(&self, scope: ScopeId, settle: Rc<dyn Fn()>) {
        let mut armed = self.armed.borrow_mut();
        if armed.iter().any(|entry| entry.scope == scope) {
            return;
        }
        armed.push(Armed { scope, settle });
    }

    fn disarm(&self, scope: ScopeId) {
        self.armed.borrow_mut().retain(|entry| entry.scope != scope);
    }

    fn settle_all(&self) {
        let pending = std::mem::take(&mut *self.armed.borrow_mut());
        for entry in pending {
            (entry.settle)();
        }
    }
}

struct PressInterceptor {
    registry: Rc<Registry>,
}

impl InputInterceptor<ViewInputCtx<'_>> for PressInterceptor {
    fn intercept(
        &mut self,
        ev: &nativeview_abi::ValidatedEvent<'_>,
        _cx: &mut ViewInputCtx<'_>,
    ) -> Disposition {
        if ev.interaction() == Some(InteractionEvent::Press) {
            self.registry.settle_all();
        }
        Disposition::PassThrough
    }

    fn is_active(&self) -> bool {
        true
    }
}

/// Shared slot storing the mounted surface registry and input scope.
pub type MountedRegistry = Rc<RefCell<Option<(Rc<Registry>, ScopeId)>>>;

/// Mount hook that registers the surface interceptor and stores the registry for blur.
#[derive(Clone)]
pub struct PressSettle {
    /// Shared slot filled with the mounted registry and scope.
    pub registry: MountedRegistry,
    /// Flush and settle work run before a later `Press`.
    pub settle: Rc<dyn Fn()>,
}

impl Modifier for PressSettle {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        let Some(registry) = cx.surface_state(REGISTRY_KEY, Registry::default) else {
            return;
        };
        let kinds = InputKinds::EMPTY.with(InteractionEvent::Press);
        let registry_ic = Rc::clone(&registry);
        cx.ensure_input_interceptor(INTERCEPTOR_KEY, kinds, InputPriority::HIGH, move || {
            Box::new(PressInterceptor {
                registry: registry_ic,
            })
        });
        let scope = cx.node_scope(node).unwrap_or_else(current_scope_id);
        *self.registry.borrow_mut() = Some((Rc::clone(&registry), scope));
        on_node_cleanup_in_scope(scope, scope, move |_, _| {
            registry.disarm(scope);
        });
    }
}

impl PressSettle {
    /// Records this mask so the next `Press` in the host batch settles it first.
    pub fn arm(&self) {
        if let Some((registry, scope)) = self.registry.borrow().clone() {
            registry.arm(scope, Rc::clone(&self.settle));
        }
    }
}
