//! An external controller owns schema validation, typed fields, drafts and their lifetimes.
//! ActionForm owns wire decoding, RPC dispatch, pending state and session isolation.

use nativeview_reactive::LocalSignal;
use nativeview_rpc::FormPairs;

/// Adapts a form controller stored in a [`LocalSignal`] without mirroring its fields or drafts
/// into a second reactive store. Implement on the controller type in its owning crate.
///
/// Return `None` if local validation fails. Capture the controller's revision or field tokens
/// in [`Self::Snapshot`] to avoid committing edits made after dispatch. Only a live controller
/// receives settlement, once, in the same session. Reset, cancellation and disposal can drop the
/// snapshot without settlement.
pub trait FormControllerBridge: 'static {
    /// Controller-owned submission identity, e.g. field generations and stable row ids.
    type Snapshot: 'static;

    /// Validate and take one immutable snapshot in submission order, preserving repeated names.
    fn prepare_submit(&mut self) -> Option<(FormPairs, Self::Snapshot)>;

    /// Reconcile against the original snapshot, ignoring any changed registrations or values.
    fn settle_submit(&mut self, snapshot: Self::Snapshot, result: FormSettlement<'_>);
}

/// Result delivered to a [`FormControllerBridge`] before application callbacks run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormSettlement<'a> {
    /// Successful action. The controller decides how to reset or mark matching fields clean.
    Succeeded {
        /// Whether the caller requested reset on success.
        reset: bool,
    },
    /// Local decoding, server validation, pair limit or RPC failure.
    Rejected {
        /// Errors use original submitted paths, for remapping by the controller's snapshot.
        fields: &'a [(String, String)],
        /// A non-field error such as a transport failure.
        message: Option<&'a str>,
    },
}

pub(super) type Settle = Box<dyn FnOnce(FormSettlement<'_>)>;
pub(super) type Prepare = std::rc::Rc<dyn Fn() -> Option<(FormPairs, Settle)>>;

pub(super) fn prepare<C: FormControllerBridge>(
    controller: LocalSignal<C>,
) -> Option<(FormPairs, Settle)> {
    let (pairs, snapshot) = controller.try_write(C::prepare_submit).ok()??;
    Some((
        pairs,
        Box::new(move |result| {
            let _ = controller.try_write(|c| c.settle_submit(snapshot, result));
        }),
    ))
}
