//! `module-secure-store`: store, rotate, read, and delete `(service, account)` secrets with
//! `SecureStoreRules` key validation via `MemorySecureStore`.

use nativeview_docs::DemoPanel;

use crate::playgrounds::source::region;

// region: demo
use std::sync::Arc;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_reactive::LocalSignal;
use nativeview_secure_store::{MemorySecureStore, SecureStoreBackend, validate_key};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaLive, AriaTriState, FlexWrap, WhiteSpace};
use nativeview_ui::{Button, ButtonSize, ButtonVariant, use_theme};
use nativeview_view::{AriaProps, View, component, view};

const SERVICE: &str = "com.harbor.notes";
const ACCOUNT: &str = "refresh_token";

#[component]
pub fn CredentialVaultDemo() -> impl View {
    let vault = Arc::new(MemorySecureStore::new());
    let rotation = LocalSignal::new(0_u32);
    let revealed = LocalSignal::new(false);
    let stored = LocalSignal::new(None::<String>);
    let note = LocalSignal::new("Vault is empty (in-memory browser preview; uses OS Keychain / Credential Manager natively).".to_owned());

    let store_token = {
        let vault = Arc::clone(&vault);
        move |()| {
            let next = rotation.peek() + 1;
            let secret = format!("tok_live_v{next}_9f4a");
            match vault.set(SERVICE, ACCOUNT, secret.as_bytes()) {
                Ok(()) => {
                    rotation.set(next);
                    let read_back = vault
                        .get(SERVICE, ACCOUNT)
                        .ok()
                        .flatten()
                        .and_then(|b| String::from_utf8(b).ok());
                    stored.set(read_back);
                    note.set(format!("Stored token v{next} under ({SERVICE}, {ACCOUNT})."));
                }
                Err(err) => note.set(format!("Store failed: {err}.")),
            }
        }
    };

    let delete_token = {
        let vault = Arc::clone(&vault);
        move |()| {
            let deleted = vault.delete(SERVICE, ACCOUNT).unwrap_or(false);
            stored.set(None);
            revealed.set(false);
            note.set(if deleted {
                "Deleted secret — subsequent reads return None.".to_owned()
            } else {
                "Nothing to delete.".to_owned()
            });
        }
    };

    let test_empty_key = move |()| {
        if let Err(err) = validate_key("", ACCOUNT) {
            note.set(format!("Rejected empty service key: {err}"));
        }
    };

    view! {
        Node(style: TypedStyle::col().width_px(330.0).max_width_pct(100.0).gap(12.0)) {
            Node(
                test_id: "vault-card",
                style: move || {
                    let t = use_theme();
                    TypedStyle::col()
                        .gap(6.0)
                        .padding(14.0)
                        .radius(12.0)
                        .background(t.surface.subtle)
                        .border(1.0, t.border.default)
                },
            ) {
                Node(style: TypedStyle::row().align_items(FlexAlign::Center).justify_content(FlexJustify::SpaceBetween).gap(8.0)) {
                    Text(
                        format!("{SERVICE} / {ACCOUNT}"),
                        style: move || {
                            TypedStyle::new()
                                .min_width_px(0.0)
                                .flex_shrink(1.0)
                                .font_size(12.0)
                                .font_weight(600)
                                .color(use_theme().text.secondary)
                        },
                    )
                    Text(
                        move || if stored.get().is_some() { "Present" } else { "Empty" },
                        test_id: "vault-presence",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new()
                                .flex_shrink(0.0)
                                .white_space(WhiteSpace::NoWrap)
                                .font_size(11.5)
                                .font_weight(600)
                                .color(if stored.get().is_some() { t.status.accent.text } else { t.text.secondary })
                        },
                    )
                }
                Text(
                    move || match stored.get() {
                        Some(val) if revealed.get() => val,
                        Some(_) => "••••••••••••••••••".to_owned(),
                        None => "No secret stored".to_owned(),
                    },
                    test_id: "vault-secret",
                    style: move || TypedStyle::new().font_size(14.0).font_weight(600).tabular_nums().color(use_theme().text.primary),
                )
            }
            Node(style: TypedStyle::row().align_items(FlexAlign::Center).flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                Button(
                    label: move || if stored.get().is_some() { "Rotate token" } else { "Store token" },
                    test_id: "vault-store",
                    size: ButtonSize::Sm,
                    on_press: store_token,
                )
                Button(
                    label: "Reveal secret",
                    test_id: "vault-reveal",
                    aria_pressed: move || Some(AriaTriState::from(revealed.get())),
                    size: ButtonSize::Sm,
                    variant: move || if revealed.get() { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                    disabled: move || stored.get().is_none(),
                    on_press: move |()| revealed.set(!revealed.peek()),
                )
                Button(
                    label: "Delete",
                    test_id: "vault-delete",
                    size: ButtonSize::Sm,
                    variant: ButtonVariant::Secondary,
                    disabled: move || stored.get().is_none(),
                    on_press: delete_token,
                )
                Button(
                    label: "Test empty key",
                    test_id: "vault-invalid",
                    size: ButtonSize::Sm,
                    variant: ButtonVariant::Ghost,
                    on_press: test_empty_key,
                )
            }
            Text(
                move || note.get(),
                test_id: "vault-status",
                aria: AriaProps::new().live(AriaLive::Polite),
                style: move || TypedStyle::new().font_size(12.0).color(use_theme().text.secondary),
            )
        }
    }
}
// endregion: demo

pub(super) fn source() -> &'static str {
    region(include_str!("secure_store.rs"), "demo")
}

#[component]
pub fn ModuleSecureStoreDemo() -> impl View {
    DemoPanel::new("pg-mod-secure-store-root")
        .demo(CredentialVaultDemo::new())
        .build()
}
