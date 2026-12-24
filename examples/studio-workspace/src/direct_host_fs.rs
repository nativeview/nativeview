//! Bounded, cancellable async `nativeview-filesystem` Markdown import/save helpers and
//! [`FsOpController`] for **Aether Studio Workspace** (Patch E).

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use nativeview_abi::NvModStatus;
use nativeview_app::DirectHostHandle;
use nativeview_filesystem::{
    DirectFilesystemClient, FileFilter, FilePickerOptions, FilesystemAsyncBackend,
    FilesystemService, SaveFileOptions, uri_file_name,
};
use nativeview_host_services::ServiceSlots;
use nativeview_reactive::{LocalSignal, ScopeId, try_use_context};

use crate::direct_host::{copy_text, haptic_confirm_batch, haptic_selection};
use crate::sdk::StudioHostServices;
use crate::state::parse_markdown_blocks;
use crate::ui::store::StudioStore;

/// Largest Markdown file (512 KiB) that becomes a document.
pub const MAX_IMPORT_MARKDOWN_BYTES: usize = 512 * 1024;

fn direct_fs_client(host: Option<&DirectHostHandle>) -> Option<DirectFilesystemClient> {
    let h = host?;
    let env = h.peek_env()?;
    // SAFETY: `env` stays live until the host calls `bind_direct_host(None)`.
    unsafe { DirectFilesystemClient::from_env(env, Arc::clone(h.local_async())) }
}

/// Returns `true` when Direct-FFI `nativeview-filesystem` or an explicit test `ServiceSlots` backend exists.
pub fn filesystem_available(host: Option<&DirectHostHandle>, slots: Option<&ServiceSlots>) -> bool {
    direct_fs_client(host).is_some()
        || slots.and_then(|s| s.get::<FilesystemService>()).is_some()
}

fn slug_from_title(title: &str) -> String {
    let mut slug = String::with_capacity(title.len().min(32));
    let mut prev_dash = false;
    for ch in title.chars().take(48) {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !slug.is_empty() {
            slug.push('-');
            prev_dash = true;
        }
    }
    slug.trim_matches('-').to_owned()
}

/// Calls one async method on the host's filesystem: the Direct-FFI client, else an explicit
/// `ServiceSlots` backend. `None` (arguments dropped unused) when neither exists, else the call's
/// request id.
macro_rules! call_filesystem {
    ($host:expr, $slots:expr, $method:ident($($arg:expr),+ $(,)?)) => {
        if let Some(client) = direct_fs_client($host) {
            Some(client.$method($($arg),+))
        } else if let Some(service) = $slots.get::<FilesystemService>() {
            Some(service.$method($($arg),+))
        } else {
            None
        }
    };
}

/// Decodes an imported Markdown file, enforcing [`MAX_IMPORT_MARKDOWN_BYTES`].
fn decode_markdown(bytes: Vec<u8>) -> Result<String, &'static str> {
    if bytes.len() > MAX_IMPORT_MARKDOWN_BYTES {
        return Err("Markdown file exceeds 512 KiB limit");
    }
    String::from_utf8(bytes).map_err(|_| "Markdown file is not valid UTF-8")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FsOpOwner {
    Bridge,
    DocsView,
}

struct ActiveFsOp {
    op_gen: u64,
    owner: FsOpOwner,
    req_id: Option<u64>,
}

/// Root-scoped async filesystem coordinator enforcing non-overlapping pickers, synchronous
/// completion safety, and deterministic cancellation on unmount/unbind/`try_restore_state`.
#[derive(Clone)]
pub(crate) struct FsOpController {
    busy: LocalSignal<bool>,
    inner: Rc<RefCell<(u64, Option<ActiveFsOp>)>>,
}

impl FsOpController {
    pub(crate) fn new() -> Self {
        Self {
            busy: LocalSignal::new_in_scope(ScopeId::ROOT, false),
            inner: Rc::new(RefCell::new((1, None))),
        }
    }

    pub(crate) fn from_root() -> Option<Self> {
        try_use_context::<Self>()
    }

    pub(crate) fn is_busy(&self) -> bool {
        self.busy.get()
    }

    fn begin_op(&self, owner: FsOpOwner) -> Option<u64> {
        let mut st = self.inner.borrow_mut();
        if st.1.is_some() {
            return None;
        }
        let op_gen = st.0;
        st.0 = st.0.wrapping_add(1).max(1);
        st.1 = Some(ActiveFsOp {
            op_gen,
            owner,
            req_id: None,
        });
        drop(st);
        self.busy.set(true);
        Some(op_gen)
    }

    fn record_req_id(&self, op_gen: u64, req_id: Option<u64>) {
        let mut st = self.inner.borrow_mut();
        let Some(active) = st.1.as_mut().filter(|a| a.op_gen == op_gen) else {
            return;
        };
        if let Some(id) = req_id {
            active.req_id = Some(id);
        } else {
            st.1 = None;
            drop(st);
            self.busy.set(false);
        }
    }

    /// Whether a picker, or the file I/O an inline picker already started, is still pending.
    fn is_op_active(&self) -> bool {
        self.inner.borrow().1.is_some()
    }

    fn finish_op(&self, op_gen: u64) -> bool {
        let mut st = self.inner.borrow_mut();
        if !st.1.as_ref().is_some_and(|a| a.op_gen == op_gen) {
            return false;
        }
        st.1 = None;
        drop(st);
        self.busy.set(false);
        true
    }

    /// Forgets any active op without FFI: used after an unbind/rebind, where the core
    /// `DirectHostHandle` already cancelled the previous env's slab slot and dropped its
    /// continuation (cancelling here would send the old env's request id to the new host).
    pub(crate) fn reset(&self) {
        let _ = self.take_active(None);
    }

    /// Cancels `owner`'s in-flight op on the current host (e.g. `DocsFileActions` unmount).
    pub(crate) fn cancel_owned(
        &self,
        owner: FsOpOwner,
        host: &DirectHostHandle,
        slots: &ServiceSlots,
    ) {
        if let Some(Some(id)) = self.take_active(Some(owner)) {
            let _ = call_filesystem!(Some(host), slots, cancel(id));
        }
    }

    /// Clears the active op (when it matches `owner_filter`) and `busy`, returning its request id.
    fn take_active(&self, owner_filter: Option<FsOpOwner>) -> Option<Option<u64>> {
        let req_id = {
            let mut st = self.inner.borrow_mut();
            if !st
                .1
                .as_ref()
                .is_some_and(|a| owner_filter.is_none_or(|o| a.owner == o))
            {
                return None;
            }
            st.1.take().and_then(|a| a.req_id)
        };
        let _ = self.busy.try_set(false);
        Some(req_id)
    }

    /// Launches async Markdown file pick without ever holding `WorkspaceState`'s mutex.
    pub(crate) fn start_import_markdown(
        &self,
        owner: FsOpOwner,
        store: &StudioStore,
        host: Option<&DirectHostHandle>,
        services: &StudioHostServices,
    ) -> bool {
        let Some(op_gen) = self.begin_op(owner) else {
            return false;
        };
        let opts = FilePickerOptions {
            title: Some("Import Markdown Document".into()),
            initial_dir: None,
            filters: vec![FileFilter::new("Markdown", ["md", "markdown", "txt"])],
            allow_multiple: false,
            pick_directories: false,
        };
        let req_id = call_filesystem!(
            host,
            services.slots(),
            pick_files(opts, Box::new(move |res| on_import_picked(op_gen, owner, res)))
        );
        if req_id.is_none() {
            on_import_picked(op_gen, owner, Err(NvModStatus::Unsupported));
        }
        self.record_req_id(op_gen, req_id.flatten());
        if self.is_op_active() {
            store.update(|st| st.set_status_notice("Opening Markdown file..."));
        }
        true
    }

    /// Launches async Markdown save without ever holding `WorkspaceState`'s mutex across FFI.
    pub(crate) fn start_save_markdown(
        &self,
        owner: FsOpOwner,
        store: &StudioStore,
        host: Option<&DirectHostHandle>,
        services: &StudioHostServices,
    ) -> bool {
        let Some(op_gen) = self.begin_op(owner) else {
            return false;
        };
        let (default_name, markdown) = store.with(|st| {
            let slug = st.active_doc().map_or("document", |d| d.slug.as_str());
            (format!("{slug}.md"), st.active_doc_markdown())
        });
        let opts = SaveFileOptions {
            title: Some("Save Markdown Document".into()),
            default_name: Some(default_name),
            initial_dir: None,
            filters: vec![FileFilter::new("Markdown", ["md"])],
        };
        // Shared because without a filesystem the callback is dropped uncalled.
        let markdown = Arc::<str>::from(markdown);
        let picked = Arc::clone(&markdown);
        let req_id = call_filesystem!(
            host,
            services.slots(),
            save_file(opts, Box::new(move |res| on_save_picked(op_gen, owner, picked, res)))
        );
        if req_id.is_none() {
            on_save_picked(op_gen, owner, markdown, Err(NvModStatus::Unsupported));
        }
        self.record_req_id(op_gen, req_id.flatten());
        if self.is_op_active() {
            store.update(|st| st.set_status_notice("Saving Markdown..."));
        }
        true
    }
}

/// The root store and host services, once `op_gen` is confirmed as the active op and finished.
/// `None` for a stale completion (cancelled, unmounted, or rebound meanwhile).
struct FinishedOp {
    store: StudioStore,
    host: Option<DirectHostHandle>,
    services: Arc<StudioHostServices>,
}

impl FinishedOp {
    fn take(op_gen: u64) -> Option<Self> {
        if let Some(ctrl) = FsOpController::from_root()
            && !ctrl.finish_op(op_gen)
        {
            return None;
        }
        let store = StudioStore::from_root()?;
        let services = store.services();
        Some(Self { store, host: nativeview_app::try_use_direct_host(), services })
    }

    fn notice(&self, text: impl Into<String>) {
        self.store.update(|st| st.set_status_notice(text));
    }

    /// Starts the file I/O that follows a picker as its own op of `owner`, so the UI stays busy
    /// and unmount or rebind cancels it like the picker. `call` returns `call_filesystem!`'s result.
    fn chain(&self, owner: FsOpOwner, call: impl FnOnce(u64) -> Option<Option<u64>>) {
        if let Some(ctrl) = FsOpController::from_root()
            && let Some(op_gen) = ctrl.begin_op(owner)
        {
            let req_id = call(op_gen);
            ctrl.record_req_id(op_gen, req_id.flatten());
            if req_id.is_none() {
                self.notice("Filesystem unavailable on this host");
            }
        }
    }
}

fn on_import_picked(op_gen: u64, owner: FsOpOwner, res: Result<Vec<String>, NvModStatus>) {
    let Some(op) = FinishedOp::take(op_gen) else {
        return;
    };
    match res.map(|uris| uris.into_iter().next()) {
        Ok(Some(uri)) => {
            let fallback = uri_file_name(&uri)
                .and_then(|n| Some(std::path::Path::new(&n).file_stem()?.to_str()?.to_owned()))
                .unwrap_or_else(|| "Imported Doc".to_owned());
            op.chain(owner, |op_gen| {
                call_filesystem!(
                    op.host.as_ref(),
                    op.services.slots(),
                    read_file(&uri, Box::new(move |res| on_import_read(op_gen, fallback, res)))
                )
            });
        }
        Ok(None) | Err(NvModStatus::Cancelled) => op.notice("Import cancelled"),
        Err(NvModStatus::Unsupported) => op.notice("File picker unavailable on this host"),
        Err(err) => op.notice(format!("Import failed ({err:?})")),
    }
}

fn on_import_read(op_gen: u64, fallback_title: String, res: Result<Vec<u8>, NvModStatus>) {
    let Some(op) = FinishedOp::take(op_gen) else {
        return;
    };
    let content = match res.map(decode_markdown) {
        Ok(Ok(content)) => content,
        Ok(Err(msg)) => return op.notice(msg),
        Err(err) => return op.notice(format!("Failed to read file ({err:?})")),
    };
    let (parsed_title, blocks) = parse_markdown_blocks(&content);
    let title = parsed_title.unwrap_or(fallback_title);
    let slug = slug_from_title(&title);
    op.store.update(|st| {
        let _ = st.import_markdown_doc(title, slug, blocks);
    });
    haptic_confirm_batch(op.host.as_ref(), Some(op.services.slots()));
}

fn on_save_picked(
    op_gen: u64,
    owner: FsOpOwner,
    markdown: Arc<str>,
    res: Result<Option<String>, NvModStatus>,
) {
    let Some(op) = FinishedOp::take(op_gen) else {
        return;
    };
    match res {
        Ok(Some(uri)) => {
            let name = uri_file_name(&uri).unwrap_or_else(|| uri.clone());
            op.chain(owner, |op_gen| {
                call_filesystem!(
                    op.host.as_ref(),
                    op.services.slots(),
                    write_file(
                        &uri,
                        markdown.as_bytes(),
                        Box::new(move |res| on_saved(op_gen, &name, res)),
                    )
                )
            });
        }
        Ok(None) | Err(NvModStatus::Cancelled) => op.notice("Save cancelled"),
        Err(NvModStatus::Unsupported) => {
            let slots = Some(op.services.slots());
            let copied = copy_text(op.host.as_ref(), slots, &markdown).is_ok();
            let notice = if copied {
                "File picker unavailable — copied MD & opened preview"
            } else {
                "File picker unavailable — opened MD preview (clipboard unavailable)"
            };
            op.store.update(|st| {
                st.current.doc_markdown_preview_open = true;
                st.set_status_notice(notice);
            });
            haptic_selection(op.host.as_ref(), slots);
        }
        Err(err) => op.notice(format!("Save failed ({err:?})")),
    }
}

fn on_saved(op_gen: u64, name: &str, res: Result<(), NvModStatus>) {
    let Some(op) = FinishedOp::take(op_gen) else {
        return;
    };
    match res {
        Ok(()) => {
            op.notice(format!("Saved {name}"));
            haptic_confirm_batch(op.host.as_ref(), Some(op.services.slots()));
        }
        Err(err) => op.notice(format!("Failed to save file ({err:?})")),
    }
}
