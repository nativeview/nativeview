// Materializes a validated `NvBinValue` into a borrowed C `NvValue` tree.

use std::marker::PhantomData;

use super::bin::view::BinValueView;
use super::ffi_types::{
    NvMapEntry, NvValue, NvValueArray, NvValueData, NvValueMap, NvValueTag,
};
use super::ffi_views::NvValueRef;

/// `NvValue` tree of a validated `NvBinValue`, for C signatures that take `NvValue` (a hybrid
/// `Value` prop or event parameter) without wrapping the encoding in `Bytes`.
///
/// Strings, bytes, and map keys borrow the encoded bytes (`'a`); container slices point into two
/// flat arenas owned by the tree (one for array elements, one for map entries), sized exactly by a
/// counting pass and filled breadth-first, so they never reallocate once a pointer is taken.
pub struct NvValueTree<'a> {
    root: NvValue,
    _elems: Vec<NvValue>,
    _entries: Vec<NvMapEntry>,
    _bytes: PhantomData<&'a [u8]>,
}

impl<'a> NvValueTree<'a> {
    /// Materializes a validated [`BinValueView`] into an owned C [`NvValue`] tree borrowing `'a`.
    pub fn new(view: BinValueView<'a>) -> Self {
        let mut counts = Counts::default();
        counts.add(view);
        let elems = Vec::with_capacity(counts.elems);
        let entries = Vec::with_capacity(counts.entries);
        let mut builder = Builder {
            elems_base: elems.as_ptr(),
            entries_base: entries.as_ptr(),
            elems,
            entries,
            reserved_elems: 0,
            reserved_entries: 0,
            pending: Vec::with_capacity(counts.containers),
        };
        let root = builder.node(view);
        builder.fill();
        Self {
            root,
            _elems: builder.elems,
            _entries: builder.entries,
            _bytes: PhantomData,
        }
    }

    /// The root `NvValue`; every pointer reachable from it stays valid while `self` lives.
    #[inline]
    pub fn root(&self) -> &NvValue {
        &self.root
    }

    /// Returns a zero-copy [`NvValueRef`] view over the materialized root value.
    #[inline]
    pub fn as_value_ref(&self) -> NvValueRef<'_> {
        NvValueRef { raw: &self.root }
    }
}

#[derive(Default)]
struct Counts {
    elems: usize,
    entries: usize,
    containers: usize,
}

impl Counts {
    fn add(&mut self, view: BinValueView<'_>) {
        if let Some(items) = view.as_array() {
            self.containers += usize::from(items.len() > 0);
            self.elems += items.len();
            items.for_each(|item| self.add(item));
        } else if let Some(entries) = view.as_map() {
            self.containers += usize::from(entries.len() > 0);
            self.entries += entries.len();
            entries.for_each(|(_, item)| self.add(item));
        }
    }
}

struct Builder<'a> {
    elems: Vec<NvValue>,
    entries: Vec<NvMapEntry>,
    /// Taken once from the exactly sized arenas; `Vec::push` within capacity keeps them valid.
    elems_base: *const NvValue,
    entries_base: *const NvMapEntry,
    reserved_elems: usize,
    reserved_entries: usize,
    /// Containers whose children are not built yet, in the order their arena blocks were reserved.
    pending: Vec<BinValueView<'a>>,
}

impl<'a> Builder<'a> {
    /// Builds a scalar, or reserves a container's arena block and queues its children.
    fn node(&mut self, view: BinValueView<'a>) -> NvValue {
        match view.tag() {
            NvValueTag::Null => NvValue::null(),
            NvValueTag::Bool => NvValue::bool(view.as_bool().unwrap_or_default()),
            NvValueTag::I64 => NvValue::i64(view.as_i64().unwrap_or_default()),
            NvValueTag::F64 => NvValue::f64(view.as_f64().unwrap_or_default()),
            NvValueTag::Str => NvValue::from_str(view.as_str().unwrap_or_default()),
            NvValueTag::Bytes => NvValue::from_bytes(view.as_bytes().unwrap_or_default()),
            NvValueTag::Array => {
                let len = view.array_len().unwrap_or_default();
                // An empty container owns no arena block and queues no children.
                let ptr = if len == 0 {
                    std::ptr::null()
                } else {
                    self.pending.push(view);
                    self.elems_base.wrapping_add(self.reserved_elems)
                };
                self.reserved_elems += len;
                NvValue {
                    tag: NvValueTag::Array as u32,
                    data: NvValueData {
                        array_val: NvValueArray { ptr, len },
                    },
                }
            }
            NvValueTag::Map => {
                let len = view.map_len().unwrap_or_default();
                let ptr = if len == 0 {
                    std::ptr::null()
                } else {
                    self.pending.push(view);
                    self.entries_base.wrapping_add(self.reserved_entries)
                };
                self.reserved_entries += len;
                NvValue {
                    tag: NvValueTag::Map as u32,
                    data: NvValueData {
                        map_val: NvValueMap { ptr, len },
                    },
                }
            }
        }
    }

    /// Appends each queued container's children contiguously, breadth-first, so every container's
    /// block lands exactly where `node` reserved it.
    fn fill(&mut self) {
        let mut next = 0;
        while let Some(&container) = self.pending.get(next) {
            next += 1;
            if let Some(items) = container.as_array() {
                for item in items {
                    let value = self.node(item);
                    push_within_capacity(&mut self.elems, value);
                }
            } else if let Some(entries) = container.as_map() {
                for (key, item) in entries {
                    let value = self.node(item);
                    push_within_capacity(&mut self.entries, NvMapEntry::new(key, value));
                }
            }
        }
    }
}

/// The arenas are sized by `Counts` over the same validated view, so this always pushes; the
/// guard only makes a reallocation (which would dangle the reserved pointers) impossible.
#[inline]
fn push_within_capacity<T>(arena: &mut Vec<T>, value: T) {
    debug_assert!(arena.len() < arena.capacity(), "arena sized by `Counts`");
    if arena.len() < arena.capacity() {
        arena.push(value);
    }
}
