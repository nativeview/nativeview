//! Interactive `view!` UI for the standalone `nativeview-storage` showcase.

use std::sync::Arc;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_reactive::{try_use_context, LocalSignal};
use nativeview_storage::{MemoryStorage, StorageBackend, StorageWriteOp};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{
    use_theme, AppBrand, Appearance, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant,
    ThemeConfig, ThemeProvider,
};
use nativeview_view::{component, view, AnyView, View};

use crate::state::{
    clear_storage_namespace, encode_counter_bytes, format_hex_bytes, load_storage_snapshot,
    StorageBackendHandle, StorageShowcaseKey, StorageSnapshot, DRAFT_NOTE_CYCLE,
    KEY_COUNTER_BYTES, KEY_DRAFT_NOTE, KEY_THEME_PREF, STORAGE_NAMESPACE, THEME_PREF_CYCLE,
};

fn next_cycle_value<'a>(current: Option<&str>, cycle: &'a [&'a str]) -> &'a str {
    let Some(cur) = current else {
        return cycle[0];
    };
    match cycle.iter().position(|&item| item == cur) {
        Some(idx) => cycle[(idx + 1) % cycle.len()],
        None => cycle[0],
    }
}

fn record_write_error(snap: LocalSignal<StorageSnapshot>, op: &str, err: impl std::fmt::Display) {
    let mut cur = snap.peek();
    cur.last_op = op.to_owned();
    cur.status_line = format!("Status: {err}");
    cur.has_error = true;
    snap.set(cur);
}

/// Root interactive `view!` component resolving [`StorageBackendHandle`] from reactive context
/// (falling back to an isolated [`MemoryStorage`] when mounted without context).
#[component]
pub fn StorageShowcaseApp() -> impl View {
    let backend: Arc<dyn StorageBackend> = try_use_context::<StorageBackendHandle>()
        .map_or_else(
            || Arc::new(MemoryStorage::new()) as Arc<dyn StorageBackend>,
            |handle| handle.arc(),
        );
    storage_showcase_with_backend(backend)
}

/// Builds the interactive Storage showcase wired directly to `backend`.
pub fn storage_showcase_with_backend(backend: Arc<dyn StorageBackend>) -> impl View {
    let initial = load_storage_snapshot(backend.as_ref(), "Loaded", None);
    let snap = LocalSignal::new(initial);
    let selected_key = LocalSignal::new(StorageShowcaseKey::ThemePref);

    let key_selector_buttons: Vec<AnyView> = StorageShowcaseKey::ALL
        .into_iter()
        .map(|key| {
            AnyView::new(view! {
                Button(
                    test_id: key.test_id(),
                    size: ButtonSize::Sm,
                    variant: move || {
                        if selected_key.get() == key {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Outline
                        }
                    },
                    on_press: move |()| selected_key.set(key),
                ) {
                    Text(key.key_name())
                }
            })
        })
        .collect();

    let b_theme = Arc::clone(&backend);
    let b_draft = Arc::clone(&backend);
    let b_counter = Arc::clone(&backend);
    let b_batch = Arc::clone(&backend);
    let b_reload = Arc::clone(&backend);
    let b_delete = Arc::clone(&backend);
    let b_compact = Arc::clone(&backend);
    let b_clear = Arc::clone(&backend);

    let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);

    view! {
        ThemeProvider(theme: theme) {
            Node(
                test_id: "storage-showcase-root",
                style: move || {
                    let theme = use_theme();
                    TypedStyle::col()
                        .width_pct(100.0)
                        .max_width_px(740.0)
                        .padding(16.0)
                        .gap(12.0)
                        .bg(theme.surface.base)
                },
            ) {
                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .align(FlexAlign::Center)
                        .justify(FlexJustify::SpaceBetween)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                ) {
                    Text(
                        "NativeView Storage Showcase",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.primary)
                                .font_size(18.0)
                        },
                    )
                    Node(
                        style: TypedStyle::row()
                            .align(FlexAlign::Center)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(6.0),
                    ) {
                        Badge(
                            test_id: "badge-key-count",
                            variant: BadgeVariant::Accent,
                            label: move || format!("Keys: {}", snap.get().key_count),
                        )
                        Badge(
                            test_id: "badge-counter",
                            variant: move || {
                                if snap.get().counter_value() > 0 {
                                    BadgeVariant::Success
                                } else {
                                    BadgeVariant::Neutral
                                }
                            },
                            label: move || format!("Counter: {}", snap.get().counter_value()),
                        )
                        Badge(
                            test_id: "badge-last-op",
                            variant: move || {
                                if snap.get().has_error {
                                    BadgeVariant::Warning
                                } else {
                                    BadgeVariant::Neutral
                                }
                            },
                            label: move || snap.get().last_op,
                        )
                    }
                }

                Text(
                    "Scoped binary KV persistence (nativeview-storage): NativeStorage WAL on desktop, BrowserStorage over window.localStorage on Web.",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .color(theme.text.secondary)
                            .font_size(12.0)
                    },
                )

                Node(
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::col()
                            .width_pct(100.0)
                            .padding(12.0)
                            .gap(8.0)
                            .radius(12.0)
                            .border(1.0, theme.border.default)
                            .bg(theme.surface.raised)
                    },
                ) {
                    Text(
                        "Write Preset Keys (UTF-8 Strings & 4-Byte LE Binary Counter)",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.primary)
                                .font_size(13.0)
                        },
                    )
                    Node(
                        style: TypedStyle::row()
                            .width_pct(100.0)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(8.0),
                    ) {
                        Button(
                            test_id: "action-save-theme",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Primary,
                            on_press: move |()| {
                                let cur = snap.peek();
                                let next =
                                    next_cycle_value(cur.theme_pref.as_deref(), &THEME_PREF_CYCLE);
                                match b_theme.put(
                                    STORAGE_NAMESPACE,
                                    KEY_THEME_PREF.as_bytes(),
                                    next.as_bytes(),
                                ) {
                                    Ok(()) => {
                                        selected_key.set(StorageShowcaseKey::ThemePref);
                                        snap.set(load_storage_snapshot(
                                            b_theme.as_ref(),
                                            "Saved theme_pref",
                                            None,
                                        ));
                                    }
                                    Err(err) => record_write_error(snap, "Save theme_pref", err),
                                }
                            },
                        ) {
                            Text("Save theme_pref")
                        }
                        Button(
                            test_id: "action-save-draft",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |()| {
                                let cur = snap.peek();
                                let next =
                                    next_cycle_value(cur.draft_note.as_deref(), &DRAFT_NOTE_CYCLE);
                                match b_draft.put(
                                    STORAGE_NAMESPACE,
                                    KEY_DRAFT_NOTE.as_bytes(),
                                    next.as_bytes(),
                                ) {
                                    Ok(()) => {
                                        selected_key.set(StorageShowcaseKey::DraftNote);
                                        snap.set(load_storage_snapshot(
                                            b_draft.as_ref(),
                                            "Saved draft_note",
                                            None,
                                        ));
                                    }
                                    Err(err) => record_write_error(snap, "Save draft_note", err),
                                }
                            },
                        ) {
                            Text("Save draft_note")
                        }
                        Button(
                            test_id: "action-inc-counter",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Primary,
                            on_press: move |()| {
                                let next_val = snap.peek().counter_value().saturating_add(1);
                                let bytes = encode_counter_bytes(next_val);
                                match b_counter.put(
                                    STORAGE_NAMESPACE,
                                    KEY_COUNTER_BYTES.as_bytes(),
                                    &bytes,
                                ) {
                                    Ok(()) => {
                                        selected_key.set(StorageShowcaseKey::CounterBytes);
                                        snap.set(load_storage_snapshot(
                                            b_counter.as_ref(),
                                            "Incremented counter_bytes",
                                            None,
                                        ));
                                    }
                                    Err(err) => record_write_error(snap, "Increment counter", err),
                                }
                            },
                        ) {
                            Text("Increment counter_bytes")
                        }
                        Button(
                            test_id: "action-batch-seed",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Outline,
                            on_press: move |()| {
                                let next_val = snap.peek().counter_value().saturating_add(1);
                                let ops = [
                                    StorageWriteOp::Put {
                                        key: KEY_THEME_PREF.as_bytes().to_vec(),
                                        value: THEME_PREF_CYCLE[0].as_bytes().to_vec(),
                                    },
                                    StorageWriteOp::Put {
                                        key: KEY_DRAFT_NOTE.as_bytes().to_vec(),
                                        value: DRAFT_NOTE_CYCLE[0].as_bytes().to_vec(),
                                    },
                                    StorageWriteOp::Put {
                                        key: KEY_COUNTER_BYTES.as_bytes().to_vec(),
                                        value: encode_counter_bytes(next_val).to_vec(),
                                    },
                                ];
                                match b_batch.commit_batch(STORAGE_NAMESPACE, &ops) {
                                    Ok(()) => {
                                        snap.set(load_storage_snapshot(
                                            b_batch.as_ref(),
                                            "Batch Seeded",
                                            None,
                                        ));
                                    }
                                    Err(err) => record_write_error(snap, "Batch Seed", err),
                                }
                            },
                        ) {
                            Text("Atomic Batch Seed")
                        }
                    }
                }

                Node(
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::col()
                            .width_pct(100.0)
                            .padding(12.0)
                            .gap(8.0)
                            .radius(12.0)
                            .border(1.0, theme.border.default)
                            .bg(theme.surface.raised)
                    },
                ) {
                    Text(
                        "Inspect, Reload, Delete, Compact & Clear",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.primary)
                                .font_size(13.0)
                        },
                    )
                    Node(
                        style: TypedStyle::row()
                            .width_pct(100.0)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(8.0),
                    ) {
                        {key_selector_buttons}
                        Button(
                            test_id: "action-reload",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |()| {
                                snap.set(load_storage_snapshot(
                                    b_reload.as_ref(),
                                    "Reloaded",
                                    None,
                                ));
                            },
                        ) {
                            Text("Reload")
                        }
                        Button(
                            test_id: "action-delete-selected",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |()| {
                                let key = selected_key.peek().key_name();
                                match b_delete.delete(STORAGE_NAMESPACE, key.as_bytes()) {
                                    Ok(removed) => {
                                        let note = if removed {
                                            format!("Status: removed {key}")
                                        } else {
                                            format!("Status: {key} was absent")
                                        };
                                        snap.set(load_storage_snapshot(
                                            b_delete.as_ref(),
                                            "Deleted",
                                            Some(note),
                                        ));
                                    }
                                    Err(err) => record_write_error(snap, "Delete", err),
                                }
                            },
                        ) {
                            Text("Delete Selected")
                        }
                        Button(
                            test_id: "action-compact",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Ghost,
                            on_press: move |()| match b_compact.compact(STORAGE_NAMESPACE) {
                                Ok(stats) => {
                                    let note = format!(
                                        "Status: compacted {} keys ({} -> {} B)",
                                        stats.live_keys, stats.bytes_before, stats.bytes_after
                                    );
                                    snap.set(load_storage_snapshot(
                                        b_compact.as_ref(),
                                        "Compacted",
                                        Some(note),
                                    ));
                                }
                                Err(err) => record_write_error(snap, "Compact", err),
                            },
                        ) {
                            Text("Compact WAL")
                        }
                        Button(
                            test_id: "action-clear-all",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Destructive,
                            on_press: move |()| match clear_storage_namespace(b_clear.as_ref()) {
                                Ok(removed) => {
                                    let note = format!("Status: cleared {removed} keys");
                                    snap.set(load_storage_snapshot(
                                        b_clear.as_ref(),
                                        "Cleared",
                                        Some(note),
                                    ));
                                }
                                Err(err) => record_write_error(snap, "Clear", err),
                            },
                        ) {
                            Text("Clear Namespace")
                        }
                    }
                }

                Node(
                    test_id: "storage-inspector-card",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::col()
                            .width_pct(100.0)
                            .padding(14.0)
                            .gap(6.0)
                            .radius(12.0)
                            .border(1.0, theme.border.default)
                            .bg(theme.surface.sunken)
                    },
                ) {
                    Text(
                        move || snap.get().inspected_summary(selected_key.get()).0,
                        test_id: "storage-inspected-key",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.primary)
                                .font_size(14.0)
                        },
                    )
                    Text(
                        move || {
                            let (_, val) = snap.get().inspected_summary(selected_key.get());
                            format!("Value: {val}")
                        },
                        test_id: "storage-inspected-value",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.primary)
                                .font_size(13.0)
                        },
                    )
                    Text(
                        move || match snap.get().theme_pref {
                            Some(v) => format!("theme_pref: {v}"),
                            None => "theme_pref: (absent)".to_owned(),
                        },
                        test_id: "storage-theme-readout",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.secondary)
                                .font_size(12.0)
                        },
                    )
                    Text(
                        move || match snap.get().draft_note {
                            Some(v) => format!("draft_note: {v}"),
                            None => "draft_note: (absent)".to_owned(),
                        },
                        test_id: "storage-draft-readout",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.secondary)
                                .font_size(12.0)
                        },
                    )
                    Text(
                        move || {
                            let cur = snap.get();
                            match cur.counter_raw.as_deref() {
                                Some(raw) => format!(
                                    "counter_bytes: {} [{}]",
                                    cur.counter_value(),
                                    format_hex_bytes(raw)
                                ),
                                None => "counter_bytes: (absent)".to_owned(),
                            }
                        },
                        test_id: "storage-counter-readout",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.secondary)
                                .font_size(12.0)
                        },
                    )
                    Text(
                        move || {
                            let keys = snap.get().keys;
                            if keys.is_empty() {
                                "Stored Keys: (none)".to_owned()
                            } else {
                                format!("Stored Keys: {}", keys.join(", "))
                            }
                        },
                        test_id: "storage-keys-list",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.secondary)
                                .font_size(12.0)
                        },
                    )
                    Text(
                        move || snap.get().status_line,
                        test_id: "storage-status-readout",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.secondary)
                                .font_size(11.0)
                        },
                    )
                }
            }
        }
    }
}
