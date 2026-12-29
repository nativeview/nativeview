//! `module-drag-out`: build and validate cross-app `DragOutRequest` payloads, infer MIME types,
//! inspect host drag capabilities via `DirectDragOutClient`, and block unsafe paths/URIs.

use nativeview_docs::{DemoPanel, demo_choice};

use crate::playgrounds::source::region;

// region: demo
use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_app::try_use_direct_host;
use nativeview_drag_out::{
    DirectDragOutClient, DragOutItem, DragOutRequest, DragPreview, infer_mime_from_path,
    normalize_drag_out_request,
};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaLive, FlexWrap, TextOverflow, WhiteSpace};
use nativeview_ui::{Button, ButtonSize, ButtonVariant, use_theme};
use nativeview_view::{AriaProps, View, component, view};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ExportPayload {
    InvoicePdf,
    ShareLink,
    UnsafeTraversal,
}

fn validate_drag_request(kind: ExportPayload) -> Result<DragOutRequest, nativeview_abi::NvModStatus> {
    let mut req = build_drag_request(kind);
    normalize_drag_out_request(&mut req)?;
    Ok(req)
}
fn build_drag_request(kind: ExportPayload) -> DragOutRequest {
    match kind {
        ExportPayload::InvoicePdf => DragOutRequest::new(
            vec![
                DragOutItem::file("/tmp/harbor-invoice-1042.pdf"),
                DragOutItem::text("Harbor Invoice #1042 — €30.00"),
            ],
            24.0,
            24.0,
        )
        .with_preview(DragPreview::badge("harbor-invoice-1042.pdf", 2)),
        ExportPayload::ShareLink => DragOutRequest::new(
            vec![DragOutItem::uri("https://nativeview.org/docs/modules/drag-out")],
            24.0,
            24.0,
        )
        .with_preview(DragPreview::badge("nativeview.org", 1)),
        ExportPayload::UnsafeTraversal => DragOutRequest::new(
            vec![DragOutItem::file("../etc/passwd")],
            24.0,
            24.0,
        ),
    }
}

#[component]
pub fn DragExportInspector(payload: LocalSignal<ExportPayload>) -> impl View {
    let host_note = LocalSignal::new(
        "Probe host capabilities to inspect supported drag-out features.".to_owned(),
    );

    let probe_host = move |()| {
        let Some(host) = try_use_direct_host() else {
            host_note.set("Drag-out host is unavailable here.".to_owned());
            return;
        };
        let Some(client) = host.client::<DirectDragOutClient>() else {
            host_note.set("Drag-out host is unavailable here.".to_owned());
            return;
        };
        match client.capabilities() {
            Ok(caps) => {
                let mut features = Vec::new();
                if caps.supports_drag_out {
                    features.push("drag-out");
                }
                if caps.supports_files {
                    features.push("files");
                }
                if caps.supports_custom_preview {
                    features.push("custom preview");
                }
                if caps.supports_multi_item {
                    features.push("multi-item");
                }
                let summary = if features.is_empty() {
                    "Host reports drag-out unsupported".to_owned()
                } else {
                    format!("Host supports: {}", features.join(", "))
                };
                host_note.set(summary);
            }
            Err(_) => host_note.set("Could not read host capabilities.".to_owned()),
        }
    };

    view! {
        Node(style: TypedStyle::col().width_px(330.0).max_width_pct(100.0).gap(12.0)) {
            Node(
                test_id: "drag-out-card",
                style: move || {
                    let t = use_theme();
                    let ok = validate_drag_request(payload.get()).is_ok();
                    TypedStyle::col()
                        .gap(6.0)
                        .padding(14.0)
                        .radius(12.0)
                        .background(if ok { t.surface.subtle } else { t.status.danger.subtle })
                        .border(1.0, if ok { t.border.default } else { t.status.danger.border })
                },
            ) {
                Node(style: TypedStyle::row().align_items(FlexAlign::Center).justify_content(FlexJustify::SpaceBetween).gap(8.0)) {
                    Text(
                        move || match payload.get() {
                            ExportPayload::InvoicePdf => "harbor-invoice-1042.pdf (+ text)",
                            ExportPayload::ShareLink => "https://nativeview.org/docs/modules/drag-out",
                            ExportPayload::UnsafeTraversal => "../etc/passwd",
                        },
                        test_id: "drag-out-item",
                        style: move || {
                            TypedStyle::new()
                                .min_width_px(0.0)
                                .flex_shrink(1.0)
                                .overflow_clip()
                                .max_lines(1)
                                .text_overflow(TextOverflow::Ellipsis)
                                .font_size(13.0)
                                .font_weight(600)
                                .color(use_theme().text.primary)
                        },
                    )
                    Text(
                        move || match payload.get() {
                            ExportPayload::InvoicePdf => infer_mime_from_path("harbor-invoice-1042.pdf"),
                            ExportPayload::ShareLink => "text/uri-list",
                            ExportPayload::UnsafeTraversal => "rejected",
                        },
                        test_id: "drag-out-mime",
                        style: move || {
                            let t = use_theme();
                            let ok = validate_drag_request(payload.get()).is_ok();
                            TypedStyle::new()
                                .flex_shrink(0.0)
                                .white_space(WhiteSpace::NoWrap)
                                .font_size(11.5)
                                .color(if ok { t.status.accent.text } else { t.status.danger.text })
                        },
                    )
                }
                Text(
                    move || match validate_drag_request(payload.get()) {
                        Ok(clean) => format!(
                            "Validated · {} item{} · preview badge ready",
                            clean.items.len(),
                            if clean.items.len() == 1 { "" } else { "s" }
                        ),
                        Err(_) => "Blocked before OS drag: invalid path traversal.".to_owned(),
                    },
                    test_id: "drag-out-validation",
                    aria: AriaProps::new().live(AriaLive::Polite),
                    style: move || {
                        let t = use_theme();
                        let ok = validate_drag_request(payload.get()).is_ok();
                        TypedStyle::new()
                            .font_size(12.5)
                            .color(if ok { t.text.secondary } else { t.status.danger.text })
                    },
                )
            }
            Node(style: TypedStyle::row().align_items(FlexAlign::Center).justify_content(FlexJustify::SpaceBetween).flex_wrap(FlexWrap::Wrap).gap(8.0)) {
                Button(
                    label: "Probe host",
                    test_id: "drag-out-probe",
                    size: ButtonSize::Sm,
                    variant: ButtonVariant::Secondary,
                    on_press: probe_host,
                )
                Text(
                    move || host_note.get(),
                    test_id: "drag-out-host",
                    aria: AriaProps::new().live(AriaLive::Polite),
                    style: move || TypedStyle::new().font_size(12.0).color(use_theme().text.secondary),
                )
            }
        }
    }
}
// endregion: demo

const PAYLOADS: [(ExportPayload, &str, &str); 3] = [
    (ExportPayload::InvoicePdf, "pdf", "PDF + text"),
    (ExportPayload::ShareLink, "uri", "HTTPS link"),
    (ExportPayload::UnsafeTraversal, "unsafe", "../etc/passwd"),
];

pub(super) fn source() -> &'static str {
    region(include_str!("drag_out.rs"), "demo")
}

#[component]
pub fn ModuleDragOutDemo() -> impl View {
    let payload = LocalSignal::new(ExportPayload::InvoicePdf);
    DemoPanel::new("pg-mod-drag-out-root")
        .control(demo_choice(
            "pg-mod-drag-out-payload",
            "Payload",
            &PAYLOADS,
            move || payload.get(),
            move |p| payload.set(p),
        ))
        .demo(DragExportInspector::new(payload))
        .build()
}
