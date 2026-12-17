//! Comprehensive regression tests covering all 18 M4-A adversarial review findings.

use crate::common;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use common::UiHarness;
use nativeview_abi::{EventBatchBuf, EventFlags, InteractionEvent, SurfaceId, TimestampUs};
use nativeview_i18n::{CalendarDate, LocaleId};
use nativeview_image::{read_image_src, Image as ImageTable, ImageSrc, ImageSrcView};
use nativeview_linking::Link as LinkTable;
use nativeview_reactive::{LocalSignal, Signal};
use nativeview_tables::tables::{Interaction, Layout};
use nativeview_ui::components::tooltip::merge_aria_describedby;
use nativeview_ui::prelude::*;
use nativeview_view::{table_fn, view, ModifierList, Node, Text};
use nativeview_web_html::{
    DataAttrList, HtmlDataAttrs, HtmlForm, HtmlSemantics, PopoverAction, SemanticElement,
};

fn d(y: i32, m: u8, day: u8) -> CalendarDate {
    CalendarDate::new(y, m, day).expect("valid date")
}

/// #1: Updating an existing keyed item in `RadioGroup`, `DropdownMenu`, `Select`, `Combobox`, and
/// `Accordion` updates rendered text, disabled state, and event guards in-place.
#[test]
fn for_lists_update_keyed_items_reactively_across_all_five_components() {
    let mut h = UiHarness::new(|| {
        let radio_opts = LocalSignal::new(vec![
            ListOption::new("r1", "Radio Old"),
            ListOption::new("r2", "Radio Two"),
        ]);
        let menu_items = LocalSignal::new(vec![MenuItem::new("m1", "Menu Old")]);
        let select_opts = LocalSignal::new(vec![ListOption::new("s1", "Select Old")]);
        let combo_opts = LocalSignal::new(vec![ComboboxOption::new("c1", "Combo Old")]);
        let acc_items = LocalSignal::new(vec![AccordionItem::new("a1", "Acc Old", "Body Old")]);

        let radio_sel = LocalSignal::new(String::new());
        let menu_sel = LocalSignal::new(String::new());
        let select_val = LocalSignal::new(Option::<String>::None);
        let combo_sel = LocalSignal::new(Vec::<String>::new());

        let radio_log = Text(move || radio_sel.get()).test_id("radio-log");
        let menu_log = Text(move || menu_sel.get()).test_id("menu-log");
        let select_log = Text(move || select_val.get().unwrap_or_default()).test_id("select-log");
        let combo_log = Text(move || combo_sel.with(|v| v.join(","))).test_id("combo-log");
        let mutate_btn = Node::new()
            .test_id("mutate-all")
            .on_press(move |_| {
                radio_opts.set(vec![
                    ListOption::new("r1", "Radio New").disabled(true),
                    ListOption::new("r2", "Radio Two"),
                ]);
                menu_items.set(vec![
                    MenuItem::new("m1", "Menu New").disabled(true).destructive(true),
                ]);
                select_opts.set(vec![ListOption::new("s1", "Select New").disabled(true)]);
                combo_opts.set(vec![ComboboxOption::new("c1", "Combo New").disabled(true)]);
                acc_items.set(vec![
                    AccordionItem::new("a1", "Acc New", "Body New").disabled(true),
                ]);
            })
            .child(Text("Mutate"));

        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Col {
                    {mutate_btn}
                    {radio_log}
                    {menu_log}
                    {select_log}
                    {combo_log}
                    RadioGroup(
                        test_id: "rg",
                        options: radio_opts,
                        on_change: move |v: String| radio_sel.set(v),
                    )
                    DropdownMenu(
                        test_id: "dd",
                        open: true,
                        trigger_label: "Menu",
                        items: menu_items,
                        on_select: move |id: String| menu_sel.set(id),
                    )
                    Select(
                        test_id: "sel",
                        options: select_opts,
                        value: select_val,
                        on_change: move |v: String| select_val.set(Some(v)),
                    )
                    Combobox(
                        test_id: "cb",
                        options: combo_opts,
                        selected: combo_sel,
                        on_change: move |v: Vec<String>| combo_sel.set(v),
                    )
                    Accordion(
                        test_id: "acc",
                        items: acc_items,
                    )
                }
            }
        }
    });

    // Open Select and Combobox popups so their keyed options mount before mutation.
    h.press("sel-trigger");
    h.press("cb-input");

    assert_eq!(h.text_of("rg-r1"), "Radio Old");
    assert_eq!(h.raw_bool(h.find("rg-r1"), "disabled"), Some(false));
    assert_eq!(h.text_of("dd-item-m1"), "Menu Old");
    assert_eq!(h.raw_bool(h.find("dd-item-m1"), "disabled"), Some(false));
    assert_eq!(h.text_of("sel-option-s1"), "Select Old");
    assert_eq!(h.raw_bool(h.find("sel-option-s1"), "disabled"), Some(false));
    assert_eq!(h.text_of("cb-option-c1"), "Combo Old");
    assert_eq!(h.raw_bool(h.find("cb-option-c1"), "disabled"), Some(false));
    assert_eq!(h.accessible_text_of("acc-item-a1-summary"), "Acc Old");
    assert_eq!(h.text_of("acc-item-a1-content"), "Body Old");
    assert_eq!(
        h.raw_bool(h.find("acc-item-a1-summary"), "disabled"),
        Some(false)
    );

    // Mutate every keyed item's label/summary/content + disabled flag in-place.
    h.press("mutate-all");

    assert_eq!(h.text_of("rg-r1"), "Radio New");
    assert_eq!(h.raw_str(h.find("rg-r1"), "accessibilityLabel"), Some("Radio New"));
    assert_eq!(h.raw_bool(h.find("rg-r1"), "disabled"), Some(true));
    let mut dis_radio = EventBatchBuf::new();
    h.push_press(&mut dis_radio, "rg-r1");
    assert!(!h.dispatch_events(dis_radio.as_validated()));
    assert_eq!(h.text_of("radio-log"), "", "disabled radio must not select");

    assert_eq!(h.text_of("dd-item-m1"), "Menu New");
    assert_eq!(h.raw_bool(h.find("dd-item-m1"), "disabled"), Some(true));
    let mut dis_menu = EventBatchBuf::new();
    h.push_press(&mut dis_menu, "dd-item-m1");
    assert!(!h.dispatch_events(dis_menu.as_validated()));
    assert_eq!(h.text_of("menu-log"), "", "disabled menu item must not select");

    assert_eq!(h.text_of("sel-option-s1"), "Select New");
    assert_eq!(h.raw_bool(h.find("sel-option-s1"), "disabled"), Some(true));
    h.press("sel-option-s1");
    assert_eq!(h.text_of("select-log"), "", "disabled select option must not commit");

    assert_eq!(h.text_of("cb-option-c1"), "Combo New");
    assert_eq!(h.raw_bool(h.find("cb-option-c1"), "disabled"), Some(true));
    h.press("cb-option-c1");
    assert_eq!(h.text_of("combo-log"), "", "disabled combobox option must not select");

    assert_eq!(h.accessible_text_of("acc-item-a1-summary"), "Acc New");
    assert_eq!(h.text_of("acc-item-a1-content"), "Body New");
    assert_eq!(
        h.raw_bool(h.find("acc-item-a1-summary"), "disabled"),
        Some(true)
    );
    h.press("acc-item-a1-summary");
    assert_eq!(
        h.raw_bool(h.find("acc-item-a1"), "open"),
        Some(false),
        "disabled accordion item must not open"
    );
}

/// #2: `Dialog`, `Sheet`, and `BottomSheet` preserve caller `with: ModifierList` across
/// open -> close -> reopen cycles.
#[test]
fn dialog_sheet_and_bottom_sheet_preserve_with_modifiers_across_reopen() {
    let mut h = UiHarness::new(|| {
        let open = Signal::new(true);
        let toggle = Node::new()
            .test_id("toggle")
            .on_press(move |_| open.set(!open.peek()))
            .child(Text("Toggle"));
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Col {
                    {toggle}
                    Dialog(
                        open: open,
                        test_id: "dlg",
                        with: ModifierList::new().with(link_href_modifier("nv://dlg")),
                    ) {
                        Text("Dialog Body")
                    }
                    Sheet(
                        open: open,
                        test_id: "sh",
                        with: ModifierList::new().with(link_href_modifier("nv://sh")),
                    ) {
                        Text("Sheet Body")
                    }
                    BottomSheet(
                        open: open,
                        test_id: "bs",
                        with: ModifierList::new().with(link_href_modifier("nv://bs")),
                    ) {
                        Text("BottomSheet Body")
                    }
                }
            }
        }
    });

    let assert_has_link = |h: &UiHarness, tid: &str, expected_href: &str| {
        let node = h.find(tid);
        let store = h.surface.store();
        let owner = if store.has::<LinkTable>(node) {
            node
        } else {
            store.parent(node).expect("wrapper parent")
        };
        let row = store
            .try_row::<LinkTable>(owner)
            .unwrap_or_else(|| panic!("expected Link modifier for {tid}"));
        assert_eq!(row.href(), expected_href);
    };

    // 1st open.
    assert_has_link(&h, "dlg", "nv://dlg");
    assert_has_link(&h, "sh", "nv://sh");
    assert_has_link(&h, "bs", "nv://bs");

    // Close -> overlays unmount.
    h.press("toggle");
    assert!(h.maybe_find("dlg").is_none());
    assert!(h.maybe_find("sh").is_none());
    assert!(h.maybe_find("bs").is_none());

    // 2nd open -> caller `with` modifiers must still be present!
    h.press("toggle");
    assert_has_link(&h, "dlg", "nv://dlg");
    assert_has_link(&h, "sh", "nv://sh");
    assert_has_link(&h, "bs", "nv://bs");
}

/// #3: `DatePicker` and `DateRangePicker` reactively sync `min_date`, `max_date`, and `today`.
#[test]
fn date_picker_and_range_picker_sync_reactive_constraints_and_today() {
    let mut h = UiHarness::new(|| {
        let min_sig = LocalSignal::new(Some(d(2024, 2, 1)));
        let max_sig = LocalSignal::new(Some(d(2024, 2, 28)));
        let today_sig = LocalSignal::new(Some(d(2024, 2, 10)));
        let picked = LocalSignal::new(Option::<CalendarDate>::None);
        let range_picked = LocalSignal::new(Option::<DateRange>::None);

        let tighten = Node::new()
            .test_id("tighten")
            .on_press(move |_| {
                min_sig.set(Some(d(2024, 2, 15)));
                max_sig.set(Some(d(2024, 2, 20)));
                today_sig.set(Some(d(2024, 2, 18)));
            })
            .child(Text("Tighten"));
        let out = Text(move || {
            picked
                .get()
                .map(|dt| format!("{:04}-{:02}-{:02}", dt.year, dt.month, dt.day))
                .unwrap_or_default()
        })
        .test_id("picked-out");
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Col {
                    {tighten}
                    {out}
                    DatePicker(
                        test_id: "dp",
                        locale: LocaleId::parse("en-US").unwrap(),
                        default_open: true,
                        today: today_sig,
                        min_date: min_sig,
                        max_date: max_sig,
                        on_change: move |v: Option<CalendarDate>| picked.set(v),
                    )
                    DateRangePicker(
                        test_id: "drp",
                        locale: LocaleId::parse("en-US").unwrap(),
                        default_open: true,
                        today: today_sig,
                        min_date: min_sig,
                        max_date: max_sig,
                        on_change: move |v: Option<DateRange>| range_picked.set(v),
                    )
                }
            }
        }
    });

    assert_eq!(h.raw_str(h.find("dp-cell-2024-02-10"), "data-today"), Some("true"));
    assert_eq!(h.raw_str(h.find("dp-cell-2024-02-12"), "ariaDisabled"), Some("false"));
    assert_eq!(h.raw_str(h.find("drp-cell-2024-02-12"), "ariaDisabled"), Some("false"));

    // Tighten bounds reactively -> Feb 12 & Feb 25 become disabled; today moves to Feb 18.
    h.press("tighten");
    assert_eq!(h.raw_str(h.find("dp-cell-2024-02-12"), "ariaDisabled"), Some("true"));
    assert_eq!(h.raw_str(h.find("dp-cell-2024-02-25"), "ariaDisabled"), Some("true"));
    assert_eq!(h.raw_str(h.find("dp-cell-2024-02-18"), "data-today"), Some("true"));
    assert_eq!(h.raw_str(h.find("dp-cell-2024-02-10"), "data-today"), Some("false"));

    assert_eq!(h.raw_str(h.find("drp-cell-2024-02-12"), "ariaDisabled"), Some("true"));
    assert_eq!(h.raw_str(h.find("drp-cell-2024-02-25"), "ariaDisabled"), Some("true"));
    assert_eq!(h.raw_str(h.find("drp-cell-2024-02-18"), "data-today"), Some("true"));

    // Pressing newly-disabled date must not select it.
    h.press("dp-cell-2024-02-12");
    assert_eq!(h.text_of("picked-out"), "");
    // Pressing an in-bounds date still selects it.
    h.press("dp-cell-2024-02-18");
    assert_eq!(h.text_of("picked-out"), "2024-02-18");
}

/// #4 & #7: Clearing `popovertargetaction` preserves other `HtmlSemantics` fields, and clearing
/// `Form` `action`/`target` writes empty strings to `HtmlForm`.
#[test]
fn html_invoker_preserves_html_semantics_and_form_clears_action_target() {
    let mut h = UiHarness::new(|| {
        let pop_act = LocalSignal::new(Some("show".to_owned()));
        let form_act = LocalSignal::new(Some("/submit".to_owned()));
        let form_tgt = LocalSignal::new(Some("nv-sink".to_owned()));

        let clear = Node::new()
            .test_id("clear")
            .on_press(move |_| {
                pop_act.set(None);
                form_act.set(None);
                form_tgt.set(None);
            })
            .child(Text("Clear"));
        let keep_button_sem = ModifierList::new().with(table_fn(|tx, node| {
            tx.edit::<HtmlSemantics>(node)
                .element(Some(SemanticElement::Button));
        }));
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Col {
                    {clear}
                    Button(
                        test_id: "inv-btn",
                        popovertarget: "menu-1",
                        popovertargetaction: pop_act,
                        with: keep_button_sem,
                    ) {
                        Text("Invoke")
                    }
                    Form(
                        test_id: "dyn-form",
                        action: form_act,
                        target: form_tgt,
                    ) {
                        Text("Body")
                    }
                }
            }
        }
    });

    let btn = h.find("inv-btn");
    let sem_before = h.surface.store().try_row::<HtmlSemantics>(btn).expect("sem");
    assert_eq!(sem_before.element(), Some(SemanticElement::Button));
    assert_eq!(sem_before.popover_action(), Some(PopoverAction::Show));

    let form = h.find("dyn-form");
    let f_before = h.surface.store().try_row::<HtmlForm>(form).expect("form");
    assert_eq!(f_before.action(), "/submit");
    assert_eq!(f_before.target(), "nv-sink");

    h.press("clear");

    let sem_after = h
        .surface
        .store()
        .try_row::<HtmlSemantics>(btn)
        .expect("HtmlSemantics must stay attached when element is still set");
    assert_eq!(sem_after.element(), Some(SemanticElement::Button));
    assert_eq!(sem_after.popover_action(), None);

    let f_after = h.surface.store().try_row::<HtmlForm>(form).expect("form");
    assert_eq!(f_after.action(), "");
    assert_eq!(f_after.target(), "");
}

/// #5 & #12: Controlled `TabsRoot` and `Disclosure` do not diverge when parent vetoes `on_change`.
#[test]
fn controlled_tabs_and_disclosure_respect_parent_veto() {
    let mut h = UiHarness::new(|| {
        let tab_requests = LocalSignal::new(Vec::<String>::new());
        let disc_requests = LocalSignal::new(Vec::<bool>::new());

        let tab_log = Text(move || tab_requests.with(|v| v.join(","))).test_id("tab-log");
        let disc_log = Text(move || {
            disc_requests.with(|v| {
                v.iter()
                    .map(|b| if *b { "1" } else { "0" })
                    .collect::<Vec<_>>()
                    .join(",")
            })
        })
        .test_id("disc-log");

        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Col {
                    {tab_log}
                    {disc_log}
                    TabsRoot(
                        test_id: "tabs",
                        value: "a",
                        on_change: move |next: String| {
                            // Veto: record request without updating `value`.
                            tab_requests.with_mut(|v| v.push(next));
                        },
                    ) {
                        TabList {
                            TabTrigger(value: "a", test_id: "tab-a") { Text("A") }
                            TabTrigger(value: "b", test_id: "tab-b") { Text("B") }
                        }
                        TabPanel(value: "a", test_id: "panel-a") { Text("Panel A") }
                        TabPanel(value: "b", test_id: "panel-b") { Text("Panel B") }
                    }
                    Disclosure(
                        test_id: "disc",
                        summary: "Details",
                        open: false,
                        on_open_change: move |next: bool| {
                            // Veto: record request without updating `open`.
                            disc_requests.with_mut(|v| v.push(next));
                        },
                    ) {
                        Text("Secret")
                    }
                }
            }
        }
    });

    h.press("tab-b");
    h.keydown("tab-a", "ArrowRight", false);
    assert_eq!(h.text_of("tab-log"), "b,b");
    assert_eq!(h.raw_str(h.find("tab-a"), "ariaSelected"), Some("true"));
    assert_eq!(h.raw_str(h.find("tab-b"), "ariaSelected"), Some("false"));
    assert!(h.maybe_find("panel-a").is_some());
    assert!(h.maybe_find("panel-b").is_none());

    h.press("disc-summary");
    assert_eq!(h.text_of("disc-log"), "1");
    assert_eq!(h.raw_str(h.find("disc-summary"), "ariaExpanded"), Some("false"));
    assert_eq!(h.raw_str(h.find("disc-content"), "data-nv-open"), Some("false"));
}

/// #6: `BottomSheet` stays open and restores its detent height when parent vetoes `on_dismiss`.
#[test]
fn bottom_sheet_stays_open_at_detent_when_parent_vetoes_dismiss() {
    let mut h = UiHarness::new(|| {
        let dismiss_count = Signal::new(0u32);
        let count_txt = Text(move || dismiss_count.get().to_string()).test_id("dismiss-count");
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Col {
                    {count_txt}
                    BottomSheet(
                        open: true,
                        test_id: "bs",
                        initial_detent: 0usize,
                        viewport_height: 800.0f32,
                        on_dismiss: move |()| dismiss_count.update(|c| *c += 1),
                    ) {
                        Text("Content")
                    }
                }
            }
        }
    });

    // Initial height is Peek (0.25 * 800 = 200px).
    let sheet = h.find("bs");
    assert_eq!(
        h.surface.store().try_row::<Layout>(sheet).unwrap().height().value(),
        200.0
    );

    // 1. Vetoed close custom event keeps sheet open at 200px (NOT collapsed to 0px).
    h.custom("bs", "close", false);
    assert_eq!(h.text_of("dismiss-count"), "1");
    assert_eq!(
        h.surface.store().try_row::<Layout>(h.find("bs")).unwrap().height().value(),
        200.0
    );

    // 2. Vetoed ArrowDown dismiss from lowest detent keeps sheet open at 200px.
    h.keydown("bs-handle", "ArrowDown", false);
    assert_eq!(h.text_of("dismiss-count"), "2");
    assert_eq!(
        h.surface.store().try_row::<Layout>(h.find("bs")).unwrap().height().value(),
        200.0
    );

    // 3. Sheet remains interactive after veto: ArrowUp snaps to Half (0.50 * 800 = 400px).
    h.keydown("bs-handle", "ArrowUp", false);
    assert_eq!(
        h.surface.store().try_row::<Layout>(h.find("bs")).unwrap().height().value(),
        400.0
    );
}

/// #8: `Image::src` reacts to live `LocalSignal<ImageSrc>` and `LocalSignal<String>` updates.
#[test]
fn image_src_updates_reactively() {
    let mut h = UiHarness::new(|| {
        let src_sig = LocalSignal::new(ImageSrc::from("https://example.com/a.png"));
        let str_sig = LocalSignal::new(String::from("https://example.com/1.png"));
        let swap = Node::new()
            .test_id("swap-img")
            .on_press(move |_| {
                src_sig.set(ImageSrc::from("https://example.com/b.png"));
                str_sig.set(String::new());
            })
            .child(Text("Swap"));
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Col {
                    {swap}
                    Image(test_id: "img-src", src: src_sig)
                    Image(test_id: "img-str", src: str_sig)
                }
            }
        }
    });

    let img_a = h.find("img-src");
    let img_b = h.find("img-str");
    assert_eq!(
        read_image_src(h.surface.store(), h.surface.store().try_row::<ImageTable>(img_a).unwrap().src()),
        Some(ImageSrcView::Url("https://example.com/a.png"))
    );
    assert_eq!(
        read_image_src(h.surface.store(), h.surface.store().try_row::<ImageTable>(img_b).unwrap().src()),
        Some(ImageSrcView::Url("https://example.com/1.png"))
    );

    h.press("swap-img");
    assert_eq!(
        read_image_src(h.surface.store(), h.surface.store().try_row::<ImageTable>(img_a).unwrap().src()),
        Some(ImageSrcView::Url("https://example.com/b.png"))
    );
    assert_eq!(
        read_image_src(h.surface.store(), h.surface.store().try_row::<ImageTable>(img_b).unwrap().src()),
        None
    );
}

/// #9: `Switch` blocks same-batch disable+press races, and `Checkbox` supports `ToggleAction`
/// parity (table-only omits `Press` listener; dual-mode fires on press/Space and respects `disabled`).
#[test]
fn switch_runtime_disabled_guard_and_checkbox_action_parity() {
    let mut h = UiHarness::new(|| {
        let sw_disabled = Signal::new(false);
        let sw_fires = Signal::new(0u32);
        let cb_checked = LocalSignal::new(CheckboxState::Unchecked);
        let cb_disabled = Signal::new(false);
        let cb_log = LocalSignal::new(Vec::<bool>::new());

        let disable_sw = Node::new()
            .test_id("disable-sw")
            .on_press(move |_| sw_disabled.set(true))
            .child(Text("Disable"));
        let disable_cb = Node::new()
            .test_id("disable-cb")
            .on_press(move |_| cb_disabled.set(true))
            .child(Text("Disable CB"));
        let sw_txt = Text(move || sw_fires.get().to_string()).test_id("sw-fires");
        let cb_txt = Text(move || {
            cb_log.with(|v| v.iter().map(|b| if *b { "1" } else { "0" }).collect::<Vec<_>>().join(","))
        })
        .test_id("cb-log");

        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Col {
                    {disable_sw}
                    {disable_cb}
                    {sw_txt}
                    {cb_txt}
                    Switch(
                        test_id: "sw",
                        checked: false,
                        disabled: sw_disabled,
                        on_change: move |_: bool| sw_fires.update(|c| *c += 1),
                    )
                    Checkbox(
                        test_id: "cb-inert",
                        checked: CheckboxState::Unchecked,
                        action: ToggleAction::from_modifier(link_href_modifier("nv://cb-inert")),
                    )
                    Checkbox(
                        test_id: "cb-dual",
                        checked: cb_checked,
                        disabled: cb_disabled,
                        action: ToggleAction::new(
                            link_href_modifier("nv://cb-dual"),
                            move |next: bool| {
                                cb_checked.set(CheckboxState::from(next));
                                cb_log.with_mut(|v| v.push(next));
                            },
                        ),
                    )
                }
            }
        }
    });

    // Same-batch disable + press on Switch must NOT fire `on_change`.
    let mut batch = EventBatchBuf::new();
    h.push_press(&mut batch, "disable-sw");
    h.push_press(&mut batch, "sw");
    h.dispatch(&batch);
    assert_eq!(h.text_of("sw-fires"), "0");

    // Table-only Checkbox attaches modifier and keeps `InteractionEvent::Press` unsubscribed.
    let inert_id = h.find("cb-inert");
    assert_eq!(
        h.surface.store().try_row::<LinkTable>(inert_id).unwrap().href(),
        "nv://cb-inert"
    );
    assert!(
        !h.surface
            .store()
            .try_row::<Interaction>(inert_id)
            .unwrap()
            .listeners()
            .contains(InteractionEvent::Press)
    );

    // Dual-mode Checkbox fires on Press and Space, then detaches listeners when disabled.
    h.press("cb-dual");
    h.keydown("cb-dual", " ", false);
    assert_eq!(h.text_of("cb-log"), "1,0");
    // Same-batch disable + press on Checkbox must also NOT fire.
    let mut cb_batch = EventBatchBuf::new();
    h.push_press(&mut cb_batch, "disable-cb");
    h.push_press(&mut cb_batch, "cb-dual");
    h.dispatch(&cb_batch);
    assert_eq!(h.text_of("cb-log"), "1,0");
    // After commit, disabled Checkbox has no Press listener attached.
    let mut disabled_press = EventBatchBuf::new();
    h.push_press(&mut disabled_press, "cb-dual");
    assert!(!h.dispatch_events(disabled_press.as_validated()));
    assert_eq!(h.text_of("cb-log"), "1,0");
}

/// #10 & #11: `Form` preserves `persist_key` on `Some -> None` controller swap, `use_form_value`
/// restores drafts on controller swap, and `RangeSlider` emits `on_change` once for dual drafts.
#[test]
fn form_controller_swap_restores_drafts_and_range_slider_emits_once() {
    let mut storage1 = MemoryFormDraftStorage::new();
    let fields1 = [
        ("lo".to_owned(), "25".to_owned()),
        ("hi".to_owned(), "75".to_owned()),
    ]
    .into_iter()
    .collect();
    storage1
        .save_draft("f1", &nativeview_ui::encode_form_draft(&fields1).unwrap())
        .unwrap();

    let mut storage2 = MemoryFormDraftStorage::new();
    let fields2 = [("choice".to_owned(), "opt_b".to_owned())]
        .into_iter()
        .collect();
    storage2
        .save_draft("f2", &nativeview_ui::encode_form_draft(&fields2).unwrap())
        .unwrap();

    let range_emissions = Rc::new(RefCell::new(Vec::<(f64, f64)>::new()));
    let range_emissions_cb = Rc::clone(&range_emissions);

    let mut h = UiHarness::new(move || {
        let choice_val = LocalSignal::new(Option::<String>::None);
        let range_val = LocalSignal::new((10.0f64, 90.0f64));
        let fallback_key_out = LocalSignal::new(String::new());
        let ctrl1 = LocalSignal::new(FormController::with_persistence("f1", storage1.clone()));
        let ctrl2 = LocalSignal::new(FormController::with_persistence("f2", storage2.clone()));
        let active_ctrl = LocalSignal::new(Some(ctrl1));

        let swap_to_2 = Node::new()
            .test_id("swap-2")
            .on_press(move |_| active_ctrl.set(Some(ctrl2)))
            .child(Text("Swap 2"));
        let swap_to_none = Node::new()
            .test_id("swap-none")
            .on_press(move |_| active_ctrl.set(None))
            .child(Text("Swap None"));

        let choice_txt =
            Text(move || choice_val.get().unwrap_or_default()).test_id("choice-out");
        let key_txt = Text(move || fallback_key_out.get()).test_id("key-out");

        let probe = move || {
            if let Some(c) = use_form_context() {
                let k = c.with(|fc| fc.persist_key().unwrap_or("").to_owned());
                fallback_key_out.set_if_changed(k);
            }
        };

        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Col {
                    {swap_to_2}
                    {swap_to_none}
                    {choice_txt}
                    {key_txt}
                    Form(
                        test_id: "swap-form",
                        persist_key: "fallback-key",
                        controller: active_ctrl,
                    ) {
                        {
                            // Keep a reactive probe reading `use_form_context()` persist_key.
                            Text(move || {
                                probe();
                                String::new()
                            })
                        }
                        RangeSlider(
                            test_id: "rs",
                            low: move || range_val.get().0,
                            high: move || range_val.get().1,
                            low_name: "lo",
                            high_name: "hi",
                            on_change: move |pair: (f64, f64)| {
                                range_emissions_cb.borrow_mut().push(pair);
                                range_val.set(pair);
                            },
                        )
                        Select(
                            test_id: "choice-sel",
                            name: "choice",
                            options: vec![
                                ListOption::new("opt_a", "A"),
                                ListOption::new("opt_b", "B"),
                            ],
                            value: choice_val,
                            on_change: move |v: String| choice_val.set(Some(v)),
                        )
                    }
                }
            }
        }
    });

    // Effects queued during initial mount execute on the next render cycle.
    h.render();

    // #11: RangeSlider must fire `on_change` ONCE with the combined `(25.0, 75.0)` pair.
    assert_eq!(
        *range_emissions.borrow(),
        vec![(25.0, 75.0)],
        "dual draft restoration must emit combined pair once, never half-restored"
    );

    // #10a: Swapping controller to `ctrl2` restores `choice` draft via `use_form_value`.
    h.press("swap-2");
    assert_eq!(h.text_of("choice-out"), "opt_b");

    // #10b: Swapping controller `Some -> None` falls back to controller keeping `persist_key`.
    h.press("swap-none");
    assert_eq!(h.text_of("key-out"), "fallback-key");
}

/// #14, #16, #17, #18: ARIA describedby dedupe, overlay/layout keyboard activation & modifier
/// guards, `TableCell` numeric toggle preserving caller `HtmlDataAttrs`, and `ThemeProvider`
/// untracked mount.
#[test]
fn describedby_keyboard_parity_table_cell_data_attrs_and_theme_provider() {
    assert_eq!(
        merge_aria_describedby(Some("  err-1   err-1  help-2 ".to_owned()), None),
        Some("err-1 help-2".to_owned())
    );

    let theme_child_mounts = Rc::new(Cell::new(0u32));
    let mounts_inner = Rc::clone(&theme_child_mounts);

    let mut h = UiHarness::new(move || {
        let dlg_open = Signal::new(false);
        let numeric = Signal::new(true);
        let theme_sig = LocalSignal::new(Theme::LIGHT);
        let parent_keys = LocalSignal::new(Vec::<String>::new());

        let toggle_num = Node::new()
            .test_id("toggle-num")
            .on_press(move |_| numeric.set(!numeric.peek()))
            .child(Text("Toggle Num"));
        let toggle_theme = Node::new()
            .test_id("toggle-theme")
            .on_press(move |_| theme_sig.set(Theme::DARK))
            .child(Text("Dark"));
        let parent_log = Text(move || parent_keys.with(|v| v.join(","))).test_id("parent-keys");
        let dlg_state = Text(move || dlg_open.get().to_string()).test_id("dlg-state");

        let custom_data = ModifierList::new().with(table_fn(|tx, node| {
            let list = DataAttrList::from_pairs(vec![("custom".to_owned(), "keep".to_owned())]);
            tx.edit::<HtmlDataAttrs>(node).entries(Some(&list));
        }));

        let mount_probe = {
            mounts_inner.set(mounts_inner.get() + 1);
            Text("probe")
        };

        Node::new()
            .on_key(InteractionEvent::KeyDown, move |cx| {
                let k = cx.event().key().to_owned();
                parent_keys.with_mut(|v| v.push(k));
            })
            .child(view! {
                ThemeProvider(theme: theme_sig) {
                    Col {
                        {mount_probe}
                        {toggle_num}
                        {toggle_theme}
                        {parent_log}
                        {dlg_state}
                        Dialog(
                            open: dlg_open,
                            test_id: "kb-dlg",
                            trigger_label: "Open",
                            close_label: "Close",
                            on_open_change: move |next: bool| dlg_open.set(next),
                        ) {
                            Text("Dialog")
                        }
                        Disclosure(test_id: "kb-disc", summary: "Summary") {
                            Text("Body")
                        }
                        TabsRoot(test_id: "kb-tabs", default_value: "t1") {
                            TabList {
                                TabTrigger(value: "t1", test_id: "kb-t1") { Text("T1") }
                                TabTrigger(value: "t2", test_id: "kb-t2") { Text("T2") }
                            }
                        }
                        Table {
                            TableBody {
                                TableRow {
                                    TableCell(
                                        test_id: "num-cell",
                                        numeric: numeric,
                                        with: custom_data,
                                    ) {
                                        Text("42")
                                    }
                                }
                            }
                        }
                    }
                }
            })
    });

    // #16a: Dialog trigger Enter opens, close button Space closes, neither leaks to parent.
    h.keydown("kb-dlg-trigger", "Enter", false);
    assert_eq!(h.text_of("dlg-state"), "true");
    h.keydown("kb-dlg-close", " ", false);
    assert_eq!(h.text_of("dlg-state"), "false");
    assert_eq!(h.text_of("parent-keys"), "");

    // #16b: Disclosure & TabTrigger stop propagation on Enter/ArrowRight, and ignore Ctrl+Enter.
    h.keydown("kb-disc-summary", "Enter", false);
    assert_eq!(h.raw_bool(h.find("kb-disc"), "open"), Some(true));
    assert_eq!(h.text_of("parent-keys"), "");

    // Ctrl+Enter on Disclosure must be ignored (not toggle) and bubble to parent.
    let mut ctrl_enter = EventBatchBuf::new();
    let disc_sum = h.find("kb-disc-summary");
    let ts = TimestampUs(h.next_ts());
    ctrl_enter.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: disc_sum, timestamp: ts, key: "Enter", code: "Enter", flags: EventFlags::from_modifiers(false, true, false, false, false), key_code: 13 });
    h.dispatch(&ctrl_enter);
    assert_eq!(h.raw_bool(h.find("kb-disc"), "open"), Some(true));
    assert_eq!(h.text_of("parent-keys"), "Enter");

    h.keydown("kb-t1", "ArrowRight", false);
    assert_eq!(h.raw_str(h.find("kb-t2"), "ariaSelected"), Some("true"));
    assert_eq!(h.text_of("parent-keys"), "Enter", "TabTrigger arrow must stop propagation");

    // #17: TableCell numeric true -> false preserves caller `data-custom="keep"`.
    let cell = h.find("num-cell");
    assert_eq!(h.raw_str(cell, "data-nv-numeric"), Some("true"));
    assert_eq!(h.raw_str(cell, "data-custom"), Some("keep"));
    h.press("toggle-num");
    assert_eq!(h.raw_str(cell, "data-nv-numeric"), None);
    assert_eq!(h.raw_str(cell, "data-custom"), Some("keep"));

    // #18: ThemeProvider theme update propagates without remounting children.
    assert_eq!(theme_child_mounts.get(), 1);
    h.press("toggle-theme");
    assert_eq!(theme_child_mounts.get(), 1);
}
