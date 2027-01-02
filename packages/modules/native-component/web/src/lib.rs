//! Web and SSR leaf for [`nativeview-native-component`](https://docs.rs/nativeview-native-component)
//! in [Native View Engine](https://docs.rs/nativeview).
//!
//! Realizes `nv.native_component` nodes as app-registered Web Custom Elements through
//! [`WebTableRegistry`]. Map each host component name to a Custom Element tag defined via
//! `customElements.define` using [`NativeComponentWebSystem::with_element`]. On WASM targets the
//! leaf assigns the encoded `NvBinValue` props buffer to `el.nvProps` (`Uint8Array`) on every
//! commit and bridges bubbling `nv-native-component` `CustomEvent`s back into NativeView custom
//! events. A module can use its own custom element name directly when it starts with `nv-`.
//! Other unregistered names render the shared magenta placeholder (both in SSR and live DOM)
//! and log a single warning per name.
//!
//! ![Native View Engine Backends Pipeline](https://nativeview.org/assets/docs/backends-pipeline.svg)
//!
//! ## Quick Start
//!
//! Map component names to Custom Element tags and install the leaf on a [`WebTableRegistry`]:
//!
//! ```rust
//! use nativeview_backend_web::WebTableRegistry;
//! use nativeview_native_component_web::{register, NativeComponentWebSystem};
//!
//! let system = NativeComponentWebSystem::new()
//!     .with_element("MapView", "app-map-view")
//!     .with_element("VideoPlayer", "app-video-player");
//!
//! let mut registry = WebTableRegistry::new();
//! register(&mut registry, system);
//! ```
//!
//! ## Key Types & Functions
//!
//! - [`NativeComponentWebSystem`] — [`WebTableSystem`] implementation resolving component names to
//!   Custom Element tags, SSR attributes, placeholder markup, and live WASM property/event bridges.
//! - [`register`] — installs [`NativeComponentWebSystem`] onto a [`WebTableRegistry`].
//! - [`placeholder_css`] — generates inline CSS matching the shared placeholder colors.
//! - [`COMPONENT_ATTR`] & [`UNREGISTERED_ATTR`] — DOM data attributes emitted during SSR and live
//!   commits.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

#[cfg(target_arch = "wasm32")]
mod wasm;

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::sync::Mutex;

use nativeview_backend_web::{
    is_safe_custom_tag, push_attr_escaped, WebSystemCommitCtx, WebTableCaps, WebTableRegistry,
    WebTableSystem,
};
use nativeview_native_component::{
    placeholder_label, NativeComponent, NATIVE_COMPONENT_MAX_NAME_BYTES,
    NATIVE_COMPONENT_PLACEHOLDER_FILL_RGBA, NATIVE_COMPONENT_PLACEHOLDER_STROKE_RGBA,
};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};

/// Attribute naming the component on its element (SSR and live).
pub const COMPONENT_ATTR: &str = "data-nv-component";
/// Attribute marking a placeholder for an unregistered component.
pub const UNREGISTERED_ATTR: &str = "data-nv-unregistered";

/// [`WebTableSystem`] of `nv.native_component`: component name → Custom Element tag registry.
///
/// # Examples
///
/// ```rust
/// use nativeview_native_component_web::NativeComponentWebSystem;
///
/// let _system = NativeComponentWebSystem::new().with_element("MapView", "my-map-view");
/// ```
#[derive(Debug, Default)]
pub struct NativeComponentWebSystem {
    elements: HashMap<String, &'static str>,
    warned: Mutex<HashSet<String>>,
}

impl NativeComponentWebSystem {
    /// An empty registry: every component renders the placeholder until registered.
    pub fn new() -> Self {
        Self::default()
    }

    /// Realizes component `name` as the Custom Element `tag` (defined by the app through
    /// `customElements.define`).
    ///
    /// # Panics
    /// When `tag` is not a valid Custom Element name.
    pub fn with_element(mut self, name: impl Into<String>, tag: &'static str) -> Self {
        // A Custom Element name starts with a lowercase ASCII letter and contains a hyphen.
        let custom = tag.starts_with(|c: char| c.is_ascii_lowercase())
            && tag.contains('-')
            && !tag.chars().any(|c| c.is_ascii_uppercase());
        assert!(custom && is_safe_custom_tag(tag), "`{tag}` is not a valid Custom Element name");
        self.elements.insert(name.into(), tag);
        self
    }

    /// The registered tag of `node`'s component, `None` for an unregistered (or oversized) name.
    fn element<'s>(&self, store: &'s NodeStore, node: NodeId) -> Option<&'s str> {
        let row = store.try_row::<NativeComponent>(node)?;
        let name = row.component();
        if name.len() > NATIVE_COMPONENT_MAX_NAME_BYTES as usize {
            return None;
        }
        self.elements.get(name).copied().or_else(|| {
            (name.starts_with("nv-") && name.len() > 3 && !name.bytes().any(|b| b.is_ascii_uppercase())
                && is_safe_custom_tag(name)).then_some(name)
        })
    }

    /// Placeholder `(name, label)` of an unregistered `node`, warning once per name.
    fn unregistered(&self, store: &NodeStore, node: NodeId) -> Option<(String, String)> {
        let row = store.try_row::<NativeComponent>(node)?;
        if self.element(store, node).is_some() {
            return None;
        }
        let name = row.component().to_owned();
        let label = placeholder_label(&name);
        if self.warned.lock().unwrap_or_else(|e| e.into_inner()).insert(name.clone()) {
            warn(&label);
        }
        Some((name, label))
    }
}

/// `rgba(..)` CSS of a packed engine `Rgba` word.
fn css_rgba(word: u32) -> String {
    let [r, g, b, a] = word.to_le_bytes();
    format!("rgba({r},{g},{b},{:.3})", f32::from(a) / 255.0)
}

/// Inline CSS of the placeholder box.
///
/// # Examples
///
/// ```rust
/// use nativeview_native_component_web::placeholder_css;
///
/// let css = placeholder_css();
/// assert!(css.contains("border:1px dashed"));
/// ```
pub fn placeholder_css() -> String {
    format!(
        "display:flex;align-items:center;justify-content:center;text-align:center;background:{};border:1px dashed {};color:light-dark(#86198f,#f0abfc);font:12px system-ui,sans-serif;padding:10px 12px;box-sizing:border-box;overflow:hidden;",
        css_rgba(NATIVE_COMPONENT_PLACEHOLDER_FILL_RGBA as u32),
        css_rgba(NATIVE_COMPONENT_PLACEHOLDER_STROKE_RGBA as u32),
    )
}

fn warn(message: &str) {
    #[cfg(target_arch = "wasm32")]
    wasm::warn(message);
    #[cfg(not(target_arch = "wasm32"))]
    eprintln!("nativeview-native-component: {message}");
}

impl WebTableSystem for NativeComponentWebSystem {
    fn slot(&self) -> TableSlot {
        NativeComponent::slot()
    }

    fn priority(&self) -> u8 {
        125
    }

    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::TAG | WebTableCaps::SSR_ATTRS | WebTableCaps::SSR_INNER | WebTableCaps::INLINE_CSS
    }

    fn tag_name<'a>(&self, store: &'a NodeStore, node: NodeId) -> Option<&'a str> {
        Some(self.element(store, node).unwrap_or("div"))
    }

    fn write_ssr_attrs(&self, store: &NodeStore, node: NodeId, _id_scope: Option<&str>, out: &mut String) {
        let Some(row) = store.try_row::<NativeComponent>(node) else {
            return;
        };
        let _ = write!(out, " {COMPONENT_ATTR}=\"");
        push_attr_escaped(row.component(), out);
        out.push('"');
        if self.element(store, node).is_none() {
            let _ = write!(out, " {UNREGISTERED_ATTR}=\"\"");
        }
    }

    fn write_ssr_inner(&self, store: &NodeStore, node: NodeId, _id_scope: Option<&str>, out: &mut String) -> bool {
        let Some((_, label)) = self.unregistered(store, node) else {
            return false;
        };
        push_attr_escaped(&label, out);
        true
    }

    fn write_inline_css(&self, store: &NodeStore, node: NodeId, out: &mut String) {
        if store.try_row::<NativeComponent>(node).is_some() && self.element(store, node).is_none() {
            out.push_str(&placeholder_css());
        }
    }

    fn commit_node(&self, ctx: &mut WebSystemCommitCtx<'_>, store: &NodeStore, node: NodeId, _dirty_words: u32) {
        let Some(row) = store.try_row::<NativeComponent>(node) else {
            return;
        };
        ctx.set_attr(node, COMPONENT_ATTR, row.component());
        match self.unregistered(store, node) {
            Some((_, label)) => {
                ctx.set_attr(node, UNREGISTERED_ATTR, "");
                let mut html = String::new();
                push_attr_escaped(&label, &mut html);
                ctx.set_inner_html(node, html);
            }
            None => {
                ctx.remove_attr(node, UNREGISTERED_ATTR);
                ctx.clear_inner_html(node);
                #[cfg(target_arch = "wasm32")]
                if let Some(el) = ctx.live_element {
                    let props = store
                        .resource::<nativeview_native_component::NativeComponentProps>(row.props())
                        .unwrap_or_default();
                    wasm::set_props(el, props);
                }
            }
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn native_event_bridges(&self) -> &'static [nativeview_backend_web::NativeEventBridge] {
        &wasm::BRIDGES
    }
}

/// Installs the `native-component` web leaf (with its element registry) on a renderer's table registry.
///
/// # Examples
///
/// ```rust
/// use nativeview_backend_web::WebTableRegistry;
/// use nativeview_native_component_web::{register, NativeComponentWebSystem};
///
/// let mut registry = WebTableRegistry::new();
/// register(&mut registry, NativeComponentWebSystem::new());
/// ```
pub fn register(registry: &mut WebTableRegistry, system: NativeComponentWebSystem) {
    registry.register(system);
}

/// Make module-owned elements available without replacing the application's mappings.
pub fn ensure_registered(registry: &mut WebTableRegistry) {
    if !registry.contains(NativeComponent::slot()) {
        register(registry, NativeComponentWebSystem::new());
    }
}
