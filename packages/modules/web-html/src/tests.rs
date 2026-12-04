use super::*;
use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_store::{ChangeSet, NodeId, NodeStore};

#[test]
fn web_html_and_html5_tables_roundtrip() {
    register_web_html_tables();
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let n = tx.create();
    tx.set_children(NodeId::ROOT, &[n]);
    tx.edit::<WebHtml>(n)
        .tag("article")
        .html("<p>Hello <strong>HTML</strong></p>");
    tx.edit::<HtmlSemantics>(n)
        .element(Some(SemanticElement::Dialog))
        .open(true)
        .closed_by(Some(ClosedBy::CloseRequest))
        .popover(Some(PopoverMode::Auto));
    tx.edit::<HtmlInvoker>(n)
        .command("show-modal")
        .command_for("dlg-1")
        .popover_target("pop-1");
    tx.edit::<HtmlForm>(n)
        .action("/submit")
        .method(Some(FormMethod::Post))
        .enctype(Some(FormEnctype::Multipart))
        .novalidate(true)
        .listen(HtmlFormEvent::Submit);
    tx.edit::<HtmlFormControl>(n)
        .name("email")
        .button_type(Some(ButtonType::Submit));
    tx.edit::<HtmlTableCell>(n)
        .scope(Some(TableCellScope::Col))
        .colspan(2)
        .rowspan(3)
        .headers("hdr-1")
        .abbr("Short");
    tx.edit::<HtmlDataAttrs>(n)
        .entries(Some(&DataAttrList::from_pairs(vec![
            ("data-state".into(), "open".into()),
            ("data-x".into(), "42".into()),
        ])));
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    assert_eq!(store.try_row::<WebHtml>(n).unwrap().tag(), "article");
    assert!(store.try_row::<HtmlSemantics>(n).unwrap().open());
    assert_eq!(
        store.try_row::<HtmlInvoker>(n).unwrap().command(),
        "show-modal"
    );
    let form = store.try_row::<HtmlForm>(n).unwrap();
    assert!(form.novalidate());
    assert!(form.listeners().contains(HtmlFormEvent::Submit));
    assert_eq!(HtmlForm::DESC.events_word, 0);

    let mut batch = EventBatchBuf::new();
    batch.push_form_submit(SurfaceId::ROOT, n, TimestampUs(7), "payload");
    let ev = batch.as_validated().get(0).unwrap();
    assert_eq!(html_form_event(&ev), Some(HtmlFormEvent::Submit));
    assert_eq!(ev.text(), "payload");

    assert_eq!(
        store.try_row::<HtmlFormControl>(n).unwrap().button_type(),
        Some(ButtonType::Submit)
    );
    let tc = store.try_row::<HtmlTableCell>(n).unwrap();
    assert_eq!(tc.scope(), Some(TableCellScope::Col));
    assert_eq!(tc.colspan(), 2);
    assert_eq!(tc.rowspan(), 3);
    assert_eq!(tc.headers(), "hdr-1");
    assert_eq!(tc.abbr(), "Short");
    assert_eq!(SemanticElement::Caption as u8, 29);
    assert_eq!(SemanticElement::Colgroup as u8, 30);
    assert_eq!(SemanticElement::Col as u8, 31);
    assert_eq!(SemanticElement::Caption.as_html_tag(), "caption");
    assert_eq!(SemanticElement::Colgroup.as_html_tag(), "colgroup");
    assert_eq!(SemanticElement::Col.as_html_tag(), "col");

    let list = store
        .resource::<DataAttrList>(store.try_row::<HtmlDataAttrs>(n).unwrap().entries())
        .unwrap();
    assert_eq!(list.len(), 2);
    let pairs: Vec<(&str, &str)> = list.iter().collect();
    assert_eq!(pairs, vec![("data-state", "open"), ("data-x", "42")]);

    let orig = DataAttrList::from_pairs(vec![
        ("data-state".into(), "open".into()),
        ("data-x".into(), "42".into()),
    ]);
    let mut words = Vec::new();
    assert!(orig.write_words(&mut words));
    let vw = nativeview_store::ValidatedWords::<DataAttrList>::try_new(&words).unwrap();
    let rebuilt = DataAttrList::from_pairs(
        DataAttrList::view(vw)
            .iter()
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect(),
    );
    assert_eq!(rebuilt, orig);
    assert!(!DataAttrList::validate(&[]));
    assert!(!DataAttrList::validate(&[0x7FFF_FFFF]));
}
