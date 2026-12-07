//! Arrow ownership (`ArrowAxes`): the WAI-ARIA keyboard model per widget, the conditional
//! ownership that keeps single-column forms D-Pad navigable, the ancestor union up to a
//! `data-nv-spatial-nav` boundary, and the selector / classifier parity.

use nativeview_backend_web::{
    ARROW_OWNER_SELECTOR, ArrowAxes as A, ArrowOwner, ArrowOwnerFacts, ArrowOwnership,
    ControlArrowOwner, SpatialNavBoundary,
};

fn role(role: &str) -> ArrowOwnerFacts<'_> {
    ArrowOwnerFacts {
        tag: "DIV",
        role: Some(role),
        ..ArrowOwnerFacts::default()
    }
}

fn oriented<'a>(r: &'a str, orientation: &'a str) -> ArrowOwnerFacts<'a> {
    ArrowOwnerFacts {
        orientation: Some(orientation),
        ..role(r)
    }
}

fn input(input_type: &str) -> ArrowOwnerFacts<'_> {
    ArrowOwnerFacts {
        tag: "INPUT",
        input_type,
        ..ArrowOwnerFacts::default()
    }
}

fn select(list_box: bool) -> ArrowOwnerFacts<'static> {
    ArrowOwnerFacts {
        tag: "SELECT",
        list_box,
        ..ArrowOwnerFacts::default()
    }
}

fn nav(mode: &str) -> ArrowOwnerFacts<'_> {
    ArrowOwnerFacts {
        spatial_nav: Some(mode),
        ..role("grid")
    }
}

#[test]
fn roles_follow_the_wai_aria_keyboard_model() {
    for (r, axes) in [
        ("slider", A::HORIZONTAL),
        ("tablist", A::HORIZONTAL),
        ("menubar", A::HORIZONTAL),
        ("toolbar", A::HORIZONTAL),
        ("listbox", A::VERTICAL),
        ("menu", A::VERTICAL),
        // A focusable splitter moves across its (default horizontal) orientation.
        ("separator", A::VERTICAL),
        ("radiogroup", A::BOTH),
        ("radio", A::BOTH),
        ("grid", A::BOTH),
        ("treegrid", A::BOTH),
        ("tree", A::BOTH),
        (" grid ", A::BOTH),
        ("button", A::NONE),
        ("tab", A::NONE),
        ("", A::NONE),
    ] {
        assert_eq!(A::of_widget(&role(r)), axes, "{r}");
    }
    for (r, o, axes) in [
        ("tablist", "vertical", A::VERTICAL),
        ("toolbar", "vertical", A::VERTICAL),
        ("slider", "vertical", A::VERTICAL),
        ("listbox", "horizontal", A::HORIZONTAL),
        ("menu", "horizontal", A::HORIZONTAL),
        ("separator", "vertical", A::HORIZONTAL),
        ("separator", "horizontal", A::VERTICAL),
        ("grid", "horizontal", A::BOTH),
        ("radiogroup", "vertical", A::VERTICAL),
        ("radiogroup", "horizontal", A::HORIZONTAL),
        ("tablist", " vertical ", A::VERTICAL),
        ("tablist", "diagonal", A::HORIZONTAL),
    ] {
        assert_eq!(A::of_widget(&oriented(r, o)), axes, "{r} {o}");
    }
}

#[test]
fn collapsed_pickers_and_value_fields_never_dead_end_a_vertical_form() {
    let expanded = |value| ArrowOwnerFacts {
        expanded: value,
        ..role("combobox")
    };
    assert_eq!(A::of_widget(&expanded(Some("true"))), A::VERTICAL);
    for collapsed in [None, Some("false"), Some("TRUE"), Some("")] {
        assert_eq!(A::of_widget(&expanded(collapsed)), A::NONE, "{collapsed:?}");
    }
    // Drop-down <select>: Select opens its picker; only an in-page list box owns Up / Down.
    assert_eq!(A::of_widget(&select(false)), A::NONE);
    assert_eq!(A::of_widget(&select(true)), A::VERTICAL);
    assert_eq!(
        A::of_widget(&ArrowOwnerFacts {
            tag: "select",
            list_box: true,
            ..ArrowOwnerFacts::default()
        }),
        A::VERTICAL
    );
    // Spinbuttons (and `<input type=number>`, a plain text field) keep navigating.
    assert_eq!(A::of_widget(&role("spinbutton")), A::NONE);
    assert_eq!(A::of_widget(&input("number")), A::NONE);
    assert_eq!(A::of_widget(&input("text")), A::NONE);
}

#[test]
fn native_inputs_own_their_arrows_and_roles_win_over_tags() {
    assert_eq!(A::of_widget(&input("range")), A::HORIZONTAL);
    assert_eq!(A::of_widget(&input("RANGE")), A::HORIZONTAL);
    assert_eq!(
        A::of_widget(&ArrowOwnerFacts {
            orientation: Some("vertical"),
            ..input("range")
        }),
        A::VERTICAL
    );
    // Native radios own both axes for TV navigation (respecting aria-orientation), while keeping
    // widget_arrows empty so `should_prevent_default_widget_key` never cancels native arrows.
    assert_eq!(A::of_widget(&input("radio")), A::BOTH);
    assert_eq!(A::of_widget(&input("RADIO")), A::BOTH);
    assert_eq!(
        A::of_widget(&ArrowOwnerFacts {
            orientation: Some("horizontal"),
            ..input("radio")
        }),
        A::HORIZONTAL
    );
    assert_eq!(
        ArrowOwner::of(&input("radio")),
        ArrowOwner {
            spatial_nav: SpatialNavBoundary::None,
            control: ControlArrowOwner::NativeControl {
                tv: A::BOTH,
                native_shield: A::BOTH,
            },
        }
    );
    assert_eq!(
        ArrowOwner::of(&input("range")),
        ArrowOwner {
            spatial_nav: SpatialNavBoundary::None,
            control: ControlArrowOwner::NativeControl {
                tv: A::HORIZONTAL,
                native_shield: A::BOTH,
            },
        }
    );
    assert_eq!(
        ArrowOwner::of(&select(true)),
        ArrowOwner {
            spatial_nav: SpatialNavBoundary::None,
            control: ControlArrowOwner::NativeControl {
                tv: A::VERTICAL,
                native_shield: A::VERTICAL,
            },
        }
    );
    // `<input role=combobox>` collapsed: the role decides (the caret keeps Left / Right via
    // the text-input context, not via ownership).
    assert_eq!(
        A::of_widget(&ArrowOwnerFacts {
            role: Some("combobox"),
            ..input("range")
        }),
        A::NONE
    );
    assert_eq!(
        A::of_widget(&ArrowOwnerFacts {
            role: Some("grid"),
            ..select(false)
        }),
        A::BOTH
    );
}

#[test]
fn ownership_unions_widgets_up_to_the_spatial_nav_boundary() {
    let of = |chain: &[ArrowOwnerFacts<'_>]| A::of_ancestors(chain.iter().map(ArrowOwner::of));
    assert_eq!(of(&[]), A::NONE);
    // A tab inside a vertical listbox: both axes stay with the widgets.
    assert_eq!(of(&[role("tablist"), role("listbox")]), A::BOTH);
    assert_eq!(of(&[select(false), role("toolbar")]), A::HORIZONTAL);
    // `off` hands both axes over, wherever it sits; `trim` + ASCII case-insensitive.
    for off in ["off", "OFF", " Off "] {
        assert_eq!(of(&[role("button"), nav(off)]), A::BOTH, "{off:?}");
    }
    // Any other value opts the subtree back in: widgets above the boundary never count, the
    // boundary element itself neither, widgets below it do.
    for on in ["on", "", "auto"] {
        assert_eq!(of(&[nav(on), role("grid")]), A::NONE, "{on:?}");
        assert_eq!(of(&[role("slider"), nav(on), role("grid")]), A::HORIZONTAL);
    }
    assert_eq!(of(&[role("slider"), nav("off")]), A::BOTH);
    assert_eq!(
        ArrowOwner::of(&nav("off")),
        ArrowOwner {
            spatial_nav: SpatialNavBoundary::Off,
            control: ControlArrowOwner::Widget(A::BOTH),
        }
    );
    assert_eq!(
        ArrowOwner::of(&nav("on")),
        ArrowOwner {
            spatial_nav: SpatialNavBoundary::On,
            control: ControlArrowOwner::Widget(A::BOTH),
        }
    );
    assert_eq!(
        ArrowOwner::of(&role("menu")),
        ArrowOwner {
            spatial_nav: SpatialNavBoundary::None,
            control: ControlArrowOwner::Widget(A::VERTICAL),
        }
    );

    // Split ownership: native controls & spatial-nav="off" own TV axes WITHOUT triggering
    // widget `preventDefault()`, even when wrapped inside an ARIA container like `radiogroup`.
    let split = |chain: &[ArrowOwnerFacts<'_>]| {
        ArrowOwnership::of_ancestors(chain.iter().map(ArrowOwner::of))
    };
    let plain_nav = |mode: &'static str| ArrowOwnerFacts {
        tag: "DIV",
        spatial_nav: Some(mode),
        ..ArrowOwnerFacts::default()
    };
    assert_eq!(split(&[input("radio")]), ArrowOwnership { widget: A::NONE, tv: A::BOTH });
    assert_eq!(
        split(&[input("radio"), role("radiogroup")]),
        ArrowOwnership { widget: A::NONE, tv: A::BOTH },
        "enclosing radiogroup must not cause preventDefault on native <input type=radio>"
    );
    assert_eq!(
        split(&[
            ArrowOwnerFacts { orientation: Some("horizontal"), ..input("radio") },
            role("radiogroup"),
        ]),
        ArrowOwnership { widget: A::NONE, tv: A::BOTH },
        "oriented native <input type=radio> must still shield BOTH browser-native axes from radiogroup"
    );
    assert_eq!(split(&[input("range")]), ArrowOwnership { widget: A::NONE, tv: A::HORIZONTAL });
    assert_eq!(
        split(&[input("range"), role("listbox")]),
        ArrowOwnership { widget: A::NONE, tv: A::BOTH },
        "native <input type=range> shields BOTH browser-native axes from enclosing listbox while keeping standalone vertical TV escape"
    );
    assert_eq!(split(&[select(true)]), ArrowOwnership { widget: A::NONE, tv: A::VERTICAL });
    assert_eq!(
        split(&[select(true), role("tablist")]),
        ArrowOwnership { widget: A::HORIZONTAL, tv: A::BOTH },
        "<select multiple|size>1> shields only vertical, leaving horizontal tablist widget arrows intact"
    );
    assert_eq!(
        split(&[role("button"), plain_nav("off")]),
        ArrowOwnership { widget: A::NONE, tv: A::BOTH },
        "plain data-nv-spatial-nav=off pauses TV nav without forcing widget preventDefault"
    );
    // `data-nv-spatial-nav` is strictly orthogonal to ARIA widget ownership: it stops TV axis
    // accumulation without dropping widget_arrows on the same element or enclosing ARIA ancestors.
    assert_eq!(
        split(&[nav("on")]),
        ArrowOwnership { widget: A::BOTH, tv: A::NONE },
        "same-element role=grid + data-nv-spatial-nav=on keeps widget=BOTH while opting TV back in"
    );
    assert_eq!(
        split(&[plain_nav("on"), role("tablist")]),
        ArrowOwnership { widget: A::HORIZONTAL, tv: A::NONE },
        "data-nv-spatial-nav=on must not drop enclosing tablist widget_arrows"
    );
    assert_eq!(
        split(&[plain_nav("off"), role("tablist")]),
        ArrowOwnership { widget: A::HORIZONTAL, tv: A::BOTH },
        "data-nv-spatial-nav=off must not drop enclosing tablist widget_arrows"
    );
    assert_eq!(
        split(&[role("radio"), role("radiogroup")]),
        ArrowOwnership { widget: A::BOTH, tv: A::BOTH },
        "custom ARIA radio owns both TV and widget preventDefault axes"
    );
}

#[test]
fn axes_combine_as_a_bit_set() {
    assert_eq!(A::HORIZONTAL | A::VERTICAL, A::BOTH);
    let mut axes = A::NONE;
    axes |= A::VERTICAL;
    assert_eq!(axes, A::VERTICAL);
    assert!(A::BOTH.owns_horizontal() && A::BOTH.owns_vertical());
    assert!(!A::NONE.owns_horizontal() && !A::NONE.owns_vertical());
}

/// Every role the classifier owns axes for is matched by the selector, and the selector names
/// nothing the classifier ignores (a widget missing from either side silently loses arrows).
#[test]
fn selector_and_classifier_agree() {
    let parts: Vec<&str> = ARROW_OWNER_SELECTOR.split(',').collect();
    let roles: Vec<&str> = parts
        .iter()
        .filter_map(|p| p.strip_prefix("[role=")?.strip_suffix(']'))
        .collect();
    let owning = |r: &str| {
        A::of_widget(&ArrowOwnerFacts {
            expanded: Some("true"),
            ..role(r)
        }) != A::NONE
    };
    for r in roles.iter().copied() {
        assert!(owning(r), "selector lists non-owning role {r}");
    }
    for r in [
        "alert",
        "application",
        "article",
        "button",
        "cell",
        "checkbox",
        "columnheader",
        "combobox",
        "dialog",
        "document",
        "feed",
        "grid",
        "gridcell",
        "group",
        "link",
        "list",
        "listbox",
        "listitem",
        "menu",
        "menubar",
        "menuitem",
        "menuitemcheckbox",
        "menuitemradio",
        "option",
        "radio",
        "radiogroup",
        "row",
        "rowgroup",
        "scrollbar",
        "searchbox",
        "separator",
        "slider",
        "spinbutton",
        "switch",
        "tab",
        "table",
        "tablist",
        "tabpanel",
        "textbox",
        "toolbar",
        "tree",
        "treegrid",
        "treeitem",
    ] {
        assert_eq!(
            owning(r),
            roles.contains(&r),
            "selector / classifier disagree on {r}"
        );
    }
    for native in ["select", "input[type=range]", "input[type=radio]", "[data-nv-spatial-nav]"] {
        assert!(parts.contains(&native), "{native}");
    }
    assert!(
        !ARROW_OWNER_SELECTOR.contains(":is("),
        "Chromium 56-79 TVs lack :is()"
    );
}
