//! Pure DOM decision rules behind the `wasm32` controller: focusability, focus-trap activity,
//! Select activation targets, and multi-pad slot resets.

use nativeview_tv_web::rules::{
    ActivationFacts, BackDialogDismissFacts, BackOverlayRank, BackPlainOverlayFacts,
    FocusableFacts, MAX_GAMEPADS, TrapFacts, UNAVAILABLE_SELECTOR, absent_pad_slots,
    back_overlay_selector, can_dismiss_popover, is_editable, is_hidden_visibility, is_laid_out,
    is_text_like_input_type, non_dialog_overlay_selector, parse_overlay_order, parse_tabindex,
    pick_topmost_back_overlay, should_defer_plain_escape_to_web_html,
    should_synthetically_dismiss_back,
};

fn tag(tag: &str) -> FocusableFacts<'_> {
    FocusableFacts {
        tag,
        ..FocusableFacts::default()
    }
}

#[test]
fn natively_focusable_tags_and_tabindex() {
    for t in ["BUTTON", "SELECT", "TEXTAREA", "SUMMARY", "INPUT"] {
        assert!(tag(t).is_focusable(), "{t}");
    }
    assert!(!tag("A").is_focusable(), "<a> without href");
    assert!(
        FocusableFacts {
            has_href: true,
            ..tag("A")
        }
        .is_focusable()
    );
    assert!(
        !FocusableFacts {
            input_type: "HIDDEN",
            ..tag("INPUT")
        }
        .is_focusable()
    );
    assert!(!tag("DIV").is_focusable(), "plain div needs a tabindex");
    for (tabindex, focusable) in [
        ("0", true),
        (" 3 ", true),
        ("-1", false),
        ("-2", false),
        (" -1 ", false),
        ("garbage", false),
    ] {
        let div = FocusableFacts {
            tabindex: Some(tabindex),
            ..tag("DIV")
        };
        assert_eq!(div.is_focusable(), focusable, "div tabindex={tabindex:?}");
    }
    let button = FocusableFacts {
        tabindex: Some("-1"),
        ..tag("BUTTON")
    };
    assert!(
        !button.is_focusable(),
        "negative tabindex removes native focusability"
    );
    let garbage = FocusableFacts {
        tabindex: Some("x"),
        ..tag("BUTTON")
    };
    assert!(garbage.is_focusable(), "unparsable tabindex is ignored");
    let px = FocusableFacts {
        tabindex: Some("0px"),
        ..tag("DIV")
    };
    assert!(
        px.is_focusable(),
        "the HTML integer parser stops at the first non-digit"
    );
}

#[test]
fn tabindex_follows_the_html_rules_for_parsing_integers() {
    for (raw, parsed) in [
        (" -7", Some(-7)),
        ("0px", Some(0)),
        ("\t\n3 4", Some(3)),
        ("+2", Some(2)),
        ("-1.5", Some(-1)),
        ("007", Some(7)),
        ("-0", Some(0)),
        ("", None),
        ("-", None),
        ("+-1", None),
        ("px0", None),
        ("\u{a0}1", None),
        ("99999999999", None),
        ("-2147483648", Some(i32::MIN)),
    ] {
        assert_eq!(parse_tabindex(Some(raw)), parsed, "{raw:?}");
    }
    assert_eq!(parse_tabindex(None), None);
}

#[test]
fn contenteditable_disabled_aria_disabled_and_inert_are_excluded() {
    for (value, focusable) in [
        ("", true),
        ("true", true),
        ("plaintext-only", true),
        ("false", false),
        (" FALSE ", false),
    ] {
        let div = FocusableFacts {
            contenteditable: Some(value),
            ..tag("DIV")
        };
        assert_eq!(div.is_focusable(), focusable, "contenteditable={value:?}");
        assert_eq!(is_editable(Some(value)), focusable);
    }
    let editable_off_but_tabbable = FocusableFacts {
        contenteditable: Some("false"),
        tabindex: Some("0"),
        ..tag("DIV")
    };
    assert!(
        editable_off_but_tabbable.is_focusable(),
        "tabindex still qualifies it"
    );
    for facts in [
        FocusableFacts {
            disabled: true,
            ..tag("BUTTON")
        },
        FocusableFacts {
            unavailable: true,
            ..tag("BUTTON")
        },
        FocusableFacts {
            disabled: true,
            tabindex: Some("0"),
            ..tag("INPUT")
        },
    ] {
        assert!(!facts.is_focusable(), "{facts:?}");
    }
    assert!(is_hidden_visibility("hidden") && is_hidden_visibility("collapse"));
    assert!(!is_hidden_visibility("visible"));
    for part in ["[inert]", "[hidden]", "[aria-disabled=true]"] {
        assert!(UNAVAILABLE_SELECTOR.split(',').any(|p| p == part), "{part}");
    }
}

#[test]
fn layout_needs_a_box_and_reads_visibility_only_then() {
    let unreachable = || -> bool { unreachable!("computed style read for an element without a box") };
    assert!(!is_laid_out(0.0, 10.0, unreachable));
    assert!(!is_laid_out(10.0, 0.0, unreachable));
    assert!(!is_laid_out(f32::NAN, 10.0, unreachable));
    assert!(is_laid_out(10.0, 10.0, || false));
    assert!(!is_laid_out(10.0, 10.0, || true), "visibility: hidden");
}

fn rendered() -> TrapFacts<'static> {
    TrapFacts {
        laid_out: true,
        ..TrapFacts::default()
    }
}

#[test]
fn traps_must_be_rendered_non_inert_and_modal_or_explicit() {
    let explicit = TrapFacts {
        focus_trap: Some(""),
        ..rendered()
    };
    assert!(explicit.is_active());
    assert!(
        !TrapFacts {
            focus_trap: Some("false"),
            ..rendered()
        }
        .is_active()
    );
    assert!(
        !TrapFacts {
            laid_out: false,
            ..explicit
        }
        .is_active(),
        "display:none / visibility:hidden trap"
    );
    assert!(
        !TrapFacts {
            inert_or_hidden: true,
            ..explicit
        }
        .is_active(),
        "[hidden] / [inert]"
    );

    let dialog = TrapFacts {
        open_dialog: true,
        ..rendered()
    };
    assert!(
        TrapFacts {
            modal: Some(true),
            ..dialog
        }
        .is_active()
    );
    assert!(
        !TrapFacts {
            modal: Some(false),
            ..dialog
        }
        .is_active(),
        "non-modal show()"
    );
    // Legacy engines without `:modal`: `aria-modal` (written by NV for modal dialogs).
    assert!(
        TrapFacts {
            modal: None,
            aria_modal: Some("true"),
            ..dialog
        }
        .is_active()
    );
    assert!(
        !TrapFacts {
            modal: None,
            aria_modal: Some("false"),
            ..dialog
        }
        .is_active()
    );
    assert!(
        !TrapFacts {
            modal: None,
            ..dialog
        }
        .is_active()
    );
    // Modern engine reporting `:modal` false still honors an explicit aria-modal dialog.
    assert!(
        TrapFacts {
            modal: Some(false),
            aria_modal: Some("true"),
            ..dialog
        }
        .is_active()
    );
    assert!(
        !TrapFacts {
            aria_modal: Some("true"),
            ..rendered()
        }
        .is_active(),
        "closed dialog"
    );
    let opted_out_modal = TrapFacts {
        modal: Some(true),
        focus_trap: Some("false"),
        ..dialog
    };
    assert!(
        opted_out_modal.is_active(),
        "a modal dialog makes the rest inert anyway"
    );
    assert!(
        !TrapFacts {
            laid_out: false,
            ..opted_out_modal
        }
        .is_active(),
        "a visibility:hidden modal never traps"
    );
}

#[test]
fn aria_modal_dialogs_trap_without_a_dialog_element() {
    let aria = |role, aria_modal| TrapFacts {
        role: Some(role),
        aria_modal: Some(aria_modal),
        ..rendered()
    };
    // e.g. a bottom sheet: `div[role=dialog][aria-modal=true]`.
    assert!(aria("dialog", "true").is_active());
    assert!(aria("alertdialog", "true").is_active());
    assert!(aria(" dialog ", "true").is_active());
    assert!(!aria("dialog", "false").is_active());
    assert!(
        !aria("region", "true").is_active(),
        "aria-modal needs a dialog role"
    );
    assert!(
        !TrapFacts {
            laid_out: false,
            ..aria("dialog", "true")
        }
        .is_active(),
        "closed (unrendered) sheet"
    );
    assert!(
        !TrapFacts {
            inert_or_hidden: true,
            ..aria("dialog", "true")
        }
        .is_active()
    );
}

#[test]
fn stacked_traps_prefer_focus_then_the_top_layer() {
    let plain = rendered();
    let top_layer = TrapFacts {
        modal: Some(true),
        ..plain
    };
    let focused = TrapFacts {
        contains_focus: true,
        ..plain
    };
    assert!(focused.rank() > top_layer.rank());
    assert!(top_layer.rank() > plain.rank());
    assert_eq!(
        TrapFacts {
            contains_focus: true,
            ..top_layer
        }
        .rank(),
        focused.rank(),
        "among traps holding focus, document order (innermost) decides"
    );
}

#[test]
fn select_never_activates_what_navigation_could_not_reach() {
    let button = ActivationFacts {
        tag: "BUTTON",
        laid_out: true,
        ..ActivationFacts::default()
    };
    assert!(button.is_activatable());
    assert!(
        ActivationFacts {
            tabindex: Some("0"),
            ..button
        }
        .is_activatable()
    );
    for facts in [
        ActivationFacts {
            tag: "DIALOG",
            ..button
        },
        ActivationFacts {
            tag: "dialog",
            ..button
        },
        ActivationFacts {
            tabindex: Some("-1"),
            ..button
        },
        ActivationFacts {
            disabled: true,
            ..button
        },
        // Mirrors `FocusableFacts`: inert / hidden / aria-disabled ancestors, no box,
        // `visibility: hidden`.
        ActivationFacts {
            unavailable: true,
            ..button
        },
        ActivationFacts {
            laid_out: false,
            ..button
        },
    ] {
        assert!(!facts.is_activatable(), "{facts:?}");
    }
}

#[test]
fn absent_gamepads_release_their_slots() {
    let stale: Vec<usize> = absent_pad_slots(0b101, 4).collect();
    assert_eq!(stale, [1, 3]);
    assert_eq!(absent_pad_slots(0, 0).count(), 0);
    assert_eq!(
        absent_pad_slots(u64::MAX, MAX_GAMEPADS + 8).count(),
        0,
        "capped at 64 pads"
    );
}

#[test]
fn back_overlay_dismissal_respects_native_escape_closedby_and_text_inputs() {
    assert!(!should_synthetically_dismiss_back("Escape"));
    for key in ["", "Unidentified", "GoBack", "XF86Back", "GamepadB", "Foxtrot"] {
        assert!(should_synthetically_dismiss_back(key), "{key:?}");
    }

    let modal_open = BackDialogDismissFacts {
        open: true,
        modal: true,
        closed_by: Some("any"),
        inert_or_hidden: false,
        rendered: true,
    };
    assert!(modal_open.can_dismiss());
    assert!(
        BackDialogDismissFacts {
            closed_by: None,
            ..modal_open
        }
        .can_dismiss(),
        "modal defaults to closerequest"
    );
    assert!(
        BackDialogDismissFacts {
            closed_by: Some("closerequest"),
            ..modal_open
        }
        .can_dismiss()
    );
    assert!(
        !BackDialogDismissFacts {
            closed_by: Some(" NONE "),
            ..modal_open
        }
        .can_dismiss()
    );
    assert!(!BackDialogDismissFacts { open: false, ..modal_open }.can_dismiss());
    assert!(
        !BackDialogDismissFacts {
            inert_or_hidden: true,
            ..modal_open
        }
        .can_dismiss()
    );
    assert!(
        !BackDialogDismissFacts {
            rendered: false,
            ..modal_open
        }
        .can_dismiss()
    );

    // Non-modal <dialog open> defaults to `none` and only dismisses for `any` / `closerequest`.
    let non_modal = BackDialogDismissFacts {
        modal: false,
        closed_by: None,
        ..modal_open
    };
    assert!(!non_modal.can_dismiss());
    assert!(
        !BackDialogDismissFacts {
            closed_by: Some("none"),
            ..non_modal
        }
        .can_dismiss()
    );
    assert!(
        BackDialogDismissFacts {
            closed_by: Some(" ANY "),
            ..non_modal
        }
        .can_dismiss()
    );
    assert!(
        BackDialogDismissFacts {
            closed_by: Some("CloseRequest"),
            ..non_modal
        }
        .can_dismiss()
    );

    // Popover light-dismiss excludes `popover="manual"`, unknown modes, and inert/hidden popovers.
    for attr in [Some(""), Some("auto"), Some(" AUTO "), Some("hint")] {
        assert!(can_dismiss_popover(attr, false), "{attr:?}");
        assert!(!can_dismiss_popover(attr, true), "inert {attr:?}");
    }
    for attr in [None, Some("manual"), Some(" MANUAL "), Some("invalid")] {
        assert!(!can_dismiss_popover(attr, false), "{attr:?}");
    }

    for t in ["text", "search", "email", "password", "number", ""] {
        assert!(is_text_like_input_type(t), "{t}");
    }
    for t in ["checkbox", "radio", "range", "RANGE", "button", "submit", "reset", "hidden", "COLOR"] {
        assert!(!is_text_like_input_type(t), "{t}");
    }

    // Plain `Overlay` rows (`[data-nv-overlay="open"]`).
    let plain = BackPlainOverlayFacts {
        overlay_state: Some("open"),
        close_policy: Some("closerequest"),
        modal: false,
        aria_modal_dialog: false,
        native_manual_popover: false,
        inert_or_hidden: false,
        rendered: true,
    };
    assert!(plain.is_open_active());
    assert!(plain.can_dismiss());
    assert!(!plain.blocks_back());

    // Pure ARIA modal (`[role="dialog"][aria-modal="true"]`) without `data-nv-overlay`:
    // dismissible when `close_policy` allows, blocks Back when absent or `"none"`, and stays
    // inactive when explicitly marked `data-nv-overlay="closed"`.
    let aria_modal = BackPlainOverlayFacts {
        overlay_state: None,
        close_policy: Some("closerequest"),
        modal: true,
        aria_modal_dialog: true,
        ..plain
    };
    assert!(aria_modal.is_open_active());
    assert!(aria_modal.can_dismiss());
    assert!(!aria_modal.blocks_back());
    let aria_modal_blocking = BackPlainOverlayFacts {
        close_policy: None,
        ..aria_modal
    };
    assert!(!aria_modal_blocking.can_dismiss());
    assert!(aria_modal_blocking.blocks_back());
    let aria_modal_closed = BackPlainOverlayFacts {
        overlay_state: Some("closed"),
        ..aria_modal
    };
    assert!(!aria_modal_closed.is_open_active());
    assert!(!aria_modal_closed.can_dismiss());
    assert!(!aria_modal_closed.blocks_back());

    // Plain MANUAL / Toast / passive non-modal overlays omit `data-nv-overlay-close` and MUST NOT
    // swallow TV Back (P0 #2 contract alignment with `PlainOverlayState::close_policy_attr`).
    let passive_plain = BackPlainOverlayFacts {
        close_policy: None,
        modal: false,
        ..plain
    };
    assert!(!passive_plain.can_dismiss(), "absent close_policy must not claim dismissal");
    assert!(!passive_plain.blocks_back(), "passive non-modal plain overlay must not block Back");
    let modal_no_policy = BackPlainOverlayFacts {
        close_policy: None,
        modal: true,
        ..plain
    };
    assert!(!modal_no_policy.can_dismiss());
    assert!(modal_no_policy.blocks_back(), "modal without close_policy blocks Back");
    assert!(
        BackPlainOverlayFacts {
            close_policy: Some(" ANY "),
            ..plain
        }
        .can_dismiss()
    );
    assert!(
        !BackPlainOverlayFacts {
            close_policy: Some("none"),
            ..plain
        }
        .can_dismiss()
    );
    assert!(
        !BackPlainOverlayFacts {
            close_policy: Some("none"),
            modal: false,
            ..plain
        }
        .blocks_back(),
        "non-modal non-escapable plain overlay passes Back through"
    );
    let blocking_modal = BackPlainOverlayFacts {
        close_policy: Some("none"),
        modal: true,
        ..plain
    };
    assert!(!blocking_modal.can_dismiss());
    assert!(blocking_modal.blocks_back(), "non-escapable plain modal blocks Back");
    assert!(
        !BackPlainOverlayFacts {
            overlay_state: Some("closed"),
            ..plain
        }
        .can_dismiss()
    );
    assert!(
        !BackPlainOverlayFacts {
            native_manual_popover: true,
            ..plain
        }
        .can_dismiss(),
        "native HtmlSemantics popover=manual (e.g. ToastViewport) is not dismissed as a plain overlay"
    );
    assert!(
        !BackPlainOverlayFacts {
            inert_or_hidden: true,
            ..blocking_modal
        }
        .blocks_back()
    );
    assert!(
        !BackPlainOverlayFacts {
            rendered: false,
            ..blocking_modal
        }
        .blocks_back()
    );

    // P0 #1: Chromium < 114 selector safety (`:popover-open` omitted when Popover unsupported)
    // plus ARIA modal dialog recognition (`[role=dialog|alertdialog][aria-modal=true]`).
    assert_eq!(
        non_dialog_overlay_selector(true),
        "[popover]:popover-open,[data-nv-overlay=open],[role=dialog][aria-modal=true],[role=alertdialog][aria-modal=true]"
    );
    assert_eq!(
        non_dialog_overlay_selector(false),
        "[data-nv-overlay=open],[role=dialog][aria-modal=true],[role=alertdialog][aria-modal=true]"
    );
    assert_eq!(
        back_overlay_selector(true),
        "dialog[open],[popover]:popover-open,[data-nv-overlay=open],[role=dialog][aria-modal=true],[role=alertdialog][aria-modal=true]"
    );
    assert_eq!(
        back_overlay_selector(false),
        "dialog[open],[data-nv-overlay=open],[role=dialog][aria-modal=true],[role=alertdialog][aria-modal=true]"
    );
    assert!(should_defer_plain_escape_to_web_html(true, false));
    assert!(should_defer_plain_escape_to_web_html(false, true));
    assert!(
        !should_defer_plain_escape_to_web_html(false, false),
        "standalone ARIA modal / unmanaged plain overlay must receive Escape directly"
    );

    // P1 #7: Top-layer show-order ranking beats DOM document order & modal-dialog fallback tier.
    assert_eq!(parse_overlay_order(None), None);
    assert_eq!(parse_overlay_order(Some("0")), None);
    assert_eq!(parse_overlay_order(Some(" 42 ")), Some(42));
    assert_eq!(parse_overlay_order(Some("abc")), None);

    // Plain overlay opened at order 2 ABOVE a modal dialog at order 1 (even if earlier in DOM).
    let ranks_show_order = [
        BackOverlayRank::new(Some(2), 1, 0), // plain overlay opened second, earlier in DOM
        BackOverlayRank::new(Some(1), 2, 5), // modal dialog opened first, later in DOM
    ];
    assert_eq!(pick_topmost_back_overlay(&ranks_show_order), Some(0));

    // Unstamped legacy DOM fallback: nested inside modal (tier 3) > modal dialog (tier 2) >
    // popover/plain (tier 1) > non-modal dialog (tier 0), ties by later dom_index.
    let ranks_legacy = [
        BackOverlayRank::new(None, 2, 0),
        BackOverlayRank::new(None, 1, 4),
        BackOverlayRank::new(None, 3, 2),
    ];
    assert_eq!(pick_topmost_back_overlay(&ranks_legacy), Some(2));
    assert_eq!(pick_topmost_back_overlay(&[]), None);
}
