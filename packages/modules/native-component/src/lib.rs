//! Host-native components by name (`packages/modules/native-component`).
//!
//! One `nv.native_component` row names a component the embedding host registered (for React
//! Native Fabric imports: the `codegenNativeComponent` name) and carries its props as one binary
//! `NvBinValue` map ([`NativeComponentProps`]). Each host realizes the row through its factory
//! registry (unknown names render a visible placeholder) and reports component events back as
//! custom named events (`name` = the RN event prop, e.g. `onChange`; data = `NvBinValue` payload).
//!
//! With the `view` feature, [`NativeComponentView`] mounts such a node from `view!`; `nv codegen
//! import-rn` emits one typed `#[component]` per imported Fabric component on top of it.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use std::sync::Arc;

use nativeview_abi::Key64;
use nativeview_store::{
    read_bytes_words, validate_bytes_words, write_bytes_words, FlatResource, NvTable, Res, Str,
    ValidatedWords,
};

#[cfg(feature = "view")]
mod view;
#[cfg(feature = "view")]
pub use view::{Callback, NativeComponentView};

pub mod policy;

pub use policy::*;

/// Upper bound of one encoded props map.
pub const MAX_PROPS_BYTES: usize = NATIVE_COMPONENT_MAX_PROPS_BYTES as usize;

/// DOM `CustomEvent` a web custom element dispatches (bubbling, `detail = { name: string, data:
/// Uint8Array }`) to report a component event; every other host calls its emitter directly.
pub const WEB_EVENT: &str = "nv-native-component";

/// Text every host shows (and logs once per name) in place of a component no factory is
/// registered for.
pub fn placeholder_label(name: &str) -> String {
    format!("Unregistered native component: {name}")
}

/// Encoded `NvBinValue` props map of one native component (`[byte_len, padded bytes…]` words).
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct NativeComponentProps(pub Arc<[u8]>);

impl NativeComponentProps {
    /// Encodes one `NvBinValue` map into `NativeComponentProps` using [`nativeview_abi::BinWriter`].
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
