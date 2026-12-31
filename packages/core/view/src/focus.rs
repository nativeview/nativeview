//! [`request_focus`]: an app moves the focus itself.

use nativeview_store::{NodeId, Transaction};
use nativeview_tables::tables::{FocusRequestToken, Interaction};

/// Asks the host to give the focus to `node` with the next commit. It gets it if people can use it then.
pub fn request_focus(tx: &mut Transaction<'_>, node: NodeId) {
    let before = tx.store().try_row::<Interaction>(node).map_or(FocusRequestToken::None, |i| i.focus_request());
    tx.edit::<Interaction>(node).focus_request(before.next());
}
