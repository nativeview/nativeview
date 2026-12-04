//! Bounded, cancellable async `nativeview-filesystem` Markdown import/save helpers and
//! [`FsOpController`] for **Aether Studio Workspace** (Patch E).

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use dioxus_core::try_consume_context;
use dioxus_signals::{ReadableExt, Signal, WritableExt};
use nativeview_abi::NvModStatus;
use nativeview_dioxus::DirectHostHandle;
use nativeview_filesystem::{
    DirectFilesystemClient, FileFilter, FilePickerOptions, FilesystemAsyncBackend,
    FilesystemBackend, SaveFileOptions,
};
use nativeview_host_services::ServiceSlots;

use crate::direct_host::{copy_text, haptic_confirm_batch, haptic_selection};
use crate::sdk::StudioHostServices;
use crate::state::DocBlockKind;
use crate::ui::store::StudioStore;

/// Hard upper bound (512 KiB) for imported Markdown files to prevent unbounded allocations.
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
        || slots.and_then(|s| s.get::<dyn FilesystemBackend>()).is_some()
}

/// Parses GitHub-Flavored Markdown into `(optional_h1_title, blocks)`.
pub fn parse_markdown_blocks(markdown: &str) -> (Option<String>, Vec<(DocBlockKind, String)>) {
    let (mut title, mut blocks) = (None, Vec::new());
    let (mut para, mut code, mut in_code) = (String::new(), String::new(), false);
    let flush = |buf: &mut String, out: &mut Vec<(DocBlockKind, String)>| {
        if !buf.trim().is_empty() {
            out.push((DocBlockKind::Paragraph, buf.trim().to_owned()));
        }
        buf.clear();
    };
    for raw in markdown.lines() {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        let t = line.trim();
        if t.starts_with("```") {
            flush(&mut para, &mut blocks);
            if in_code {
                blocks.push((DocBlockKind::Code, code.trim_end().to_owned()));
                code.clear();
            }
            in_code = !in_code;
            continue;
        }
        if in_code {
            if !code.is_empty() {
                code.push('\n');
            }
            code.push_str(line);
            continue;
        }
        if t.is_empty() {
            flush(&mut para, &mut blocks);
        } else if let Some(h1) = t.strip_prefix("# ").map(str::trim).filter(|s| !s.is_empty()) {
            flush(&mut para, &mut blocks);
            title.get_or_insert_with(|| h1.to_owned());
            blocks.push((DocBlockKind::Heading1, h1.to_owned()));
        } else if t.starts_with("## ") || t.starts_with("### ") || t.starts_with("#### ") {
            flush(&mut para, &mut blocks);
            let txt = t.trim_start_matches('#').trim();
            if !txt.is_empty() {
                blocks.push((DocBlockKind::Heading2, txt.to_owned()));
            }
        } else if let Some(r) = ["- [x] ", "- [X] ", "* [x] ", "* [X] "]
            .iter()
            .find_map(|p| t.strip_prefix(p))
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            flush(&mut para, &mut blocks);
            blocks.push((DocBlockKind::Checklist { checked: true }, r.to_owned()));
        } else if let Some(r) = ["- [ ] ", "* [ ] "]
            .iter()
            .find_map(|p| t.strip_prefix(p))
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            flush(&mut para, &mut blocks);
            blocks.push((DocBlockKind::Checklist { checked: false }, r.to_owned()));
        } else if let Some(r) = t.strip_prefix('>').map(str::trim).filter(|s| !s.is_empty()) {
            flush(&mut para, &mut blocks);
            blocks.push((DocBlockKind::Callout, r.to_owned()));
        } else {
            if !para.is_empty() {
                para.push(' ');
            }
            para.push_str(t);
        }
    }
    if in_code && !code.trim().is_empty() {
        blocks.push((DocBlockKind::Code, code.trim_end().to_owned()));
    }
    flush(&mut para, &mut blocks);
    (title, blocks)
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

/// Reads a local Markdown file with a hard 512 KiB ceiling and Android `content://` guard.
pub fn read_markdown_file_bounded(path: &str) -> Result<String, String> {
    if path.starts_with("content://") {
        return Err("Android SAF content:// stream I/O not yet supported".to_owned());
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        use std::io::Read;
        let file = std::fs::File::open(path).map_err(|e| format!("Failed to open file: {e}"))?;
        let mut buf = Vec::new();
        file.take((MAX_IMPORT_MARKDOWN_BYTES + 1) as u64)
            .read_to_end(&mut buf)
            .map_err(|e| format!("Failed to read file: {e}"))?;
        if buf.len() > MAX_IMPORT_MARKDOWN_BYTES {
            return Err("Markdown file exceeds 512 KiB limit".to_owned());
        }
        String::from_utf8(buf).map_err(|_| "Markdown file is not valid UTF-8".to_owned())
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = path;
        Err("Local filesystem read unavailable on Web".to_owned())
    }
}

/// Writes a Markdown file with an Android `content://` guard.
pub fn write_markdown_file(path: &str, content: &str) -> Result<(), String> {
    if path.starts_with("content://") {
        return Err("Android SAF content:// stream I/O not yet supported".to_owned());
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::fs::write(path, content.as_bytes()).map_err(|e| format!("Failed to save file: {e}"))
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (path, content);
        Err("Local filesystem write unavailable on Web".to_owned())
    }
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
    busy: Signal<bool>,
    inner: Rc<RefCell<(u64, Option<ActiveFsOp>)>>,
}

impl FsOpController {
    pub(crate) fn new() -> Self {
        Self {
            busy: Signal::new(false),
            inner: Rc::new(RefCell::new((1, None))),
        }
    }

    pub(crate) fn from_root() -> Option<Self> {
        try_consume_context::<Self>()
    }

    pub(crate) fn is_busy(&self) -> bool {
        *self.busy.read()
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
        let mut sig = self.busy;
        sig.set(true);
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
            let mut sig = self.busy;
            sig.set(false);
        }
    }

    fn is_op_active(&self, op_gen: u64) -> bool {
        self.inner
            .borrow()
            .1
            .as_ref()
            .is_some_and(|a| a.op_gen == op_gen)
    }

    fn finish_op(&self, op_gen: u64) -> bool {
        let mut st = self.inner.borrow_mut();
        if !st.1.as_ref().is_some_and(|a| a.op_gen == op_gen) {
            return false;
        }
        st.1 = None;
        drop(st);
        let mut sig = self.busy;
        sig.set(false);
        true
    }

    /// Forgets any active op without FFI: used after an unbind/rebind, where the core
    /// `DirectHostHandle` already cancelled the previous env's slab slot and dropped its
    /// continuation (cancelling here would send the old env's request id to the new host).
    pub(crate) fn reset(&self) {
        let _ = self.take_active(None);
    }

    /// Cancels `owner`'s in-flight op on the current host (e.g. `DocsFileActions` unmount).
    pub(crate) fn cancel_owned(&self, owner: FsOpOwner, host: &DirectHostHandle) {
        if let Some(Some(id)) = self.take_active(Some(owner))
            && let Some(c) = direct_fs_client(Some(host))
        {
            c.cancel(id);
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
        let mut sig = self.busy;
        let _ = sig.try_write().map(|mut g| *g = false);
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
        let req_id = if let Some(c) = direct_fs_client(host) {
            c.pick_files(opts, Box::new(move |res| finish_markdown_import(op_gen, res)))
        } else if let Some(b) = services.slots().get::<dyn FilesystemBackend>() {
            finish_markdown_import(op_gen, b.pick_files(&opts).map_err(NvModStatus::from));
            None
        } else {
            finish_markdown_import(op_gen, Err(NvModStatus::Unsupported));
            None
        };
        self.record_req_id(op_gen, req_id);
        if self.is_op_active(op_gen) {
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
        let req_id = if let Some(c) = direct_fs_client(host) {
            c.save_file(opts, Box::new(move |res| finish_markdown_save(op_gen, markdown, res)))
        } else if let Some(b) = services.slots().get::<dyn FilesystemBackend>() {
            finish_markdown_save(op_gen, markdown, b.save_file(&opts).map_err(NvModStatus::from));
            None
        } else {
            finish_markdown_save(op_gen, markdown, Err(NvModStatus::Unsupported));
            None
        };
        self.record_req_id(op_gen, req_id);
        if self.is_op_active(op_gen) {
            store.update(|st| st.set_status_notice("Saving Markdown..."));
        }
        true
    }
}

fn finish_markdown_import(op_gen: u64, res: Result<Vec<String>, NvModStatus>) {
    if let Some(ctrl) = FsOpController::from_root()
        && !ctrl.finish_op(op_gen)
    {
        return;
    }
    let Some(store) = StudioStore::from_root() else {
        return;
    };
    let (host, services) = (nativeview_dioxus::try_use_direct_host(), store.services());
    match res {
        Ok(paths) if !paths.is_empty() => match read_markdown_file_bounded(&paths[0]) {
            Ok(content) => {
                let (parsed_title, blocks) = parse_markdown_blocks(&content);
                let fallback = std::path::Path::new(&paths[0])
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Imported Doc")
                    .to_owned();
                let title = parsed_title.unwrap_or(fallback);
                let slug = slug_from_title(&title);
                store.update(|st| {
                    let _ = st.import_markdown_doc(title, slug, blocks);
                });
                haptic_confirm_batch(host.as_ref(), Some(services.slots()));
            }
            Err(msg) => store.update(|st| st.set_status_notice(msg)),
        },
        Ok(_) | Err(NvModStatus::Cancelled) => {
            store.update(|st| st.set_status_notice("Import cancelled"));
        }
        Err(NvModStatus::Unsupported) => {
            store.update(|st| st.set_status_notice("File picker unavailable on this host"));
        }
        Err(err) => store.update(|st| st.set_status_notice(format!("Import failed ({err:?})"))),
    }
}

fn finish_markdown_save(op_gen: u64, markdown: String, res: Result<Option<String>, NvModStatus>) {
    if let Some(ctrl) = FsOpController::from_root()
        && !ctrl.finish_op(op_gen)
    {
        return;
    }
    let Some(store) = StudioStore::from_root() else {
        return;
    };
    let (host, services) = (nativeview_dioxus::try_use_direct_host(), store.services());
    match res {
        Ok(Some(path)) => match write_markdown_file(&path, &markdown) {
            Ok(()) => {
                let name = std::path::Path::new(&path)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or(&path)
                    .to_owned();
                store.update(|st| st.set_status_notice(format!("Saved {name}")));
                haptic_confirm_batch(host.as_ref(), Some(services.slots()));
            }
            Err(msg) => store.update(|st| st.set_status_notice(msg)),
        },
        Ok(None) | Err(NvModStatus::Cancelled) => {
            store.update(|st| st.set_status_notice("Save cancelled"));
        }
        Err(NvModStatus::Unsupported) => {
            let copied = copy_text(host.as_ref(), Some(services.slots()), &markdown).is_ok();
            let notice = if copied {
                "File picker unavailable — copied MD & opened preview"
            } else {
                "File picker unavailable — opened MD preview (clipboard unavailable)"
            };
            store.update(|st| {
                st.current.doc_markdown_preview_open = true;
                st.set_status_notice(notice);
            });
            haptic_selection(host.as_ref(), Some(services.slots()));
        }
        Err(err) => store.update(|st| st.set_status_notice(format!("Save failed ({err:?})"))),
    }
}
