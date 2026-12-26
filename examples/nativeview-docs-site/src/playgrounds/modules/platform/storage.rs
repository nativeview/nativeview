//! `module-storage`: a packing list that survives a reload.

use std::sync::Arc;

use nativeview_docs::DemoPanel;

use crate::playgrounds::source::region;

// region: demo
use nativeview_reactive::LocalSignal;
use nativeview_storage::{StorageBackend, StorageWriteOp};
use nativeview_style::TypedStyle;
use nativeview_ui::{Button, ButtonSize, ButtonVariant, Checkbox, CheckboxState, use_theme};
use nativeview_view::{AnyView, View, component, view};

const THINGS: [&str; 5] = ["Passport", "Toothbrush", "Charger", "Rain jacket", "Book"];
const LIST: &str = "packing-list";

fn key(thing: &str) -> Vec<u8> {
    format!("packed/{thing}").into_bytes()
}

/// Which things were packed when the app ran last.
fn load(storage: &dyn StorageBackend) -> Vec<bool> {
    let entries = storage.scan_prefix(LIST, b"packed/", THINGS.len() as u32).unwrap_or_default();
    THINGS.iter().map(|thing| entries.iter().any(|entry| entry.key == key(thing))).collect()
}

fn pack(storage: &dyn StorageBackend, thing: &str, packed: bool) {
    // Without storage (a full disk, a private window), the list still works until it closes.
    let _ = if packed {
        storage.put(LIST, &key(thing), b"1")
    } else {
        storage.delete(LIST, &key(thing)).map(|_| ())
    };
}

/// Forgets all things in one step.
fn unpack_all(storage: &dyn StorageBackend) {
    let deletes: Vec<StorageWriteOp> = THINGS.iter().map(|thing| StorageWriteOp::Delete { key: key(thing) }).collect();
    let _ = storage.commit_batch(LIST, &deletes);
}

#[component]
pub fn PackingList(storage: Arc<dyn StorageBackend>) -> impl View {
    let packed = LocalSignal::new(load(&*storage));

    let rows: Vec<AnyView> = THINGS
        .iter()
        .enumerate()
        .map(|(row, &thing)| {
            let storage = Arc::clone(&storage);
            AnyView::new(view! {
                Checkbox(
                    label: thing,
                    test_id: format!("pack-{row}"),
                    checked: move || if packed.get()[row] { CheckboxState::Checked } else { CheckboxState::Unchecked },
                    on_change: move |on: bool| {
                        let mut all = packed.peek();
                        all[row] = on;
                        packed.set(all);
                        pack(&*storage, thing, on);
                    },
                )
            })
        })
        .collect();

    view! {
        Node(style: TypedStyle::col().width_px(260.0).gap(14.0)) {
            Text(
                move || {
                    let left = packed.get().iter().filter(|&&packed| !packed).count();
                    match left {
                        0 => "Ready to go".to_owned(),
                        1 => "1 thing to pack".to_owned(),
                        _ => format!("{left} things to pack"),
                    }
                },
                test_id: "pack-left",
                style: move || TypedStyle::new().font_size(17.0).font_weight(600).color(use_theme().text.primary),
            ) {}
            {rows}
            Button(
                label: "Unpack all",
                test_id: "pack-reset",
                size: ButtonSize::Sm,
                variant: ButtonVariant::Secondary,
                disabled: move || !packed.get().contains(&true),
                on_press: move |()| {
                    packed.set(vec![false; THINGS.len()]);
                    unpack_all(&*storage);
                },
            )
        }
    }
}
// endregion: demo

pub(super) fn source() -> &'static str {
    region(include_str!("storage.rs"), "demo")
}

#[component]
pub fn ModuleStorageDemo() -> impl View {
    #[cfg(all(target_arch = "wasm32", feature = "web"))]
    let storage: Arc<dyn StorageBackend> = Arc::new(nativeview_storage_web::BrowserStorage::new());
    #[cfg(not(all(target_arch = "wasm32", feature = "web")))]
    let storage: Arc<dyn StorageBackend> = Arc::new(nativeview_storage::MemoryStorage::new());
    DemoPanel::new("pg-mod-storage-root").demo(PackingList::new(storage)).build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_is_there_the_next_time() {
        let storage = nativeview_storage::MemoryStorage::new();
        assert_eq!(load(&storage), [false; 5], "an empty storage");
        pack(&storage, "Charger", true);
        pack(&storage, "Book", true);
        pack(&storage, "Book", false);
        assert_eq!(load(&storage), [false, false, true, false, false]);
        unpack_all(&storage);
        assert_eq!(load(&storage), [false; 5]);
    }
}
