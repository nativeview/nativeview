//! Host-native components by name for [Native View Engine](https://docs.rs/nativeview).
//!
//! `nativeview-native-component` defines the `nv.native_component` table ([`NativeComponent`]) and
//! its binary [`NativeComponentProps`] resource so applications can embed host-registered views—such
//! as React Native Fabric components imported via `nv codegen import-rn` or custom platform
//! widgets—inside a NativeView scene.
//!
//! ## Quick Start
//!
//! ```rust
//! use nativeview_native_component::{
//!     NativeComponent, NativeComponentProps, NativeComponentValue,
//! };
//! use nativeview_store::{ChangeSet, NodeId, NodeStore};
//!
//! fn main() -> Result<(), nativeview_abi::DecodeError> {
//!     let props = NativeComponentProps::from_map(|m| {
//!         m.key("mapType").str("satellite");
//!         m.key("showsCompass").bool(true);
//!     })?;
//!
//!     let mut store = NodeStore::new();
//!     let mut tx = store.tx();
//!     let node = tx.create();
//!     tx.set_children(NodeId::ROOT, &[node]);
//!     NativeComponentValue {
//!         component: "RNMapsAirMap".to_owned(),
//!         props: Some(props),
//!     }
//!     .write(&mut tx, node);
//!     tx.commit_into(&mut ChangeSet::default());
//!
//!     let row = store.try_row::<NativeComponent>(node).expect("native component row");
//!     assert_eq!(row.component(), "RNMapsAirMap");
//!     assert!(!store.resource::<NativeComponentProps>(row.props()).unwrap().is_empty());
//!     Ok(())
//! }
//! ```
//!
//! ## Platforms & Feature Flags
//!
//! Each host realizes `nv.native_component` rows through its own factory registry: Apple
//! (AppKit/UIKit and SwiftUI), Android (Views and Jetpack Compose), Web Custom Elements
//! (`nativeview-native-component-web`), Skia painters (`nativeview-native-component-skia`), GTK4,
//! Qt 6, Windows Win32, and Flutter. Unregistered or oversized names render the shared magenta
//! placeholder using [`placeholder_label`] and [`policy`] constants.
//!
//! Enable the optional `view` feature for `NativeComponentView`, `Callback`, and `TypedStyle` to
//! mount `nv.native_component` nodes reactively inside `view!`.
//!
//! Full guides (view mounting, `nv codegen import-rn`, per-host registries, and headless testing)
//! live in `packages/modules/native-component/docs/` and on
//! [nativeview.org/docs/modules/native-component](https://nativeview.org/docs/modules/native-component).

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

#[cfg(doctest)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    mod index {}
    #[doc = include_str!("../docs/getting-started.mdx")]
    mod getting_started {}
    #[doc = include_str!("../docs/host-registries.mdx")]
    mod host_registries {}
    #[doc = include_str!("../docs/testing-and-platforms.mdx")]
    mod testing_and_platforms {}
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
