//! Responsive (`@media` + `@container`) typography: which nodes carry responsive `Typography`
//! patches, and the exact cascade-then-inherit fold that resolves a paragraph root's effective
//! [`ResolvedTextStyle`] under a [`ResponsiveTextEnv`].

use nativeview_store::{NodeId, NodeStore, RowPatchView};
#[cfg(any(feature = "taffy", test))]
use nativeview_tables::container::ContainerRules;
use nativeview_tables::media::{ConditionalTier, MediaEnv};
use nativeview_tables::tables::{Responsive, Typography};
#[cfg(any(feature = "taffy", test))]
use nativeview_tables::tables::{Layout, ResponsiveRules, Visual};

use crate::measure::ResolvedTextStyle;
use crate::text_inherit::resolve_inherited_text;
use super::scope::{ContainerRecord, ContainerScope, GenSlots};
#[cfg(feature = "taffy")]
use super::mix64;
use super::{is_node_show_on_hidden, visit_node_responsive_patches};

/// Active responsive environment threaded into paragraph compilation: the `@media` environment
/// plus the `@container` scope and container records each node resolves against.
#[derive(Clone, Copy)]
pub struct ResponsiveTextEnv<'a> {
    pub(crate) media: &'a MediaEnv,
    pub(crate) container_scope_of: &'a dyn Fn(NodeId) -> ContainerScope,
    pub(crate) container_records: Option<&'a GenSlots<ContainerRecord>>,
}

impl crate::scene::ResponsivePatches for ResponsiveTextEnv<'_> {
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
            (self.container_scope_of)(id),
            self.container_records,
            f,
        );
    }

    #[inline]
    fn is_show_on_hidden(&self, store: &NodeStore, id: NodeId) -> bool {
        is_node_show_on_hidden(store, id, self.media)
    }
}

/// Most `Typography`/`Responsive`-bearing ancestors folded for one paragraph root; deeper chains
/// start the fold from the default style at the topmost recorded node.
const MAX_STYLED_ANCESTORS: usize = 128;

#[cfg(any(feature = "taffy", test))]
#[inline]
fn patch_touches_typography(pv: RowPatchView<'_>) -> bool {
    pv.has_table::<Typography>()
        || pv.get_prop(Visual::VISIBILITY).is_some()
        || pv.get_prop(Layout::DIRECTION).is_some()
}

/// Returns `true` if `id` carries a `Responsive` rule patching any `Typography` property.
#[cfg(any(feature = "taffy", test))]
pub(crate) fn node_has_own_responsive_typo(store: &NodeStore, id: NodeId) -> bool {
    let Some(resp) = store.try_row::<Responsive>(id) else {
        return false;
    };
    let media = !resp.rules().is_none()
        && store
            .resource::<ResponsiveRules>(resp.rules())
            .is_some_and(|r| r.iter().any(|(_, pv)| patch_touches_typography(pv)));
    media
        || (!resp.container_rules().is_none()
            && store
                .resource::<ContainerRules>(resp.container_rules())
                .is_some_and(|r| r.iter().any(|(_, pv)| patch_touches_typography(pv))))
}

#[cfg(any(feature = "taffy", test))]
#[inline]
fn patch_touches_inline_content(pv: RowPatchView<'_>) -> bool {
    pv.has_table::<Typography>()
        || pv.get_prop(Layout::DISPLAY).is_some()
        || pv.get_prop(Visual::BACKGROUND).is_some()
        || pv.get_prop(Visual::VISIBILITY).is_some()
}

/// Returns `true` if inline descendant `id` carries a `Responsive` gate or rule affecting
/// paragraph compilation (`show_on`, `Typography`, `Layout::DISPLAY`, `Visual::BACKGROUND`, or
/// `Visual::VISIBILITY`).
#[cfg(any(feature = "taffy", test))]
fn inline_node_has_responsive_content(store: &NodeStore, id: NodeId) -> bool {
    let Some(resp) = store.try_row::<Responsive>(id) else {
        return false;
    };
    if resp.show_on().is_some() {
        return true;
    }
    let media = !resp.rules().is_none()
        && store
            .resource::<ResponsiveRules>(resp.rules())
            .is_some_and(|r| r.iter().any(|(_, pv)| patch_touches_inline_content(pv)));
    media
        || (!resp.container_rules().is_none()
            && store
                .resource::<ContainerRules>(resp.container_rules())
                .is_some_and(|r| r.iter().any(|(_, pv)| patch_touches_inline_content(pv))))
}

/// Returns `true` if paragraph root `pid` carries a responsive `Typography` patch or any inline
/// descendant carries a responsive content patch (`show_on`, `display`, `Typography`, inline
/// `background`/`visibility`). Out-of-flow subtrees (an overlay card under a link) are boxes with
/// their own paragraphs and are skipped. Zero allocations: inline subtrees deeper than the fixed
/// stack answer `true` (conservative: it only costs a scratch compile per measure).
#[cfg(any(feature = "taffy", test))]
pub(crate) fn paragraph_has_inline_responsive_typo(store: &NodeStore, pid: NodeId) -> bool {
    const CAP: usize = 64;
    if node_has_own_responsive_typo(store, pid) {
        return true;
    }
    let mut stack = [NodeId::NULL; CAP];
    let mut len = 0usize;
    for &c in store.children(pid) {
        if len == CAP {
            return true;
        }
        stack[len] = c;
        len += 1;
    }
    while len > 0 {
        len -= 1;
        let cur = stack[len];
        if !store.is_inline(cur) {
            continue;
        }
        if inline_node_has_responsive_content(store, cur) {
            return true;
        }
        for &c in store.children(cur) {
            if len == CAP {
                return true;
            }
            stack[len] = c;
            len += 1;
        }
    }
    false
}

/// Applies every `Typography` property present in `pv` onto `style` (same validation as
/// [`resolve_inherited_text`]).
#[inline]
pub(crate) fn apply_patch_to_resolved_text_style(
    pv: RowPatchView<'_>,
    style: &mut ResolvedTextStyle,
) {
    if !pv.has_table::<Typography>() {
        return;
    }
    style.list.apply_patch(pv);
    if let Some(c) = pv.get_prop(Typography::COLOR) {
        style.color = c;
    }
    if let Some(fs) = pv.get_prop(Typography::FONT_SIZE)
        && fs.is_finite()
        && fs >= 0.0
    {
        style.font_size = fs;
    }
    if let Some(lh) = pv.get_prop(Typography::LINE_HEIGHT)
        && (lh.is_auto() || (lh.value().is_finite() && lh.value() >= 0.0))
    {
        style.line_height = lh;
    }
    if let Some(ls) = pv.get_prop(Typography::LETTER_SPACING)
        && ls.is_finite()
    {
        style.letter_spacing = ls;
    }
    if let Some(ml) = pv.get_prop(Typography::MAX_LINES) {
        style.max_lines = ml.map_or(0, |nz| u32::from(nz.get()));
    }
    if let Some(fw) = pv.get_prop(Typography::FONT_WEIGHT) {
        style.font_weight = fw;
    }
    if let Some(st) = pv.get_prop(Typography::FONT_STYLE) {
        style.font_style = st;
    }
    if let Some(ws) = pv.get_prop(Typography::WHITE_SPACE) {
        style.white_space = ws;
    }
    if let Some(wb) = pv.get_prop(Typography::WORD_BREAK) {
        style.word_break = wb;
    }
    if let Some(ow) = pv.get_prop(Typography::OVERFLOW_WRAP) {
        style.overflow_wrap = ow;
    }
    if let Some(ta) = pv.get_prop(Typography::TEXT_ALIGN) {
        style.text_align = ta;
    }
    if let Some(td) = pv.get_prop(Typography::TEXT_DECORATION) {
        style.text_decoration = td;
    }
    if let Some(tt) = pv.get_prop(Typography::TEXT_TRANSFORM) {
        style.text_transform = tt;
    }
    if let Some(va) = pv.get_prop(Typography::VERTICAL_ALIGN) {
        style.vertical_align = va;
    }
    if let Some(to) = pv.get_prop(Typography::TEXT_OVERFLOW) {
        style.text_overflow.mode = to;
    }
    if let Some(fv) = pv.get_res_id(Typography::FONT_VARIATIONS) {
        style.font_variations = fv;
    }
}

/// Effective text style of `id` under `env`: `base -> @media -> @container` resolved on every
/// ancestor, then inherited, exactly like CSS cascade-then-inherit. When no ancestor-or-self
/// carries a `Responsive` row the fold is skipped and `resolve_inherited_text(parent_text)` is
/// returned unchanged.
pub(crate) fn responsive_inherited_text(
    store: &NodeStore,
    id: NodeId,
    parent_text: ResolvedTextStyle,
    env: ResponsiveTextEnv<'_>,
) -> ResolvedTextStyle {
    // Record only nodes that can change the fold (a `Typography` or `Responsive` row); all other
    // ancestors pass their parent's style through unchanged.
    let mut chain = [NodeId::NULL; MAX_STYLED_ANCESTORS];
    let mut len = 0usize;
    let mut any_responsive = false;
    let mut cur = Some(id);
    for _ in 0..crate::MAX_TREE_DEPTH {
        let Some(n) = cur else { break };
        let responsive = store.has::<Responsive>(n);
        if (responsive || store.has::<Typography>(n)) && len < MAX_STYLED_ANCESTORS {
            chain[len] = n;
            len += 1;
            any_responsive |= responsive;
        }
        cur = store.parent(n).filter(|&p| p != n);
    }
    if !any_responsive {
        return resolve_inherited_text(store, id, parent_text);
    }
    let mut style = ResolvedTextStyle::default();
    for &n in chain[..len].iter().rev() {
        style = resolve_inherited_text(store, n, style);
        if store.has::<Responsive>(n) {
            visit_node_responsive_patches(
                store,
                n,
                env.media,
                (env.container_scope_of)(n),
                env.container_records,
                |_, pv| {
                    apply_patch_to_resolved_text_style(pv, &mut style);
                },
            );
        }
    }
    style
}

/// Recompile key of a responsive paragraph: the `MediaEnv` plus the committed `@container` scope of
/// `pid` and of every `Responsive` ancestor whose typography it may inherit.
#[cfg(feature = "taffy")]
pub(crate) fn paragraph_env_hash(
    store: &NodeStore,
    pid: NodeId,
    media_signature: u64,
    container_scope_of: &dyn Fn(NodeId) -> ContainerScope,
) -> u64 {
    let mut chain = mix64(0, container_scope_of(pid).chain);
    let mut cur = store.parent(pid).filter(|&p| p != pid);
    for _ in 0..crate::MAX_TREE_DEPTH {
        let Some(n) = cur else { break };
        if store.has::<Responsive>(n) {
            chain = mix64(chain, container_scope_of(n).chain);
        }
        cur = store.parent(n).filter(|&p| p != n);
    }
    super::env_hash(media_signature, chain)
}

/// Responsive paragraphs compiled under a live layout env (the committed store holds the runs
/// of the last committed env), each compiled once per env and pass: Taffy measures a paragraph
/// several times per pass under the same env.
#[cfg(feature = "taffy")]
#[derive(Debug, Default)]
pub(crate) struct MeasureParagraphs {
    pub(crate) store: crate::ParagraphStore,
    /// Per paragraph root: `(pass_gen, env_key)` its scratch runs were compiled under.
    compiled: GenSlots<(u64, u64)>,
    pass_gen: u64,
}

#[cfg(feature = "taffy")]
impl MeasureParagraphs {
    /// Advances the pass epoch in O(1) so base-row edits invalidate scratch compiles without
    /// sweeping every node slot.
    pub(crate) fn begin_pass(&mut self, cap: usize) {
        self.compiled.ensure_len(cap);
        self.pass_gen = self.pass_gen.wrapping_add(1);
        if self.pass_gen == 0 {
            self.compiled.reset_all();
            self.pass_gen = 1;
        }
    }

    /// Whether `pid` still needs compiling under `env_key`; records it as compiled.
    pub(crate) fn needs_compile(&mut self, pid: NodeId, env_key: u64) -> bool {
        let key = (self.pass_gen, env_key);
        if self.compiled.get(pid) == Some(key) {
            return false;
        }
        self.compiled.set(pid, key);
        true
    }

    pub(crate) fn reset(&mut self) {
        self.store.reset();
        self.compiled.release();
        self.pass_gen = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_store::{ChangeSet, ResourceId, RowPatch};
    use nativeview_tables::StylePatchExt;
    use nativeview_tables::font_variation::{FontAxisTag, FontVariationAxis, FontVariations};
    use nativeview_tables::media::{MediaQuery, ResponsiveRule};
    use nativeview_tables::tables::TextContent;

    #[test]
    fn responsive_media_propagates_font_variations_and_invalidates_paragraph_compile() {
        let mut store = NodeStore::new();
        let (vars_id, root_text) = {
            let mut tx = store.tx();
            let n = tx.create();
            tx.edit::<TextContent>(n).text("Variable");
            let vars_id = tx.with_temp_resources(|r| {
                let id = r.intern(&FontVariations::from_axes([
                    FontVariationAxis::new(FontAxisTag::WGHT, 750.0).unwrap(),
                    FontVariationAxis::new(FontAxisTag::OPSZ, 28.0).unwrap(),
                ]));
                r.tx().edit::<Responsive>(n).rules(Some(&ResponsiveRules::new(vec![ResponsiveRule {
                    query: MediaQuery::min_width(600),
                    patch: RowPatch::new().font_variations_id(id),
                }])));
                id
            });
            tx.set_children(NodeId::ROOT, &[n]);
            tx.commit_into(&mut ChangeSet::default());
            (vars_id, n)
        };

        let no_scope = |_: NodeId| ContainerScope::default();
        let narrow = MediaEnv { width_pt: 400.0, ..MediaEnv::default() };
        let wide = MediaEnv { width_pt: 800.0, ..MediaEnv::default() };

        let narrow_env = ResponsiveTextEnv {
            media: &narrow,
            container_scope_of: &no_scope,
            container_records: None,
        };
        let wide_env = ResponsiveTextEnv {
            media: &wide,
            container_scope_of: &no_scope,
            container_records: None,
        };

        assert_eq!(
            responsive_inherited_text(&store, root_text, ResolvedTextStyle::default(), narrow_env)
                .font_variations,
            ResourceId::NONE
        );
        assert_eq!(
            responsive_inherited_text(&store, root_text, ResolvedTextStyle::default(), wide_env)
                .font_variations,
            vars_id
        );

        let mut paras = crate::ParagraphStore::default();
        let (lc1, pc1) = paras.recompile_paragraph(
            &store, root_text, ResolvedTextStyle::default(), false, None, Some(narrow_env),
        );
        assert!(lc1 && pc1, "initial compile marks layout and paint changed");
        let (lc2, pc2) = paras.recompile_paragraph(
            &store, root_text, ResolvedTextStyle::default(), false, None, Some(narrow_env),
        );
        assert!(!lc2 && !pc2, "unchanged env is a clean no-op");
        let (lc3, pc3) = paras.recompile_paragraph(
            &store, root_text, ResolvedTextStyle::default(), false, None, Some(wide_env),
        );
        assert!(lc3 && pc3, "crossing @media font_variations breakpoint must dirty paragraph layout & paint");
    }

    /// Responsive typography on an overlay card nested in a run belongs to the card's own
    /// paragraph, never the enclosing one; the same rule on the run itself does.
    #[test]
    fn inline_responsive_typo_skips_out_of_flow_overlays() {
        use nativeview_tables::tables::{Overlay, OverlayFlags, OverlayLayer};
        let rule = |r: &mut nativeview_store::TempResources<'_>, n: NodeId| {
            let id = r.intern(&FontVariations::from_axes([
                FontVariationAxis::new(FontAxisTag::WGHT, 750.0).unwrap(),
            ]));
            r.tx().edit::<Responsive>(n).rules(Some(&ResponsiveRules::new(vec![ResponsiveRule {
                query: MediaQuery::min_width(600),
                patch: RowPatch::new().font_variations_id(id),
            }])));
        };
        let mut store = NodeStore::new();
        let (p, link, card, card_text) = {
            let mut tx = store.tx();
            let [p, link, label, card, card_text] = [(); 5].map(|_| tx.create());
            tx.set_children(NodeId::ROOT, &[p]);
            tx.set_children(p, &[link]);
            tx.set_children(link, &[label, card]);
            tx.set_children(card, &[card_text]);
            tx.edit::<TextContent>(p).text("See ");
            tx.edit::<TextContent>(label).text("link");
            tx.edit::<TextContent>(card_text).text("Quick doc");
            tx.edit::<Overlay>(card).layer(OverlayLayer::Popover).options(OverlayFlags::OPEN);
            tx.with_temp_resources(|r| {
                rule(r, card);
                rule(r, card_text);
            });
            tx.commit_into(&mut ChangeSet::default());
            (p, link, card, card_text)
        };
        assert!(store.is_inline(link) && store.is_out_of_flow(card));
        assert!(!paragraph_has_inline_responsive_typo(&store, p), "the card's rules are its own");
        assert!(paragraph_has_inline_responsive_typo(&store, card_text));

        let mut tx = store.tx();
        tx.with_temp_resources(|r| rule(r, link));
        tx.commit_into(&mut ChangeSet::default());
        assert!(paragraph_has_inline_responsive_typo(&store, p), "a run's rules are the paragraph's");
    }
}
