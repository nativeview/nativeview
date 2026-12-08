//! Shared `view!` UI exercising all `nativeview-web-html` tables (`HtmlSemantics`, `HtmlForm`,
//! `HtmlFormControl`, `HtmlTableCell`, `HtmlDataAttrs`, `WebHtml` / `RawHtml`, and
//! `StreamBoundary` / `StreamSlot`).

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_reactive::LocalSignal;
use nativeview_store::NodeId;
use nativeview_style::TypedStyle;
use nativeview_view::{Modifier, MountCx, Node, Text, View, component, table_effect, view};
use nativeview_web_html::{
    ButtonType, ClosedBy, DataAttrList, FormMethod, HtmlCellScope, HtmlDataAttrs, HtmlForm,
    HtmlFormControl, HtmlFormEvent, HtmlSemantics, HtmlTableCell, RawHtml, SemanticElement,
    StreamBoundaryView, StreamSlot, StreamSlotRole,
};

/// Trusted static HTML fragment A (rendered verbatim via `RawHtml`).
pub const FRAGMENT_OVERVIEW: &str =
    "<p><strong>Trusted Fragment A:</strong> rendered via <code>WebHtml</code> inside <code>&lt;article&gt;</code>.</p>";

/// Trusted static HTML fragment B (rendered verbatim via `RawHtml`).
pub const FRAGMENT_STREAMING: &str =
    "<p><strong>Trusted Fragment B:</strong> updated reactively without rebuilding the outer surface.</p>";

struct SemanticModifier {
    element: SemanticElement,
}

impl Modifier for SemanticModifier {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        cx.tx
            .edit::<HtmlSemantics>(node)
            .element(Some(self.element));
    }
}

struct OpenableSemanticModifier {
    element: SemanticElement,
    open: LocalSignal<bool>,
    closedby: Option<ClosedBy>,
}

impl Modifier for OpenableSemanticModifier {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        let mut edit = cx.tx.edit::<HtmlSemantics>(node).element(Some(self.element));
        if let Some(cb) = self.closedby {
            edit = edit.closed_by(Some(cb));
        }
        let _ = edit;
        table_effect(self.open, move |tx, n, is_open| {
            tx.edit::<HtmlSemantics>(n).open(*is_open);
        })
        .apply(cx, node);
    }
}

struct FormMetaModifier;

impl Modifier for FormMetaModifier {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        cx.tx
            .edit::<HtmlForm>(node)
            .action("/api/subscribe")
            .method(Some(FormMethod::Post))
            .name("newsletter")
            .novalidate(true);
    }
}

struct SubmitControlModifier;

impl Modifier for SubmitControlModifier {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        cx.tx
            .edit::<HtmlSemantics>(node)
            .element(Some(SemanticElement::Button));
        cx.tx
            .edit::<HtmlFormControl>(node)
            .button_type(Some(ButtonType::Submit))
            .name("subscribe");
    }
}

struct TableCellModifier {
    element: SemanticElement,
    scope: Option<HtmlCellScope>,
    colspan: u16,
}

impl Modifier for TableCellModifier {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        cx.tx
            .edit::<HtmlSemantics>(node)
            .element(Some(self.element));
        let mut cell = cx.tx.edit::<HtmlTableCell>(node);
        if let Some(scope) = self.scope {
            cell = cell.scope(Some(scope));
        }
        if self.colspan > 1 {
            cell = cell.colspan(self.colspan);
        }
        let _ = cell;
    }
}

struct TierDataAttrsModifier {
    tier: LocalSignal<&'static str>,
}

impl Modifier for TierDataAttrsModifier {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        table_effect(self.tier, move |tx, n, current_tier: &&'static str| {
            let list = DataAttrList::from_pairs(vec![
                ("module".to_string(), "web-html".to_string()),
                ("tier".to_string(), (*current_tier).to_string()),
            ]);
            tx.edit::<HtmlDataAttrs>(n).entries(Some(&list));
        })
        .apply(cx, node);
    }
}

fn card_style() -> TypedStyle {
    TypedStyle::new()
        .flex_col()
        .gap(10.0)
        .padding(14.0)
        .bg(ColorRgba::rgb(30, 41, 59))
        .border(1.0, ColorRgba::rgb(51, 65, 85))
        .radius(10.0)
}

fn button_style(active: bool) -> TypedStyle {
    TypedStyle::new()
        .flex_row()
        .align_items(FlexAlign::Center)
        .padding_xy(10.0, 6.0)
        .bg(if active {
            ColorRgba::rgb(14, 116, 144)
        } else {
            ColorRgba::rgb(15, 23, 42)
        })
        .border(
            1.0,
            if active {
                ColorRgba::rgb(56, 189, 248)
            } else {
                ColorRgba::rgb(71, 85, 105)
            },
        )
        .radius(6.0)
        .color(ColorRgba::rgb(248, 250, 252))
        .font_size(12.0)
        .font_weight(600)
}

/// Interactive `nativeview-web-html` showcase view.
#[component]
pub fn ShowcaseApp() -> impl View {
    let dialog_open = LocalSignal::new(false);
    let details_open = LocalSignal::new(true);
    let alt_fragment = LocalSignal::new(false);
    let tier = LocalSignal::new("starter");
    let submit_count = LocalSignal::new(0u32);

    let root_style = TypedStyle::new()
        .flex_col()
        .gap(12.0)
        .padding(18.0)
        .width_px(760.0)
        .bg(ColorRgba::rgb(15, 23, 42))
        .border(1.0, ColorRgba::rgb(51, 65, 85))
        .radius(14.0);

    let nav_bar = Node::new()
        .test_id("semantic-nav")
        .with(SemanticModifier {
            element: SemanticElement::Nav,
        })
        .style(
            TypedStyle::new()
                .flex_row()
                .justify_content(FlexJustify::SpaceBetween)
                .align_items(FlexAlign::Center),
        )
        .child(
            Text("NativeView Web-HTML Showcase").style(
                TypedStyle::new()
                    .color(ColorRgba::rgb(248, 250, 252))
                    .font_size(18.0)
                    .font_weight(700),
            ),
        )
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .flex_row()
                        .gap(8.0)
                        .align_items(FlexAlign::Center),
                )
                .child(
                    Node::new()
                        .test_id("btn-toggle-dialog")
                        .style(move || button_style(dialog_open.get()))
                        .on_press(move |_| dialog_open.set(!dialog_open.peek()))
                        .child(Text("Toggle Dialog")),
                )
                .child(
                    Node::new()
                        .test_id("btn-toggle-details")
                        .style(move || button_style(details_open.get()))
                        .on_press(move |_| details_open.set(!details_open.peek()))
                        .child(Text("Toggle Details")),
                )
                .child(
                    Node::new()
                        .test_id("btn-switch-html")
                        .style(move || button_style(alt_fragment.get()))
                        .on_press(move |_| alt_fragment.set(!alt_fragment.peek()))
                        .child(Text("Switch RawHtml")),
                )
                .child(
                    Node::new()
                        .test_id("btn-cycle-tier")
                        .style(move || button_style(tier.get() == "pro"))
                        .on_press(move |_| {
                            let next = if tier.peek() == "starter" {
                                "pro"
                            } else {
                                "starter"
                            };
                            tier.set(next);
                        })
                        .child(Text("Cycle data-tier")),
                ),
        );

    let dialog_node = Node::new()
        .test_id("semantic-dialog")
        .with(OpenableSemanticModifier {
            element: SemanticElement::Dialog,
            open: dialog_open,
            closedby: Some(ClosedBy::Any),
        })
        .style(
            TypedStyle::new()
                .padding(12.0)
                .bg(ColorRgba::rgb(17, 24, 39))
                .border(1.0, ColorRgba::rgb(56, 189, 248))
                .radius(8.0),
        )
        .child(Text("Native <dialog> controlled by HtmlSemantics::open"));

    let details_node = Node::new()
        .test_id("semantic-details")
        .with(OpenableSemanticModifier {
            element: SemanticElement::Details,
            open: details_open,
            closedby: None,
        })
        .style(card_style())
        .child(
            Node::new()
                .test_id("semantic-summary")
                .with(SemanticModifier {
                    element: SemanticElement::Summary,
                })
                .child(Text("HTML5 <details> / <summary> Disclosure")),
        )
        .child(
            Text("Rendered directly as native <details> with reactive open state.").style(
                TypedStyle::new()
                    .color(ColorRgba::rgb(148, 163, 184))
                    .font_size(12.0),
            ),
        );

    let form_node = Node::new()
        .test_id("semantic-form")
        .with(FormMetaModifier)
        .on_event::<HtmlForm>(HtmlFormEvent::Submit, move |_cx| {
            submit_count.set(submit_count.peek().saturating_add(1));
        })
        .style(card_style())
        .child(
            Text("Native <form> Submission Delegation (HtmlFormEvent::Submit)").style(
                TypedStyle::new()
                    .color(ColorRgba::rgb(148, 163, 184))
                    .font_size(12.0)
                    .font_weight(600),
            ),
        )
        .child(
            Node::new()
                .test_id("btn-form-submit")
                .with(SubmitControlModifier)
                .style(button_style(true))
                .child(Text("Submit Native Form")),
        );

    let table_node = Node::new()
        .test_id("semantic-table")
        .with(SemanticModifier {
            element: SemanticElement::Table,
        })
        .with(TierDataAttrsModifier { tier })
        .child(
            Node::new()
                .with(SemanticModifier {
                    element: SemanticElement::Thead,
                })
                .child(
                    Node::new()
                        .with(SemanticModifier {
                            element: SemanticElement::Tr,
                        })
                        .child(
                            Node::new()
                                .test_id("th-capability")
                                .with(TableCellModifier {
                                    element: SemanticElement::Th,
                                    scope: Some(HtmlCellScope::Col),
                                    colspan: 1,
                                })
                                .child(Text("Table")),
                        )
                        .child(
                            Node::new()
                                .test_id("th-role")
                                .with(TableCellModifier {
                                    element: SemanticElement::Th,
                                    scope: Some(HtmlCellScope::Col),
                                    colspan: 1,
                                })
                                .child(Text("DOM Realization")),
                        ),
                ),
        )
        .child(
            Node::new()
                .with(SemanticModifier {
                    element: SemanticElement::Tbody,
                })
                .child(
                    Node::new()
                        .with(SemanticModifier {
                            element: SemanticElement::Tr,
                        })
                        .child(
                            Node::new()
                                .with(TableCellModifier {
                                    element: SemanticElement::Td,
                                    scope: None,
                                    colspan: 1,
                                })
                                .child(Text("HtmlSemantics")),
                        )
                        .child(
                            Node::new()
                                .with(TableCellModifier {
                                    element: SemanticElement::Td,
                                    scope: None,
                                    colspan: 1,
                                })
                                .child(Text("<nav>, <dialog>, <details>, <table>")),
                        ),
                )
                .child(
                    Node::new()
                        .with(SemanticModifier {
                            element: SemanticElement::Tr,
                        })
                        .child(
                            Node::new()
                                .test_id("td-summary-span")
                                .with(TableCellModifier {
                                    element: SemanticElement::Td,
                                    scope: None,
                                    colspan: 2,
                                })
                                .child(Text("Unified live DOM + SSR via WebTableSystem")),
                        ),
                ),
        );

    let raw_html_view = RawHtml::new(move || {
        if alt_fragment.get() {
            FRAGMENT_STREAMING
        } else {
            FRAGMENT_OVERVIEW
        }
    })
    .tag("article")
    .test_id("raw-html-article")
    .style(card_style());

    let stream_view = StreamBoundaryView::new("details")
        .test_id("stream-boundary")
        .style(card_style())
        .child(
            StreamSlot::new("feed")
                .role(StreamSlotRole::Output)
                .test_id("stream-slot-feed")
                .child(Text("Declarative Shadow DOM stream slot: feed")),
        );

    view! {
        Node(test_id: "web-html-surface", style: root_style) {
            {nav_bar}
            {dialog_node}
            {details_node}
            {form_node}
            Node(style: card_style()) {
                {table_node}
            }
            {raw_html_view}
            {stream_view}
            Node(
                test_id: "telemetry-bar",
                style: TypedStyle::new()
                    .flex_row()
                    .justify_content(FlexJustify::SpaceBetween)
                    .padding_xy(12.0, 8.0)
                    .bg(ColorRgba::rgb(2, 6, 23))
                    .border(1.0, ColorRgba::rgb(51, 65, 85))
                    .radius(8.0),
            ) {
                Text(
                    move || {
                        format!(
                            "Dialog: {} | Details: {} | Tier: {} | Fragment: {} | Submits: {}",
                            if dialog_open.get() { "OPEN" } else { "CLOSED" },
                            if details_open.get() { "OPEN" } else { "CLOSED" },
                            tier.get(),
                            if alt_fragment.get() { "B" } else { "A" },
                            submit_count.get()
                        )
                    },
                    test_id: "telemetry-counts",
                    style: TypedStyle::new()
                        .color(ColorRgba::rgb(56, 189, 248))
                        .font_size(12.0)
                        .font_weight(600),
                )
            }
        }
    }
}
