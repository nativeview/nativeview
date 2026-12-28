//! Shared MIME inference and payload conversions bridging `nativeview-drag-out` with
//! `nativeview_abi::DragPayload` / `NV_DROP_EFFECT_*` / `DragOutcomeFlags`.

use nativeview_abi::{
    DragOutcomeFlags, DragPayload, NvModStatus, NV_DROP_EFFECT_COPY, NV_DROP_EFFECT_LINK,
    NV_DROP_EFFECT_MOVE, NV_DROP_EFFECT_NONE,
};

use crate::contract::{validate_drag_out_request, ALLOW_ALL};
use crate::spec::{DragItemKind, DragOperation, DragOutItem, DragOutRequest, DragPreview, DragPreviewKind};

/// Infers a canonical MIME type from a file path or filename extension.
#[must_use]
pub fn infer_mime_from_path(path: &str) -> &'static str {
    let ext = path
        .rsplit(['/', '\\'])
        .next()
        .and_then(|name| name.rsplit_once('.'))
        .map(|(_, e)| e)
        .unwrap_or("");
    if ext.eq_ignore_ascii_case("png") {
        "image/png"
    } else if ext.eq_ignore_ascii_case("jpg") || ext.eq_ignore_ascii_case("jpeg") {
        "image/jpeg"
    } else if ext.eq_ignore_ascii_case("webp") {
        "image/webp"
    } else if ext.eq_ignore_ascii_case("gif") {
        "image/gif"
    } else if ext.eq_ignore_ascii_case("svg") {
        "image/svg+xml"
    } else if ext.eq_ignore_ascii_case("pdf") {
        "application/pdf"
    } else if ext.eq_ignore_ascii_case("json") {
        "application/json"
    } else if ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("markdown") {
        "text/markdown"
    } else if ext.eq_ignore_ascii_case("html") || ext.eq_ignore_ascii_case("htm") {
        "text/html"
    } else if ext.eq_ignore_ascii_case("txt") {
        "text/plain"
    } else if ext.eq_ignore_ascii_case("csv") {
        "text/csv"
    } else if ext.eq_ignore_ascii_case("zip") {
        "application/zip"
    } else {
        "application/octet-stream"
    }
}

impl DragOperation {
    /// Converts an ABI `NV_DROP_EFFECT_*` discriminant into [`DragOperation`].
    #[must_use]
    #[inline]
    pub const fn from_abi_drop_effect(effect: u8) -> Self {
        match Self::try_from_u8(effect) {
            Some(op) => op,
            None => Self::None,
        }
    }

    /// Converts this operation back into the canonical ABI `NV_DROP_EFFECT_*` value.
    #[must_use]
    #[inline]
    pub const fn as_abi_drop_effect(self) -> u8 {
        match self {
            Self::None => NV_DROP_EFFECT_NONE,
            Self::Copy => NV_DROP_EFFECT_COPY,
            Self::Move => NV_DROP_EFFECT_MOVE,
            Self::Link => NV_DROP_EFFECT_LINK,
        }
    }

    /// Packs terminal outcome flags matching `nativeview_abi::DragOutcomeFlags`.
    #[must_use]
    #[inline]
    pub const fn to_outcome_flags(self, cancelled: bool) -> DragOutcomeFlags {
        if cancelled {
            DragOutcomeFlags::CANCELLED
        } else if !matches!(self, Self::None) {
            DragOutcomeFlags::DROPPED
        } else {
            DragOutcomeFlags::EMPTY
        }
    }
}

impl DragOutItem {
    /// Plain text item (`text/plain`).
    #[must_use]
    pub fn text(content: impl Into<String>) -> Self {
        Self {
            kind: DragItemKind::Text,
            mime_type: "text/plain".to_owned(),
            text: Some(content.into()),
            filename: None,
            bytes: Vec::new(),
        }
    }

    /// Rich text item with an explicit MIME type (e.g. `"text/html"`, `"text/markdown"`).
    #[must_use]
    pub fn rich_text(mime_type: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            kind: DragItemKind::Text,
            mime_type: mime_type.into(),
            text: Some(content.into()),
            filename: None,
            bytes: Vec::new(),
        }
    }

    /// URL / URI item (`text/uri-list`).
    #[must_use]
    pub fn uri(url: impl Into<String>) -> Self {
        Self {
            kind: DragItemKind::Uri,
            mime_type: "text/uri-list".to_owned(),
            text: Some(url.into()),
            filename: None,
            bytes: Vec::new(),
        }
    }

    /// Local filesystem file item with inferred MIME type and basename.
    #[must_use]
    pub fn file(path: impl Into<String>) -> Self {
        let path_str = path.into();
        let mime = infer_mime_from_path(&path_str).to_owned();
        let filename = path_str
            .rsplit(['/', '\\'])
            .next()
            .filter(|s| !s.is_empty() && *s != "." && *s != "..")
            .map(ToOwned::to_owned);
        Self {
            kind: DragItemKind::File,
            mime_type: mime,
            text: Some(path_str),
            filename,
            bytes: Vec::new(),
        }
    }

    /// In-memory encoded image item (e.g. PNG/JPEG/WebP bytes with suggested filename).
    #[must_use]
    pub fn image(
        mime_type: impl Into<String>,
        filename: Option<String>,
        bytes: Vec<u8>,
    ) -> Self {
        Self {
            kind: DragItemKind::Image,
            mime_type: mime_type.into(),
            text: None,
            filename,
            bytes,
        }
    }

    /// Arbitrary MIME-typed binary item with optional suggested filename.
    #[must_use]
    pub fn bytes(
        mime_type: impl Into<String>,
        filename: Option<String>,
        bytes: Vec<u8>,
    ) -> Self {
        Self {
            kind: DragItemKind::Bytes,
            mime_type: mime_type.into(),
            text: None,
            filename,
            bytes,
        }
    }

    /// Converts a shared core [`DragPayload`] into one or more [`DragOutItem`] values, preserving
    /// files, URIs, text, and custom MIME bytes without duplicating representation logic.
    #[must_use]
    pub fn from_drag_payload(payload: &DragPayload) -> Vec<Self> {
        let mut items = Vec::new();
        for file in &payload.files {
            if let Some(ref path) = file.path
                && !path.is_empty()
            {
                let mut item = Self::file(path.clone());
                if !file.mime.is_empty() {
                    item.mime_type = file.mime.clone();
                }
                if !file.name.is_empty() {
                    item.filename = Some(file.name.clone());
                }
                items.push(item);
            }
        }
        for uri in &payload.uris {
            if !uri.is_empty() {
                items.push(Self::uri(uri.clone()));
            }
        }
        if let Some(ref text) = payload.text
            && !text.is_empty()
        {
            let mime = if payload.mime.is_empty() {
                "text/plain"
            } else {
                payload.mime.as_str()
            };
            items.push(Self::rich_text(mime, text.clone()));
        }
        if !payload.custom.is_empty() {
            let mime = if payload.mime.is_empty() {
                "application/octet-stream"
            } else {
                payload.mime.as_str()
            };
            let kind = if mime
                .get(..6)
                .is_some_and(|p| p.eq_ignore_ascii_case("image/"))
            {
                DragItemKind::Image
            } else {
                DragItemKind::Bytes
            };
            items.push(Self {
                kind,
                mime_type: mime.to_owned(),
                text: None,
                filename: None,
                bytes: payload.custom.clone(),
            });
        }
        items
    }
}

impl DragPreview {
    /// Custom RGBA8888 bitmap preview with explicit hotspot and scale factor.
    #[must_use]
    pub fn rgba(
        width: u32,
        height: u32,
        rgba_bytes: Vec<u8>,
        scale_factor: f32,
        hotspot_x: f32,
        hotspot_y: f32,
    ) -> Self {
        Self {
            kind: DragPreviewKind::RgbaImage,
            label: None,
            mime_type: None,
            bytes: rgba_bytes,
            width,
            height,
            scale_factor,
            hotspot_x,
            hotspot_y,
            badge_count: 0,
        }
    }

    /// Custom encoded image preview (PNG/JPEG/WebP).
    #[must_use]
    pub fn encoded(
        mime_type: impl Into<String>,
        bytes: Vec<u8>,
        width: u32,
        height: u32,
        hotspot_x: f32,
        hotspot_y: f32,
    ) -> Self {
        Self {
            kind: DragPreviewKind::EncodedImage,
            label: None,
            mime_type: Some(mime_type.into()),
            bytes,
            width,
            height,
            scale_factor: 1.0,
            hotspot_x,
            hotspot_y,
            badge_count: 0,
        }
    }

    /// Native rounded pill/badge preview rendered by the host.
    #[must_use]
    pub fn badge(label: impl Into<String>, badge_count: u32) -> Self {
        Self {
            kind: DragPreviewKind::LabelBadge,
            label: Some(label.into()),
            mime_type: None,
            bytes: Vec::new(),
            width: 0,
            height: 0,
            scale_factor: 1.0,
            hotspot_x: 12.0,
            hotspot_y: 12.0,
            badge_count,
        }
    }
}

impl DragOutRequest {
    /// Creates a new drag-out request allowing Copy, Move, and Link.
    #[must_use]
    pub fn new(items: Vec<DragOutItem>, origin_x: f32, origin_y: f32) -> Self {
        Self {
            items,
            allowed_operations: ALLOW_ALL,
            origin_x,
            origin_y,
            preview: None,
        }
    }

    /// Builds a validated [`DragOutRequest`] directly from a core [`DragPayload`].
    pub fn from_drag_payload(
        payload: &DragPayload,
        origin_x: f32,
        origin_y: f32,
    ) -> Result<Self, NvModStatus> {
        let req = Self::new(DragOutItem::from_drag_payload(payload), origin_x, origin_y);
        validate_drag_out_request(&req)?;
        Ok(req)
    }

    /// Restricts permitted OS drop operations (`ALLOW_COPY`, `ALLOW_MOVE`, `ALLOW_LINK`).
    #[must_use]
    #[inline]
    pub const fn with_allowed_operations(mut self, mask: u8) -> Self {
        self.allowed_operations = mask;
        self
    }

    /// Attaches a custom drag preview.
    #[must_use]
    pub fn with_preview(mut self, preview: DragPreview) -> Self {
        self.preview = Some(preview);
        self
    }
}
