use nativeview_abi::table::effect;

use crate::{
    ChangeSet, FlatResource, Length, NodeId, NodeStore, NvTable, RealizationOrder, Res, Rgba,
    Str, TableSlot, WordEnum, WordValue,
};

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum Align {
    #[default]
    Start = 0,
    Center = 1,
    End = 2,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Shadows(pub Vec<f32>);

impl Shadows {
    pub fn to_le_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.0.len() * 4);
        for &v in &self.0 {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out
    }
}

impl FlatResource for Shadows {
    const KIND: nativeview_abi::Key64 = nativeview_abi::Key64::of("test.shadows");
    type View<'a> = Vec<f32>;

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        out.extend(self.0.iter().map(|&v| v.to_bits()));
        true
    }

    fn validate(_words: &[u32]) -> bool {
        true
    }

    fn view<'a>(words: crate::ValidatedWords<'a, Self>) -> Self::View<'a> {
        words.iter().map(|&w| f32::from_bits(w)).collect()
    }
}

#[allow(dead_code)]
#[derive(crate::NvTable)]
#[nv_table(name = "test.visual", storage = "dense", flags = "publish")]
pub struct Visual {
    /// Background color.
    #[effect(paint)]
    pub bg: Rgba,
    #[effect(composite)]
    #[default(1.0)]
    pub opacity: f32,
    #[effect(layout)]
    #[default(Length::AUTO)]
    pub width: Length,
    #[effect(layout)]
    pub align: Align,
    #[effect(layout)]
    #[default(true)]
    pub wrap: bool,
    #[effect(semantics)]
    pub label: Str,
    #[effect(paint)]
    pub shadows: Res<Shadows>,
}

#[allow(dead_code)]
#[derive(crate::NvTable)]
#[nv_table(name = "test.text", storage = "sparse")]
pub struct Text {
    #[effect(measure)]
    pub text: Str,
    #[effect(paint)]
    #[default(Rgba::BLACK)]
    pub color: Rgba,
}

/// A sparse table published to the scene (`NvTableView` carries its row index).
#[allow(dead_code)]
#[derive(crate::NvTable)]
#[nv_table(name = "test.badge", storage = "sparse", flags = "publish")]
pub struct Badge {
    #[effect(paint)]
    pub color: Rgba,
}

fn commit(store: &mut NodeStore) -> ChangeSet {
    let mut c = ChangeSet::default();
    store.tx().commit_into(&mut c);
    c
}


fn commit_tx(tx: crate::Transaction<'_>) -> ChangeSet {
    let mut c = ChangeSet::default();
    tx.commit_into(&mut c);
    c
}


/// Resolves node slot `index` through a published sparse `NvTableView` exactly as a host does.
fn published_row_of(v: &nativeview_abi::table::NvTableView, index: u32) -> Option<u32> {
    use nativeview_abi::table::{NV_ROW_INDEX_PAGE_BITS, NV_ROW_INDEX_PAGE_LEN};
    let slot = (index >> NV_ROW_INDEX_PAGE_BITS) as usize;
    if slot >= v.row_index_dir_len as usize {
        return None;
    }
    // SAFETY: the view borrows the live store; `row_index_dir_len` / `row_index_page_count` bound both reads.
    let page = unsafe { *v.row_index_dir.add(slot) };
    if page >= v.row_index_page_count {
        return None;
    }
    let at = page as usize * NV_ROW_INDEX_PAGE_LEN as usize + (index & (NV_ROW_INDEX_PAGE_LEN - 1)) as usize;
    // SAFETY: `at < row_index_page_count * NV_ROW_INDEX_PAGE_LEN`.
    let row_plus_one = unsafe { *v.row_index_pages.add(at) };
    (row_plus_one != 0 && row_plus_one <= v.row_count).then(|| row_plus_one - 1)
}


fn build_wire_frame_num(frame_num: u64, ops: &[(u8, u8, u32, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&crate::wire::MAGIC.to_le_bytes());
    out.extend_from_slice(&crate::wire::VERSION.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&frame_num.to_le_bytes());
    out.extend_from_slice(&(ops.len() as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    for &(tag, slot, count, body) in ops {
        let inline = count.min(0xFFFF);
        let head = (tag as u32) | ((slot as u32) << 8) | (inline << 16);
        let extra = usize::from(count >= 0xFFFF) * 4;
        let padded_body = (body.len() + extra).div_ceil(4) * 4;
        out.extend_from_slice(&head.to_le_bytes());
        out.extend_from_slice(&((padded_body / 4) as u32).to_le_bytes());
        if count >= 0xFFFF {
            out.extend_from_slice(&count.to_le_bytes());
        }
        out.extend_from_slice(body);
        while !out.len().is_multiple_of(4) {
            out.push(0);
        }
    }
    let words = (out.len() / 4) as u32;
    out[20..24].copy_from_slice(&words.to_le_bytes());
    out
}

fn build_wire_frame(ops: &[(u8, u8, u32, &[u8])]) -> Vec<u8> {
    build_wire_frame_num(1, ops)
}

fn encode_table_decl(desc: &nativeview_abi::table::TableDesc, wire_slot: u8) -> Vec<u8> {
    let mut b = Vec::new();
    crate::wire::encode_declare_table_entry(&mut b, wire_slot, desc);
    b
}


mod basics;
mod paging_and_opt;
mod publish_and_replica;
mod session_budget;
mod tokens;
mod wire_budgets;
