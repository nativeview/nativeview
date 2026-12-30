use super::*;

#[test]
fn all_aria_roles_map_exhaustively_and_deterministically() {
    let all_roles = [
        (AriaRole::Button, Role::Button),
        (AriaRole::Link, Role::Link),
        (AriaRole::Heading, Role::Heading),
        (AriaRole::Text, Role::Label),
        (AriaRole::Image, Role::Image),
        (AriaRole::TextBox, Role::TextInput),
        (AriaRole::SearchBox, Role::SearchInput),
        (AriaRole::ScrollArea, Role::ScrollView),
        (AriaRole::Checkbox, Role::CheckBox),
        (AriaRole::Switch, Role::Switch),
        (AriaRole::Radio, Role::RadioButton),
        (AriaRole::Slider, Role::Slider),
        (AriaRole::Tab, Role::Tab),
        (AriaRole::TabList, Role::TabList),
        (AriaRole::TabPanel, Role::TabPanel),
        (AriaRole::Dialog, Role::Dialog),
        (AriaRole::AlertDialog, Role::AlertDialog),
        (AriaRole::Alert, Role::Alert),
        (AriaRole::Status, Role::Status),
        (AriaRole::Tooltip, Role::Tooltip),
        (AriaRole::Navigation, Role::Navigation),
        (AriaRole::Main, Role::Main),
        (AriaRole::Article, Role::Article),
        (AriaRole::Complementary, Role::Complementary),
        (AriaRole::Banner, Role::Banner),
        (AriaRole::ContentInfo, Role::ContentInfo),
        (AriaRole::Form, Role::Form),
        (AriaRole::Region, Role::Region),
        (AriaRole::Group, Role::Group),
        (AriaRole::List, Role::List),
        (AriaRole::ListItem, Role::ListItem),
        (AriaRole::ListBox, Role::ListBox),
        (AriaRole::Option, Role::ListBoxOption),
        (AriaRole::Menu, Role::Menu),
        (AriaRole::MenuItem, Role::MenuItem),
        (AriaRole::Separator, Role::Splitter),
        (AriaRole::Presentation, Role::GenericContainer),
        (AriaRole::Table, Role::Table),
        (AriaRole::Row, Role::Row),
        (AriaRole::Cell, Role::Cell),
        (AriaRole::ColumnHeader, Role::ColumnHeader),
        (AriaRole::RowHeader, Role::RowHeader),
        (AriaRole::Code, Role::Code),
        (AriaRole::CodeBlock, Role::Code),
        (AriaRole::ProgressBar, Role::ProgressIndicator),
        (AriaRole::ComboBox, Role::ComboBox),
        (AriaRole::Grid, Role::Grid),
        (AriaRole::GridCell, Role::GridCell),
        (AriaRole::RadioGroup, Role::RadioGroup),
        (AriaRole::Meter, Role::Meter),
        (AriaRole::Tree, Role::Tree),
        (AriaRole::TreeItem, Role::TreeItem),
        (AriaRole::TreeGrid, Role::TreeGrid),
    ];
    assert_eq!(all_roles.len(), 53);
    for (aria, expected) in all_roles {
        assert_eq!(aria_role_to_accesskit(aria), expected);
    }
}

#[test]
fn role_matrix_maps_every_aria_role_input_kind_and_implicit_table_to_expected_roles() {
    use nativeview_engine::semantics::resolve_semantic_role;

    // Explicit expectations: (`accesskit::Role` emitted, ARIA role seen by semantic queries).
    let explicit: [(AriaRole, Role, Option<AriaRole>); 53] = [
        (AriaRole::Button, Role::Button, Some(AriaRole::Button)),
        (AriaRole::Link, Role::Link, Some(AriaRole::Link)),
        (AriaRole::Heading, Role::Heading, Some(AriaRole::Heading)),
        (AriaRole::Text, Role::Label, Some(AriaRole::Text)),
        (AriaRole::Image, Role::Image, Some(AriaRole::Image)),
        (AriaRole::TextBox, Role::TextInput, Some(AriaRole::TextBox)),
        (AriaRole::SearchBox, Role::SearchInput, Some(AriaRole::SearchBox)),
        (AriaRole::ScrollArea, Role::ScrollView, Some(AriaRole::ScrollArea)),
        (AriaRole::Checkbox, Role::CheckBox, Some(AriaRole::Checkbox)),
        (AriaRole::Switch, Role::Switch, Some(AriaRole::Switch)),
        (AriaRole::Radio, Role::RadioButton, Some(AriaRole::Radio)),
        (AriaRole::Slider, Role::Slider, Some(AriaRole::Slider)),
        (AriaRole::Tab, Role::Tab, Some(AriaRole::Tab)),
        (AriaRole::TabList, Role::TabList, Some(AriaRole::TabList)),
        (AriaRole::TabPanel, Role::TabPanel, Some(AriaRole::TabPanel)),
        (AriaRole::Dialog, Role::Dialog, Some(AriaRole::Dialog)),
        (AriaRole::AlertDialog, Role::AlertDialog, Some(AriaRole::AlertDialog)),
        (AriaRole::Alert, Role::Alert, Some(AriaRole::Alert)),
        (AriaRole::Status, Role::Status, Some(AriaRole::Status)),
        (AriaRole::Tooltip, Role::Tooltip, Some(AriaRole::Tooltip)),
        (AriaRole::Navigation, Role::Navigation, Some(AriaRole::Navigation)),
        (AriaRole::Main, Role::Main, Some(AriaRole::Main)),
        (AriaRole::Article, Role::Article, Some(AriaRole::Article)),
        (AriaRole::Complementary, Role::Complementary, Some(AriaRole::Complementary)),
        (AriaRole::Banner, Role::Banner, Some(AriaRole::Banner)),
        (AriaRole::ContentInfo, Role::ContentInfo, Some(AriaRole::ContentInfo)),
        (AriaRole::Form, Role::Form, Some(AriaRole::Form)),
        (AriaRole::Region, Role::Region, Some(AriaRole::Region)),
        (AriaRole::Group, Role::Group, Some(AriaRole::Group)),
        (AriaRole::List, Role::List, Some(AriaRole::List)),
        (AriaRole::ListItem, Role::ListItem, Some(AriaRole::ListItem)),
        (AriaRole::ListBox, Role::ListBox, Some(AriaRole::ListBox)),
        (AriaRole::Option, Role::ListBoxOption, Some(AriaRole::Option)),
        (AriaRole::Menu, Role::Menu, Some(AriaRole::Menu)),
        (AriaRole::MenuItem, Role::MenuItem, Some(AriaRole::MenuItem)),
        (AriaRole::Separator, Role::Splitter, Some(AriaRole::Separator)),
        (AriaRole::Presentation, Role::GenericContainer, None),
        (AriaRole::Table, Role::Table, Some(AriaRole::Table)),
        (AriaRole::Row, Role::Row, Some(AriaRole::Row)),
        (AriaRole::Cell, Role::Cell, Some(AriaRole::Cell)),
        (AriaRole::ColumnHeader, Role::ColumnHeader, Some(AriaRole::ColumnHeader)),
        (AriaRole::RowHeader, Role::RowHeader, Some(AriaRole::RowHeader)),
        (AriaRole::Code, Role::Code, Some(AriaRole::Code)),
        (AriaRole::CodeBlock, Role::Code, Some(AriaRole::CodeBlock)),
        (AriaRole::ProgressBar, Role::ProgressIndicator, Some(AriaRole::ProgressBar)),
        (AriaRole::ComboBox, Role::ComboBox, Some(AriaRole::ComboBox)),
        (AriaRole::Grid, Role::Grid, Some(AriaRole::Grid)),
        (AriaRole::GridCell, Role::GridCell, Some(AriaRole::GridCell)),
        (AriaRole::RadioGroup, Role::RadioGroup, Some(AriaRole::RadioGroup)),
        (AriaRole::Meter, Role::Meter, Some(AriaRole::Meter)),
        (AriaRole::Tree, Role::Tree, Some(AriaRole::Tree)),
        (AriaRole::TreeItem, Role::TreeItem, Some(AriaRole::TreeItem)),
        (AriaRole::TreeGrid, Role::TreeGrid, Some(AriaRole::TreeGrid)),
    ];
    let text_box = Some(AriaRole::TextBox);
    let input_kinds = [
        (InputKind::Text, Role::TextInput, text_box),
        (InputKind::Email, Role::EmailInput, text_box),
        (InputKind::Password, Role::PasswordInput, text_box),
        (InputKind::Tel, Role::PhoneNumberInput, text_box),
        (InputKind::Url, Role::UrlInput, text_box),
        (InputKind::Number, Role::NumberInput, text_box),
        (InputKind::Search, Role::SearchInput, Some(AriaRole::SearchBox)),
        (InputKind::Date, Role::DateInput, text_box),
        (InputKind::Time, Role::TimeInput, text_box),
    ];

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut cases: Vec<(NodeId, Role, Option<AriaRole>)> = Vec::new();
    let hidden_input;
    {
        let mut tx = store.tx();
        for (role, expected, aria) in explicit {
            let n = tx.create();
            tx.edit::<Accessibility>(n).role(Some(role));
            cases.push((n, expected, aria));
        }
        for (kind, expected, aria) in input_kinds {
            let n = tx.create();
            tx.edit::<TextInput>(n).input_kind(kind);
            tx.edit::<Accessibility>(n).role(aria);
            cases.push((n, expected, aria));
        }
        // `InputKind::Hidden` is absent from the AccessKit tree.
        hidden_input = tx.create();
        tx.edit::<TextInput>(hidden_input).input_kind(InputKind::Hidden);
        tx.edit::<Layout>(hidden_input).display(Display::None);

        let multi = tx.create();
        tx.edit::<TextInput>(multi).multiline(true);
        tx.edit::<Accessibility>(multi).role(Some(AriaRole::TextBox));
        cases.push((multi, Role::MultilineTextInput, text_box));

        // A secure input stays a password field even under an explicit `Presentation` role.
        let sec_pres = tx.create();
        tx.edit::<TextInput>(sec_pres).secure(true);
        tx.edit::<Accessibility>(sec_pres).role(Some(AriaRole::Presentation));
        cases.push((sec_pres, Role::PasswordInput, None));

        let link = tx.create();
        tx.edit::<Accessibility>(link).role(Some(AriaRole::Link));
        cases.push((link, Role::Link, Some(AriaRole::Link)));

        let img = tx.create();
        tx.edit::<Accessibility>(img)
            .role(Some(AriaRole::Image))
            .label("alt");
        cases.push((img, Role::Image, Some(AriaRole::Image)));

        let scroll = tx.create();
        tx.edit::<Scroll>(scroll);
        cases.push((scroll, Role::ScrollView, Some(AriaRole::ScrollArea)));

        let txt = tx.create();
        tx.edit::<TextContent>(txt).text("plain");
        cases.push((txt, Role::Label, Some(AriaRole::Text)));

        // Paragraph refinement: text root with a semantic inline link child.
        let para = tx.create();
        tx.edit::<TextContent>(para).text("prefix ");
        let inline_link = tx.create();
        tx.edit::<Layout>(inline_link).display(Display::Inline);
        tx.edit::<Accessibility>(inline_link).role(Some(AriaRole::Link));
        tx.edit::<TextContent>(inline_link).text("click");
        tx.set_children(para, &[inline_link]);
        cases.push((para, Role::Paragraph, Some(AriaRole::Text)));

        let press = tx.create();
        tx.edit::<Interaction>(press).listen(InteractionEvent::Press);
        cases.push((press, Role::Button, Some(AriaRole::Button)));

        // WAI-ARIA 1.2 §5.2.8.1: a focusable `Presentation` falls back to its implicit role.
        let focusable_pres = tx.create();
        tx.edit::<Accessibility>(focusable_pres).role(Some(AriaRole::Presentation));
        tx.edit::<Interaction>(focusable_pres)
            .focusable(true)
            .listen(InteractionEvent::Press);
        cases.push((focusable_pres, Role::Button, Some(AriaRole::Button)));

        let non_focusable_pres = tx.create();
        tx.edit::<Accessibility>(non_focusable_pres).role(Some(AriaRole::Presentation));
        tx.edit::<Interaction>(non_focusable_pres).listen(InteractionEvent::Press);
        cases.push((non_focusable_pres, Role::GenericContainer, None));

        let generic = tx.create();
        cases.push((generic, Role::GenericContainer, None));

        let mut children: Vec<NodeId> = cases.iter().map(|&(n, _, _)| n).collect();
        children.push(hidden_input);
        tx.set_children(NodeId::ROOT, &children);
        tx.commit_into(&mut changes);
    }
    assert_eq!(cases.len(), 53 + 9 + 11);

    assert_eq!(crate::resolve_node_role(&store, NodeId::ROOT), Role::Window);
    assert_eq!(resolve_semantic_role(&store, NodeId::ROOT), None);
    assert_eq!(crate::resolve_node_role(&store, hidden_input), Role::TextInput);
    assert_eq!(resolve_semantic_role(&store, hidden_input), None);
    for &(nid, role, aria) in &cases {
        assert_eq!(crate::resolve_node_role(&store, nid), role, "accesskit role of {nid:?}");
        assert_eq!(resolve_semantic_role(&store, nid), aria, "semantic query role of {nid:?}");
    }

    // Tree level: every emitted AccessKit node carries the expected role.
    let mut bridge = AccessKitTreeBridge::new();
    let update = bridge.build_full_tree_update(&store, &MapGeo::new(1.0), "Roles");
    let by_id: HashMap<_, _> = update.nodes.into_iter().collect();
    assert_eq!(by_id[&bridge.encode_store_node_id(NodeId::ROOT)].role(), Role::Window);
    assert!(!by_id.contains_key(&bridge.encode_store_node_id(hidden_input)));
    for &(nid, role, _) in &cases {
        let node = by_id
            .get(&bridge.encode_store_node_id(nid))
            .unwrap_or_else(|| panic!("{nid:?} missing from the AccessKit tree"));
        assert_eq!(node.role(), role, "emitted AccessKit role of {nid:?}");
    }
}

#[test]
fn full_tree_emits_aria_attrs_relations_password_masking_and_omits_hidden_subtrees() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (heading, label_node, desc_node, slider, password, hidden_a11y, hidden_display, link) = {
        let mut tx = store.tx();
        let heading = tx.create();
        tx.edit::<Accessibility>(heading)
            .role(Some(AriaRole::Heading))
            .level(Some(2));
        tx.edit::<TextContent>(heading).text("Settings");

        let label_node = tx.create();
        tx.edit::<DebugId>(label_node).id("vol-label");
        tx.edit::<TextContent>(label_node).text("Volume");

        let desc_node = tx.create();
        tx.edit::<DebugId>(desc_node).id("vol-desc");
        tx.edit::<TextContent>(desc_node).text("Adjust output level");

        let slider = tx.create();
        tx.edit::<Accessibility>(slider)
            .role(Some(AriaRole::Slider))
            .orientation(Some(AriaOrientation::Horizontal))
            .live(Some(AriaLive::Polite))
            .autocomplete(Some(AriaAutoComplete::List))
            .has_popup(Some(AriaHasPopup::Listbox))
            .checked(Some(AriaTriState::Mixed))
            .selected(Some(AriaTriState::True))
            .expanded(Some(AriaTriState::False))
            .invalid(true)
            .busy(true)
            .multiselectable(true)
            .modal(true)
            .value_now(Some(42.0))
            .value_min(Some(0.0))
            .value_max(Some(100.0))
            .hint("Drag or use arrows")
            .relations(Some(&AriaRelations {
                controls: "vol-desc".into(),
                labelled_by: "vol-label".into(),
                described_by: "vol-desc".into(),
                active_descendant: "vol-label".into(),
                owns: "vol-desc vol-label".into(),
            }));
        tx.edit::<Interaction>(slider).focusable(true);

        let password = tx.create();
        tx.edit::<TextInput>(password)
            .secure(true)
            .placeholder("Enter secret")
            .required(true)
            .value("s3cr€t");

        let hidden_a11y = tx.create();
        let hidden_a11y_child = tx.create();
        tx.edit::<Accessibility>(hidden_a11y).hidden(true);
        tx.edit::<TextContent>(hidden_a11y_child).text("Secret aria-hidden");
        tx.set_children(hidden_a11y, &[hidden_a11y_child]);

        let hidden_display = tx.create();
        let hidden_display_child = tx.create();
        tx.edit::<Layout>(hidden_display).display(Display::None);
        tx.edit::<TextContent>(hidden_display_child).text("Secret display-none");
        tx.set_children(hidden_display, &[hidden_display_child]);

        let link = tx.create();
        tx.edit::<Accessibility>(link)
            .role(Some(AriaRole::Link))
            .current(Some(AriaCurrent::Page))
            .label("Docs icon");

        tx.set_children(
            NodeId::ROOT,
            &[
                heading,
                label_node,
                desc_node,
                slider,
                password,
                hidden_a11y,
                hidden_display,
                link,
            ],
        );
        tx.commit_into(&mut changes);
        (
            heading,
            label_node,
            desc_node,
            slider,
            password,
            hidden_a11y,
            hidden_display,
            link,
        )
    };

    let mut geo = MapGeo::new(2.0);
    geo.rects.insert(
        NodeId::ROOT,
        LayoutRect { x: 0.0, y: 0.0, width: 400.0, height: 300.0 },
    );
    geo.rects.insert(
        password,
        LayoutRect { x: 10.0, y: 50.0, width: 200.0, height: 32.0 },
    );
    geo.focused = Some(password);
    // Select `"3cr€"` (bytes 1..7 -> char indices 1..5 in `"s3cr€t"`).
    geo.selections.insert(password, (1, 7));

    let mut bridge = AccessKitTreeBridge::new();
    let update = bridge.build_full_tree_update(&store, &geo, "Prefs Window");
    assert!(update.tree.is_some());
    assert_eq!(update.tree_id, TreeId::ROOT);
    assert_eq!(update.focus, bridge.encode_store_node_id(password));

    let by_id: HashMap<_, _> = update.nodes.into_iter().collect();
    let root = &by_id[&bridge.encode_store_node_id(NodeId::ROOT)];
    assert_eq!(root.role(), Role::Window);
    assert_eq!(root.label(), Some("Prefs Window"));
    assert_eq!(root.transform(), Some(&Affine::scale(2.0)));
    assert!(!root.children().contains(&bridge.encode_store_node_id(hidden_a11y)));
    assert!(!root.children().contains(&bridge.encode_store_node_id(hidden_display)));
    assert!(!by_id.contains_key(&bridge.encode_store_node_id(hidden_a11y)));
    assert!(!by_id.contains_key(&bridge.encode_store_node_id(hidden_display)));

    // Heading: aria-level=2 -> AccessKit 0-based level=1.
    let h = &by_id[&bridge.encode_store_node_id(heading)];
    assert_eq!(h.role(), Role::Heading);
    assert_eq!(h.level(), Some(1));
    assert_eq!(h.label(), Some("Settings"));

    // Label: text content goes in `value()`, NOT `label()`.
    let lbl = &by_id[&bridge.encode_store_node_id(label_node)];
    assert_eq!(lbl.role(), Role::Label);
    assert_eq!(lbl.value(), Some("Volume"));
    assert_eq!(lbl.label(), None);

    // Slider: all ARIA attributes & resolved AriaRelations.
    let sl = &by_id[&bridge.encode_store_node_id(slider)];
    assert_eq!(sl.role(), Role::Slider);
    assert_eq!(sl.orientation(), Some(Orientation::Horizontal));
    assert_eq!(sl.live(), Some(Live::Polite));
    assert_eq!(sl.auto_complete(), Some(AutoComplete::List));
    assert_eq!(sl.has_popup(), Some(HasPopup::Listbox));
    assert_eq!(sl.toggled(), Some(Toggled::Mixed));
    assert_eq!(sl.is_selected(), Some(true));
    assert_eq!(sl.is_expanded(), Some(false));
    assert_eq!(sl.invalid(), Some(Invalid::True));
    assert!(sl.is_busy());
    assert!(sl.is_multiselectable());
    assert!(sl.is_modal());
    assert_eq!(sl.numeric_value(), Some(42.0));
    assert_eq!(sl.min_numeric_value(), Some(0.0));
    assert_eq!(sl.max_numeric_value(), Some(100.0));
    assert_eq!(sl.description(), Some("Drag or use arrows"));
    assert_eq!(sl.labelled_by(), &[bridge.encode_store_node_id(label_node)]);
    assert_eq!(sl.described_by(), &[bridge.encode_store_node_id(desc_node)]);
    assert_eq!(sl.controls(), &[bridge.encode_store_node_id(desc_node)]);
    assert_eq!(sl.active_descendant(), Some(bridge.encode_store_node_id(label_node)));
    assert_eq!(sl.owns(), &[desc_node, label_node].map(|node| bridge.encode_store_node_id(node)));
    assert!(sl.supports_action(Action::Increment));
    assert!(sl.supports_action(Action::Decrement));

    // Link: role + aria-current.
    let lnk = &by_id[&bridge.encode_store_node_id(link)];
    assert_eq!(lnk.role(), Role::Link);
    assert_eq!(lnk.aria_current(), Some(accesskit::AriaCurrent::Page));

    // Multi-frame clear-back: clearing `current` on `link` transitions `aria_current()` to `None`.
    let mut clear_changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Accessibility>(link).current(None);
        tx.commit_into(&mut clear_changes);
    }
    let cleared = bridge
        .sync_changes(&store, &clear_changes, &geo, "Prefs Window", false)
        .expect("clearing aria-current must produce an incremental tree update");
    let cleared_map: HashMap<_, _> = cleared.nodes.into_iter().collect();
    let lnk_cleared = &cleared_map[&bridge.encode_store_node_id(link)];
    assert_eq!(lnk_cleared.role(), Role::Link);
    assert_eq!(lnk_cleared.aria_current(), None);

    // PasswordInput: NEVER leaks plaintext; emits bullet mask + synthetic TextRun + selection!
    let pw = &by_id[&bridge.encode_store_node_id(password)];
    assert_eq!(pw.role(), Role::PasswordInput);
    assert_eq!(pw.value(), Some("••••••"));
    assert_eq!(pw.placeholder(), Some("Enter secret"));
    assert!(pw.is_required());
    assert!(pw.supports_action(Action::SetValue));
    assert!(pw.supports_action(Action::ReplaceSelectedText));
    let run_id = encode_text_run_id(bridge.epoch(), password);
    assert_eq!(pw.children(), &[run_id]);
    let run = &by_id[&run_id];
    assert_eq!(run.role(), Role::TextRun);
    assert_eq!(run.value(), Some("••••••"));
    assert_eq!(run.character_lengths(), &[3, 3, 3, 3, 3, 3]);
    assert_eq!(
        run.character_lengths().iter().map(|&n| usize::from(n)).sum::<usize>(),
        run.value().expect("text run value").len()
    );
    assert_eq!(
        pw.text_selection(),
        Some(&TextSelection {
            anchor: TextPosition { node: run_id, character_index: 1 },
            focus: TextPosition { node: run_id, character_index: 5 },
        })
    );

    // Link with ARIA role and label.
    let lnk = &by_id[&bridge.encode_store_node_id(link)];
    assert_eq!(lnk.role(), Role::Link);
    assert_eq!(lnk.label(), Some("Docs icon"));
    assert!(lnk.supports_action(Action::Click));
}

#[test]
fn accessibility_required_projects_without_text_input_row_and_clears_back() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let field_node;
    {
        let mut tx = store.tx();
        field_node = tx.create();
        tx.append_child(NodeId::ROOT, field_node);
        tx.edit::<Accessibility>(field_node)
            .role(Some(AriaRole::ComboBox))
            .label("Country")
            .required(true);
        tx.commit_into(&mut changes);
    }

    let mut geo = MapGeo::new(1.0);
    geo.rects.insert(
        NodeId::ROOT,
        LayoutRect { x: 0.0, y: 0.0, width: 600.0, height: 400.0 },
    );
    geo.rects.insert(
        field_node,
        LayoutRect { x: 10.0, y: 10.0, width: 200.0, height: 32.0 },
    );

    let mut bridge = AccessKitTreeBridge::new();
    let initial = bridge.build_full_tree_update(&store, &geo, "Form");
    let by_id: HashMap<_, _> = initial.nodes.into_iter().collect();
    let node = &by_id[&bridge.encode_store_node_id(field_node)];
    assert!(
        node.is_required(),
        "Accessibility::required(true) must project to AccessKit without a TextInput row"
    );

    // Clearing Accessibility::required transitions node.is_required() back to false.
    let mut clear_changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Accessibility>(field_node).required(false);
        tx.commit_into(&mut clear_changes);
    }
    let cleared = bridge
        .sync_changes(&store, &clear_changes, &geo, "Form", false)
        .expect("clearing required produces incremental update");
    let cleared_map: HashMap<_, _> = cleared.nodes.into_iter().collect();
    assert!(!cleared_map[&bridge.encode_store_node_id(field_node)].is_required());
}

