use super::*;

fn relative_luminance(c: ColorRgba) -> f64 {
    let chan = |v: u8| {
        let s = f64::from(v) / 255.0;
        if s <= 0.03928 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * chan(c.r) + 0.7152 * chan(c.g) + 0.0722 * chan(c.b)
}

fn contrast_ratio(a: ColorRgba, b: ColorRgba) -> f64 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

#[test]
fn action_strip_wrap_unwrap_move_remove_and_extract_form_lifecycle() {
    let mut h = Harness::new(MockEnv::new());
    // Selected is #2 (first sibling with 1 child). Move Up disabled, Move Down enabled.
    h.press("nv-dt-act-move-up");
    assert!(h.take_requests().is_empty(), "first sibling cannot move up");

    h.press("nv-dt-act-move-down");
    let reqs = h.take_requests();
    assert!(reqs.iter().any(|r| matches!(
        r,
        SourceRequest::Edit(SourceEdit {
            change: SourceChange::Move {
                placement: SourcePlacement::After,
                ..
            },
            ..
        })
    )));

    // Wrap & Unwrap on container #2 vs leaf #4.
    h.app.surface().run_in_runtime(|| h.state.select_node(2));
    h.draw();
    h.take_requests();
    h.press("nv-dt-act-wrap");
    assert!(h.take_requests().iter().any(|r| matches!(
        r,
        SourceRequest::Edit(SourceEdit {
            change: SourceChange::Wrap { tag, .. },
            ..
        }) if tag == "Node"
    )));

    h.app.surface().run_in_runtime(|| h.state.select_node(4));
    h.draw();
    h.take_requests();
    h.press("nv-dt-act-unwrap");
    assert!(
        h.take_requests().is_empty(),
        "leaf with 0 children cannot unwrap"
    );

    h.app.surface().run_in_runtime(|| h.state.select_node(2));
    h.draw();
    h.take_requests();
    h.press("nv-dt-act-unwrap");
    assert!(h.take_requests().iter().any(|r| matches!(
        r,
        SourceRequest::Edit(SourceEdit {
            change: SourceChange::Unwrap { force: false },
            ..
        })
    )));

    // Extract form: live PascalCase validation, in-flight lock, error preserving draft, and success.
    h.env.borrow_mut().hold_extract = true;
    h.press("nv-dt-act-extract");
    assert!(h.has("nv-dt-extract-form"));
    h.type_text("nv-dt-extract-input", "badName");
    assert!(h.text("nv-dt-extract-error").contains("uppercase"));
    h.submit("nv-dt-extract-input", "badName");
    assert!(
        h.take_requests().is_empty(),
        "invalid name blocked client-side"
    );

    h.type_text("nv-dt-extract-input", "HeroCard");
    assert!(!h.has("nv-dt-extract-error"));
    h.submit("nv-dt-extract-input", "HeroCard");
    assert!(h.has("nv-dt-extract-pending"));
    assert!(h.text("nv-dt-extract-pending").contains("HeroCard"));
    assert!(h.has("nv-dt-verifying-pill"));
    // Duplicate submit while building must be ignored.
    h.submit("nv-dt-extract-input", "HeroCard");
    assert_eq!(h.take_requests().len(), 1);

    // Simulate compiler error -> unlocks input, preserves draft, shows inline error & rollback banner.
    let err_reply = h.env.borrow_mut().pending_extract_reply.take().unwrap();
    h.app.surface().run_in_runtime(|| {
        err_reply(DevToolsResponse::Error {
            code: 400,
            message: "rolled back: captured variable `title`".into(),
        });
    });
    h.draw();
    assert!(h.has("nv-dt-extract-form"));
    assert!(h.text("nv-dt-extract-error").contains("rolled back"));
    assert!(h.has("nv-dt-rollback-banner"));
    h.press("nv-dt-rollback-dismiss");
    assert!(!h.has("nv-dt-rollback-banner"));

    // Retry and succeed -> form closes and focus_place selects extracted node (#20).
    h.env.borrow_mut().hold_extract = false;
    h.press("nv-dt-extract-submit");
    assert!(!h.has("nv-dt-extract-form"));
    assert_eq!(h.selected(), Some(20));

    // Delete action.
    h.app.surface().run_in_runtime(|| h.state.select_node(4));
    h.draw();
    h.take_requests();
    h.press("nv-dt-act-delete");
    assert!(h.take_requests().iter().any(|r| matches!(
        r,
        SourceRequest::Edit(SourceEdit {
            change: SourceChange::Remove,
            ..
        })
    )));
}

#[test]
fn toolbar_undo_redo_scoped_shortcuts_context_menu_and_input_guards() {
    let mut h = Harness::new(MockEnv::new());
    assert!(h.has("nv-dt-undo") && h.has("nv-dt-redo"));

    // Undo / Redo disabled initially -> clicking sends nothing.
    h.press("nv-dt-undo");
    assert!(h.take_requests().is_empty());

    // Scoped shortcut Cmd+G wraps #2, enabling Undo.
    h.key("nv-devtools-tree-list", "g", EventFlags::MOD_META);
    assert!(h.take_requests().iter().any(|r| matches!(
        r,
        SourceRequest::Edit(SourceEdit {
            change: SourceChange::Wrap { .. },
            ..
        })
    )));

    // Toolbar Undo & Redo chips work.
    h.press("nv-dt-undo");
    assert!(
        h.take_requests()
            .iter()
            .any(|r| matches!(r, SourceRequest::Undo))
    );
    h.press("nv-dt-redo");
    assert!(
        h.take_requests()
            .iter()
            .any(|r| matches!(r, SourceRequest::Redo))
    );

    // Keyboard Undo (Cmd+Z) and Redo (Cmd+Shift+Z & Ctrl+Y).
    h.key("nv-devtools-tree-list", "z", EventFlags::MOD_META);
    assert!(
        h.take_requests()
            .iter()
            .any(|r| matches!(r, SourceRequest::Undo))
    );
    h.key(
        "nv-devtools-tree-list",
        "z",
        EventFlags::MOD_META | EventFlags::MOD_SHIFT,
    );
    assert!(
        h.take_requests()
            .iter()
            .any(|r| matches!(r, SourceRequest::Redo))
    );
    h.key("nv-devtools-tree-list", "z", EventFlags::MOD_CTRL);
    assert!(
        h.take_requests()
            .iter()
            .any(|r| matches!(r, SourceRequest::Undo))
    );
    h.key("nv-devtools-tree-list", "y", EventFlags::MOD_CTRL);
    assert!(
        h.take_requests()
            .iter()
            .any(|r| matches!(r, SourceRequest::Redo))
    );

    // Alt+ArrowDown moves sibling; Cmd+Shift+G unwraps; I opens Insert picker; Escape closes it.
    h.app.surface().run_in_runtime(|| h.state.select_node(2));
    h.draw();
    h.take_requests();
    h.key("nv-devtools-tree-list", "ArrowDown", EventFlags::MOD_ALT);
    assert!(h.take_requests().iter().any(|r| matches!(
        r,
        SourceRequest::Edit(SourceEdit {
            change: SourceChange::Move { .. },
            ..
        })
    )));
    h.app.surface().run_in_runtime(|| h.state.select_node(2));
    h.draw();
    h.take_requests();
    h.key(
        "nv-devtools-tree-list",
        "g",
        EventFlags::MOD_META | EventFlags::MOD_SHIFT,
    );
    assert!(h.take_requests().iter().any(|r| matches!(
        r,
        SourceRequest::Edit(SourceEdit {
            change: SourceChange::Unwrap { .. },
            ..
        })
    )));

    // Shortcuts MUST NOT fire when in_text_input or composing or while an inline edit is active!
    h.key(
        "nv-devtools-tree-list",
        "Backspace",
        EventFlags::IN_TEXT_INPUT,
    );
    h.key("nv-devtools-tree-list", "i", EventFlags::COMPOSING);
    assert!(h.take_requests().is_empty());
    assert!(!h.has("nv-dt-insert-picker"));

    h.app.surface().run_in_runtime(|| {
        h.state
            .begin_edit("nv.visual".into(), "opacity".into(), "1.0".into());
    });
    h.draw();
    h.key("nv-devtools-tree-list", "Backspace", EventFlags::EMPTY);
    assert!(
        h.take_requests().is_empty(),
        "active inline edit blocks Backspace delete"
    );
    h.key("nv-devtools-tree-list", "Escape", EventFlags::EMPTY);
    assert!(
        h.app
            .surface()
            .run_in_runtime(|| h.state.editing.get().is_none())
    );

    // Now `I` opens insert picker, `Escape` closes it, and `Cmd+Alt+C` opens extract form.
    h.key("nv-devtools-tree-list", "i", EventFlags::EMPTY);
    assert!(h.has("nv-dt-insert-picker"));
    h.key("nv-devtools-tree-list", "Escape", EventFlags::EMPTY);
    assert!(!h.has("nv-dt-insert-picker"));
    h.key(
        "nv-devtools-tree-list",
        "c",
        EventFlags::MOD_META | EventFlags::MOD_ALT,
    );
    assert!(h.has("nv-dt-extract-form"));
    h.key("nv-devtools-tree-list", "Escape", EventFlags::EMPTY);
    assert!(!h.has("nv-dt-extract-form"));

    // Context menu: right-clicking row #4 selects it, shows menu, executes Jump to Source, dismisses.
    h.context_menu("nv-dt-row-4", 60.0, 90.0);
    assert_eq!(h.selected(), Some(4));
    assert!(h.has("nv-dt-tree-context-menu"));
    h.press("nv-dt-ctx-jump-source");
    assert!(!h.has("nv-dt-tree-context-menu"));
    assert!(
        h.take_requests()
            .iter()
            .any(|r| matches!(r, SourceRequest::Open(_)))
    );

    // Click outside backdrop dismisses context menu.
    h.context_menu("nv-dt-row-4", 60.0, 90.0);
    assert!(h.has("nv-dt-tree-context-menu"));
    h.press("nv-dt-tree-context-backdrop");
    assert!(!h.has("nv-dt-tree-context-menu"));

    // `report_dev_status` toggles verifying pill & rollback banner.
    h.app.surface().run_in_runtime(|| {
        h.state.report_dev_status("Verifying structure...", false);
    });
    h.draw();
    assert!(h.has("nv-dt-verifying-pill"));
    h.app.surface().run_in_runtime(|| {
        h.state
            .report_dev_status("Check failed; rolled back edit", true);
    });
    h.draw();
    assert!(!h.has("nv-dt-verifying-pill"));
    assert!(h.text("nv-dt-rollback-banner").contains("rolled back"));
}

#[test]
fn disconnected_hides_structural_chrome_and_light_dark_palettes_hold_contrast() {
    let mut env = MockEnv::new();
    env.disconnected = true;
    let h = Harness::new(env);
    assert!(!h.has("nv-dt-structure-bar"));
    assert!(!h.has("nv-dt-undo"));
    assert!(!h.has("nv-dt-redo"));

    // Verify Light and Dark palettes keep readable contrast across structural surfaces & overlays.
    for theme in [&Theme::DARK, &Theme::LIGHT] {
        let p = DevToolsPalette::from_theme(theme);
        assert!(contrast_ratio(p.text, p.bg_subtle) >= 4.5);
        assert!(contrast_ratio(p.text, p.bg_elevated) >= 4.5);
        assert!(contrast_ratio(p.accent_fg, p.accent) >= 4.5);
        assert!(contrast_ratio(p.error, p.bg_subtle) >= 3.0);
    }

    // Exercise Light + Dark rendering with overlays open.
    let mut h_conn = Harness::new(MockEnv::new());
    h_conn.press("nv-dt-act-insert");
    for dark in [true, false] {
        h_conn
            .app
            .surface()
            .run_in_runtime(|| h_conn.state.dark_mode.set(dark));
        h_conn.draw();
        assert!(h_conn.has("nv-dt-insert-picker"));
        assert!(h_conn.has("nv-dt-structure-bar"));
    }
}

#[test]
fn dev_status_channel_holds_verifying_until_pass_and_auto_refreshes_on_rollback() {
    let queue = Rc::new(RefCell::new(Vec::<String>::new()));
    let mut h = Harness::new_with_dev_status(MockEnv::new(), true, Some(Rc::clone(&queue)));

    // Tier-1 Wrap keeps verifying pill active until background check status arrives.
    h.press("nv-dt-act-wrap");
    assert!(
        h.has("nv-dt-verifying-pill"),
        "verifying stays active on DevStatus-enabled host"
    );

    queue.borrow_mut().push("Verifying\u{2026}".into());
    h.app.surface().run_in_runtime(|| h.state.refresh());
    h.draw();
    assert!(h.has("nv-dt-verifying-pill"));

    queue.borrow_mut().push("Background check passed".into());
    h.app.surface().run_in_runtime(|| h.state.refresh());
    h.draw();
    assert!(!h.has("nv-dt-verifying-pill"));
    assert!(!h.has("nv-dt-rollback-banner"));

    // Rollback status auto-detects error without explicit flag and triggers a tree refresh.
    h.press("nv-dt-act-wrap");
    assert!(h.has("nv-dt-verifying-pill"));
    let refreshes_before = h.env.borrow().tree_refreshes;
    h.app.surface().run_in_runtime(|| {
        h.state
            .report_dev_status("Check failed \u{2014} rolled back edit", false);
    });
    h.draw();
    assert!(!h.has("nv-dt-verifying-pill"));
    assert!(h.text("nv-dt-rollback-banner").contains("rolled back"));
    assert!(
        h.env.borrow().tree_refreshes > refreshes_before,
        "rollback status must refresh the tree immediately"
    );
}
