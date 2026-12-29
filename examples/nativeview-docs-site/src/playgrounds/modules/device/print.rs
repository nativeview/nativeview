//! `module-print`: configure `PrintOptions` (`PaperSize`, `Orientation`, margins), preview the
//! generated `@page` CSS rule and page dimensions, and invoke `DirectPrintClient::print_html`.

use nativeview_docs::{DemoPanel, demo_choice};

use crate::playgrounds::source::region;

// region: demo
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use nativeview_abi::{FlexAlign, FlexJustify, NvModStatus};
use nativeview_app::try_use_direct_host;
use nativeview_print::{
    DirectPrintClient, Orientation, PageMargins, PaperSize, PrintAsyncBackend, PrintOptions,
    PrintOutcome, PrintResult, format_css_page_rule, resolve_paper_dimensions_pt,
};
use nativeview_reactive::{
    LocalSignal, SharedSignal, create_effect, on_cleanup, use_shared_signal,
};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaLive, AriaTriState, FlexWrap, WhiteSpace};
use nativeview_ui::{Button, ButtonSize, ButtonVariant, use_theme};
use nativeview_view::{AriaProps, View, component, view};

const RECEIPT_HTML: &str = r#"<!doctype html>
<html><head></head><body>
  <h1>Harbor Roasters — Receipt #1042</h1>
  <p>Ethiopia Worka 250g — €16.00</p>
  <p>Colombia Huila 250g — €14.00</p>
  <hr><p><strong>Total: €30.00</strong></p>
</body></html>"#;

fn make_options(paper: PaperSize, orientation: Orientation, backgrounds: bool) -> PrintOptions {
    PrintOptions::new("Harbor Receipt #1042")
        .paper_size(paper)
        .orientation(orientation)
        .margins(PageMargins::uniform(36.0))
        .print_backgrounds(backgrounds)
}

fn describe_print_error(status: NvModStatus) -> &'static str {
    match status {
        NvModStatus::Unsupported => "printing is unsupported on this host",
        NvModStatus::Cancelled => "cancelled",
        NvModStatus::InvalidArg => "a print job is already active",
        _ => "print host error",
    }
}

fn css_rule_lines(opts: &PrintOptions) -> (String, String) {
    let raw = format_css_page_rule(opts).unwrap_or_default();
    let mut lines = raw.lines();
    let page_line = lines.next().unwrap_or_default().to_owned();
    let color_line = lines.next().unwrap_or_default().to_owned();
    (page_line, color_line)
}

#[component]
pub fn ReceiptPrintSheet(paper: LocalSignal<PaperSize>) -> impl View {
    let orientation = LocalSignal::new(Orientation::Portrait);
    let backgrounds = LocalSignal::new(true);
    let busy = LocalSignal::new(false);
    let active_gen = Arc::new(AtomicU32::new(0));
    let pending_req = LocalSignal::new(None::<u64>);
    let status = LocalSignal::new("Ready to send HTML to the system print dialog.".to_owned());
    let reply = SharedSignal::new(None::<(u32, Result<PrintResult, NvModStatus>)>);
    let replied = use_shared_signal(&reply);

    let gen_effect = Arc::clone(&active_gen);
    create_effect(move || {
        let Some((reply_gen, res)) = replied.get() else {
            return;
        };
        if reply_gen != gen_effect.load(Ordering::Acquire) {
            return;
        }
        pending_req.set(None);
        busy.set(false);
        match res {
            Ok(done) => status.set(match done.outcome {
                PrintOutcome::Completed => "Print dialog finished.".to_owned(),
                PrintOutcome::Cancelled => "Print cancelled.".to_owned(),
                PrintOutcome::Queued => "Print job queued.".to_owned(),
            }),
            Err(err) => status.set(format!("Print failed: {}.", describe_print_error(err))),
        }
    });

    let gen_cleanup = Arc::clone(&active_gen);
    on_cleanup(move || {
        gen_cleanup.fetch_add(1, Ordering::AcqRel);
        if (busy.peek() || pending_req.peek().is_some())
            && let Some(host) = try_use_direct_host()
            && let Some(client) = host.client::<DirectPrintClient>()
        {
            if let Some(req_id) = pending_req.peek() {
                PrintAsyncBackend::cancel(&*client, req_id);
                pending_req.set(None);
            }
            let _ = client.cancel_active();
        }
    });

    let reply_send = reply.clone();
    let gen_send = Arc::clone(&active_gen);
    let print_receipt = move |()| {
        if busy.peek() {
            return;
        }
        let opts = make_options(paper.peek(), orientation.peek(), backgrounds.peek());
        let Some(host) = try_use_direct_host() else {
            status.set("Print host is unavailable here.".to_owned());
            return;
        };
        let Some(client) = host.client::<DirectPrintClient>() else {
            status.set("Print host is unavailable here.".to_owned());
            return;
        };
        let next_gen = gen_send.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        busy.set(true);
        status.set("Opening print dialog…".to_owned());
        let sink = reply_send.clone();
        let gen_cb = Arc::clone(&gen_send);
        let req_id = client.print_html(
            RECEIPT_HTML,
            opts,
            Box::new(move |res: Result<PrintResult, NvModStatus>| {
                if gen_cb.load(Ordering::Acquire) != next_gen {
                    return;
                }
                sink.update_if(|slot| {
                    if slot.as_ref().is_none_or(|prev| prev.0 <= next_gen) {
                        *slot = Some((next_gen, res));
                        true
                    } else {
                        false
                    }
                });
            }),
        );
        if gen_send.load(Ordering::Acquire) == next_gen && busy.peek() {
            pending_req.set(req_id);
        }
    };

    let gen_cancel = Arc::clone(&active_gen);
    let cancel_print = move |()| {
        if !busy.peek() {
            return;
        }
        gen_cancel.fetch_add(1, Ordering::AcqRel);
        if let Some(host) = try_use_direct_host()
            && let Some(client) = host.client::<DirectPrintClient>()
        {
            if let Some(req_id) = pending_req.peek() {
                PrintAsyncBackend::cancel(&*client, req_id);
            }
            let _ = client.cancel_active();
        }
        pending_req.set(None);
        busy.set(false);
        status.set("Print cancelled.".to_owned());
    };

    view! {
        Node(style: TypedStyle::col().width_px(330.0).max_width_pct(100.0).gap(12.0)) {
            Node(
                test_id: "print-preview",
                style: move || {
                    let t = use_theme();
                    let opts = make_options(paper.get(), orientation.get(), backgrounds.get());
                    let (w_pt, h_pt) = resolve_paper_dimensions_pt(
                        opts.paper_size,
                        opts.custom_width_pt,
                        opts.custom_height_pt,
                        opts.orientation,
                    )
                    .unwrap_or((595.28, 841.89));
                    let landscape = w_pt > h_pt;
                    TypedStyle::col()
                        .gap(6.0)
                        .padding(14.0)
                        .radius(12.0)
                        .background(t.surface.subtle)
                        .border(1.0, t.border.default)
                        .min_height_px(if landscape { 104.0 } else { 124.0 })
                },
            ) {
                Node(
                    test_id: "print-header-swatch",
                    style: move || {
                        let t = use_theme();
                        let base = TypedStyle::row()
                            .align_items(FlexAlign::Center)
                            .justify_content(FlexJustify::SpaceBetween)
                            .gap(8.0)
                            .padding_xy(8.0, 5.0)
                            .radius(8.0);
                        if backgrounds.get() {
                            base.background(t.status.accent.subtle)
                                .border(1.0, t.status.accent.border)
                        } else {
                            base.border(1.0, t.border.default)
                        }
                    },
                ) {
                    Text(
                        "Harbor Roasters · #1042",
                        style: move || {
                            TypedStyle::new()
                                .min_width_px(0.0)
                                .flex_shrink(1.0)
                                .font_size(13.5)
                                .font_weight(600)
                                .color(use_theme().text.primary)
                        },
                    )
                    Text(
                        move || {
                            let opts = make_options(paper.get(), orientation.get(), backgrounds.get());
                            let (w, h) = resolve_paper_dimensions_pt(
                                opts.paper_size,
                                opts.custom_width_pt,
                                opts.custom_height_pt,
                                opts.orientation,
                            )
                            .unwrap_or((595.28, 841.89));
                            format!("{:.0} × {:.0} pt", w, h)
                        },
                        test_id: "print-dims",
                        style: move || {
                            TypedStyle::new()
                                .flex_shrink(0.0)
                                .white_space(WhiteSpace::NoWrap)
                                .font_size(12.0)
                                .tabular_nums()
                                .color(use_theme().text.secondary)
                        },
                    )
                }
                Text(
                    move || {
                        let opts = make_options(paper.get(), orientation.get(), backgrounds.get());
                        css_rule_lines(&opts).0
                    },
                    test_id: "print-css-rule",
                    style: move || TypedStyle::new().font_size(11.5).color(use_theme().status.accent.text),
                )
                Text(
                    move || {
                        let opts = make_options(paper.get(), orientation.get(), backgrounds.get());
                        css_rule_lines(&opts).1
                    },
                    test_id: "print-color-rule",
                    style: move || TypedStyle::new().font_size(11.0).color(use_theme().text.secondary),
                )
            }
            Node(style: TypedStyle::row().align_items(FlexAlign::Center).flex_wrap(FlexWrap::Wrap).gap(8.0)) {
                Button(
                    label: move || if busy.get() { "Printing…" } else { "Print receipt" },
                    test_id: "print-run",
                    size: ButtonSize::Sm,
                    disabled: move || busy.get(),
                    on_press: print_receipt,
                )
                Button(
                    label: "Cancel",
                    test_id: "print-cancel",
                    size: ButtonSize::Sm,
                    variant: ButtonVariant::Secondary,
                    disabled: move || !busy.get(),
                    on_press: cancel_print,
                )
                Button(
                    label: "Landscape",
                    test_id: "print-orientation",
                    aria_pressed: move || Some(AriaTriState::from(orientation.get() == Orientation::Landscape)),
                    size: ButtonSize::Sm,
                    variant: move || if orientation.get() == Orientation::Landscape { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                    on_press: move |()| {
                        let next = match orientation.peek() {
                            Orientation::Portrait => Orientation::Landscape,
                            Orientation::Landscape => Orientation::Portrait,
                        };
                        orientation.set(next);
                    },
                )
                Button(
                    label: "Print backgrounds",
                    test_id: "print-bg",
                    aria_pressed: move || Some(AriaTriState::from(backgrounds.get())),
                    size: ButtonSize::Sm,
                    variant: move || if backgrounds.get() { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                    on_press: move |()| backgrounds.set(!backgrounds.peek()),
                )
            }
            Text(
                move || status.get(),
                test_id: "print-status",
                aria: AriaProps::new().live(AriaLive::Polite),
                style: move || TypedStyle::new().font_size(12.5).color(use_theme().text.secondary),
            )
        }
    }
}
// endregion: demo

const PAPERS: [(PaperSize, &str, &str); 3] = [
    (PaperSize::A4, "a4", "A4"),
    (PaperSize::Letter, "letter", "Letter"),
    (PaperSize::A5, "a5", "A5"),
];

pub(super) fn source() -> &'static str {
    region(include_str!("print.rs"), "demo")
}

#[component]
pub fn ModulePrintDemo() -> impl View {
    let paper = LocalSignal::new(PaperSize::A4);
    DemoPanel::new("pg-mod-print-root")
        .control(demo_choice(
            "pg-mod-print-paper",
            "Paper",
            &PAPERS,
            move || paper.get(),
            move |p| paper.set(p),
        ))
        .demo(ReceiptPrintSheet::new(paper))
        .build()
}
