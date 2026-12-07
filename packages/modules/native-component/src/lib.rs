//! Host-native components by name for [Native View Engine](https://docs.rs/nativeview).
//!
//! `nativeview-native-component` defines the `nv.native_component` table ([`NativeComponent`]) and
//! its binary [`NativeComponentProps`] resource so applications can embed arbitrary host-registered
//! views—such as React Native Fabric components imported via `nv codegen import-rn` or custom
//! platform widgets—directly inside a NativeView scene.
//!
//! Each host realizes rows through its own factory registry (`nativeview-native-component-skia`,
//! `nativeview-native-component-web`, Apple, Android, GTK, Qt, Windows, or Flutter). Unregistered
//! component names render a consistent magenta placeholder using [`placeholder_label`] and the
//! shared [`policy`] constants, while component events flow back to Rust as custom named events.
//!
//! ![Native View Engine Platform Host Integration](https://nativeview.org/assets/docs/module-platform-host.svg)
//!
//! ## Quick Start
//!
//! Author a [`NativeComponent`] row with binary `NvBinValue` props encoded via
//! [`NativeComponentProps::from_map`] into a `NodeStore`:
//!
//! ```rust
//! use nativeview_native_component::{
//!     NativeComponent, NativeComponentProps, NativeComponentValue,
//! };
//! use nativeview_store::{ChangeSet, NodeId, NodeStore};
//!
//! let props = NativeComponentProps::from_map(|m| {
//!     m.key("mapType").str("satellite");
//!     m.key("showsCompass").bool(true);
//! })
//! .expect("encode props");
//!
//! let mut store = NodeStore::new();
//! let mut tx = store.tx();
//! let node = tx.create();
//! tx.set_children(NodeId::ROOT, &[node]);
//! NativeComponentValue {
//!     component: "RNMapsAirMap".to_owned(),
//!     props: Some(props),
//! }
//! .write(&mut tx, node);
//! tx.commit_into(&mut ChangeSet::default());
//!
//! let row = store.try_row::<NativeComponent>(node).expect("native component row");
//! assert_eq!(row.component(), "RNMapsAirMap");
//! assert!(!store.resource::<NativeComponentProps>(row.props()).unwrap().is_empty());
//! ```
//!
//! ## Feature Flags
//!
//! | Feature | Enables |
//! | :--- | :--- |
//! | `view` | [`NativeComponentView`](https://docs.rs/nativeview-native-component/latest/nativeview_native_component/struct.NativeComponentView.html) and `Callback` for mounting `nv.native_component` nodes inside `view!`. |
//!
//! ## Key Types & Modules
//!
//! - [`NativeComponent`] & [`NativeComponentValue`] — sparse published `nv.native_component` table
//!   carrying the registered component name and encoded props handle.
//! - [`NativeComponentProps`] — `FlatResource` wrapper for binary `NvBinValue` prop maps bounded by
//!   [`MAX_PROPS_BYTES`].
//! - [`policy`] — cross-host limits and placeholder RGBA constants generated into every host leaf.
//! - [`placeholder_label`] & [`WEB_EVENT`] — shared diagnostics and browser event bridge constants.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

use std::sync::Arc;

use nativeview_abi::Key64;
use nativeview_store::{
    read_bytes_words, validate_bytes_words, write_bytes_words, FlatResource, NvTable, Res, Str,
    ValidatedWords,
};

#[cfg(feature = "view")]
mod view;
#[cfg(feature = "view")]
pub use view::{Callback, NativeComponentView, TypedStyle};

pub mod policy;

pub use policy::*;

/// Upper bound of one encoded props map in bytes.
pub const MAX_PROPS_BYTES: usize = NATIVE_COMPONENT_MAX_PROPS_BYTES as usize;

/// DOM `CustomEvent` a web custom element dispatches (bubbling, `detail = { name: string, data:
/// Uint8Array }`) to report a component event; every other host calls its emitter directly.
pub const WEB_EVENT: &str = "nv-native-component";

/// Text every host shows (and logs once per name) in place of a component no factory is
/// registered for.
///
/// # Examples
///
/// ```rust
/// use nativeview_native_component::placeholder_label;
///
/// assert_eq!(placeholder_label("MapView"), "Unregistered native component: MapView");
/// ```
pub fn placeholder_label(name: &str) -> String {
    format!("Unregistered native component: {name}")
}

/// Encoded `NvBinValue` props map of one native component (`[byte_len, padded bytes…]` words).
///
/// # Examples
///
/// ```rust
/// use nativeview_native_component::NativeComponentProps;
///
/// let props = NativeComponentProps::from_map(|m| {
///     m.key("zoom").i64(12);
/// })
/// .expect("encode");
/// assert!(!props.0.is_empty());
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct NativeComponentProps(
    /// Raw encoded `NvBinValue` map bytes.
    pub Arc<[u8]>,
);

impl NativeComponentProps {
    /// Encodes one `NvBinValue` map into `NativeComponentProps` using [`nativeview_abi::BinWriter`].
    ///
    /// # Examples
    ///
    /// ```rust
    /// use nativeview_native_component::NativeComponentProps;
    ///
    /// let props = NativeComponentProps::from_map(|m| {
    ///     m.key("title").str("Hello");
    /// })
    /// .unwrap();
    /// assert!(!props.0.is_empty());
    /// ```
    pub fn from_map(
        fill: impl FnOnce(&mut nativeview_abi::BinMapWriter<'_>),
    ) -> Result<Self, nativeview_abi::DecodeError> {
        let mut w = nativeview_abi::BinWriter::new();
        w.map(fill);
        Ok(Self(w.finish()?.into()))
    }
}

impl FlatResource for NativeComponentProps {
    const KIND: Key64 = Key64::of("nv.res.native_component_props");
    type View<'a> = &'a [u8];

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        write_bytes_words(out, &self.0, MAX_PROPS_BYTES)
    }

    fn validate(words: &[u32]) -> bool {
        let mut pos = 0;
        validate_bytes_words(words, &mut pos, MAX_PROPS_BYTES) && pos == words.len()
    }

    #[inline]
    fn view(words: ValidatedWords<'_, Self>) -> &[u8] {
        read_bytes_words(words.as_slice(), &mut 0).unwrap_or_default()
    }
}

/// Host-native component node (`nv.native_component`).
///
/// # Examples
///
/// ```rust
/// use nativeview_native_component::{NativeComponent, NativeComponentValue};
/// use nativeview_store::{ChangeSet, NodeId, NodeStore};
///
/// let mut store = NodeStore::new();
/// let mut tx = store.tx();
/// let node = tx.create();
/// tx.set_children(NodeId::ROOT, &[node]);
/// NativeComponentValue { component: "VideoPlayer".into(), props: None }.write(&mut tx, node);
/// tx.commit_into(&mut ChangeSet::default());
///
/// assert_eq!(store.try_row::<NativeComponent>(node).unwrap().component(), "VideoPlayer");
/// ```
#[derive(NvTable)]
#[nv_table(name = "nv.native_component", storage = "sparse", flags = "publish", priority = 125)]
pub struct NativeComponent {
    /// Registered host component name (RN `codegenNativeComponent` name).
    #[effect(realize)]
    pub component: Str,
    /// `NvBinValue` props map handed to the host component unchanged.
    #[effect(paint)]
    pub props: Res<NativeComponentProps>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn props_words_roundtrip_and_reject_malformed_blocks() {
        for bytes in [&[][..], &[1][..], &[1, 2, 3, 4][..], &[9; 13][..]] {
            let props = NativeComponentProps(bytes.into());
            let mut words = Vec::new();
            assert!(props.write_words(&mut words));
            assert!(NativeComponentProps::validate(&words), "{bytes:?}");
            let view = NativeComponentProps::view(ValidatedWords::try_new(&words).unwrap());
            assert_eq!(view, bytes);
            let mut trailing = words.clone();
            trailing.push(0);
            assert!(!NativeComponentProps::validate(&trailing), "trailing word must be rejected");
        }
        assert!(!NativeComponentProps::validate(&[]));
        assert!(!NativeComponentProps::validate(&[5, 0]), "length past the words");
        assert!(!NativeComponentProps::validate(&[1, 0xFF00]), "non-zero padding");
        let too_big = NativeComponentProps(vec![0; MAX_PROPS_BYTES + 1].into());
        let mut words = vec![42];
        assert!(!too_big.write_words(&mut words));
        assert_eq!(words, [42], "a failed write leaves `out` unchanged");
    }
}
