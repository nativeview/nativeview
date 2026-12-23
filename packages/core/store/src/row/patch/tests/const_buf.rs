//! Regression tests for `SemanticColor` non-color hardening (Blocker 1), pre-palette `TokenTable`
//! binding parity (Blocker 2), and fused `apply_trusted_const_patch` / `switch_trusted_const_patch`.

use nativeview_abi::ColorRgba;

use super::*;
use crate::table::NvTable;
use crate::{
    ConstPatchBuf, SemanticColorSlot, SEMANTIC_COLOR_COUNT, WORD_OP_SCALAR, WORD_OP_SEMANTIC_COLOR,
};

#[allow(dead_code)]
#[derive(crate::NvTable)]
#[nv_table(name = "test.patch.no_colors", storage = "sparse", flags = "publish")]
struct NoColorTable {
    #[effect(layout)]
    #[default(10.0)]
    gap: f32,
}

#[allow(dead_code)]
#[derive(crate::NvTable)]
#[nv_table(name = "nv.visual", storage = "dense", flags = "publish")]
struct SemVisual {
    #[effect(paint)]
    background: Rgba,
    #[effect(paint)]
    border_color: Rgba,
    #[effect(paint)]
    outline_color: Rgba,
    #[effect(paint)]
    #[default(1.0)]
    opacity: f32,
}

#[allow(dead_code)]
#[derive(crate::NvTable)]
#[nv_table(name = "nv.typography", storage = "sparse", flags = "publish", inherited)]
struct SemTypo {
    #[effect(paint)]
    #[default(Rgba::BLACK)]
    color: Rgba,
    #[effect(measure)]
    #[default(16.0)]
    font_size: f32,
}

#[test]
fn crafted_semantic_color_on_non_color_words_is_rejected_and_never_attaches_empty_tables() {
    let _ = PatchBox::slot();
    let _ = PatchTypo::slot();
    let _ = NoColorTable::slot();

    let mut palette = [ColorRgba::TRANSPARENT; SEMANTIC_COLOR_COUNT];
    palette[1] = ColorRgba::rgb(0xDE, 0xAD, 0xBE);
    let slot1 = SemanticColorSlot::role(1);

    // 1. Crafted SemanticColor op targeting NoColorTable::GAP (f32, not FieldKind::Color):
    //    must be rejected in both `apply_row_patch` (never attaches table) and `apply_table_with_mask_and_palette`.
    let no_color_words = [
        1u32,
        NoColorTable::KEY.lo(),
        NoColorTable::KEY.hi(),
        1,
        u32::from(NoColorTable::GAP.word()) | (u32::from(WORD_OP_SEMANTIC_COLOR) << 16),
        u32::MAX,
        u32::from(slot1.raw()),
    ];
    let no_color_view = RowPatchView::from_words(&no_color_words).expect("wire-valid");

    let mut row = [0u32; nativeview_abi::table::MAX_TABLE_WORDS];
    let mut mask = [0u32; nativeview_abi::table::MAX_TABLE_WORDS];
    let n_nc = NoColorTable::DESC.words();
    row[..n_nc].copy_from_slice(NoColorTable::DESC.defaults);
    assert!(no_color_view.apply_table_with_mask_and_palette::<NoColorTable>(
        Some(&palette),
        &mut row[..n_nc],
        &mut mask[..n_nc],
    ));
    assert_eq!(
        NoColorTable::GAP.get(&row[..n_nc]),
        10.0,
        "crafted SemanticColor on f32 scalar word must NEVER overwrite float bits"
    );
    assert_eq!(mask[NoColorTable::GAP.word() as usize], 0);

    let mut store = NodeStore::new();
    let node = {
        let mut tx = store.tx();
        tx.set_root_token_palette(palette);
        let id = tx.spawn().id();
        commit_tx(tx);
        id
    };
    {
        let mut tx = store.tx();
        tx.apply_row_patch(node, no_color_view);
        commit_tx(tx);
    }
    assert!(
        !store.has::<NoColorTable>(node),
        "crafted SemanticColor targeting non-color table must NEVER attach an empty table"
    );

    // 2. Crafted SemanticColor op targeting PatchTypo::FONT_SIZE (non-color f32 on an inherited
    //    table that DOES have a color field on a different word): must not overwrite font_size
    //    and must not flip font_size's explicit bit.
    let explicit_bit = 1u32 << PatchTypo::FONT_SIZE.explicit_bit();
    let bad_typo_words = [
        1u32,
        PatchTypo::KEY.lo(),
        PatchTypo::KEY.hi(),
        2,
        u32::from(0u8) | (u32::from(WORD_OP_SCALAR) << 16),
        explicit_bit,
        explicit_bit,
        u32::from(PatchTypo::FONT_SIZE.word()) | (u32::from(WORD_OP_SEMANTIC_COLOR) << 16),
        u32::MAX,
        u32::from(slot1.raw()),
    ];
    let bad_typo_view = RowPatchView::from_words(&bad_typo_words).expect("wire-valid");
    {
        let mut tx = store.tx();
        tx.apply_row_patch(node, bad_typo_view);
        commit_tx(tx);
    }
    assert!(
        !store.has::<PatchTypo>(node),
        "crafted SemanticColor on PatchTypo::FONT_SIZE with orphan word-0 must NOT attach PatchTypo"
    );
}

#[test]
fn pre_palette_semantic_patch_binds_token_table_and_resolves_when_palette_attaches_later() {
    let _ = SemVisual::slot();
    let _ = SemTypo::slot();

    const BUF: ConstPatchBuf = ConstPatchBuf::new()
        .set_semantic_color_raw(
            SemVisual::DESC.key,
            SemVisual::BACKGROUND.word(),
            SemanticColorSlot::role(1),
            SemVisual::BACKGROUND.explicit_bit(),
        )
        .set_semantic_color_raw(
            SemTypo::DESC.key,
            SemTypo::COLOR.word(),
            SemanticColorSlot::role(2),
            SemTypo::COLOR.explicit_bit(),
        );
    const LEN: usize = BUF.word_len();
    static WORDS: [u32; LEN] = BUF.write_into::<LEN>();
    let view = RowPatchView::from_validated_words(&WORDS);

    // Mount two nodes BEFORE any root or scoped palette exists: one via `apply_row_patch`,
    // one via `apply_trusted_const_patch`.
    let mut store = NodeStore::new();
    let (n_wire, n_const) = {
        let mut tx = store.tx();
        let a = tx.spawn().id();
        let b = tx.spawn().id();
        tx.apply_row_patch(a, view);
        tx.apply_trusted_const_patch(b, view, true, None);
        commit_tx(tx);
        (a, b)
    };

    for node in [n_wire, n_const] {
        assert!(store.has::<SemVisual>(node), "pre-palette semantic patch must attach Visual");
        assert!(store.has::<SemTypo>(node), "pre-palette semantic patch must attach Typography");
        assert!(
            store.row::<SemTypo>(node).is_color_explicit(),
            "pre-palette Typography::color semantic binding must set word-0 explicit bit"
        );
        let bindings = store
            .semantic_color_bindings(node)
            .expect("pre-palette semantic patch must register TokenTable bindings");
        assert_eq!(bindings.background, SemanticColorSlot::role(1));
        assert_eq!(bindings.text_color, SemanticColorSlot::role(2));
    }

    // Attach root palette AFTER mount: both nodes immediately resolve to palette colors!
    let mut pal = [ColorRgba::TRANSPARENT; SEMANTIC_COLOR_COUNT];
    pal[1] = ColorRgba::rgb(0x11, 0x22, 0x33);
    pal[2] = ColorRgba::rgb(0xEE, 0xDD, 0xCC);
    {
        let mut tx = store.tx();
        tx.set_root_token_palette(pal);
        commit_tx(tx);
    }
    for node in [n_wire, n_const] {
        let bindings = store.semantic_color_bindings(node).unwrap();
        assert_eq!(store.resolve_semantic_color(node, bindings.background), Some(pal[1]));
        assert_eq!(store.resolve_semantic_color(node, bindings.text_color), Some(pal[2]));
    }
}

#[test]
fn switch_trusted_const_patch_merges_drops_adds_and_updates_semantic_bindings() {
    let _ = SemVisual::slot();
    let _ = SemTypo::slot();
    let _ = PatchBox::slot();

    const BUF_A: ConstPatchBuf = ConstPatchBuf::new()
        .set_semantic_color_raw(
            SemVisual::DESC.key,
            SemVisual::BACKGROUND.word(),
            SemanticColorSlot::role(1),
            SemVisual::BACKGROUND.explicit_bit(),
        )
        .set_scalar_raw(
            SemVisual::DESC.key,
            SemVisual::OPACITY.word(),
            SemVisual::OPACITY.shift(),
            SemVisual::OPACITY.mask(),
            0.75f32.to_bits(),
            SemVisual::OPACITY.explicit_bit(),
        )
        .set_semantic_color_raw(
            SemTypo::DESC.key,
            SemTypo::COLOR.word(),
            SemanticColorSlot::role(2),
            SemTypo::COLOR.explicit_bit(),
        )
        .set_scalar_raw(
            PatchBox::DESC.key,
            PatchBox::ALIGN.word(),
            PatchBox::ALIGN.shift(),
            PatchBox::ALIGN.mask(),
            PatchAlign::Center as u32,
            PatchBox::ALIGN.explicit_bit(),
        );
    const LEN_A: usize = BUF_A.word_len();
    static WORDS_A: [u32; LEN_A] = BUF_A.write_into::<LEN_A>();

    const BUF_B: ConstPatchBuf = ConstPatchBuf::new()
        .set_scalar_raw(
            SemVisual::DESC.key,
            SemVisual::BACKGROUND.word(),
            SemVisual::BACKGROUND.shift(),
            SemVisual::BACKGROUND.mask(),
            Rgba::rgb(0xEF, 0x44, 0x44).0,
            SemVisual::BACKGROUND.explicit_bit(),
        )
        .set_scalar_raw(
            PatchBox::DESC.key,
            PatchBox::WRAP.word(),
            PatchBox::WRAP.shift(),
            PatchBox::WRAP.mask(),
            1,
            PatchBox::WRAP.explicit_bit(),
        );
    const LEN_B: usize = BUF_B.word_len();
    static WORDS_B: [u32; LEN_B] = BUF_B.write_into::<LEN_B>();

    let mut pal = [ColorRgba::TRANSPARENT; SEMANTIC_COLOR_COUNT];
    pal[1] = ColorRgba::rgb(10, 20, 30);
    pal[2] = ColorRgba::rgb(240, 240, 240);

    let mut store = NodeStore::new();
    let node = {
        let mut tx = store.tx();
        tx.set_root_token_palette(pal);
        let id = tx.spawn().id();
        tx.apply_trusted_const_patch(id, RowPatchView::from_validated_words(&WORDS_A), true, None);
        commit_tx(tx);
        id
    };
    assert_eq!(store.row::<SemVisual>(node).background(), Rgba::from(pal[1]));
    assert_eq!(store.row::<SemVisual>(node).opacity(), 0.75);
    assert_eq!(store.row::<PatchBox>(node).align(), PatchAlign::Center);
    assert!(!store.row::<PatchBox>(node).wrap());

    // Fused switch A -> B: drops opacity back to 1.0, unbinds semantic bg + text, detaches SemTypo,
    // fuses PatchBox partial bitfield word (drops align -> Start, sets wrap -> true).
    {
        let mut tx = store.tx();
        tx.switch_trusted_const_patch(
            node,
            RowPatchView::from_validated_words(&WORDS_A),
            RowPatchView::from_validated_words(&WORDS_B),
            false,
            None,
            &mut |key| key == SemTypo::KEY,
        );
        commit_tx(tx);
    }

    assert_eq!(store.row::<SemVisual>(node).background(), Rgba::rgb(0xEF, 0x44, 0x44));
    assert_eq!(store.row::<SemVisual>(node).opacity(), 1.0);
    assert!(!store.has::<SemTypo>(node));
    assert!(store.semantic_color_bindings(node).is_none());
    assert_eq!(store.row::<PatchBox>(node).align(), PatchAlign::Start);
    assert!(store.row::<PatchBox>(node).wrap());
}
