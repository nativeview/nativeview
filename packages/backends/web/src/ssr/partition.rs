//! Automatic interactive boundary discovery and static-stripped SSR emission
//! (`SsrPartitionMode`, `SsrRenderOptions`, `DiscoveredRoot`, and compact base64url `FlatState`
//! props encoding).

use nativeview_abi::hash::HashMap;
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{DebugId, DragDrop, Interaction, Scroll};

use crate::table_system::WebTableRegistry;

/// Controls whether SSR emits hydration markers on every node, automatically partitions static
/// outer subtrees from minimal interactive roots, or emits pure static HTML.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SsrPartitionMode {
    /// Default full-page hydration: emit `data-nv-id` on every node and `data-nv-ssr-hash` on root.
    #[default]
    Full,
    /// Automatic boundary partitioning: static outer/sibling subtrees omit `data-nv-id` completely;
    /// minimal interactive roots emit the caller-supplied root and trigger attributes (plus
    /// optional compact base64url `data-nv-props="..."`) and preserve `data-nv-id` inside their
    /// subtrees. Purely static pages emit zero boundary markers and zero `data-nv-id`s.
    Auto,
    /// Pure static HTML: omit all `data-nv-id`, `data-nv-ssr-hash`, and boundary markers.
    Static,
}

/// Options controlling [`crate::WebBackend::render_ssr_with_options`] boundary discovery and
/// hydration marker emission.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SsrRenderOptions {
    /// Partitioning mode (`Full`, `Auto`, or `Static`).
    pub mode: SsrPartitionMode,
    /// Attribute name stamped with each discovered root's id (supplied by caller vocabulary).
    pub root_attr: &'static str,
    /// Attribute name stamped with each discovered root's activation trigger.
    pub trigger_attr: &'static str,
    /// Default trigger directive stamped onto auto-discovered interactive roots
    /// (`"load"`, `"idle"`, `"visible"`, `"interaction"`, or `"adaptive"`).
    pub default_trigger: &'static str,
    /// Optional serialized `FlatState` binary payloads keyed by root [`NodeId`], emitted
    /// as compact base64url `data-nv-props="..."` attributes.
    pub root_props: Vec<(NodeId, Vec<u8>)>,
}

impl Default for SsrRenderOptions {
    fn default() -> Self {
        Self {
            mode: SsrPartitionMode::Full,
            root_attr: "",
            trigger_attr: "",
            default_trigger: "interaction",
            root_props: Vec::new(),
        }
    }
}

impl SsrRenderOptions {
    /// Creates options for automatic boundary partitioning (`SsrPartitionMode::Auto`) using
    /// caller-provided `root_attr` and `trigger_attr` attribute names.
    #[must_use]
    pub fn auto_partition(root_attr: &'static str, trigger_attr: &'static str) -> Self {
        Self {
            mode: SsrPartitionMode::Auto,
            root_attr,
            trigger_attr,
            ..Self::default()
        }
    }

    /// Creates options for pure static HTML emission (`SsrPartitionMode::Static`).
    #[must_use]
    pub fn static_only() -> Self {
        Self {
            mode: SsrPartitionMode::Static,
            ..Self::default()
        }
    }

    /// Overrides the default trigger directive for auto-discovered interactive roots.
    #[must_use]
    pub const fn with_default_trigger(mut self, trigger: &'static str) -> Self {
        self.default_trigger = trigger;
        self
    }

    /// Attaches a serialized binary `FlatState` props payload to `node`.
    #[must_use]
    pub fn with_root_props(mut self, node: NodeId, bytes: Vec<u8>) -> Self {
        self.root_props.push((node, bytes));
        self
    }
}

/// Metadata for a single discovered or explicit interactive root emitted during SSR.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredRoot {
    /// Store node acting as the interactive boundary.
    pub node: NodeId,
    /// Stable root identifier emitted on `opts.root_attr`.
    pub id: String,
    /// Activation trigger directive emitted on `opts.trigger_attr`.
    pub trigger: String,
    /// Optional compact base64url-encoded `FlatState` props (`data-nv-props="..."`).
    pub props_b64: Option<String>,
    /// `true` when already stamped by an explicit plugin table.
    pub explicit: bool,
}

/// Lookup table produced by [`discover_roots`] guiding `emit_ssr_node`.
#[derive(Default)]
pub(crate) struct RootDiscovery {
    pub(crate) roots: HashMap<u32, usize>,
    pub(crate) items: Vec<DiscoveredRoot>,
    pub(crate) root_attr: &'static str,
    pub(crate) trigger_attr: &'static str,
}

impl RootDiscovery {
    #[inline]
    pub(crate) fn root_for(&self, id: NodeId) -> Option<&DiscoveredRoot> {
        self.roots.get(&id.raw()).and_then(|&idx| self.items.get(idx))
    }
}

/// Discovers minimal interactive roots in `store` when `opts.mode == Auto`.
///
/// Static outer containers and sibling subtrees are left unmarked (and emit zero `data-nv-id`);
/// the shallowest interactive node in each interactive branch becomes a boundary root.
pub(crate) fn discover_roots(
    store: &NodeStore,
    registry: &WebTableRegistry,
    opts: &SsrRenderOptions,
) -> RootDiscovery {
    let mut discovery = RootDiscovery {
        root_attr: opts.root_attr,
        trigger_attr: opts.trigger_attr,
        ..RootDiscovery::default()
    };
    if opts.mode != SsrPartitionMode::Auto {
        return discovery;
    }
    let mut props_map: HashMap<u32, String> = HashMap::default();
    for (node, bytes) in &opts.root_props {
        if !bytes.is_empty() {
            props_map.insert(node.raw(), encode_root_props(bytes));
        }
    }
    let mut attr_buf = String::new();
    walk_discover(
        store,
        registry,
        NodeId::ROOT,
        opts,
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
    opts: &SsrRenderOptions,
    props_map: &HashMap<u32, String>,
    attr_buf: &mut String,
    out: &mut RootDiscovery,
) {
    if !store.is_live(id) {
        return;
    }
    let active = registry.active_mask(store, id);
    if id != NodeId::ROOT {
        // 1. Check for explicit plugin boundary attributes matching `opts.root_attr`.
        let attrs_mask = active & registry.ssr_attrs_mask();
        if attrs_mask != 0 && !opts.root_attr.is_empty() {
            attr_buf.clear();
            let (tag, _) = registry.resolve_tag_with_active(store, id, active);
            registry.for_each_in_mask(attrs_mask, |sys| {
                sys.write_ssr_attrs_for_tag(store, id, tag, None, attr_buf);
            });
            if let Some(explicit_id) = extract_attr(attr_buf, opts.root_attr) {
                let trigger = if opts.trigger_attr.is_empty() {
                    None
                } else {
                    extract_attr(attr_buf, opts.trigger_attr)
                }
                .unwrap_or(opts.default_trigger)
                .to_owned();
                let idx = out.items.len();
                out.items.push(DiscoveredRoot {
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
            let root_id = stable_root_id(store, id, tag);
            let idx = out.items.len();
            out.items.push(DiscoveredRoot {
                node: id,
                id: root_id,
                trigger: opts.default_trigger.to_owned(),
                props_b64: props_map.get(&id.raw()).cloned(),
                explicit: false,
            });
            out.roots.insert(id.raw(), idx);
            return;
        }
    }

    for &child in store.children(id) {
        walk_discover(store, registry, child, opts, props_map, attr_buf, out);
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

fn stable_root_id(store: &NodeStore, id: NodeId, tag: &str) -> String {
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

/// Encodes binary `FlatState` root props into compact unpadded RFC 4648 base64url (zero `serde_json`).
#[must_use]
pub fn encode_root_props(bytes: &[u8]) -> String {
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
pub fn decode_root_props(encoded: &str) -> Option<Vec<u8>> {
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
    fn base64url_root_props_round_trips_arbitrary_bytes() {
        for payload in [
            b"".as_slice(),
            b"a",
            b"ab",
            b"abc",
            b"abcd",
            &[0x00, 0xff, 0xfe, 0x7f, 0x80, 0x42, 0x13, 0x37],
        ] {
            let enc = encode_root_props(payload);
            assert!(!enc.contains('='), "must be unpadded base64url: {enc}");
            assert!(!enc.contains('+') && !enc.contains('/'));
            assert_eq!(decode_root_props(&enc).as_deref(), Some(payload));
        }
        assert_eq!(decode_root_props("!invalid!"), None);
    }

    #[test]
    fn auto_partition_strips_static_ids_and_marks_only_minimal_interactive_roots() {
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
        let opts = SsrRenderOptions::auto_partition("data-test-root", "data-test-trigger")
            .with_default_trigger("interaction")
            .with_root_props(btn, vec![1, 2, 3, 4]);
        let ssr = backend.render_ssr_with_options(&store, &opts);

        assert!(ssr.has_discovered_roots());
        assert_eq!(ssr.discovered_roots.len(), 1);
        assert_eq!(ssr.discovered_roots[0].node, btn);
        assert_eq!(ssr.discovered_roots[0].id, "theme-toggle");
        assert_eq!(ssr.discovered_roots[0].trigger, "interaction");
        assert_eq!(
            ssr.discovered_roots[0].props_b64.as_deref(),
            Some(encode_root_props(&[1, 2, 3, 4]).as_str())
        );

        // Static outer nodes MUST NOT carry `data-nv-id` or `data-nv-ssr-hash`.
        assert!(!ssr.html.contains("data-nv-ssr-hash="), "html={}", ssr.html);
        assert!(!ssr.html.contains(&format!("data-nv-id=\"{}\"", NodeId::ROOT.raw())));
        assert!(!ssr.html.contains(&format!("data-nv-id=\"{}\"", article.raw())));
        assert!(!ssr.html.contains(&format!("data-nv-id=\"{}\"", heading.raw())));

        // Interactive root carries caller root/trigger attrs, `data-nv-props`, and
        // preserves `data-nv-id` inside its subtree.
        assert!(ssr.html.contains("data-test-root=\"theme-toggle\""), "html={}", ssr.html);
        assert!(ssr.html.contains("data-test-trigger=\"interaction\""), "html={}", ssr.html);
        assert!(
            ssr.html.contains(&format!("data-nv-props=\"{}\"", encode_root_props(&[1, 2, 3, 4]))),
            "html={}",
            ssr.html
        );
        assert!(ssr.html.contains(&format!("data-nv-id=\"{}\"", btn.raw())));
        assert!(ssr.html.contains(&format!("data-nv-id=\"{}\"", btn_label.raw())));
    }

    #[test]
    fn purely_static_page_in_auto_mode_emits_zero_roots_and_zero_hydration_ids() {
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
        let opts = SsrRenderOptions::auto_partition("data-test-root", "data-test-trigger");
        let ssr = backend.render_ssr_with_options(&store, &opts);
        assert!(!ssr.has_discovered_roots());
        assert!(!ssr.html.contains("data-nv-id="), "html={}", ssr.html);
        assert!(!ssr.html.contains("data-test-root="), "html={}", ssr.html);
        assert!(!ssr.html.contains("data-nv-ssr-hash="), "html={}", ssr.html);
        assert!(ssr.html.contains("Pure static document"));
    }
}
