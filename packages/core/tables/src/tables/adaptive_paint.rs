//! Core adaptive paint table (`nve.adaptive_paint`) for OS system colors and custom Light/Dark pairs.

use nve_store::{NveTable, Rgba, WordEnum};

/// Semantic OS-adaptive color role resolved natively by each host/widget platform
/// (SwiftUI `Color.*`, Android Material You `@android:color/system_*`, Windows AC HostConfig).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum SystemColor {
    #[default]
    None = 0,
    SurfaceCanvas = 1,
    SurfaceBase = 2,
    SurfaceElevated = 3,
    SurfaceSubtle = 4,
    LabelPrimary = 5,
    LabelSecondary = 6,
    LabelTertiary = 7,
    BorderSubtle = 8,
    BorderStrong = 9,
    Accent = 10,
    OnAccent = 11,
    AccentSubtle = 12,
    Success = 13,
    Warning = 14,
    Danger = 15,
    Info = 16,
}

/// Semantic tone hint for platforms whose adaptive surface/text styling maps onto coarse tone
/// buckets (e.g. Windows Adaptive Cards HostConfig colors/styles).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum SemanticTone {
    #[default]
    Default = 0,
    Emphasis = 1,
    Accent = 2,
    Good = 3,
    Warning = 4,
    Attention = 5,
}

/// Sparse adaptive paint metadata (`nve.adaptive_paint`, 4 words = 16 B).
///
/// Attached only when a node uses an OS [`SystemColor`] role or a custom Light/Dark pair; normal
/// fixed-RGBA nodes allocate zero `AdaptivePaint` rows.
///
/// Platform color precedence:
/// 1. `*_system != SystemColor::None` → native OS adaptive system color.
/// 2. `dark_*` is `Some` → custom Light/Dark pair (Light from `Visual`/`Typography`, Dark here).
/// 3. Otherwise → fixed `Visual`/`Typography` RGBA.
#[derive(NveTable)]
#[nve_table(name = "nve.adaptive_paint", storage = "sparse", flags = "publish")]
pub struct AdaptivePaint {
    #[effect(paint)]
    pub bg_system: SystemColor,
    #[effect(paint)]
    pub fg_system: SystemColor,
    #[effect(paint)]
    pub border_system: SystemColor,
    #[effect(paint)]
    pub bg_tone: SemanticTone,
    #[effect(paint)]
    pub fg_tone: SemanticTone,
    #[effect(paint)]
    pub dark_bg: Option<Rgba>,
    #[effect(paint)]
    pub dark_fg: Option<Rgba>,
    #[effect(paint)]
    pub dark_border: Option<Rgba>,
}

const _: () = {
    assert!(<AdaptivePaint as NveTable>::DESC.words() == 4);
};

#[cfg(test)]
mod tests {
    use nve_store::wire::{WireDecoder, WireEncoder};
    use nve_store::{ChangeSet, NodeId, NodeStore, NveTable, Rgba};

    use crate::tables::{core_realization_order, register_core_tables, CORE_TABLE_DESCS};

    use super::{AdaptivePaint, SemanticTone, SystemColor};

    #[test]
    fn adaptive_paint_packs_into_four_words_and_all_paint_effects() {
        assert_eq!(AdaptivePaint::DESC.words(), 4);
        assert_eq!(AdaptivePaint::DESC.words() * core::mem::size_of::<u32>(), 16);
        assert_eq!(AdaptivePaint::DESC.name, "nve.adaptive_paint");
        assert_eq!(AdaptivePaint::DESC.storage, nve_abi::table::Storage::Sparse);
        const {
            assert!(AdaptivePaint::DESC.flags & nve_abi::table::table_flags::PUBLISH_TO_SCENE != 0);
        }
        assert!(
            CORE_TABLE_DESCS.iter().any(|d| d.key == AdaptivePaint::KEY),
            "AdaptivePaint must be registered in CORE_TABLE_DESCS"
        );
        for field in AdaptivePaint::DESC.fields {
            assert_eq!(
                field.effects,
                nve_abi::table::effect::PAINT,
                "field `{}` must be paint-only",
                field.name
            );
        }
        for &we in AdaptivePaint::DESC.word_effects {
            assert_eq!(we, nve_abi::table::effect::PAINT);
        }
    }

    #[test]
    fn adaptive_paint_roundtrips_through_nve2_wire() {
        register_core_tables();
        let mut src = NodeStore::new();
        src.set_realization_order(core_realization_order());
        let mut tx = src.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<AdaptivePaint>(n)
            .bg_system(SystemColor::SurfaceElevated)
            .fg_system(SystemColor::LabelPrimary)
            .border_system(SystemColor::BorderStrong)
            .bg_tone(SemanticTone::Emphasis)
            .fg_tone(SemanticTone::Accent)
            .dark_bg(Some(Rgba::rgb(24, 24, 27)))
            .dark_fg(Some(Rgba::rgb(248, 250, 252)))
            .dark_border(Some(Rgba::rgb(63, 63, 70)));
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let mut enc = WireEncoder::default();
        let mut wire = Vec::new();
        enc.encode(&src, &changes, &mut wire);

        let mut dst = NodeStore::replica();
        dst.set_realization_order(core_realization_order());
        let mut dec = WireDecoder::default();
        let mut dst_tx = dst.tx();
        dec.apply(&mut dst_tx, &wire).expect("NVE2 decode");
        let mut dst_changes = ChangeSet::default();
        dst_tx.commit_into(&mut dst_changes);

        let ap = dst.try_row::<AdaptivePaint>(n).expect("AdaptivePaint row");
        assert_eq!(ap.bg_system(), SystemColor::SurfaceElevated);
        assert_eq!(ap.fg_system(), SystemColor::LabelPrimary);
        assert_eq!(ap.border_system(), SystemColor::BorderStrong);
        assert_eq!(ap.bg_tone(), SemanticTone::Emphasis);
        assert_eq!(ap.fg_tone(), SemanticTone::Accent);
        assert_eq!(ap.dark_bg(), Some(Rgba::rgb(24, 24, 27)));
        assert_eq!(ap.dark_fg(), Some(Rgba::rgb(248, 250, 252)));
        assert_eq!(ap.dark_border(), Some(Rgba::rgb(63, 63, 70)));
    }
}
