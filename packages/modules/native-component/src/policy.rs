//! Cross-host `nv.native_component` limits and placeholder colors (`nv codegen abi` renders them
//! for every host leaf; colors are packed engine `Rgba` words: `r | g << 8 | b << 16 | a << 24`).

use nativeview_abi::policy::{PolicyConsumer, PolicyHome, PolicyLang};

nativeview_abi::nv_policy! {
    /// Name / props caps and the placeholder look of unregistered components.
    pub policy NATIVE_COMPONENT_POLICY = "native-component" in PolicyHome::Module("native-component"), consumers [
        PolicyConsumer { lang: PolicyLang::C, path: "packages/modules/native-component/" },
        PolicyConsumer { lang: PolicyLang::Swift, path: "packages/modules/native-component/apple/Sources/NativeViewNativeComponentApple/" },
        PolicyConsumer { lang: PolicyLang::Java, path: "packages/modules/native-component/android/" },
        PolicyConsumer { lang: PolicyLang::Dart, path: "packages/modules/native-component/" },
    ];
    /// Longest accepted component name (UTF-8 bytes); longer names render the placeholder.
    pub const NATIVE_COMPONENT_MAX_NAME_BYTES: u32 = 256;
    /// Largest accepted encoded props map.
    pub const NATIVE_COMPONENT_MAX_PROPS_BYTES: u32 = 1 << 20;
    /// Placeholder fill: translucent magenta (`#D946EF` at 15 %), unmistakably "missing".
    pub const NATIVE_COMPONENT_PLACEHOLDER_FILL_RGBA: u64 = 0x26EF_46D9;
    /// Placeholder border and label color (`#A21CAF`).
    pub const NATIVE_COMPONENT_PLACEHOLDER_STROKE_RGBA: u64 = 0xFFAF_1CA2;
}
