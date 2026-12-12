//! Unstyled Dropzone primitive (`dropzone::{Root, DropzoneFile, DropzoneRejectReason,
//! DropzoneConfig, validate_dropzone_files}`).

use nativeview_reactive::{provide_context, try_use_context, untrack, CopyProp, LocalSignal};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::AriaRole;
use nativeview_view::{
    component, AnyView, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, View,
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

fn matches_accept(file: &DropzoneFile, accept: &[String]) -> bool {
    if accept.is_empty() {
        return true;
    }
    let name_lower = file.name.to_ascii_lowercase();
    let mime_lower = file.mime_type.to_ascii_lowercase();
    accept.iter().any(|rule| {
        let r = rule.trim().to_ascii_lowercase();
        if r.starts_with('.') {
            name_lower.ends_with(&r)
        } else if let Some(prefix) = r.strip_suffix("/*") {
            mime_lower.starts_with(&format!("{prefix}/"))
        } else {
            mime_lower == r
        }
    })
}

/// Reactive drag-over state inside a [`Root`] dropzone.
#[derive(Clone)]
pub struct DropzoneContext {
    /// Whether a drag payload is currently hovering over the dropzone.
    pub is_drag_active: LocalSignal<bool>,
    /// Whether the dropzone is disabled.
    pub disabled: CopyProp<bool>,
}

/// Returns the enclosing [`DropzoneContext`], if mounted.
#[inline]
pub fn use_dropzone_state() -> Option<DropzoneContext> {
    try_use_context::<DropzoneContext>()
}

/// Unstyled file dropzone container (`data-slot="dropzone-root"`).
#[component]
pub fn Root(
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let nv_copy = nv_style.into_copy();
    provide_context(DropzoneContext {
        is_drag_active: LocalSignal::new(false),
        disabled: disabled.into_copy(),
    });
    let mut node = Node::new()
        .test_id(test_id)
        .data_slot("dropzone-root")
        .aria(AriaProps::new().role(AriaRole::Region).label(accessibility_label))
        .class(class)
        .with(with);
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropzone_validates_mime_ext_size_and_count() {
        let cfg = DropzoneConfig {
            accept: vec!["image/*".into(), ".pdf".into()],
            max_size_bytes: Some(1_000),
            max_files: Some(2),
        };
        let (ok, bad) = validate_dropzone_files(
            vec![
                DropzoneFile { name: "a.png".into(), mime_type: "image/png".into(), size_bytes: 500 },
                DropzoneFile { name: "b.txt".into(), mime_type: "text/plain".into(), size_bytes: 10 },
                DropzoneFile { name: "big.pdf".into(), mime_type: "application/pdf".into(), size_bytes: 5_000 },
                DropzoneFile { name: "ok.pdf".into(), mime_type: "application/pdf".into(), size_bytes: 200 },
                DropzoneFile { name: "extra.jpg".into(), mime_type: "image/jpeg".into(), size_bytes: 200 },
            ],
            &cfg,
        );
        assert_eq!(ok.len(), 2);
        assert_eq!(bad.len(), 3);
        assert_eq!(bad[0].1, DropzoneRejectReason::InvalidType);
        assert_eq!(bad[1].1, DropzoneRejectReason::TooLarge);
        assert_eq!(bad[2].1, DropzoneRejectReason::TooManyFiles);
    }
}
