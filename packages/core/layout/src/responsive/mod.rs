//! Engine-agnostic `@media` / `@container` cascade visitors, query-container scope tables, and
//! responsive typography helpers shared by [`crate::DisplayEnv`], [`crate::ParagraphStore`],
//! [`crate::scene`], and (when `feature = "taffy"` is enabled) [`crate::TaffyStoreLayout`].

pub(crate) mod scope;
pub(crate) mod text;

use nativeview_store::{NodeId, NodeStore, RowPatchView};
use nativeview_tables::container::ContainerRules;
#[cfg(feature = "taffy")]
use nativeview_tables::container::ContainerEnv;
use nativeview_tables::media::{ConditionalTier, MediaEnv};
use nativeview_tables::tables::{Responsive, ResponsiveRules};

use scope::{ContainerRecord, ContainerScope, GenSlots, resolve_named_container};

#[cfg(feature = "taffy")]
#[inline(always)]
fn canon_f32_bits(v: f32) -> u32 {
    if v == 0.0 {
        0.0f32.to_bits()
    } else {
        v.to_bits()
    }
}

/// Strong 64-bit mix of `seed` and `v` (splitmix64 finalizer): the per-call key mixer of the
/// layout hot path, where a streaming hasher costs more than the lookup it guards.
#[cfg(feature = "taffy")]
#[inline(always)]
pub(crate) fn mix64(seed: u64, v: u64) -> u64 {
    let mut z = seed ^ v.wrapping_add(0x9E37_79B9_7F4A_7C15).rotate_left(29);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Folds `cenv` into `seed` (container chain hashes and committed paragraph env hashes).
#[cfg(feature = "taffy")]
#[inline]
pub(crate) fn container_env_hash(seed: u64, cenv: ContainerEnv) -> u64 {
    let bits = |v: Option<f32>| u64::from(canon_f32_bits(v.unwrap_or(0.0)));
    let (sw, sh) = cenv.size_pt.unzip();
    let fb_bits = match cenv.anchored_fallback {
        Some(fb) => {
            let side_bits = match fb.side {
                None => 0u64,
                Some(s) => 1u64 + (s as u64),
            };
            1u64 | ((fb.kind as u64) << 1) | (side_bits << 3)
        }
        None => 0u64,
    };
    let axes = u64::from(cenv.inline_pt.is_some())
        | (u64::from(cenv.size_pt.is_some()) << 1)
        | (fb_bits << 2);
    let seed = mix64(mix64(seed, axes), bits(cenv.inline_pt));
    mix64(seed, bits(sw) | (bits(sh) << 32))
}

/// Deterministic non-zero mix of a media signature and a container chain hash: the O(1)
/// cache key of responsive subtrees and the recompile key of responsive paragraphs.
#[cfg(feature = "taffy")]
#[inline]
pub(crate) fn env_hash(media_signature: u64, container_chain: u64) -> u64 {
    mix64(mix64(0x4E56_4543_5145_4E56, media_signature), container_chain).max(1)
}

/// Visits every matching `@media` rule followed by every matching `@container` rule (both
/// unnamed and named `@container <name> (...)`) on `id` in deterministic cascade order
/// (`@layer nv-m` then `@layer nv-cq`), zero allocations.
#[inline]
pub(crate) fn visit_node_responsive_patches<'a>(
    store: &'a NodeStore,
    id: NodeId,
    media_env: &MediaEnv,
    container_scope: ContainerScope,
    container_records: Option<&GenSlots<ContainerRecord>>,
    mut f: impl FnMut(ConditionalTier, RowPatchView<'a>),
) {
    let Some(resp) = store.try_row::<Responsive>(id) else {
        return;
    };
    if let Some(mrules) = store.resource::<ResponsiveRules>(resp.rules()) {
        for (q, pv) in mrules.iter() {
            if q.matches(media_env) {
                f(ConditionalTier::Media, pv);
            }
        }
    }
    if container_scope.env.is_none() {
        return;
    }
    if let Some(crules) = store.resource::<ContainerRules>(resp.container_rules()) {
        for rule in crules.iter_named() {
            let matched = if rule.name_key.0 != 0 {
                container_records
                    .and_then(|recs| {
                        resolve_named_container(
                            recs,
                            container_scope.nearest,
                            rule.name_key,
                            rule.query.queries_height(),
                        )
                    })
                    .is_some_and(|(w, h)| {
                        rule.query.matches_container_with_fallback(
                            w,
                            h,
                            container_scope.env.anchored_fallback,
                        )
                    })
            } else {
                rule.query.matches(&container_scope.env)
            };
            if matched {
                f(ConditionalTier::Container, rule.patch);
            }
        }
    }
}

/// Returns `true` when `id` has a `Responsive::show_on` media gate that fails under `media_env`
/// (Patch #17: matches Web's `display:none!important;`, beating `@media`, `@container`, and
/// `StateRules`).
#[inline]
pub(crate) fn is_node_show_on_hidden(store: &NodeStore, id: NodeId, media_env: &MediaEnv) -> bool {
    store
        .try_row::<Responsive>(id)
        .and_then(|r| r.show_on())
        .is_some_and(|q| !q.matches(media_env))
}

/// One node's in-pass responsive input of the shared [`crate::StyleCascade`]: the `@media`
/// env plus the `@container` scope and container records that node queries in this layout pass.
pub(crate) struct PassPatches<'a> {
    pub(crate) media: &'a MediaEnv,
    pub(crate) container_scope: ContainerScope,
    pub(crate) container_records: Option<&'a GenSlots<ContainerRecord>>,
}

impl crate::scene::ResponsivePatches for PassPatches<'_> {
    #[inline]
    fn visit_responsive_patches<'a>(
        &self,
        store: &'a NodeStore,
        id: NodeId,
        f: &mut dyn FnMut(ConditionalTier, RowPatchView<'a>),
    ) {
        visit_node_responsive_patches(
            store,
            id,
            self.media,
            self.container_scope,
            self.container_records,
            f,
        );
    }

    #[inline]
    fn is_show_on_hidden(&self, store: &NodeStore, id: NodeId) -> bool {
        is_node_show_on_hidden(store, id, self.media)
    }
}
