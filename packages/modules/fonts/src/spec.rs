#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "fonts")]
pub mod ffi {
    /// Detected binary container format of a font payload.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum FontFormat {
        Unknown = 0,
        TrueType = 1,
        OpenType = 2,
        Woff = 3,
        Woff2 = 4,
        TrueTypeCollection = 5,
    }

    /// Posture style derived from OpenType `OS/2` and `head` tables.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum FontStyle {
        Normal = 0,
        Italic = 1,
        Oblique = 2,
    }

    /// Honest per-host capability matrix reported by the active OS font provider.
    #[repr(C)]
    #[nv_hybrid_struct(size = 4)]
    pub struct FontCapabilities {
        #[offset(0)]
        pub register_bytes: bool,
        #[offset(1)]
        pub register_file: bool,
        #[offset(2)]
        pub unregister: bool,
        #[offset(3)]
        pub system_families: bool,
    }

    /// One OpenType variable font design axis parsed from the `fvar` table.
    #[nv_hybrid_struct]
    pub struct FontAxis {
        /// 4-character OpenType axis tag (e.g. `"wght"`, `"opsz"`, `"ital"`).
        pub tag: String,
        /// Human-readable axis name resolved from the `name` table when available.
        pub name: String,
        pub min_value: f32,
        pub default_value: f32,
        pub max_value: f32,
    }

    /// Structured metadata extracted from a TrueType/OpenType/WOFF font payload.
    #[nv_hybrid_struct]
    pub struct FontMetadata {
        pub family: String,
        pub subfamily: String,
        pub postscript_name: String,
        pub format: FontFormat,
        pub weight: u16,
        pub style: FontStyle,
        pub is_variable: bool,
        pub units_per_em: u16,
        pub axes: Vec<FontAxis>,
    }

    /// Summary handle returned when a font is dynamically registered with the OS.
    #[nv_hybrid_struct]
    pub struct RegisteredFont {
        pub handle: u32,
        pub family: String,
        pub weight: u16,
        pub style: FontStyle,
        pub is_variable: bool,
    }

    #[nv_hybrid_module(name = "Fonts", binding = "direct", impl = "host")]
    pub trait FontsSpec {
        /// Query which dynamic font operations are supported by this OS provider.
        fn capabilities(&self) -> Result<FontCapabilities, NvModStatus>;
        /// Register an in-memory font payload (TTF/OTF/WOFF2) with the OS font manager.
        async fn register_bytes(
            &self,
            family: String,
            data: Vec<u8>,
        ) -> Result<RegisteredFont, NvModStatus>;
        /// Register a font file at `path` (or URL on Web) with the OS font manager.
        async fn register_file(
            &self,
            family: String,
            path: String,
        ) -> Result<RegisteredFont, NvModStatus>;
        /// Unregister a previously registered font handle and release OS resources.
        fn unregister(&self, handle: u32) -> Result<(), NvModStatus>;
        /// List all fonts currently registered through this module.
        fn list_registered(&self) -> Result<Vec<RegisteredFont>, NvModStatus>;
        /// List font family names installed on the host operating system.
        fn list_system_families(&self) -> Result<Vec<String>, NvModStatus>;
    }
}
pub use ffi::*;
