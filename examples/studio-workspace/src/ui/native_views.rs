//! Native host UI leaves for **Aether Studio Workspace** (`KeychainSyncRow`, and Slice 2
//! `BlurSurfaceWriter` / `CameraHuddleStage`).

#[cfg(feature = "secure-store")]
use std::cell::Cell;
#[cfg(feature = "secure-store")]
use std::rc::Rc;

#[cfg(feature = "secure-store")]
use dioxus_core::{use_drop, use_hook};
#[cfg(feature = "secure-store")]
use dioxus_signals::{ReadableExt, Signal, WritableExt};
use nve_dioxus::prelude::*;
#[cfg(feature = "secure-store")]
use nve_dioxus::{DirectHostHandle, use_direct_host};
#[cfg(feature = "secure-store")]
use nve_host_services::ServiceError;
#[cfg(feature = "secure-store")]
use nve_ui::{Button, ButtonSize, ButtonVariant, Input};

#[cfg(feature = "secure-store")]
use crate::collab::{StudioSyncController, scrub_bytes, scrub_string, try_use_studio_sync};
#[cfg(feature = "secure-store")]
use crate::direct_host::{self, KeychainStatus};
#[cfg(feature = "secure-store")]
use crate::ui::store::{StudioStore, use_studio};
use crate::ui::style::{text_style, use_studio_style};

#[cfg(feature = "secure-store")]
fn scrub_draft_signal(mut sig: Signal<String>) {
    if let Ok(mut guard) = sig.try_write() {
        scrub_string(std::mem::take(&mut *guard));
    }
}

#[cfg(feature = "secure-store")]
fn commit_keychain_save(
    store: StudioStore,
    host: &DirectHostHandle,
    sync_ctrl: Option<StudioSyncController>,
    draft: Signal<String>,
    mut editor_open: Signal<bool>,
    mut status: Signal<KeychainStatus>,
) {
    let trimmed = draft.read().trim().to_owned();
    if trimmed.is_empty() {
        scrub_string(trimmed);
        return;
    }
    let services = store.services();
    let res = direct_host::secure_store_set(Some(host), Some(services.slots()), trimmed.as_bytes());
    let byte_len = trimmed.len();
    match res {
        Ok(()) => {
            if let Some(ctrl) = sync_ctrl {
                ctrl.set_auth_token(Some(trimmed));
            } else {
                scrub_string(trimmed);
            }
            scrub_draft_signal(draft);
            editor_open.set(false);
            status.set(KeychainStatus::Stored { byte_len });
            store.update(|st| st.set_status_notice(format!("Keychain token saved ({byte_len}B)")));
            direct_host::haptic_confirm_batch(Some(host), Some(services.slots()));
        }
        Err(err) => {
            scrub_string(trimmed);
            scrub_draft_signal(draft);
            if matches!(err, ServiceError::Unsupported) {
                editor_open.set(false);
                status.set(KeychainStatus::Unavailable);
                store.update(|st| st.set_status_notice("Keychain unavailable on this host"));
            } else {
                store.update(|st| st.set_status_notice("Keychain save failed"));
            }
        }
    }
}

/// Compact OS Keychain / Credential Manager sync bearer token row (Patch F).
///
/// Zero startup `get(...)` prompt; transient status & masked `secure: true` draft stay strictly
/// inside this leaf component and forward secrets only to volatile in-memory `StudioSyncController`.
#[component]
pub(crate) fn KeychainSyncRow() -> Element {
    let s = use_studio_style();
    let t = s.t;
    #[cfg(not(feature = "secure-store"))]
    {
        rsx! {
            view {
                test_id: "sync-keychain-status",
                nve_style: TypedStyle::new().width_pct(100.0).min_width_px(0.0).flex_row(),
                text { nve_style: text_style(t.text.secondary, 9.0), "Keychain: Unavailable" }
            }
        }
    }
    #[cfg(feature = "secure-store")]
    {
        let store = use_studio();
        let host = use_direct_host();
        let sync_ctrl = try_use_studio_sync();
        let mut status = use_hook(|| Signal::new(KeychainStatus::Unavailable));
        let mut editor_open = use_hook(|| Signal::new(false));
        let mut draft = use_hook(|| Signal::new(String::new()));
        let last_rev = use_hook(|| Rc::new(Cell::new(None::<u64>)));

        let cur_rev = host.binding_revision();
        if last_rev.get() != Some(cur_rev) {
            let prev = last_rev.replace(Some(cur_rev));
            if prev.is_some() && let Some(ctrl) = sync_ctrl {
                ctrl.set_auth_token(None);
            }
            let services = store.services();
            let avail = direct_host::secure_store_available(Some(&host), Some(services.slots()));
            let existing_len = if prev.is_some() {
                0
            } else {
                sync_ctrl.and_then(|c| c.auth_token_len()).unwrap_or(0)
            };
            status.set(if !avail {
                KeychainStatus::Unavailable
            } else if existing_len > 0 {
                KeychainStatus::Stored { byte_len: existing_len }
            } else {
                KeychainStatus::AvailableUnloaded
            });
            editor_open.set(false);
            scrub_draft_signal(draft);
            if !avail && let Some(ctrl) = sync_ctrl {
                ctrl.set_auth_token(None);
            }
        }
        // Scrub only the local edit buffer on unmount (e.g. toggling the Studio drawer); the
        // volatile auth token stays owned and zeroed by `StudioSyncController`'s own `Drop`.
        use_drop(move || scrub_draft_signal(draft));

        let (cur_status, is_editing) = (*status.read(), *editor_open.read());
        let status_text = match cur_status {
            KeychainStatus::Unavailable => "Keychain: Unavailable".to_owned(),
            KeychainStatus::AvailableUnloaded => "Keychain: Ready".to_owned(),
            KeychainStatus::Empty => "Keychain: Empty".to_owned(),
            KeychainStatus::Stored { byte_len } => format!("Keychain: Stored ({byte_len}B)"),
        };
        let row_btn = |active: Option<bool>| {
            s.compact_control(
                TypedStyle::new()
                    .flex_1()
                    .min_width_px(0.0)
                    .min_height_px(20.0),
                2,
                s.m.pill_radius,
                active,
            )
        };
        let (h_load, h_save, h_sub, h_clear) = (host.clone(), host.clone(), host.clone(), host);
        let row_style = TypedStyle::new()
            .width_pct(100.0)
            .min_width_px(0.0)
            .flex_row()
            .gap(4.0);

        rsx! {
            view {
                test_id: "sync-keychain-row",
                nve_style: TypedStyle::new()
                    .width_pct(100.0)
                    .min_width_px(0.0)
                    .flex_col()
                    .gap(3.0),
                text {
                    test_id: "sync-keychain-status",
                    nve_style: text_style(t.text.secondary, 9.0),
                    "{status_text}"
                }
                if cur_status != KeychainStatus::Unavailable && !is_editing {
                    view {
                        nve_style: row_style.clone(),
                        if cur_status == KeychainStatus::AvailableUnloaded {
                            Button {
                                variant: ButtonVariant::Secondary,
                                size: ButtonSize::Sm,
                                test_id: Some("keychain-load-btn".into()),
                                nve_style: Some(row_btn(Some(false))),
                                on_press: move |_| {
                                    let services = store.services();
                                    match direct_host::secure_store_get(
                                        Some(&h_load),
                                        Some(services.slots()),
                                    ) {
                                        Ok(Some(bytes)) if bytes.is_empty() => {
                                            if let Some(ctrl) = sync_ctrl {
                                                ctrl.set_auth_token(None);
                                            }
                                            status.set(KeychainStatus::Empty);
                                            store.update(|st| st.set_status_notice("No Keychain token stored"));
                                        }
                                        Ok(Some(bytes)) => match String::from_utf8(bytes) {
                                            Ok(tok) => {
                                                let byte_len = tok.len();
                                                if let Some(ctrl) = sync_ctrl {
                                                    ctrl.set_auth_token(Some(tok));
                                                } else {
                                                    scrub_string(tok);
                                                }
                                                status.set(KeychainStatus::Stored { byte_len });
                                                store.update(|st| st.set_status_notice("Keychain token loaded"));
                                                direct_host::haptic_selection(Some(&h_load), Some(services.slots()));
                                            }
                                            Err(err) => {
                                                let mut raw = err.into_bytes();
                                                scrub_bytes(&mut raw);
                                                if let Some(ctrl) = sync_ctrl {
                                                    ctrl.set_auth_token(None);
                                                }
                                                store.update(|st| {
                                                    st.set_status_notice("Keychain token is not valid UTF-8");
                                                });
                                            }
                                        },
                                        Ok(None) => {
                                            if let Some(ctrl) = sync_ctrl {
                                                ctrl.set_auth_token(None);
                                            }
                                            status.set(KeychainStatus::Empty);
                                            store.update(|st| st.set_status_notice("No Keychain token stored"));
                                        }
                                        Err(ServiceError::Unsupported) => {
                                            if let Some(ctrl) = sync_ctrl {
                                                ctrl.set_auth_token(None);
                                            }
                                            status.set(KeychainStatus::Unavailable);
                                            store.update(|st| st.set_status_notice("Keychain unavailable on this host"));
                                        }
                                        Err(_) => store.update(|st| st.set_status_notice("Keychain read failed")),
                                    }
                                },
                                "Load Token"
                            }
                        }
                        Button {
                            variant: ButtonVariant::Secondary,
                            size: ButtonSize::Sm,
                            test_id: Some("keychain-edit-btn".into()),
                            nve_style: Some(row_btn(Some(false))),
                            on_press: move |_| {
                                scrub_draft_signal(draft);
                                editor_open.set(true);
                            },
                            if matches!(cur_status, KeychainStatus::Stored { .. }) { "Edit" } else { "Set" }
                        }
                        if matches!(cur_status, KeychainStatus::Stored { .. }) {
                            Button {
                                variant: ButtonVariant::Destructive,
                                size: ButtonSize::Sm,
                                test_id: Some("keychain-clear-btn".into()),
                                nve_style: Some(row_btn(None)),
                                on_press: move |_| {
                                    let services = store.services();
                                    match direct_host::secure_store_delete(
                                        Some(&h_clear),
                                        Some(services.slots()),
                                    ) {
                                        Ok(_) => {
                                            if let Some(ctrl) = sync_ctrl {
                                                ctrl.set_auth_token(None);
                                            }
                                            scrub_draft_signal(draft);
                                            status.set(KeychainStatus::Empty);
                                            store.update(|st| st.set_status_notice("Keychain token cleared"));
                                            direct_host::haptic_selection(Some(&h_clear), Some(services.slots()));
                                        }
                                        Err(ServiceError::Unsupported) => {
                                            if let Some(ctrl) = sync_ctrl {
                                                ctrl.set_auth_token(None);
                                            }
                                            scrub_draft_signal(draft);
                                            status.set(KeychainStatus::Unavailable);
                                            store.update(|st| st.set_status_notice("Keychain unavailable on this host"));
                                        }
                                        Err(_) => {
                                            store.update(|st| st.set_status_notice("Keychain clear failed"));
                                        }
                                    }
                                },
                                "Clear"
                            }
                        }
                    }
                }
                if is_editing {
                    Input {
                        test_id: Some("keychain-token-input".into()),
                        placeholder: Some("Bearer token...".into()),
                        value: draft.read().clone(),
                        secure: true,
                        accessibility_label: Some("Sync bearer token".into()),
                        on_change: move |v: String| {
                            if let Ok(mut guard) = draft.try_write() {
                                let prev = std::mem::replace(&mut *guard, v);
                                scrub_string(prev);
                            }
                        },
                        on_submit: move |_| {
                            commit_keychain_save(store, &h_sub, sync_ctrl, draft, editor_open, status);
                        },
                    }
                    view {
                        nve_style: row_style,
                        Button {
                            variant: ButtonVariant::Primary,
                            size: ButtonSize::Sm,
                            test_id: Some("keychain-save-btn".into()),
                            nve_style: Some(row_btn(None)),
                            on_press: move |_| {
                                commit_keychain_save(store, &h_save, sync_ctrl, draft, editor_open, status);
                            },
                            "Save"
                        }
                        Button {
                            variant: ButtonVariant::Secondary,
                            size: ButtonSize::Sm,
                            test_id: Some("keychain-cancel-btn".into()),
                            nve_style: Some(row_btn(Some(false))),
                            on_press: move |_| {
                                scrub_draft_signal(draft);
                                editor_open.set(false);
                            },
                            "Cancel"
                        }
                    }
                }
            }
        }
    }
}
