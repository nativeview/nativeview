//! NativeView `view!` tab implementation for [`super::secure_store_devtools_plugin`].

use std::collections::BTreeSet;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_reactive::{untrack, LocalSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{CursorKind, FlexWrap};
use nativeview_view::devtools::kit::{
    dt_badge, dt_button, dt_chip, dt_empty, dt_scroll_pane, dt_section, dt_toolbar, DtPalette,
};
use nativeview_view::devtools::PluginUiContext;
use nativeview_view::{AnyView, IntoAnyView, Match, Node, Text};

use super::audit::{
    mask_secret_preview, SecureStoreAuditEntry, SecureStoreInspector, SecureStoreOp,
    SecureStoreSnapshot, TrackedCredential,
};

#[derive(Clone, PartialEq, Eq)]
struct SecureStoreUiFrame {
    selected_service: Option<String>,
    reveal_all: bool,
    revealed_keys: BTreeSet<(String, String)>,
    status_note: Option<String>,
    snapshot: SecureStoreSnapshot,
}

pub(crate) fn build_secure_store_view(
    inspector: SecureStoreInspector,
    ctx: PluginUiContext,
) -> AnyView {
    let pal = move || ctx.palette();
    let rev = LocalSignal::new(0u64);
    let selected_service: LocalSignal<Option<String>> = LocalSignal::new(None);
    let reveal_all = LocalSignal::new(false);
    let revealed_keys: LocalSignal<BTreeSet<(String, String)>> = LocalSignal::new(BTreeSet::new());
    let status_note: LocalSignal<Option<String>> = LocalSignal::new(None);

    let bump = move || {
        let next = untrack(|| rev.get()).wrapping_add(1);
        rev.set(next);
    };

    let insp_clear = inspector.clone();
    let toolbar = dt_toolbar(
        pal,
        vec![
            dt_button("nv-dt-sec-refresh", "Refresh", pal, move || {
                status_note.set(None);
                bump();
            }),
            dt_chip(
                "nv-dt-sec-toggle-reveal",
                "Reveal / Mask All",
                move || reveal_all.get(),
                pal,
                move || {
                    let next = !untrack(|| reveal_all.get());
                    reveal_all.set(next);
                    if !next {
                        revealed_keys.set(BTreeSet::new());
                    }
                    status_note.set(Some(if next {
                        "Dev reveal enabled — values visible".to_owned()
                    } else {
                        "All secret values masked".to_owned()
                    }));
                    bump();
                },
            ),
            dt_button("nv-dt-sec-clear-audit", "Clear Audit", pal, move || {
                let cleared = insp_clear.clear_audit();
                status_note.set(Some(format!("Cleared {cleared} audit entries")));
                bump();
            }),
        ],
    )
    .into_any_view();

    let insp_snap = inspector.clone();
    let body = Match::new(
        move || {
            let _ = ctx.refresh_tick.get();
            let _ = rev.get();
            let svc = selected_service.get();
            let all_rev = reveal_all.get();
            let per_row = revealed_keys.get();
            let note = status_note.get();
            let snapshot = insp_snap.capture_snapshot(svc.as_deref());
            SecureStoreUiFrame {
                selected_service: svc,
                reveal_all: all_rev,
                revealed_keys: per_row,
                status_note: note,
                snapshot,
            }
        },
        move |frame: &SecureStoreUiFrame| {
            render_body(
                inspector.clone(),
                frame.clone(),
                selected_service,
                revealed_keys,
                status_note,
                rev,
                pal,
            )
        },
    )
    .into_any_view();

    dt_scroll_pane(pal, vec![toolbar, body]).into_any_view()
}

fn render_body(
    inspector: SecureStoreInspector,
    frame: SecureStoreUiFrame,
    selected_service: LocalSignal<Option<String>>,
    revealed_keys: LocalSignal<BTreeSet<(String, String)>>,
    status_note: LocalSignal<Option<String>>,
    rev: LocalSignal<u64>,
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> AnyView {
    let p = pal();
    let snap = &frame.snapshot;
    let any_revealed = frame.reveal_all || !frame.revealed_keys.is_empty();

    let summary_row = Node::new()
        .test_id("nv-dt-sec-summary")
        .style(
            TypedStyle::new()
                .flex_row()
                .flex_wrap(FlexWrap::Wrap)
                .align_items(FlexAlign::Center)
                .gap(6.0),
        )
        .child(dt_badge(
            format!("Services: {}", snap.services.len()),
            p.tag,
            p.bg_elevated,
        ))
        .child(dt_badge(
            format!("Active: {}/{}", snap.active_keys, snap.total_keys),
            p.success,
            p.success_bg,
        ))
        .child(dt_badge(
            format!("Audit: {}", snap.audit.len()),
            p.text,
            p.bg_elevated,
        ))
        .child(if any_revealed {
            dt_badge("REVEALED", p.warn, p.warn_bg)
        } else {
            dt_badge("MASKED", p.success, p.success_bg)
        });

    let mut svc_chips: Vec<AnyView> = vec![dt_chip(
        "nv-dt-sec-svc-all",
        "All",
        move || selected_service.get().is_none(),
        pal,
        move || {
            selected_service.set(None);
        },
    )];
    for svc in &snap.services {
        let svc_name = svc.clone();
        let active_svc = svc.clone();
        let click_svc = svc.clone();
        svc_chips.push(dynamic_chip(
            format!("nv-dt-sec-svc-{svc}"),
            svc_name,
            move || selected_service.get().as_deref() == Some(active_svc.as_str()),
            pal,
            move || {
                selected_service.set(Some(click_svc.clone()));
            },
        ));
    }

    let mut children: Vec<AnyView> = vec![
        summary_row.into_any_view(),
        dt_toolbar(pal, svc_chips).into_any_view(),
    ];

    if let Some(note) = &frame.status_note {
        let text = note.clone();
        children.push(
            Node::new()
                .test_id("nv-dt-sec-status")
                .style(move || {
                    let pal_now = pal();
                    TypedStyle::new()
                        .padding_xy(8.0, 4.0)
                        .border_radius(4.0)
                        .bg(pal_now.bg_elevated)
                        .text_color(pal_now.text_muted)
                        .font_size(10.5)
                })
                .child(Text(text))
                .into_any_view(),
        );
    }

    let key_rows: Vec<AnyView> = if snap.entries.is_empty() {
        vec![dt_empty("No tracked credentials yet.", pal)]
    } else {
        snap.entries
            .iter()
            .enumerate()
            .map(|(idx, cred)| {
                let is_revealed = frame.reveal_all
                    || frame
                        .revealed_keys
                        .contains(&(cred.service.clone(), cred.account.clone()));
                render_credential_row(
                    idx,
                    cred,
                    is_revealed,
                    inspector.clone(),
                    revealed_keys,
                    status_note,
                    rev,
                    pal,
                )
            })
            .collect()
    };
    children.push(
        dt_section(format!("Credentials ({})", snap.entries.len()), pal, key_rows).into_any_view(),
    );

    let audit_rows: Vec<AnyView> = if snap.audit.is_empty() {
        vec![dt_empty("Audit log is empty.", pal)]
    } else {
        snap.audit
            .iter()
            .take(64)
            .enumerate()
            .map(|(idx, entry)| render_audit_row(idx, entry, pal))
            .collect()
    };
    children.push(
        dt_section(format!("Audit Log ({})", snap.audit.len()), pal, audit_rows).into_any_view(),
    );

    let mut container = Node::new().style(TypedStyle::new().flex_col().gap(8.0));
    for child in children {
        container = container.child(child);
    }
    container.into_any_view()
}

#[allow(clippy::too_many_arguments)]
fn render_credential_row(
    idx: usize,
    cred: &TrackedCredential,
    is_revealed: bool,
    inspector: SecureStoreInspector,
    revealed_keys: LocalSignal<BTreeSet<(String, String)>>,
    status_note: LocalSignal<Option<String>>,
    rev: LocalSignal<u64>,
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> AnyView {
    let p = pal();
    let value_text = if is_revealed && cred.exists {
        match inspector.reveal_preview(&cred.service, &cred.account) {
            Ok(Some((len, preview))) => format!("{preview} ({len} B)"),
            Ok(None) => "(absent)".to_owned(),
            Err(err) => format!("({err})"),
        }
    } else {
        mask_secret_preview(cred.exists, cred.byte_len)
    };

    let (op_fg, op_bg) = op_badge_colors(cred.last_op, p);

    let svc_toggle = cred.service.clone();
    let acc_toggle = cred.account.clone();
    let toggle_label = if is_revealed { "Mask" } else { "Reveal" };
    let reveal_btn = Node::new()
        .test_id(format!("nv-dt-sec-reveal-{idx}"))
        .style(move || {
            let pal_now = pal();
            TypedStyle::new()
                .cursor(CursorKind::Pointer)
                .flex_shrink(0.0)
                .padding_xy(6.0, 2.0)
                .border_radius(4.0)
                .border_width(1.0)
                .border_color(if is_revealed { pal_now.warn } else { pal_now.border })
                .bg(if is_revealed { pal_now.warn_bg } else { pal_now.bg_elevated })
                .text_color(if is_revealed { pal_now.warn } else { pal_now.text })
                .font_size(10.0)
                .font_weight(600)
        })
        .on_press(move |_| {
            let mut next_set = untrack(|| revealed_keys.get());
            let pair = (svc_toggle.clone(), acc_toggle.clone());
            if !next_set.remove(&pair) {
                next_set.insert(pair);
            }
            revealed_keys.set(next_set);
            let next = untrack(|| rev.get()).wrapping_add(1);
            rev.set(next);
        })
        .child(Text(toggle_label));

    let svc_del = cred.service.clone();
    let acc_del = cred.account.clone();
    let insp_del = inspector;
    let delete_btn = Node::new()
        .test_id(format!("nv-dt-sec-del-{idx}"))
        .style(move || {
            let pal_now = pal();
            TypedStyle::new()
                .cursor(CursorKind::Pointer)
                .flex_shrink(0.0)
                .padding_xy(6.0, 2.0)
                .border_radius(4.0)
                .border_width(1.0)
                .border_color(pal_now.error)
                .bg(pal_now.error_bg)
                .text_color(pal_now.error)
                .font_size(10.0)
                .font_weight(600)
        })
        .on_press(move |_| {
            match insp_del.delete_credential(&svc_del, &acc_del) {
                Ok(true) => status_note.set(Some(format!("Deleted {svc_del}/{acc_del}"))),
                Ok(false) => status_note.set(Some(format!("{svc_del}/{acc_del} was already absent"))),
                Err(err) => status_note.set(Some(format!("Delete error: {err}"))),
            }
            let mut next_set = untrack(|| revealed_keys.get());
            next_set.remove(&(svc_del.clone(), acc_del.clone()));
            revealed_keys.set(next_set);
            let next = untrack(|| rev.get()).wrapping_add(1);
            rev.set(next);
        })
        .child(Text("Delete"));

    Node::new()
        .test_id(format!("nv-dt-sec-row-{idx}"))
        .style(move || {
            let pal_now = pal();
            TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(8.0)
                .padding_xy(6.0, 4.0)
                .border_radius(4.0)
                .border_width(1.0)
                .border_color(pal_now.border)
                .bg(pal_now.bg)
        })
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .flex_col()
                        .flex_grow(1.0)
                        .flex_shrink(1.0)
                        .gap(2.0),
                )
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .flex_row()
                                .align_items(FlexAlign::Center)
                                .gap(6.0),
                        )
                        .child(dt_badge(cred.service.clone(), p.tag, p.bg_elevated))
                        .child(
                            Node::new()
                                .style(move || {
                                    let pal_now = pal();
                                    TypedStyle::new()
                                        .text_color(pal_now.text)
                                        .font_size(11.0)
                                        .font_weight(600)
                                })
                                .child(Text(cred.account.clone())),
                        )
                        .child(dt_badge(cred.last_op.as_str(), op_fg, op_bg))
                        .child(dt_badge(
                            format!("{} B", cred.byte_len),
                            p.text_muted,
                            p.bg_elevated,
                        )),
                )
                .child(
                    Node::new()
                        .test_id(format!("nv-dt-sec-val-{idx}"))
                        .style(move || {
                            let pal_now = pal();
                            TypedStyle::new()
                                .text_color(if is_revealed { pal_now.warn } else { pal_now.text_muted })
                                .font_size(10.5)
                        })
                        .child(Text(value_text)),
                ),
        )
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .gap(4.0),
                )
                .child(reveal_btn)
                .child(delete_btn),
        )
        .into_any_view()
}

fn render_audit_row(
    idx: usize,
    entry: &SecureStoreAuditEntry,
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> AnyView {
    let p = pal();
    let (op_fg, op_bg) = op_badge_colors(entry.op, p);
    let succeeded = entry.succeeded;
    let summary = format!(
        "#{} {}/{} ({} B) — {}",
        entry.seq, entry.service, entry.account, entry.byte_len, entry.detail
    );
    Node::new()
        .test_id(format!("nv-dt-sec-audit-{idx}"))
        .style(
            TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .gap(6.0)
                .padding_xy(4.0, 2.0),
        )
        .child(dt_badge(entry.op.as_str(), op_fg, op_bg))
        .child(
            Node::new()
                .style(move || {
                    let pal_now = pal();
                    TypedStyle::new()
                        .text_color(if succeeded { pal_now.text } else { pal_now.error })
                        .font_size(10.5)
                })
                .child(Text(summary)),
        )
        .into_any_view()
}

fn op_badge_colors(op: SecureStoreOp, p: DtPalette) -> (nativeview_abi::ColorRgba, nativeview_abi::ColorRgba) {
    match op {
        SecureStoreOp::Read => (p.tag, p.bg_elevated),
        SecureStoreOp::Write => (p.success, p.success_bg),
        SecureStoreOp::Delete => (p.error, p.error_bg),
    }
}

fn dynamic_chip(
    test_id: String,
    label: String,
    active: impl Fn() -> bool + 'static,
    pal: impl Fn() -> DtPalette + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> AnyView {
    Node::new()
        .test_id(test_id)
        .style(move || {
            let p = pal();
            let on = active();
            TypedStyle::new()
                .cursor(CursorKind::Pointer)
                .padding_xy(8.0, 4.0)
                .border_radius(5.0)
                .border_width(1.0)
                .border_color(if on { p.accent } else { p.border })
                .bg(if on { p.accent } else { p.bg_elevated })
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .text_color(if on { p.accent_fg } else { p.text })
                .font_size(11.0)
                .font_weight(if on { 600 } else { 500 })
        })
        .on_press(move |_| on_press())
        .child(Text(label))
        .into_any_view()
}
