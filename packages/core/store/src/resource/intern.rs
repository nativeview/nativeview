//! Interning and ephemeral in-place mutation paths for [`ResourceStore`].

use std::any::TypeId;
use std::sync::OnceLock;

use nativeview_hash::xxh64;
use rustc_hash::FxHashMap;

use crate::id::ResourceId;
use crate::span_pool::{Span, SpanPool, MAX_SPAN_LEN};

use super::ingress::{words_as_le_bytes, FlatResource, PrevalidatedWords};
use super::{
    Entry, ResourceStore, MAX_RESOURCE_WORDS, RES_CHILDREN_HELD, RES_CREATED_THIS_FRAME,
    RES_DEFINED_THIS_FRAME, RES_EPHEMERAL, RES_OCCUPIED,
};

impl ResourceStore {
    /// Looks up a live non-ephemeral dedup match for `(R::KIND, hash, words)` and increments its
    /// refcount. Returns `Some(Some(rid))` on hit, `Some(None)` on refcount saturation, or `None`
    /// on miss.
    #[inline]
    fn dedup_hit_in<R: FlatResource>(
        dedup: &FxHashMap<(u64, u64), ResourceId>,
        entries: &mut [Entry],
        pool: &SpanPool<u32>,
        hash: u64,
        words: &[u32],
    ) -> Option<Option<ResourceId>> {
        let tid = TypeId::of::<R>();
        if let Some(&rid) = dedup.get(&(R::KIND.0, hash))
            && let Some(e) = entries.get_mut(rid.index())
            && (e.flags & (RES_OCCUPIED | RES_EPHEMERAL)) == RES_OCCUPIED
            && e.generation == rid.generation()
            && e.refs > 0
            && e.kind == R::KIND
            && e.validated_type.get() == Some(&tid)
            && pool.get(e.span) == words
        {
            return Some(e.refs.checked_add(1).map(|next| {
                e.refs = next;
                rid
            }));
        }
        None
    }

    fn finish_intern_scratch<R: FlatResource>(&mut self) -> Option<ResourceId> {
        if self.scratch.len() > MAX_RESOURCE_WORDS || !R::validate(&self.scratch) {
            return None;
        }
        let hash = xxh64(words_as_le_bytes(&self.scratch), R::KIND.0);
        if let Some(hit) = Self::dedup_hit_in::<R>(
            &self.dedup,
            &mut self.entries,
            &self.words,
            hash,
            &self.scratch,
        ) {
            return hit;
        }
        let tid = TypeId::of::<R>();

        // Collect, sort, dedup, and validate every child resource edge.
        let Self {
            scratch,
            child_scratch,
            ..
        } = self;
        child_scratch.clear();
        R::child_resources(scratch, &mut |cid| {
            if !cid.is_none() {
                child_scratch.push(cid);
            }
        });
        child_scratch.sort_unstable();
        child_scratch.dedup();
        if child_scratch.len() > MAX_SPAN_LEN as usize {
            return None;
        }
        for &cid in &self.child_scratch {
            if !self.is_live(cid) {
                return None;
            }
        }

        let rid = self.slot()?;
        // Retain every referenced child before populating the new parent slot.
        for idx in 0..self.child_scratch.len() {
            let cid = self.child_scratch[idx];
            self.retain(cid);
        }

        let span = self.words.replace(Span::EMPTY, &self.scratch);
        let child_span = self.children.replace(Span::EMPTY, &self.child_scratch);
        self.entries[rid.index()] = Entry {
            kind: R::KIND,
            validated_type: OnceLock::from(tid),
            span,
            children: child_span,
            refs: 1,
            hash,
            generation: rid.generation(),
            flags: RES_OCCUPIED
                | RES_CHILDREN_HELD
                | RES_DEFINED_THIS_FRAME
                | RES_CREATED_THIS_FRAME,
        };
        self.dedup.entry((R::KIND.0, hash)).or_insert(rid);
        self.defined.push(rid);
        Some(rid)
    }

    fn finish_ephemeral_scratch<R: FlatResource>(&mut self, old: ResourceId) -> Option<ResourceId> {
        if self.scratch.len() > MAX_RESOURCE_WORDS || !R::validate(&self.scratch) {
            return None;
        }
        let Self {
            scratch,
            child_scratch,
            ..
        } = self;
        child_scratch.clear();
        R::child_resources(scratch, &mut |cid| {
            if !cid.is_none() {
                child_scratch.push(cid);
            }
        });
        child_scratch.sort_unstable();
        child_scratch.dedup();
        if child_scratch.len() > MAX_SPAN_LEN as usize {
            return None;
        }
        for &cid in &self.child_scratch {
            if !self.is_live(cid) {
                return None;
            }
        }

        let tid = TypeId::of::<R>();
        let can_reuse = self.entry(old).is_some_and(|e| {
            (e.flags & RES_EPHEMERAL) != 0
                && e.refs == 1
                && e.kind == R::KIND
                && e.validated_type.get() == Some(&tid)
        });

        if can_reuse {
            let mut budget = usize::MAX;
            let creates_cycle = self.reaches_child_scratch_budgeted(old.index(), &mut budget);
            if !creates_cycle {
                // Retain new children BEFORE releasing old children so shared children never hit 0.
                for idx in 0..self.child_scratch.len() {
                    let cid = self.child_scratch[idx];
                    self.retain(cid);
                }
                let old_idx = old.index();
                let old_span = self.entries[old_idx].span;
                let old_children = self.entries[old_idx].children;
                let old_flags = self.entries[old_idx].flags;
                self.old_children_scratch.clear();
                self.old_children_scratch
                    .extend_from_slice(self.children.get(old_children));

                let new_span = self.words.replace(old_span, &self.scratch);
                let new_children = self.children.replace(old_children, &self.child_scratch);
                let e = &mut self.entries[old_idx];
                e.span = new_span;
                e.children = new_children;
                e.flags |= RES_OCCUPIED | RES_EPHEMERAL | RES_CHILDREN_HELD;
                self.redefined_live = true;
                self.shared_bytes.remove(&old);
                if (e.flags & RES_DEFINED_THIS_FRAME) == 0 {
                    e.flags |= RES_DEFINED_THIS_FRAME;
                    self.defined.push(old);
                }
                if (old_flags & RES_CHILDREN_HELD) != 0 {
                    for idx in 0..self.old_children_scratch.len() {
                        let cid = self.old_children_scratch[idx];
                        self.release(cid);
                    }
                }
                return Some(old);
            }
        }

        // Allocate a fresh ephemeral slot (caller releases `old` via `swap_resource` if desired).
        let rid = self.slot()?;
        for idx in 0..self.child_scratch.len() {
            let cid = self.child_scratch[idx];
            self.retain(cid);
        }
        let span = self.words.replace(Span::EMPTY, &self.scratch);
        let child_span = self.children.replace(Span::EMPTY, &self.child_scratch);
        self.entries[rid.index()] = Entry {
            kind: R::KIND,
            validated_type: OnceLock::from(tid),
            span,
            children: child_span,
            refs: 1,
            hash: 0,
            generation: rid.generation(),
            flags: RES_OCCUPIED
                | RES_EPHEMERAL
                | RES_CHILDREN_HELD
                | RES_DEFINED_THIS_FRAME
                | RES_CREATED_THIS_FRAME,
        };
        self.defined.push(rid);
        Some(rid)
    }

    /// Interns `words` directly (0 allocations on dedup hit), returning `None` if `R::validate`
    /// fails, `words.len() > MAX_SPAN_LEN`, or any embedded child resource is not live.
    pub fn try_intern_words<R: FlatResource>(&mut self, words: &[u32]) -> Option<ResourceId> {
        self.scratch.clear();
        self.scratch.extend_from_slice(words);
        self.finish_intern_scratch::<R>()
    }

    /// Interns via a closure writing flat words directly into the reusable scratch buffer (0 heap
    /// allocations on dedup hit once scratch is warm).
    pub fn try_intern_with<R: FlatResource>(
        &mut self,
        write: impl FnOnce(&mut Vec<u32>) -> bool,
    ) -> Option<ResourceId> {
        self.scratch.clear();
        if !write(&mut self.scratch) {
            return None;
        }
        self.finish_intern_scratch::<R>()
    }

    fn finish_intern_prevalidated<R: FlatResource>(
        &mut self,
        pre: PrevalidatedWords<'_, R>,
    ) -> Option<ResourceId> {
        let words = pre.as_slice();
        let hash = pre.hash();
        if words.len() > MAX_RESOURCE_WORDS {
            return None;
        }
        debug_assert!(R::validate(words));
        debug_assert_eq!(hash, xxh64(words_as_le_bytes(words), R::KIND.0));
        if let Some(hit) = Self::dedup_hit_in::<R>(
            &self.dedup,
            &mut self.entries,
            &self.words,
            hash,
            words,
        ) {
            return hit;
        }
        let tid = TypeId::of::<R>();

        let rid = self.slot()?;
        let span = self.words.replace(Span::EMPTY, words);
        self.entries[rid.index()] = Entry {
            kind: R::KIND,
            validated_type: OnceLock::from(tid),
            span,
            children: Span::EMPTY,
            refs: 1,
            hash,
            generation: rid.generation(),
            flags: RES_OCCUPIED
                | RES_CHILDREN_HELD
                | RES_DEFINED_THIS_FRAME
                | RES_CREATED_THIS_FRAME,
        };
        self.dedup.entry((R::KIND.0, hash)).or_insert(rid);
        self.defined.push(rid);
        Some(rid)
    }

    /// Interns `value`, returning `None` if encoding exceeds limits, fails validation, or references
    /// a dead child resource.
    pub fn try_intern<R: FlatResource>(&mut self, value: &R) -> Option<ResourceId> {
        let rid = if let Some(pre) = value.validated_words_with_hash() {
            self.finish_intern_prevalidated::<R>(pre)
        } else {
            self.try_intern_with::<R>(|out| value.write_words(out))
        }?;
        if let Some(arc) = value.shared_bytes() {
            self.shared_bytes.entry(rid).or_insert(arc);
        }
        Some(rid)
    }

    /// Interns `value`, returning [`ResourceId::NONE`] if validation or encode-side limits fail.
    #[inline]
    pub fn intern<R: FlatResource>(&mut self, value: &R) -> ResourceId {
        self.try_intern(value).unwrap_or(ResourceId::NONE)
    }

    /// Rewrites ephemeral `old` in place via a zero-alloc scratch closure when uniquely owned and
    /// acyclic; otherwise allocates a fresh ephemeral resource.
    pub fn try_set_ephemeral_with<R: FlatResource>(
        &mut self,
        old: ResourceId,
        write: impl FnOnce(&mut Vec<u32>) -> bool,
    ) -> Option<ResourceId> {
        self.scratch.clear();
        if !write(&mut self.scratch) {
            return None;
        }
        self.finish_ephemeral_scratch::<R>(old)
    }

    /// Rewrites ephemeral `old` in place when uniquely owned; otherwise allocates a fresh ephemeral
    /// resource. Returns `None` if encoding/validation fails.
    pub fn try_set_ephemeral<R: FlatResource>(
        &mut self,
        old: ResourceId,
        value: &R,
    ) -> Option<ResourceId> {
        let rid = self.try_set_ephemeral_with::<R>(old, |out| value.write_words(out))?;
        match value.shared_bytes() {
            Some(arc) => {
                self.shared_bytes.insert(rid, arc);
            }
            None => {
                self.shared_bytes.remove(&rid);
            }
        }
        Some(rid)
    }

    /// Rewrites ephemeral `old` in place (falling back to [`ResourceId::NONE`] on invalid input).
    #[inline]
    pub fn set_ephemeral<R: FlatResource>(&mut self, old: ResourceId, value: &R) -> ResourceId {
        self.try_set_ephemeral(old, value).unwrap_or(ResourceId::NONE)
    }
}

#[cfg(test)]
mod shared_bytes_tests {
    use std::sync::Arc;

    use nativeview_abi::Key64;

    use crate::id::ResourceId;
    use crate::resource::ingress::{
        read_bytes_words, validate_bytes_words, write_bytes_words, FlatResource, ValidatedWords,
    };
    use crate::resource::ResourceStore;

    struct BlobRes(Arc<[u8]>);

    impl FlatResource for BlobRes {
        const KIND: Key64 = Key64::of("nv.test.shared_blob");
        type View<'a> = &'a [u8];

        fn write_words(&self, out: &mut Vec<u32>) -> bool {
            !self.0.is_empty() && write_bytes_words(out, &self.0, 1024)
        }

        fn validate(words: &[u32]) -> bool {
            let mut pos = 0;
            validate_bytes_words(words, &mut pos, 1024)
                && pos == words.len()
                && words.first().copied().unwrap_or(0) > 0
        }

        fn view(words: ValidatedWords<'_, Self>) -> Self::View<'_> {
            let mut pos = 0;
            read_bytes_words(words.as_slice(), &mut pos).unwrap_or(&[])
        }

        fn shared_bytes(&self) -> Option<Arc<[u8]>> {
            Some(Arc::clone(&self.0))
        }
    }

    #[test]
    fn ephemeral_closure_rewrite_rejection_multiref_wire_overwrite_and_recycling() {
        let mut rs = ResourceStore::default();

        // 1. Typed ephemeral write A -> closure-based rewrite B on same ID invalidates A.
        let a: Arc<[u8]> = Arc::from(&b"payload-A"[..]);
        let weak_a = Arc::downgrade(&a);
        let id = rs.try_set_ephemeral(ResourceId::NONE, &BlobRes(a)).expect("write A");
        assert_eq!(rs.get::<BlobRes>(id), Some(&b"payload-A"[..]));
        assert_eq!(rs.shared_bytes(id).as_deref(), Some(&b"payload-A"[..]));
        assert_eq!(weak_a.strong_count(), 1);

        // 2. Rejected closure rewrite preserves A intact.
        assert_eq!(rs.try_set_ephemeral_with::<BlobRes>(id, |_| false), None);
        assert_eq!(rs.try_set_ephemeral_with::<BlobRes>(id, |out| write_bytes_words(out, b"", 1024)), None);
        assert_eq!(weak_a.strong_count(), 1);
        assert_eq!(rs.shared_bytes(id).as_deref(), Some(&b"payload-A"[..]));

        // 3. Successful closure rewrite B reuses same ID, updates flat words, and drops A.
        let id_b = rs
            .try_set_ephemeral_with::<BlobRes>(id, |out| write_bytes_words(out, b"payload-B", 1024))
            .expect("rewrite B");
        assert_eq!(id_b, id);
        assert_eq!(rs.get::<BlobRes>(id), Some(&b"payload-B"[..]));
        assert_eq!(rs.shared_bytes(id), None);
        assert_eq!(weak_a.strong_count(), 0, "in-place closure rewrite must drop previous Arc");

        // 4. Multiply-referenced ephemeral rewrite allocates fresh ID and preserves old owner.
        let c: Arc<[u8]> = Arc::from(&b"payload-C"[..]);
        let weak_c = Arc::downgrade(&c);
        let id_c = rs.try_set_ephemeral(id, &BlobRes(c)).expect("write C");
        assert_eq!(id_c, id);
        rs.retain(id_c); // refs == 2
        let d: Arc<[u8]> = Arc::from(&b"payload-D"[..]);
        let weak_d = Arc::downgrade(&d);
        let id_d = rs.try_set_ephemeral(id_c, &BlobRes(d)).expect("fresh slot D");
        assert_ne!(id_d, id_c);
        assert_eq!(weak_c.strong_count(), 1, "old multiply-referenced Arc must stay live");
        assert_eq!(rs.shared_bytes(id_c).as_deref(), Some(&b"payload-C"[..]));
        assert_eq!(rs.shared_bytes(id_d).as_deref(), Some(&b"payload-D"[..]));

        // 5. Live wire overwrite invalidates stale shared_bytes on id_d and drops D.
        let mut wire_words = Vec::new();
        assert!(write_bytes_words(&mut wire_words, b"wire-E", 1024));
        let wire_bytes = crate::resource::words_as_le_bytes(&wire_words);
        assert!(rs.define_at(id_d, BlobRes::KIND, true, &[], wire_bytes));
        assert_eq!(rs.get::<BlobRes>(id_d), Some(&b"wire-E"[..]));
        assert_eq!(rs.shared_bytes(id_d), None);
        assert_eq!(weak_d.strong_count(), 0, "live wire overwrite must drop stale Arc");

        // 6. Release + end_frame slot recycling drops C and invalidates stale id_c.
        rs.release(id_c);
        assert_eq!(weak_c.strong_count(), 1);
        rs.release(id_c);
        assert_eq!(weak_c.strong_count(), 0);
        rs.end_frame();
        assert_eq!(rs.shared_bytes(id_c), None);
    }
}
