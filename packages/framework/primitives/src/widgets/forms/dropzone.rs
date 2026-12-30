//! Unstyled Dropzone primitive (`dropzone::{Root, DropzoneContext, DropzoneFile,
//! DropzoneRejectReason, DropzoneConfig, validate_dropzone_files, use_dropzone}`).
//!
//! Wires directly into the core `DragDrop` (`nv.drag_drop`) table via [`DragProps`],
//! [`DragDropEvent`], and declarative `:drag-over` styling via
//! [`TypedStyle::on_drag_over_with`].

use std::rc::Rc;

use nativeview_abi::{DragDropEvent, DragFileEntry};
use nativeview_reactive::{
    create_effect, provide_context, try_use_context, untrack, Callback, CopyProp, LocalSignal,
};
use nativeview_style::{PendingStylePatch, StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaRole, DragAcceptMask, DragDrop, DropEffect, Interaction};
use nativeview_view::{
    component, table_effect, AnyModifier, AnyView, AriaProps, DragProps, EventListener,
    ModifierList, Node, OptProp, OptTextProp, Prop, TypedEventModifier, View,
};

/// Metadata for one dropped or picked file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DropzoneFile {
    /// File display name (e.g. `"report.pdf"`).
    pub name: String,
    /// Optional MIME type (e.g. `"application/pdf"`).
    pub mime_type: String,
    /// File size in bytes.
    pub size_bytes: u64,
}

impl From<&DragFileEntry> for DropzoneFile {
    #[inline]
    fn from(entry: &DragFileEntry) -> Self {
        Self {
            name: entry.name.clone(),
            mime_type: entry.mime.clone(),
            size_bytes: entry.size_bytes,
        }
    }
}

impl From<DragFileEntry> for DropzoneFile {
    #[inline]
    fn from(entry: DragFileEntry) -> Self {
        Self {
            name: entry.name,
            mime_type: entry.mime,
            size_bytes: entry.size_bytes,
        }
    }
}

/// Reason a candidate [`DropzoneFile`] was rejected by [`DropzoneConfig`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropzoneRejectReason {
    /// File MIME type or extension did not match `accept`.
    InvalidType,
    /// File exceeded `max_size_bytes`.
    TooLarge,
    /// Exceeded `max_files`.
    TooManyFiles,
}

/// Validation constraints for [`Root`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DropzoneConfig {
    /// Allowed MIME patterns (`"image/*"`, `"application/pdf"`) or extensions (`".png"`). Empty accepts all.
    pub accept: Vec<String>,
    /// Optional per-file byte limit.
    pub max_size_bytes: Option<u64>,
    /// Optional maximum accepted file count.
    pub max_files: Option<usize>,
}

/// Validates a batch of candidate files against `cfg`, returning `(accepted, rejected)`.
pub fn validate_dropzone_files(
    files: Vec<DropzoneFile>,
    cfg: &DropzoneConfig,
) -> (Vec<DropzoneFile>, Vec<(DropzoneFile, DropzoneRejectReason)>) {
    let mut accepted = Vec::new();
    let mut rejected = Vec::new();
    for file in files {
        if !matches_accept(&file, &cfg.accept) {
            rejected.push((file, DropzoneRejectReason::InvalidType));
            continue;
        }
        if let Some(max_sz) = cfg.max_size_bytes
            && file.size_bytes > max_sz
        {
            rejected.push((file, DropzoneRejectReason::TooLarge));
            continue;
        }
        if let Some(max_n) = cfg.max_files
            && accepted.len() >= max_n
        {
            rejected.push((file, DropzoneRejectReason::TooManyFiles));
            continue;
        }
        accepted.push(file);
    }
    (accepted, rejected)
}

/// The type or rule without parameters such as `; charset=utf-8`.
fn without_parameters(value: &str) -> &str {
    value.split_once(';').map_or(value, |(kind, _)| kind).trim()
}

fn matches_accept(file: &DropzoneFile, accept: &[String]) -> bool {
    if accept.is_empty() {
        return true;
    }
    let mime = without_parameters(&file.mime_type);
    let name = file.name.as_bytes();
    accept.iter().any(|rule| {
        let rule = without_parameters(rule);
        if rule == "*/*" {
            true
        } else if rule.starts_with('.') {
            name.len()
                .checked_sub(rule.len())
                .is_some_and(|start| name[start..].eq_ignore_ascii_case(rule.as_bytes()))
        } else if let Some(group) = rule.strip_suffix("/*") {
            mime.split_once('/')
                .is_some_and(|(kind, _)| kind.eq_ignore_ascii_case(group))
        } else {
            !rule.is_empty() && mime.eq_ignore_ascii_case(rule)
        }
    })
}

/// Reactive drag-over and configuration state inside a [`Root`] dropzone.
#[derive(Clone, Copy)]
pub struct DropzoneContext {
    /// Whether a drag payload is currently hovering over the dropzone.
    pub is_drag_active: LocalSignal<bool>,
    /// Whether the dropzone is disabled.
    pub disabled: CopyProp<bool>,
    config: CopyProp<DropzoneConfig>,
}

impl DropzoneContext {
    /// Returns `true` while an active drag payload is hovering over this dropzone.
    #[inline]
    pub fn is_drag_active(&self) -> bool {
        self.is_drag_active.get()
    }

    /// Returns `true` when this dropzone is disabled.
    #[inline]
    pub fn is_disabled(&self) -> bool {
        self.disabled.get()
    }

    /// Returns a snapshot of the active [`DropzoneConfig`].
    #[inline]
    pub fn config(&self) -> DropzoneConfig {
        self.config.get()
    }
}

/// Returns the enclosing [`DropzoneContext`], if mounted inside a [`Root`].
#[inline]
pub fn use_dropzone() -> Option<DropzoneContext> {
    try_use_context::<DropzoneContext>()
}

/// Unstyled file/payload dropzone container (`data-slot="dropzone-root"`) wired to `nv.drag_drop`.
///
/// Supports declarative zero-recomposition `:drag-over` styling via `drag_over_style` (applied
/// through [`TypedStyle::on_drag_over_with`]) or `nv_style`, plus file validation via `config`,
/// `on_drop`, and `on_reject`.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Root(
    #[prop(default = DragAcceptMask::FILES)] accept: Prop<DragAcceptMask>,
    #[prop(default = DropEffect::Copy)] drop_effect: Prop<DropEffect>,
    #[prop(default)] config: Prop<DropzoneConfig>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default = true)] track_drag_state: bool,
    #[prop(optional, strip_option, into)] on_drop: Option<Callback<Vec<DropzoneFile>>>,
    #[prop(optional, strip_option, into)]
    on_reject: Option<Callback<Vec<(DropzoneFile, DropzoneRejectReason)>>>,
    #[prop(optional, strip_option)] ondragenter: Option<EventListener>,
    #[prop(optional, strip_option)] ondragover: Option<EventListener>,
    #[prop(optional, strip_option)] ondragleave: Option<EventListener>,
    #[prop(optional, strip_option)] ondrop: Option<EventListener>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] drag_over_style: OptProp<PendingStylePatch>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let accept_copy = accept.into_copy();
    let disabled_copy = disabled.into_copy();
    let config_copy = config.into_copy();
    let nv_copy = nv_style.into_copy();
    let drag_over_copy = drag_over_style.into_copy();
    let is_drag_active = LocalSignal::new(false);

    let effective_accept = CopyProp::from_derived(move || {
        if disabled_copy.get() {
            DragAcceptMask::EMPTY
        } else {
            accept_copy.get()
        }
    });
    let active = CopyProp::from_derived(move || !effective_accept.get().is_empty());

    create_effect(move || {
        if !active.get() {
            is_drag_active.set_if_changed(false);
        }
    });

    provide_context(DropzoneContext {
        is_drag_active,
        disabled: disabled_copy,
        config: config_copy,
    });

    let mut mods = ModifierList::new();
    let dis_prop = Prop::Derived(Box::new(move || disabled_copy.get()));
    mods.push(AnyModifier::new(table_effect(
        dis_prop,
        move |tx, node, d: &bool| {
            tx.edit::<Interaction>(node).disabled(*d);
        },
    )));
    mods.push(AnyModifier::new(
        DragProps::new()
            .accept(effective_accept)
            .drop_effect(drop_effect),
    ));
    mods.extend_list(with);

    let mut node = Node::new()
        .debug_id(id)
        .test_id(test_id)
        .data_slot("dropzone-root")
        .aria(AriaProps::new().role(AriaRole::Region).label(accessibility_label))
        .class(class)
        .with(mods);

    let has_style = nv_copy.is_reactive()
        || drag_over_copy.is_reactive()
        || untrack(|| nv_copy.get().is_some() || drag_over_copy.get().is_some());
    if has_style {
        node = node.style(move || {
            let mut st = nv_copy.get().unwrap_or_default();
            if let Some(patch) = drag_over_copy.get() {
                st = st.on_drag_over_with(|_| patch);
            }
            st
        });
    }

    if track_drag_state || ondragenter.is_some() {
        let enter_listener: EventListener = Rc::new(move |cx| {
            if track_drag_state {
                is_drag_active.set_if_changed(true);
            }
            if let Some(cb) = ondragenter.as_ref() {
                cb(cx);
            }
        });
        node = node.when(active, move || TypedEventModifier::<DragDrop> {
            event: DragDropEvent::DragEnter,
            listener: Rc::clone(&enter_listener),
        });
    }

    if let Some(cb) = ondragover {
        node = node.when(active, move || TypedEventModifier::<DragDrop> {
            event: DragDropEvent::DragOver,
            listener: Rc::clone(&cb),
        });
    }

    if track_drag_state || ondragleave.is_some() {
        let leave_listener: EventListener = Rc::new(move |cx| {
            if track_drag_state {
                is_drag_active.set_if_changed(false);
            }
            if let Some(cb) = ondragleave.as_ref() {
                cb(cx);
            }
        });
        node = node.when(active, move || TypedEventModifier::<DragDrop> {
            event: DragDropEvent::DragLeave,
            listener: Rc::clone(&leave_listener),
        });
    }

    if track_drag_state || on_drop.is_some() || on_reject.is_some() || ondrop.is_some() {
        let drop_listener: EventListener = Rc::new(move |cx| {
            if track_drag_state {
                is_drag_active.set_if_changed(false);
            }
            if (on_drop.is_some() || on_reject.is_some())
                && let Some(payload) = cx.decode_drag_payload()
            {
                let files: Vec<DropzoneFile> =
                    payload.files().iter().map(DropzoneFile::from).collect();
                if !files.is_empty() {
                    let cfg = untrack(|| config_copy.get());
                    let (accepted, rejected) = validate_dropzone_files(files, &cfg);
                    if !accepted.is_empty()
                        && let Some(cb) = on_drop
                    {
                        let _ = cb.try_call(accepted);
                    }
                    if !rejected.is_empty()
                        && let Some(cb) = on_reject
                    {
                        let _ = cb.try_call(rejected);
                    }
                }
            }
            if let Some(cb) = ondrop.as_ref() {
                cb(cx);
            }
        });
        node = node.when(active, move || TypedEventModifier::<DragDrop> {
            event: DragDropEvent::Drop,
            listener: Rc::clone(&drop_listener),
        });
    }

    node.child(children)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use nativeview_abi::{
        ColorRgba, DragDropEvent, DragEventInput, DragEventMeta, DragFileEntry, DragFileHandle,
        DragPayload, DragSourceKind, EventBatchBuf, EventFlags, FrameId, SurfaceId, TimestampUs,
    };
    use nativeview_backend_headless::HeadlessBackend;
    use nativeview_style::PendingStylePatch;
    use nativeview_tables::interaction::{InteractionState, style_rules_of};
    use nativeview_tables::tables::DragDrop;
    use nativeview_tables::{StylePatchExt, TestIdExt};
    use nativeview_view::{ReactiveSurface, Text};

    use super::*;

    #[test]
    fn accept_rules_ignore_case_and_parameters() {
        let file = |name: &str, mime_type: &str| DropzoneFile {
            name: name.into(),
            mime_type: mime_type.into(),
            size_bytes: 1,
        };
        let matches = |rule: &str, name: &str, mime_type: &str| {
            matches_accept(&file(name, mime_type), &[rule.to_owned()])
        };
        assert!(matches(".PDF", "Größe.pdf", ""));
        assert!(matches(" .jpeg ", "A.JPEG", ""));
        assert!(!matches(".pdf", "pdf", ""));
        assert!(!matches(".pdf", "ß", ""));
        assert!(matches("Image/*", "a", "IMAGE/png"));
        assert!(!matches("image/*", "a", "imagery/png"));
        assert!(!matches("image/*", "a", "image"));
        assert!(matches("text/plain; q=1", "a", "Text/Plain; charset=utf-8"));
        assert!(matches("*/*", "a", ""));
        assert!(!matches("", "a", ""));
        assert!(!matches(" ; q=1", "a", ""));
        assert!(matches_accept(&file("a", ""), &[]));
    }

    #[test]
    fn dropzone_validates_mime_ext_size_and_count() {
        let cfg = DropzoneConfig {
            accept: vec!["image/*".into(), ".pdf".into()],
            max_size_bytes: Some(1_000),
            max_files: Some(2),
        };
        let (ok, bad) = validate_dropzone_files(
            vec![
                DropzoneFile {
                    name: "a.png".into(),
                    mime_type: "image/png".into(),
                    size_bytes: 500,
                },
                DropzoneFile {
                    name: "b.txt".into(),
                    mime_type: "text/plain".into(),
                    size_bytes: 10,
                },
                DropzoneFile {
                    name: "big.pdf".into(),
                    mime_type: "application/pdf".into(),
                    size_bytes: 5_000,
                },
                DropzoneFile {
                    name: "ok.pdf".into(),
                    mime_type: "application/pdf".into(),
                    size_bytes: 200,
                },
                DropzoneFile {
                    name: "extra.jpg".into(),
                    mime_type: "image/jpeg".into(),
                    size_bytes: 200,
                },
            ],
            &cfg,
        );
        assert_eq!(ok.len(), 2);
        assert_eq!(bad.len(), 3);
        assert_eq!(bad[0].1, DropzoneRejectReason::InvalidType);
        assert_eq!(bad[1].1, DropzoneRejectReason::TooLarge);
        assert_eq!(bad[2].1, DropzoneRejectReason::TooManyFiles);

        // `*/*` matches all MIME types and MIME parameters (`; charset=utf-8`) are stripped.
        let any_cfg = DropzoneConfig {
            accept: vec!["*/*".into()],
            ..DropzoneConfig::default()
        };
        let (ok_any, bad_any) = validate_dropzone_files(
            vec![DropzoneFile {
                name: "data.bin".into(),
                mime_type: "application/octet-stream".into(),
                size_bytes: 16,
            }],
            &any_cfg,
        );
        assert_eq!(ok_any.len(), 1);
        assert!(bad_any.is_empty());

        let param_cfg = DropzoneConfig {
            accept: vec!["text/plain".into()],
            ..DropzoneConfig::default()
        };
        let (ok_p, bad_p) = validate_dropzone_files(
            vec![DropzoneFile {
                name: "note.txt".into(),
                mime_type: "text/plain; charset=utf-8".into(),
                size_bytes: 12,
            }],
            &param_cfg,
        );
        assert_eq!(ok_p.len(), 1);
        assert!(bad_p.is_empty());
    }

    #[test]
    fn dropzone_headless_drag_enter_leave_drop_reject_and_state_rule() {
        let accepted_log: Rc<RefCell<Vec<DropzoneFile>>> = Rc::new(RefCell::new(Vec::new()));
        let rejected_log: Rc<RefCell<Vec<(DropzoneFile, DropzoneRejectReason)>>> =
            Rc::new(RefCell::new(Vec::new()));
        let acc_cb = Rc::clone(&accepted_log);
        let rej_cb = Rc::clone(&rejected_log);

        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let acc = Rc::clone(&acc_cb);
            let rej = Rc::clone(&rej_cb);
            let cfg = DropzoneConfig {
                accept: vec!["image/*".into()],
                max_size_bytes: Some(1_000),
                max_files: Some(1),
            };
            Root::builder()
                .test_id("dz")
                .config(cfg)
                .drag_over_style(PendingStylePatch::new().bg(ColorRgba::rgb(0xEE, 0xF2, 0xFF)))
                .on_drop(move |files| acc.borrow_mut().extend(files))
                .on_reject(move |bad| rej.borrow_mut().extend(bad))
                .children(AnyView::new(Text(move || {
                    let active = use_dropzone().is_some_and(|dz| dz.is_drag_active());
                    if active { "active" } else { "idle" }
                })))
                .build()
        });

        let mut headless = HeadlessBackend::new();
        surface.commit_to(FrameId(1), &mut headless).unwrap();

        let dz_node = surface.store().get_by_test_id("dz").unwrap();
        let drag_row = surface.store().try_row::<DragDrop>(dz_node).unwrap();
        assert_eq!(drag_row.accept(), DragAcceptMask::FILES);
        assert!(drag_row.listeners().contains(DragDropEvent::DragEnter));
        assert!(drag_row.listeners().contains(DragDropEvent::DragLeave));
        assert!(drag_row.listeners().contains(DragDropEvent::Drop));

        // Verify `:drag-over` zero-recomposition state rule was attached.
        let rules = style_rules_of(surface.store(), dz_node).expect("drag-over state rules");
        assert!(rules
            .referenced_self_states()
            .contains(InteractionState::DRAG_OVER));

        let read_label = |s: &ReactiveSurface| -> String {
            let child = s.store().children(dz_node)[0];
            s.store()
                .try_row::<nativeview_tables::tables::TextContent>(child)
                .map(|t| t.text().to_owned())
                .unwrap_or_default()
        };
        assert_eq!(read_label(&surface), "idle");

        let input = DragEventInput {
            surface: SurfaceId::ROOT,
            node: dz_node,
            timestamp: TimestampUs(10),
            x: 12.0,
            y: 12.0,
            flags: EventFlags::EMPTY,
            meta: DragEventMeta {
                source_kind: DragSourceKind::ExternalOs,
                ..DragEventMeta::default()
            },
        };

        // DragEnter flips `use_dropzone().is_drag_active()` to true.
        let mut batch = EventBatchBuf::new();
        batch.push_drag_enter(input, &[]);
        surface.dispatch_events(batch.as_validated());
        surface.commit_to(FrameId(2), &mut headless).unwrap();
        assert_eq!(read_label(&surface), "active");

        // DragLeave resets `is_drag_active` to false.
        batch.clear();
        batch.push_drag_leave(input);
        surface.dispatch_events(batch.as_validated());
        surface.commit_to(FrameId(3), &mut headless).unwrap();
        assert_eq!(read_label(&surface), "idle");

        // DragEnter followed by Drop with valid + invalid files validates and clears active state.
        batch.clear();
        batch.push_drag_enter(input, &[]);
        let payload = DragPayload {
            files: vec![
                DragFileEntry {
                    handle_id: DragFileHandle(1),
                    name: "photo.png".into(),
                    path: None,
                    mime: "image/png".into(),
                    size_bytes: 512,
                },
                DragFileEntry {
                    handle_id: DragFileHandle(2),
                    name: "notes.txt".into(),
                    path: None,
                    mime: "text/plain".into(),
                    size_bytes: 64,
                },
                DragFileEntry {
                    handle_id: DragFileHandle(3),
                    name: "huge.jpg".into(),
                    path: None,
                    mime: "image/jpeg".into(),
                    size_bytes: 2_000,
                },
            ],
            ..DragPayload::default()
        };
        let bytes = payload.encode_to_vec_bounded().unwrap();
        batch.push_drop(input, &bytes);
        surface.dispatch_events(batch.as_validated());
        surface.commit_to(FrameId(4), &mut headless).unwrap();

        assert_eq!(read_label(&surface), "idle");
        assert_eq!(accepted_log.borrow().len(), 1);
        assert_eq!(accepted_log.borrow()[0].name, "photo.png");
        assert_eq!(rejected_log.borrow().len(), 2);
        assert_eq!(rejected_log.borrow()[0].1, DropzoneRejectReason::InvalidType);
        assert_eq!(rejected_log.borrow()[1].1, DropzoneRejectReason::TooLarge);
    }

    #[test]
    fn dropzone_disabling_mid_drag_resets_is_drag_active() {
        use std::cell::Cell;
        use nativeview_reactive::Signal;

        let dis_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
        let dis_cap = Rc::clone(&dis_slot);

        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let dis = Signal::new(false);
            dis_cap.set(Some(dis));
            Root::builder()
                .test_id("dz-dis")
                .disabled(dis)
                .children(AnyView::new(Text(move || {
                    if use_dropzone().is_some_and(|dz| dz.is_drag_active()) {
                        "active"
                    } else {
                        "idle"
                    }
                })))
                .build()
        });

        let mut headless = HeadlessBackend::new();
        surface.commit_to(FrameId(1), &mut headless).unwrap();

        let dz_node = surface.store().get_by_test_id("dz-dis").unwrap();
        let dis = dis_slot.get().unwrap();
        let read_label = |s: &ReactiveSurface| -> String {
            let child = s.store().children(dz_node)[0];
            s.store()
                .try_row::<nativeview_tables::tables::TextContent>(child)
                .map(|t| t.text().to_owned())
                .unwrap_or_default()
        };

        let input = DragEventInput {
            surface: SurfaceId::ROOT,
            node: dz_node,
            timestamp: TimestampUs(1),
            x: 4.0,
            y: 4.0,
            flags: EventFlags::EMPTY,
            meta: DragEventMeta::default(),
        };
        let mut batch = EventBatchBuf::new();
        batch.push_drag_enter(input, &[]);
        surface.dispatch_events(batch.as_validated());
        surface.commit_to(FrameId(2), &mut headless).unwrap();
        assert_eq!(read_label(&surface), "active");

        // Disabling mid-drag immediately resets is_drag_active to false.
        surface.run_in_runtime(|| dis.set(true));
        surface.commit_to(FrameId(3), &mut headless).unwrap();
        assert_eq!(read_label(&surface), "idle");
    }
}
