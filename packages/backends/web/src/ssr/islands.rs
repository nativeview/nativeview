//! Automatic island boundary discovery and static-stripped SSR emission (`SsrIslandMode`,
//! `SsrRenderOptions`, `DiscoveredIsland`, and compact base64url `FlatState` props encoding).

use nativeview_abi::hash::HashMap;
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{DebugId, DragDrop, Interaction, Scroll};

use crate::table_system::WebTableRegistry;

/// Controls whether SSR emits hydration markers on every node, automatically partitions static
/// outer subtrees from minimal interactive island roots, or emits pure static HTML.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SsrIslandMode {
    /// Default full-page hydration: emit `data-nv-id` on every node and `data-nv-ssr-hash` on root.
    #[default]
    Full,
    /// Automatic island partitioning: static outer/sibling subtrees omit `data-nv-id` completely;
    /// minimal interactive roots emit `data-nv-island="<id>"` + `data-nv-hydrate="<trigger>"`
    /// (plus optional compact base64url `data-nv-props="..."`) and preserve `data-nv-id` inside
    /// their island subtrees. Purely static pages emit zero island markers and zero `data-nv-id`s.
    Auto,
    /// Pure static HTML: omit all `data-nv-id`, `data-nv-ssr-hash`, and island markers.
    Static,
}

/// Options controlling [`crate::WebBackend::render_ssr_with_options`] island boundary discovery
/// and hydration marker emission.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SsrRenderOptions {
    /// Partitioning mode (`Full`, `Auto`, or `Static`).
    pub island_mode: SsrIslandMode,
    /// Default hydration trigger stamped onto auto-discovered interactive island roots
    /// (`"load"`, `"idle"`, `"visible"`, `"interaction"`, or `"adaptive"`).
    pub default_trigger: &'static str,
    /// Optional serialized `FlatState` binary payloads keyed by island root [`NodeId`], emitted
    /// as compact base64url `data-nv-props="..."` attributes.
    pub island_props: Vec<(NodeId, Vec<u8>)>,
}

impl Default for SsrRenderOptions {
    fn default() -> Self {
        Self {
            island_mode: SsrIslandMode::Full,
            default_trigger: "interaction",
            island_props: Vec::new(),
        }
    }
}

impl SsrRenderOptions {
    /// Creates options for automatic island partitioning (`SsrIslandMode::Auto`).
    #[must_use]
    pub fn auto_islands() -> Self {
        Self {
            island_mode: SsrIslandMode::Auto,
            ..Self::default()
        }
    }

    /// Creates options for pure static HTML emission (`SsrIslandMode::Static`).
    #[must_use]
    pub fn static_only() -> Self {
        Self {
            island_mode: SsrIslandMode::Static,
            ..Self::default()
        }
    }

    /// Overrides the default trigger directive for auto-discovered islands.
    #[must_use]
    pub const fn with_default_trigger(mut self, trigger: &'static str) -> Self {
        self.default_trigger = trigger;
        self
    }

    /// Attaches a serialized binary `FlatState` props payload to `node`.
    #[must_use]
    pub fn with_island_props(mut self, node: NodeId, bytes: Vec<u8>) -> Self {
        self.island_props.push((node, bytes));
        self
    }
}

/// Metadata for a single discovered or explicit island root emitted during SSR.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredIsland {
    /// Store node acting as the island boundary.
    pub node: NodeId,
    /// Stable island identifier (`data-nv-island="<id>"`).
    pub id: String,
    /// Hydration trigger directive (`data-nv-hydrate="<trigger>"`).
    pub trigger: String,
    /// Optional compact base64url-encoded `FlatState` props (`data-nv-props="..."`).
    pub props_b64: Option<String>,
    /// `true` when already stamped by an explicit `Island` / `IslandRegion` plugin table.
    pub explicit: bool,
}

/// Lookup table produced by [`discover_islands`] guiding `emit_ssr_node`.
#[derive(Default)]
pub(crate) struct IslandDiscovery {
    pub(crate) roots: HashMap<u32, usize>,
    pub(crate) islands: Vec<DiscoveredIsland>,
}

impl IslandDiscovery {
    #[inline]
    pub(crate) fn root_for(&self, id: NodeId) -> Option<&DiscoveredIsland> {
        self.roots.get(&id.raw()).and_then(|&idx| self.islands.get(idx))
    }
}

/// Discovers minimal interactive island roots in `store` when `opts.island_mode == Auto`.
///
/// Static outer containers and sibling subtrees are left unmarked (and emit zero `data-nv-id`);
/// the shallowest interactive node in each interactive branch becomes an island boundary.
pub(crate) fn discover_islands(
    store: &NodeStore,
    registry: &WebTableRegistry,
    opts: &SsrRenderOptions,
) -> IslandDiscovery {
    let mut discovery = IslandDiscovery::default();
    if opts.island_mode != SsrIslandMode::Auto {
        return discovery;
    }
    let mut props_map: HashMap<u32, String> = HashMap::default();
    for (node, bytes) in &opts.island_props {
        if !bytes.is_empty() {
            props_map.insert(node.raw(), encode_island_props(bytes));
        }
    }
    let mut attr_buf = String::new();
    walk_discover(
        store,
        registry,
        NodeId::ROOT,
        opts.default_trigger,
        &props_map,
        &mut attr_buf,
        &mut discovery,
    );
    discovery
}

fn walk_discover(
    store: &NodeStore,
    registry: &WebTableRegistry,
    id: NodeId,
    default_trigger: &'static str,
    props_map: &HashMap<u32, String>,
    attr_buf: &mut String,
    out: &mut IslandDiscovery,
) {
    if !store.is_live(id) {
        return;
    }
    let active = registry.active_mask(store, id);
    if id != NodeId::ROOT {
        // 1. Check for explicit `Island` / `IslandRegion` plugin attributes (`data-nv-island="..."`).
        let attrs_mask = active & registry.ssr_attrs_mask();
        if attrs_mask != 0 {
            attr_buf.clear();
            let (tag, _) = registry.resolve_tag_with_active(store, id, active);
            registry.for_each_in_mask(attrs_mask, |sys| {
                sys.write_ssr_attrs_for_tag(store, id, tag, None, attr_buf);
            });
            if let Some(explicit_id) = extract_attr(attr_buf, "data-nv-island") {
                let trigger = extract_attr(attr_buf, "data-nv-hydrate")
                    .unwrap_or(default_trigger)
                    .to_owned();
                let idx = out.islands.len();
                out.islands.push(DiscoveredIsland {
                    node: id,
                    id: explicit_id.to_owned(),
                    trigger,
                    props_b64: props_map.get(&id.raw()).cloned(),
                    explicit: true,
                });
                out.roots.insert(id.raw(), idx);
                return;
            }
        }

        // 2. Check if this node is locally interactive (event listeners, native form controls,
        //    draggable/scroll listeners, or explicit props attached).
        let (tag, _) = registry.resolve_tag_with_active(store, id, active);
        if is_locally_interactive(store, id, tag) || props_map.contains_key(&id.raw()) {
            let island_id = stable_island_id(store, id, tag);
            let idx = out.islands.len();
            out.islands.push(DiscoveredIsland {
                node: id,
                id: island_id,
                trigger: default_trigger.to_owned(),
                props_b64: props_map.get(&id.raw()).cloned(),
                explicit: false,
            });
            out.roots.insert(id.raw(), idx);
            return;
        }
    }

    for &child in store.children(id) {
        walk_discover(store, registry, child, default_trigger, props_map, attr_buf, out);
    }
}

fn is_locally_interactive(store: &NodeStore, id: NodeId, tag: &str) -> bool {
    if let Some(inter) = store.try_row::<Interaction>(id)
        && (!inter.listeners().is_empty() || inter.global_key_target())
    {
        return true;
    }
    if let Some(scroll) = store.try_row::<Scroll>(id)
        && !scroll.listeners().is_empty()
    {
        return true;
    }
    if let Some(dd) = store.try_row::<DragDrop>(id)
        && (dd.draggable() || !dd.listeners().is_empty())
    {
        return true;
    }
    matches!(
        tag,
        "button" | "input" | "select" | "textarea" | "form" | "details"
    )
}

fn stable_island_id(store: &NodeStore, id: NodeId, tag: &str) -> String {
    if let Some(dbg) = store.try_row::<DebugId>(id) {
        if !dbg.id().is_empty() {
            return dbg.id().to_owned();
        }
        if !dbg.test_id().is_empty() {
            return dbg.test_id().to_owned();
        }
    }
    let mut h = nativeview_abi::Xxh64Hasher::new(0);
    h.update(tag.as_bytes());
    h.update(&id.raw().to_le_bytes());
    format!("nv-i-{:08x}", h.digest() as u32)
}

fn extract_attr<'a>(attrs: &'a str, name: &str) -> Option<&'a str> {
    let needle = format!(" {name}=\"");
    let start = attrs.find(&needle)? + needle.len();
    let end = attrs[start..].find('"')?;
    Some(&attrs[start..start + end])
}

/// Encodes binary `FlatState` island props into compact unpadded RFC 4648 base64url (zero `serde_json`).
#[must_use]
pub fn encode_island_props(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0];
        let b1 = *chunk.get(1).unwrap_or(&0);
        let b2 = *chunk.get(2).unwrap_or(&0);
        out.push(TABLE[(b0 >> 2) as usize] as char);
        out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
        }
        if chunk.len() > 2 {
            out.push(TABLE[(b2 & 0x3f) as usize] as char);
        }
    }
    out
}

/// Decodes unpadded RFC 4648 base64url `data-nv-props` back into raw `FlatState` bytes.
#[must_use]
pub fn decode_island_props(encoded: &str) -> Option<Vec<u8>> {
    let val = |b: u8| -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'-' => Some(62),
            b'_' => Some(63),
            _ => None,
        }
    };
    let raw = encoded.as_bytes();
    if raw.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity((raw.len() * 3) / 4);
    for chunk in raw.chunks(4) {
        let v0 = val(chunk[0])?;
        let v1 = val(chunk[1])?;
        out.push((v0 << 2) | (v1 >> 4));
        if chunk.len() >= 3 {
            let v2 = val(chunk[2])?;
            out.push((v1 << 4) | (v2 >> 2));
            if chunk.len() == 4 {
                let v3 = val(chunk[3])?;
                out.push((v2 << 6) | v3);
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::WebBackend;
    use nativeview_store::ChangeSet;
    use nativeview_tables::tables::{DebugId, Interaction, TextContent};

    #[test]
    fn base64url_island_props_round_trips_arbitrary_bytes() {
        for payload in [
            b"".as_slice(),
            b"a",
            b"ab",
            b"abc",
            b"abcd",
            &[0x00, 0xff, 0xfe, 0x7f, 0x80, 0x42, 0x13, 0x37],
        ] {
            let enc = encode_island_props(payload);
            assert!(!enc.contains('='), "must be unpadded base64url: {enc}");
            assert!(!enc.contains('+') && !enc.contains('/'));
            assert_eq!(decode_island_props(&enc).as_deref(), Some(payload));
        }
        assert_eq!(decode_island_props("!invalid!"), None);
    }

    #[test]
    fn auto_islands_strips_static_ids_and_marks_only_minimal_interactive_roots() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (article, heading, btn, btn_label) = {
            let mut tx = store.tx();
            let article = tx.create();
            let heading = tx.create();
            let btn = tx.create();
            let btn_label = tx.create();
            tx.set_children(NodeId::ROOT, &[article]);
            tx.set_children(article, &[heading, btn]);
            tx.set_children(btn, &[btn_label]);
            tx.edit::<TextContent>(heading).text("Static Prose");
            tx.edit::<DebugId>(btn).test_id("theme-toggle");
            tx.edit::<Interaction>(btn)
                .listeners(nativeview_store::EventSet::from_raw(1));
            tx.edit::<TextContent>(btn_label).text("Toggle");
            tx.commit_into(&mut changes);
            (article, heading, btn, btn_label)
        };

        let backend = WebBackend::new();
        let opts = SsrRenderOptions::auto_islands()
            .with_default_trigger("interaction")
            .with_island_props(btn, vec![1, 2, 3, 4]);
        let ssr = backend.render_ssr_with_options(&store, &opts);

        assert!(ssr.has_islands());
        assert_eq!(ssr.discovered_islands.len(), 1);
        assert_eq!(ssr.discovered_islands[0].node, btn);
        assert_eq!(ssr.discovered_islands[0].id, "theme-toggle");
        assert_eq!(ssr.discovered_islands[0].trigger, "interaction");
        assert_eq!(
            ssr.discovered_islands[0].props_b64.as_deref(),
            Some(encode_island_props(&[1, 2, 3, 4]).as_str())
        );

        // Static outer nodes MUST NOT carry `data-nv-id` or `data-nv-ssr-hash`.
        assert!(!ssr.html.contains("data-nv-ssr-hash="), "html={}", ssr.html);
        assert!(!ssr.html.contains(&format!("data-nv-id=\"{}\"", NodeId::ROOT.raw())));
        assert!(!ssr.html.contains(&format!("data-nv-id=\"{}\"", article.raw())));
        assert!(!ssr.html.contains(&format!("data-nv-id=\"{}\"", heading.raw())));

        // Interactive root carries `data-nv-island`, `data-nv-hydrate`, `data-nv-props`, and
        // preserves `data-nv-id` inside its island subtree.
        assert!(ssr.html.contains("data-nv-island=\"theme-toggle\""), "html={}", ssr.html);
        assert!(ssr.html.contains("data-nv-hydrate=\"interaction\""), "html={}", ssr.html);
        assert!(
            ssr.html.contains(&format!("data-nv-props=\"{}\"", encode_island_props(&[1, 2, 3, 4]))),
            "html={}",
            ssr.html
        );
        assert!(ssr.html.contains(&format!("data-nv-id=\"{}\"", btn.raw())));
        assert!(ssr.html.contains(&format!("data-nv-id=\"{}\"", btn_label.raw())));
    }

    #[test]
    fn purely_static_page_in_auto_mode_emits_zero_islands_and_zero_hydration_ids() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        {
            let mut tx = store.tx();
            let p = tx.create();
            tx.set_children(NodeId::ROOT, &[p]);
            tx.edit::<TextContent>(p).text("Pure static document");
            tx.commit_into(&mut changes);
        }

        let backend = WebBackend::new();
        let ssr = backend.render_ssr_with_options(&store, &SsrRenderOptions::auto_islands());
        assert!(!ssr.has_islands());
        assert!(!ssr.html.contains("data-nv-id="), "html={}", ssr.html);
        assert!(!ssr.html.contains("data-nv-island="), "html={}", ssr.html);
        assert!(!ssr.html.contains("data-nv-ssr-hash="), "html={}", ssr.html);
        assert!(ssr.html.contains("Pure static document"));
    }
}
