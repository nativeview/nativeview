//! Unit & hardening tests for table-generic [`RowPatch`], flat-buffer [`ResourceStore`]
//! nested child refcounting, cycle rejection, topological `NV02` wire transfer, and adversarial
//! corruption guards.

use std::sync::atomic::{AtomicUsize, Ordering};

use crate::wire::{Op, WireDecoder, WireEncoder, WireError};
use crate::{
    ChangeSet, FlatResource, GridLine, Length, NodeId, NodeStore, Res, ResolvedRow, ResourceId,
    Rgba, RowPatch, RowPatchView, Str, ValidatedWords, WordEnum, WordMask,
};

fn commit_tx(tx: crate::Transaction<'_>) -> ChangeSet {
    let mut c = ChangeSet::default();
    tx.commit_into(&mut c);
    c
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, WordEnum)]
enum PatchAlign {
    #[default]
    Start = 0,
    Center = 1,
    End = 2,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ChildBlob(Vec<u32>);

impl FlatResource for ChildBlob {
    const KIND: nativeview_abi::Key64 = nativeview_abi::Key64::of("test.patch.child_blob");
    type View<'a> = &'a [u32];

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        if self.0.is_empty() || self.0.len() > 64 {
            return false;
        }
        out.extend_from_slice(&self.0);
        true
    }

    fn validate(words: &[u32]) -> bool {
        !words.is_empty() && words.len() <= 64
    }

    fn view(words: ValidatedWords<'_, Self>) -> &[u32] {
        words.as_slice()
    }
}

#[allow(dead_code)]
#[derive(crate::NvTable)]
#[nv_table(name = "test.patch.box", storage = "sparse", flags = "publish")]
struct PatchBox {
    #[effect(layout)]
    #[default(Length::AUTO)]
    width: Length,
    #[effect(paint)]
    bg: Rgba,
    #[effect(layout)]
    align: PatchAlign,
    #[effect(layout)]
    wrap: bool,
    #[effect(layout)]
    grid: GridLine,
    #[effect(paint)]
    opt_tint: Option<Rgba>,
    #[effect(paint)]
    stamp: u64,
    #[effect(semantics)]
    label: Str,
    #[effect(paint)]
    child_blob: Res<ChildBlob>,
    #[effect(paint)]
    patch_res: Res<RowPatch>,
}

#[allow(dead_code)]
#[derive(crate::NvTable)]
#[nv_table(name = "test.patch.typo", storage = "sparse", flags = "publish", inherited)]
struct PatchTypo {
    #[effect(paint)]
    #[default(Rgba::BLACK)]
    color: Rgba,
    #[effect(measure)]
    #[default(16.0)]
    font_size: f32,
    #[effect(measure)]
    #[default(400u16)]
    font_weight: u16,
    #[effect(measure)]
    family: Str,
}


mod const_patch;
mod core;
mod inherited;
mod security;
