//! Integration tests for `AttachmentPicker`, `AttachmentList`, `AttachmentItem`, and
//! `AttachmentStatus` (empty state, interactive callbacks, keyboard activation, reactive updates,
//! Web SSR output, and WCAG AA contrast).

mod common;

use std::cell::RefCell;
use std::rc::Rc;

use common::UiHarness;
use nativeview_backend_web::WebBackend;
use nativeview_reactive::LocalSignal;
use nativeview_tables::tables::TextContent;
use nativeview_ui::audit::text_contrast_violations;
use nativeview_ui::{AttachmentItem, AttachmentPicker, AttachmentStatus, Theme, ThemeProvider};
use nativeview_view::view;

fn collect_texts(h: &UiHarness) -> Vec<String> {
    let store = h.surface.store();
    store
        .live_nodes()
        .filter_map(|id| store.try_row::<TextContent>(id).map(|t| t.text().to_owned()))
        .collect()
}

#[test]
fn renders_empty_state_and_invokes_pick_remove_select_callbacks() {
    let picked = Rc::new(RefCell::new(0usize));
    let removed = Rc::new(RefCell::new(Vec::<String>::new()));
    let selected = Rc::new(RefCell::new(Vec::<String>::new()));
    let items_holder: Rc<RefCell<Option<LocalSignal<Vec<AttachmentItem>>>>> =
        Rc::new(RefCell::new(None));

    let picked_cb = Rc::clone(&picked);
    let removed_cb = Rc::clone(&removed);
    let selected_cb = Rc::clone(&selected);
    let holder_in = Rc::clone(&items_holder);

    let mut h = UiHarness::new(move || {
        let items = LocalSignal::new(Vec::<AttachmentItem>::new());
        *holder_in.borrow_mut() = Some(items);
        let p = Rc::clone(&picked_cb);
        let r = Rc::clone(&removed_cb);
        let s = Rc::clone(&selected_cb);
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                AttachmentPicker(
                    test_id: "doc-picker",
                    title: "Legal Documents",
                    add_label: "Attach file",
                    items: move || items.get(),
                    on_pick: move |()| *p.borrow_mut() += 1,
                    on_remove: move |id: String| r.borrow_mut().push(id),
                    on_select: move |id: String| s.borrow_mut().push(id),
                )
            }
        }
    });

    let empty_texts = collect_texts(&h);
    assert!(empty_texts.iter().any(|t| t == "Legal Documents"));
    assert!(empty_texts.iter().any(|t| t == "Attach file"));
    assert!(empty_texts.iter().any(|t| t == "No attachments yet"));
    let _ = h.find("attachment-list-empty");

    // Pointer press & keyboard Enter on Add button invoke `on_pick`
    h.press("attachment-picker-add");
    assert_eq!(*picked.borrow(), 1);
    h.keydown("attachment-picker-add", "Enter", false);
    assert_eq!(*picked.borrow(), 2);

    // Populate all four statuses reactively
    let items = items_holder.borrow().expect("items signal initialized");
    h.surface.in_root_scope(|| {
        items.set(vec![
            AttachmentItem::new("a1", "Kaufvertrag.pdf")
                .with_kind_label("PDF")
                .with_meta_label("2 pages · OCR")
                .with_status(AttachmentStatus::Ready),
            AttachmentItem::new("a2", "Anlage.docx")
                .with_kind_label("DOCX")
                .with_status(AttachmentStatus::Extracting),
            AttachmentItem::new("a3", "Scan.png")
                .with_kind_label("IMAGE")
                .with_status(AttachmentStatus::Error("Corrupt PNG header".into())),
            AttachmentItem::new("a4", "Notiz.txt")
                .with_kind_label("TEXT")
                .with_status(AttachmentStatus::Pending),
        ]);
    });
    h.render();

    let texts = collect_texts(&h);
    assert!(texts.iter().any(|t| t == "Kaufvertrag.pdf"));
    assert!(texts.iter().any(|t| t == "2 pages · OCR"));
    assert!(texts.iter().any(|t| t == "Extracting..."));
    assert!(texts.iter().any(|t| t == "Corrupt PNG header"));
    assert!(texts.iter().any(|t| t == "Pending"));
    assert!(texts.iter().any(|t| t == "4"));

    // Select & remove callbacks receive exact item IDs
    h.press("attachment-select-a1");
    assert_eq!(*selected.borrow(), vec!["a1".to_owned()]);

    h.press("attachment-remove-a3");
    assert_eq!(*removed.borrow(), vec!["a3".to_owned()]);

    // Web SSR renders semantic structure and attachment content
    let mut web = WebBackend::new();
    nativeview_web_html_web::register_web_html_systems(web.table_registry_mut());
    nativeview_button_web::register(web.table_registry_mut());
    let ssr = web.render_ssr(h.surface.store());
    assert!(ssr.html.contains("Kaufvertrag.pdf"), "{}", ssr.html);
    assert!(ssr.html.contains("Corrupt PNG header"), "{}", ssr.html);
    assert!(ssr.html.contains("<button"), "{}", ssr.html);
}

#[test]
fn passes_wcag_aa_contrast_in_light_and_dark_themes() {
    for theme in [Theme::LIGHT, Theme::DARK] {
        let sample = vec![
            AttachmentItem::new("1", "Vertrag.pdf")
                .with_kind_label("PDF")
                .with_meta_label("3 pages")
                .with_status(AttachmentStatus::Ready),
            AttachmentItem::new("2", "Scan.png")
                .with_kind_label("IMAGE")
                .with_status(AttachmentStatus::Extracting),
            AttachmentItem::new("3", "Broken.docx")
                .with_kind_label("DOCX")
                .with_status(AttachmentStatus::Error("Malformed archive".into())),
        ];
        let h = UiHarness::new(move || {
            let s = sample.clone();
            view! {
                ThemeProvider(theme: theme) {
                    AttachmentPicker(
                        items: s,
                        on_pick: move |()| {},
                        on_remove: move |_id: String| {},
                    )
                }
            }
        });

        let violations = text_contrast_violations(h.surface.store(), 4.5);
        assert!(
            violations.is_empty(),
            "WCAG AA contrast violations in theme {:?}: {violations:#?}",
            theme.polarity
        );
    }
}
