//! Which parts of a server-rendered page are interactive: finds the island boundaries of a store,
//! so that everything else ships as static HTML without hydration ids.
//!
//! ```ignore
//! let islands = discover_islands(&store, backend.table_registry(), &IslandDiscoveryOptions::new());
//! let ssr = backend.render_ssr_partial(&store, &hydration_roots(&islands));
//! ```

use nativeview_backend_web::html::write_attr;
use nativeview_backend_web::WebTableRegistry;
use nativeview_island::{attr, Island, IslandRegion, IslandTrigger};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{DebugId, DragDrop, Interaction, Scroll};

use crate::write_island_attrs;

/// Options of [`discover_islands`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IslandDiscoveryOptions {
    default_trigger: IslandTrigger,
    props: Vec<(NodeId, String)>,
}

impl Default for IslandDiscoveryOptions {
    fn default() -> Self {
        Self { default_trigger: IslandTrigger::Interaction, props: Vec::new() }
    }
}

impl IslandDiscoveryOptions {
    /// Discovered islands hydrate on the first interaction and carry no props.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Overrides the trigger of islands that name none themselves.
    #[must_use]
    pub const fn with_default_trigger(mut self, trigger: IslandTrigger) -> Self {
        self.default_trigger = trigger;
        self
    }

    /// Attaches serialized binary `FlatState` props to `node`, which makes it an island.
    #[must_use]
    pub fn with_props(mut self, node: NodeId, bytes: &[u8]) -> Self {
        if !bytes.is_empty() {
            self.props.push((node, encode_island_props(bytes)));
        }
        self
    }

    fn props_of(&self, node: NodeId) -> Option<&str> {
        self.props.iter().rev().find(|(id, _)| *id == node).map(|(_, props)| props.as_str())
    }
}

/// One island boundary of a page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredIsland {
    /// Store node acting as the island boundary.
    pub node: NodeId,
    /// Stable island identifier ([`attr::ISLAND`]).
    pub id: String,
    /// When the island hydrates ([`attr::HYDRATE`]).
    pub trigger: IslandTrigger,
    /// Unpadded base64url props ([`attr::PROPS`]).
    pub props_b64: Option<String>,
    /// `true` for an [`Island`] or [`IslandRegion`] node, whose plugin writes the attributes itself.
    pub explicit: bool,
}

/// The `roots` of `WebBackend::render_ssr_partial` for `islands`.
#[must_use]
pub fn hydration_roots(islands: &[DiscoveredIsland]) -> Vec<(NodeId, String)> {
    islands
        .iter()
        .map(|island| {
            let mut attrs = String::new();
            if !island.explicit {
                write_island_attrs(&island.id, island.trigger, &mut attrs);
            }
            if let Some(props) = &island.props_b64 {
                write_attr(attr::PROPS, props, &mut attrs);
            }
            (island.node, attrs)
        })
        .collect()
}

/// Finds the island boundaries of `store` in document order: explicit islands, nodes with props,
/// and the shallowest interactive node of every other branch. Nothing inside an island is one.
#[must_use]
pub fn discover_islands(
    store: &NodeStore,
    registry: &WebTableRegistry,
    opts: &IslandDiscoveryOptions,
) -> Vec<DiscoveredIsland> {
    let mut islands = Vec::new();
    discover_below(store, registry, NodeId::ROOT, opts, &mut islands);
    islands
}

fn discover_below(
    store: &NodeStore,
    registry: &WebTableRegistry,
    parent: NodeId,
    opts: &IslandDiscoveryOptions,
    out: &mut Vec<DiscoveredIsland>,
) {
    for &child in store.children(parent) {
        if !store.is_live(child) {
            continue;
        }
        match island_at(store, registry, child, opts) {
            Some(island) => out.push(island),
            None => discover_below(store, registry, child, opts, out),
        }
    }
}

fn island_at(
    store: &NodeStore,
    registry: &WebTableRegistry,
    node: NodeId,
    opts: &IslandDiscoveryOptions,
) -> Option<DiscoveredIsland> {
    let props = opts.props_of(node);
    let named = store
        .try_row::<Island>(node)
        .map(|row| (row.instance().to_owned(), row.trigger()))
        .or_else(|| store.try_row::<IslandRegion>(node).map(|row| (row.id().to_owned(), row.trigger())));
    let explicit = named.is_some();
    let (id, trigger) = match named {
        Some(named) => named,
        None => {
            let (tag, _) = registry.resolve_tag_with_active(store, node, registry.active_mask(store, node));
            if props.is_none() && !is_locally_interactive(store, node, tag) {
                return None;
            }
            (stable_island_id(store, node, tag), opts.default_trigger)
        }
    };
    Some(DiscoveredIsland { node, id, trigger, props_b64: props.map(str::to_owned), explicit })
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

/// Decodes unpadded RFC 4648 base64url [`attr::PROPS`] back into raw `FlatState` bytes.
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
    use crate::{register_island_systems, IslandWebSystem};
    use nativeview_backend_web::{SsrOutput, WebBackend};
    use nativeview_island::IslandRegionValue;
    use nativeview_store::{ChangeSet, EventSet, Transaction};
    use nativeview_tables::tables::TextContent;

    fn store_of(build: impl FnOnce(&mut Transaction<'_>)) -> NodeStore {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        build(&mut tx);
        tx.commit_into(&mut ChangeSet::default());
        store
    }

    fn render(store: &NodeStore, opts: &IslandDiscoveryOptions) -> (Vec<DiscoveredIsland>, SsrOutput) {
        let mut web = WebBackend::new();
        register_island_systems(web.renderer_mut().registry_mut(), IslandWebSystem::new());
        let islands = discover_islands(store, web.table_registry(), opts);
        let ssr = web.render_ssr_partial(store, &hydration_roots(&islands));
        (islands, ssr)
    }

    fn hydration_id(node: NodeId) -> String {
        format!("data-nv-id=\"{}\"", node.raw())
    }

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
    fn only_the_shallowest_interactive_node_of_a_branch_hydrates() {
        let mut nodes = [NodeId::ROOT; 5];
        let store = store_of(|tx| {
            nodes = std::array::from_fn(|_| tx.create());
            let [article, heading, btn, label, inner] = nodes;
            tx.set_children(NodeId::ROOT, &[article]);
            tx.set_children(article, &[heading, btn]);
            tx.set_children(btn, &[label, inner]);
            tx.edit::<TextContent>(heading).text("Static Prose");
            tx.edit::<DebugId>(btn).test_id("theme-toggle");
            tx.edit::<Interaction>(btn).listeners(EventSet::from_raw(1));
            tx.edit::<TextContent>(label).text("Toggle");
            tx.edit::<Interaction>(inner).listeners(EventSet::from_raw(1));
        });
        let [article, heading, btn, label, inner] = nodes;

        let (islands, ssr) = render(&store, &IslandDiscoveryOptions::new().with_props(btn, &[1, 2, 3, 4]));
        let props = encode_island_props(&[1, 2, 3, 4]);
        assert_eq!(
            islands,
            [DiscoveredIsland {
                node: btn,
                id: "theme-toggle".to_owned(),
                trigger: IslandTrigger::Interaction,
                props_b64: Some(props.clone()),
                explicit: false,
            }]
        );
        assert!(!ssr.html.contains("data-nv-ssr-hash="), "html={}", ssr.html);
        for fixed in [NodeId::ROOT, article, heading] {
            assert!(!ssr.html.contains(&hydration_id(fixed)), "html={}", ssr.html);
        }
        for live in [btn, label, inner] {
            assert!(ssr.html.contains(&hydration_id(live)), "html={}", ssr.html);
        }
        for (name, value) in
            [(attr::ISLAND, "theme-toggle"), (attr::HYDRATE, "interaction"), (attr::PROPS, props.as_str())]
        {
            assert_eq!(ssr.html.matches(&format!("{name}=\"{value}\"")).count(), 1, "html={}", ssr.html);
        }
    }

    #[test]
    fn an_explicit_region_keeps_its_own_id_and_trigger_and_writes_them_once() {
        let mut region = NodeId::ROOT;
        let store = store_of(|tx| {
            region = tx.create();
            tx.set_children(NodeId::ROOT, &[region]);
            IslandRegionValue { id: "chart".to_owned(), trigger: IslandTrigger::Visible }.write(tx, region);
        });
        let opts = IslandDiscoveryOptions::new().with_default_trigger(IslandTrigger::Idle);
        let (islands, ssr) = render(&store, &opts);
        assert_eq!(islands.len(), 1);
        assert_eq!((islands[0].id.as_str(), islands[0].trigger), ("chart", IslandTrigger::Visible));
        assert!(islands[0].explicit);
        assert_eq!(ssr.html.matches(attr::ISLAND).count(), 1, "html={}", ssr.html);
        assert!(ssr.html.contains(&hydration_id(region)), "html={}", ssr.html);
    }

    #[test]
    fn a_static_page_has_no_islands_and_no_hydration_ids() {
        let store = store_of(|tx| {
            let p = tx.create();
            tx.set_children(NodeId::ROOT, &[p]);
            tx.edit::<TextContent>(p).text("Pure static document");
        });
        let (islands, ssr) = render(&store, &IslandDiscoveryOptions::new());
        assert!(islands.is_empty());
        for absent in ["data-nv-id=", attr::ISLAND, "data-nv-ssr-hash="] {
            assert!(!ssr.html.contains(absent), "html={}", ssr.html);
        }
        assert!(ssr.html.contains("Pure static document"));
    }

    #[test]
    fn empty_props_make_no_island() {
        let mut p = NodeId::ROOT;
        let store = store_of(|tx| {
            p = tx.create();
            tx.set_children(NodeId::ROOT, &[p]);
        });
        assert!(render(&store, &IslandDiscoveryOptions::new().with_props(p, &[])).0.is_empty());
        assert_eq!(render(&store, &IslandDiscoveryOptions::new().with_props(p, &[7])).0.len(), 1);
    }
}
