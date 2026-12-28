//! Slice S7 Web CSS `var(--nv-*)` lowering, `:root` & diff-only nested `[data-nv-theme]`
//! custom properties, `color-mix(...)` alpha scaling, XSS attribute/selector sanitization,
//! theme-invariant content-addressed classes, and SSR + streaming parity tests.

use nativeview_abi::ColorRgba;
use nativeview_backend_web::WebBackend;
use nativeview_store::{
    ChangeSet, NodeId, NodeStore, Rgba, SemanticColorBindings, SemanticColorSlot, TokenPaletteId,
    SEMANTIC_COLOR_COUNT,
};
use nativeview_abi::SemanticColor;
use nativeview_tables::tables::{Typography, Visual};

fn test_palette(base_r: u8, primary: ColorRgba) -> [ColorRgba; SEMANTIC_COLOR_COUNT] {
    let mut colors = [ColorRgba::rgb(base_r, 0x20, 0x30); SEMANTIC_COLOR_COUNT];
    colors[SemanticColor::Background.index()] = ColorRgba::rgb(base_r, 0xFA, 0xFC);
    colors[SemanticColor::Foreground.index()] = ColorRgba::rgb(0x11, 0x18, 0x27);
    colors[SemanticColor::Primary.index()] = primary;
    colors[SemanticColor::PrimaryForeground.index()] = ColorRgba::WHITE;
    colors[SemanticColor::Border.index()] = ColorRgba::rgb(0xCB, 0xD5, 0xE1);
    colors[SemanticColor::Ring.index()] = primary;
    colors
}

#[test]
fn ssr_emits_root_and_diff_only_scoped_vars_and_var_declarations() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let light = test_palette(0xF8, ColorRgba::rgb(0x25, 0x63, 0xEB));
    let mut scoped_colors = light;
    scoped_colors[SemanticColor::Primary.index()] = ColorRgba::rgb(0xE1, 0x1D, 0x48);

    {
        let mut tx = store.tx();
        let root_pid = tx.set_root_token_palette(light);
        let btn = tx.create();
        let alpha_chip = tx.create();
        let scoped_card = tx.create();
        tx.set_children(NodeId::ROOT, &[btn, alpha_chip, scoped_card]);

        // Button bound to primary / primary-foreground / border / ring.
        tx.edit::<Visual>(btn)
            .background(Rgba::from(light[SemanticColor::Primary.index()]))
            .border_width(1.0)
            .border_color(Rgba::from(light[SemanticColor::Border.index()]))
            .outline_width(2.0)
            .outline_color(Rgba::from(light[SemanticColor::Ring.index()]));
        tx.edit::<Typography>(btn).color(Rgba::WHITE);
        tx.set_semantic_colors(
            btn,
            SemanticColorBindings {
                background: SemanticColorSlot::role(SemanticColor::Primary.index() as u8),
                text_color: SemanticColorSlot::role(SemanticColor::PrimaryForeground.index() as u8),
                border_color: SemanticColorSlot::role(SemanticColor::Border.index() as u8),
                outline_color: SemanticColorSlot::role(SemanticColor::Ring.index() as u8),
            },
        );

        // Alpha-scaled semantic background (`bg-primary/50`).
        tx.edit::<Visual>(alpha_chip).background(Rgba::new(0x25, 0x63, 0xEB, 128));
        tx.set_semantic_colors(
            alpha_chip,
            SemanticColorBindings {
                background: SemanticColorSlot::role_alpha(
                    SemanticColor::Primary.index() as u8,
                    0.5,
                ),
                ..SemanticColorBindings::EMPTY
            },
        );

        // Nested scoped theme overriding ONLY `Primary`.
        let spid = tx.alloc_scoped_token_palette(Some(root_pid), Some("rose-card"), scoped_colors);
        tx.bind_node_token_palette(scoped_card, spid);
        tx.edit::<Visual>(scoped_card)
            .background(Rgba::from(scoped_colors[SemanticColor::Primary.index()]));
        tx.set_semantic_colors(
            scoped_card,
            SemanticColorBindings {
                background: SemanticColorSlot::role(SemanticColor::Primary.index() as u8),
                ..SemanticColorBindings::EMPTY
            },
        );
        tx.commit_into(&mut changes);
    }

    let backend = WebBackend::new();
    let ssr = backend.render_ssr(&store);

    // 1. `:root` defines `--nv-background`, `--nv-primary`, etc.
    assert!(ssr.style_css.contains(":root{"), "missing :root palette: {}", ssr.style_css);
    assert!(ssr.style_css.contains("--nv-primary:#2563eb;"), "{}", ssr.style_css);
    assert!(ssr.style_css.contains("--nv-background:#f8fafc;"), "{}", ssr.style_css);

    // 2. Scoped theme stamps `data-nv-theme="rose-card"` on HTML and emits ONLY the differing token.
    assert!(ssr.html.contains("data-nv-theme=\"rose-card\""), "{}", ssr.html);
    let scoped_rule_start = ssr
        .style_css
        .find("[data-nv-theme=\"rose-card\"]{")
        .expect("missing scoped theme CSS rule");
    let scoped_rule_end = ssr.style_css[scoped_rule_start..]
        .find('}')
        .expect("closing brace")
        + scoped_rule_start;
    let scoped_rule = &ssr.style_css[scoped_rule_start..=scoped_rule_end];
    assert!(scoped_rule.contains("--nv-primary:#e11d48;"), "{scoped_rule}");
    assert!(
        !scoped_rule.contains("--nv-background:"),
        "diff-only scoped theme must omit unchanged parent tokens: {scoped_rule}"
    );

    // 3. Semantic bindings lower to `var(--nv-*)` and `color-mix(...)`.
    assert!(ssr.style_css.contains("background:var(--nv-primary);"), "{}", ssr.style_css);
    assert!(ssr.style_css.contains("color:var(--nv-primary-foreground);"), "{}", ssr.style_css);
    assert!(ssr.style_css.contains("border:1px solid var(--nv-border);"), "{}", ssr.style_css);
    assert!(ssr.style_css.contains("outline:2px solid var(--nv-ring);"), "{}", ssr.style_css);
    assert!(
        ssr.style_css
            .contains("background:color-mix(in srgb,var(--nv-primary) 50%,transparent);"),
        "{}",
        ssr.style_css
    );

    // 4. Flipping root palette to Dark keeps every node's HTML class identical (0 DOM mutations!).
    let dark = test_palette(0x0A, ColorRgba::rgb(0x60, 0xA5, 0xFA));
    {
        let mut tx = store.tx();
        tx.update_token_palette(TokenPaletteId::ROOT, dark);
        tx.commit_into(&mut changes);
    }
    let ssr_dark = backend.render_ssr(&store);
    assert_eq!(
        ssr.html, ssr_dark.html,
        "flipping root TokenTable palette must leave SSR HTML classes 100% identical"
    );
    assert!(ssr_dark.style_css.contains("--nv-primary:#60a5fa;"), "{}", ssr_dark.style_css);
}

#[test]
fn theme_attr_id_is_xss_safe_and_streaming_ssr_deduplicates_palettes() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let light = test_palette(0xFA, ColorRgba::rgb(0x1D, 0x4E, 0xD8));
    let mut dark_override = light;
    dark_override[SemanticColor::Primary.index()] = ColorRgba::rgb(0xF9, 0x73, 0x16);

    let (slot_parent, root_pid) = {
        let mut tx = store.tx();
        let root_pid = tx.set_root_token_palette(light);
        let slot_parent = tx.create();
        tx.set_children(NodeId::ROOT, &[slot_parent]);
        tx.commit_into(&mut changes);
        (slot_parent, root_pid)
    };

    let backend = WebBackend::new();
    let mut shell = backend
        .render_ssr_streaming_shell(&store)
        .expect("streaming shell");
    assert!(shell.ssr.style_css.contains(":root{"));

    // Mount a streamed child with an XSS-hostile `theme_id` and render delta chunk.
    {
        let mut tx = store.tx();
        let child = tx.create();
        tx.set_children(slot_parent, &[child]);
        let spid = tx.alloc_scoped_token_palette(
            Some(root_pid),
            Some("evil\"];}body{display:none}<script>alert(1)</script>"),
            dark_override,
        );
        tx.bind_node_token_palette(child, spid);
        tx.edit::<Visual>(child).background(Rgba::WHITE);
        tx.set_semantic_colors(
            child,
            SemanticColorBindings {
                background: SemanticColorSlot::role(SemanticColor::Primary.index() as u8),
                ..SemanticColorBindings::EMPTY
            },
        );
        tx.commit_into(&mut changes);
    }

    let delta = backend.render_ssr_subtree_delta(&store, slot_parent, &mut shell.style_tracker);
    // Delta chunk must NOT duplicate `:root{`, and MUST emit sanitized `[data-nv-theme="..."]`.
    assert!(
        !delta.style_css.contains(":root{"),
        "streaming delta must not re-emit unchanged :root palette: {}",
        delta.style_css
    );
    assert!(delta.style_css.contains("[data-nv-theme=\""), "{}", delta.style_css);
    assert!(!delta.style_css.contains("<script"), "{}", delta.style_css);
    assert!(!delta.html.contains("<script"), "{}", delta.html);
    assert!(!delta.style_css.contains("display:none"), "{}", delta.style_css);
}

#[test]
fn semantic_color_and_text_res_patches_emit_css_vars_and_survive_theme_flip() {
    use nativeview_store::{RowPatch, TextRes};
    use nativeview_tables::interaction::InteractionState;
    use nativeview_tables::media::MediaQuery;
    use nativeview_tables::rules::{StyleRule, StyleRules};
    use nativeview_tables::tables::{ListStyleType, Responsive, TextOverflow};
    use nativeview_tables::StylePatchExt;

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let light = test_palette(0xF8, ColorRgba::rgb(0x25, 0x63, 0xEB));

    {
        let mut tx = store.tx();
        tx.set_root_token_palette(light);
        let btn = tx.create();
        tx.set_children(NodeId::ROOT, &[btn]);

        tx.with_temp_resources(|scope| {
            let mono_id = scope.intern(&TextRes::from("ui-monospace, monospace"));
            let serif_id = scope.intern(&TextRes::from("Georgia, serif"));
            let tok_id = scope.intern(&TextRes::from("…more"));
            let marker_id = scope.intern(&TextRes::from("» "));
            let hover_patch = RowPatch::new()
                .bind_bg_semantic(SemanticColor::Primary, Some(0.8))
                .bind_border_color_semantic(SemanticColor::Border, None)
                .bind_outline_color_semantic(SemanticColor::Ring, None)
                .font_family_id(mono_id);
            let md_patch = RowPatch::new()
                .bind_color_semantic(SemanticColor::Muted, None)
                .font_family_id(serif_id)
                .text_overflow(TextOverflow::Token)
                .text_overflow_token_id(tok_id)
                .list_style_type(ListStyleType::Disc)
                .list_marker_id(marker_id);
            scope.tx().edit::<Responsive>(btn).style_rules(Some(&StyleRules::new(vec![
                StyleRule::state(InteractionState::HOVER, hover_patch),
                StyleRule::media(MediaQuery::min_width(768), md_patch),
            ])));
        });
        tx.commit_into(&mut changes);
    }

    let backend = WebBackend::new();
    let ssr_light = backend.render_ssr(&store);

    assert!(
        ssr_light.style_css.contains(
            "background-color:color-mix(in srgb,var(--nv-primary) 80%,transparent);"
        ),
        "hover:bg-primary/80 must emit CSS var color-mix: {}",
        ssr_light.style_css
    );
    assert!(
        ssr_light.style_css.contains("border-color:var(--nv-border);"),
        "hover:border-border must emit var(--nv-border): {}",
        ssr_light.style_css
    );
    assert!(
        ssr_light.style_css.contains("outline-color:var(--nv-ring);"),
        "hover:outline-ring must emit var(--nv-ring): {}",
        ssr_light.style_css
    );
    assert!(
        ssr_light.style_css.contains("color:var(--nv-muted);"),
        "md:text-muted must emit var(--nv-muted): {}",
        ssr_light.style_css
    );
    assert!(
        ssr_light.style_css.contains("text-overflow:\"…more\";"),
        "md:text-overflow-[…more] must emit text-overflow token: {}",
        ssr_light.style_css
    );
    assert!(
        ssr_light.style_css.contains("font-family:ui-monospace, monospace;"),
        "hover:font-mono must emit font-family declaration: {}",
        ssr_light.style_css
    );
    assert!(
        ssr_light.style_css.contains("font-family:Georgia, serif;"),
        "md:font-serif must emit font-family declaration: {}",
        ssr_light.style_css
    );

    // Flip root palette to Dark: HTML classes remain 100% identical (0 DOM mutations!).
    let dark = test_palette(0x0A, ColorRgba::rgb(0x60, 0xA5, 0xFA));
    {
        let mut tx = store.tx();
        tx.update_token_palette(TokenPaletteId::ROOT, dark);
        tx.commit_into(&mut changes);
    }
    let ssr_dark = backend.render_ssr(&store);
    assert_eq!(
        ssr_light.html, ssr_dark.html,
        "flipping root palette must keep HTML classes identical for semantic-color patches"
    );
    assert!(ssr_dark.style_css.contains("--nv-primary:#60a5fa;"), "{}", ssr_dark.style_css);
}

#[test]
fn patch_css_gates_semantic_vars_on_palette_and_preserves_base_list_and_overflow_token() {
    use nativeview_store::{ResourceId, RowPatch, TextRes};
    use nativeview_tables::interaction::InteractionState;
    use nativeview_tables::rules::{StyleRule, StyleRules};
    use nativeview_tables::tables::{ListStyleType, Responsive, TextOverflow};
    use nativeview_tables::StylePatchExt;

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        // Deliberately NO root token palette attached: semantic color patches must NOT emit
        // undefined `var(--nv-*)` declarations.
        let no_pal = tx.create();
        let sem_hover = RowPatch::new()
            .bind_bg_semantic(SemanticColor::Primary, None)
            .bind_color_semantic(SemanticColor::Muted, None);
        tx.set_resource(
            no_pal,
            Responsive::STYLE_RULES,
            Some(&StyleRules::new(vec![StyleRule::state(
                InteractionState::HOVER,
                sem_hover,
            )])),
        );

        // List with base `UpperRoman`; hover patches ONLY `list_marker("({n}) ")` -> must preserve
        // `upper-roman` counter style.
        let roman_list = tx.create();
        tx.edit::<Typography>(roman_list).list_style_type(ListStyleType::UpperRoman);
        tx.with_temp_resources(|scope| {
            let tmpl = scope.intern(&TextRes::from("({n}) "));
            let patch = RowPatch::new().list_marker_id(tmpl);
            scope.tx().set_resource(
                roman_list,
                Responsive::STYLE_RULES,
                Some(&StyleRules::new(vec![StyleRule::state(
                    InteractionState::HOVER,
                    patch,
                )])),
            );
        });

        // List with base `Disc` + custom `list_marker("» ")`; hover clears `list_marker(NONE)` ->
        // must restore base `Disc` bullet (`"• "`), not `--nv-mkd:none`.
        let clear_list = tx.create();
        tx.edit::<Typography>(clear_list)
            .list_style_type(ListStyleType::Disc)
            .list_marker(Some(&TextRes::from("» ")));
        let clear_patch = RowPatch::new().list_marker_id(ResourceId::NONE);
        tx.set_resource(
            clear_list,
            Responsive::STYLE_RULES,
            Some(&StyleRules::new(vec![StyleRule::state(
                InteractionState::HOVER,
                clear_patch,
            )])),
        );

        // Ancestor sets `text_overflow_token("…more")`; child switches `text_overflow` to `Token`
        // on `:hover` without re-specifying the token -> must preserve inherited `"…more"`.
        let tok_parent = tx.create();
        tx.edit::<Typography>(tok_parent)
            .text_overflow_token(Some(&TextRes::from("…more")));
        let tok_child = tx.create();
        tx.set_children(tok_parent, &[tok_child]);
        let tok_patch = RowPatch::new().text_overflow(TextOverflow::Token);
        tx.set_resource(
            tok_child,
            Responsive::STYLE_RULES,
            Some(&StyleRules::new(vec![StyleRule::state(
                InteractionState::HOVER,
                tok_patch,
            )])),
        );

        tx.set_children(NodeId::ROOT, &[no_pal, roman_list, clear_list, tok_parent]);
        tx.commit_into(&mut changes);
    }

    let backend = WebBackend::new();
    let ssr = backend.render_ssr(&store);

    assert!(
        !ssr.style_css.contains("var(--nv-"),
        "without an attached palette, patch CSS must not emit undefined var(--nv-*): {}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains("--nv-mkt:upper-roman;")
            && ssr.style_css.contains("--nv-mkd-m:block;--nv-mk-lit:initial;--nv-mk-pre:\"(\";--nv-mk-suf:\") \";"),
        "patching only list_marker must preserve base UpperRoman counter independently: {}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains("--nv-mkd-t:block;--nv-mkt:disc;--nv-mk-dsuf:\" \";")
            && ssr.style_css.contains("--nv-mkd-m:initial;--nv-mk-lit:initial;--nv-mk-pre:initial;--nv-mk-suf:initial;"),
        "clearing list_marker in a patch must clear template vars and restore base Disc bullet: {}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains("text-overflow:\"…more\";"),
        "switching text_overflow to Token in a patch must preserve inherited token: {}",
        ssr.style_css
    );
}

#[test]
fn const_patch_buf_apply_row_patch_emits_web_css_vars_and_unbinds_on_switch() {
    use nativeview_store::{ConstPatchBuf, NvTable, RowPatchView};
    nativeview_tables::tables::register_core_tables();

    const CARD_BUILDER: ConstPatchBuf = ConstPatchBuf::new()
        .set_semantic_color_raw(
            Visual::DESC.key,
            Visual::BACKGROUND.word(),
            SemanticColorSlot::role(SemanticColor::Card.index() as u8),
            Visual::BACKGROUND.explicit_bit(),
        )
        .set_scalar_raw(
            Visual::DESC.key,
            Visual::BORDER_WIDTH.word(),
            Visual::BORDER_WIDTH.shift(),
            Visual::BORDER_WIDTH.mask(),
            1.0f32.to_bits(),
            Visual::BORDER_WIDTH.explicit_bit(),
        )
        .set_semantic_color_raw(
            Visual::DESC.key,
            Visual::BORDER_COLOR.word(),
            SemanticColorSlot::role(SemanticColor::Border.index() as u8),
            Visual::BORDER_COLOR.explicit_bit(),
        )
        .set_semantic_color_raw(
            Typography::DESC.key,
            Typography::COLOR.word(),
            SemanticColorSlot::role(SemanticColor::CardForeground.index() as u8),
            Typography::COLOR.explicit_bit(),
        );
    const CARD_LEN: usize = CARD_BUILDER.word_len();
    static CARD_WORDS: [u32; CARD_LEN] = CARD_BUILDER.write_into::<CARD_LEN>();

    const RED_BUILDER: ConstPatchBuf = ConstPatchBuf::new().set_scalar_raw(
        Visual::DESC.key,
        Visual::BACKGROUND.word(),
        Visual::BACKGROUND.shift(),
        Visual::BACKGROUND.mask(),
        Rgba::new(0xEF, 0x44, 0x44, 0xFF).0,
        Visual::BACKGROUND.explicit_bit(),
    );
    const RED_LEN: usize = RED_BUILDER.word_len();
    static RED_WORDS: [u32; RED_LEN] = RED_BUILDER.write_into::<RED_LEN>();

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let light = test_palette(0xF8, ColorRgba::rgb(0x25, 0x63, 0xEB));

    let card_node = {
        let mut tx = store.tx();
        tx.set_root_token_palette(light);
        let node = tx.create();
        tx.set_children(NodeId::ROOT, &[node]);
        tx.apply_row_patch(node, RowPatchView::from_validated_words(&CARD_WORDS));
        tx.commit_into(&mut changes);
        node
    };

    let backend = WebBackend::new();
    let ssr_card = backend.render_ssr(&store);
    assert!(
        ssr_card.style_css.contains("background:var(--nv-card);"),
        "ConstPatchBuf bg-card must emit var(--nv-card): {}",
        ssr_card.style_css
    );
    assert!(
        ssr_card.style_css.contains("color:var(--nv-card-foreground);"),
        "ConstPatchBuf text-card-foreground must emit var(--nv-card-foreground): {}",
        ssr_card.style_css
    );
    assert!(
        ssr_card.style_css.contains("border:1px solid var(--nv-border);"),
        "ConstPatchBuf border-border must emit var(--nv-border): {}",
        ssr_card.style_css
    );

    // Switch node from semantic CARD_WORDS to concrete RED_WORDS: semantic bindings must unbind
    // and Web CSS must stop emitting `var(--nv-card)` and emit `#ef4444`.
    {
        let mut tx = store.tx();
        let prev = RowPatchView::from_validated_words(&CARD_WORDS);
        let next = RowPatchView::from_validated_words(&RED_WORDS);
        tx.clear_row_patch_diff(card_node, prev, Some(next), None, None);
        tx.apply_row_patch(card_node, next);
        tx.commit_into(&mut changes);
    }

    let ssr_red = backend.render_ssr(&store);
    assert!(
        !ssr_red.style_css.contains("var(--nv-card)"),
        "switched concrete node must not retain stale var(--nv-card): {}",
        ssr_red.style_css
    );
    assert!(
        !ssr_red.style_css.contains("var(--nv-border)"),
        "dropped border-border must not retain stale var(--nv-border): {}",
        ssr_red.style_css
    );
    assert!(
        ssr_red.style_css.contains("background:#ef4444;"),
        "switched concrete node must emit background:#ef4444: {}",
        ssr_red.style_css
    );
}
