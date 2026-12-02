
/// Custom negative error enum (`#[repr(i32)]`) for lossless `BatchError<MenuError>` verification.

#[nve_hybrid_spec(namespace = "batch_services")]
pub mod ffi {
    #[repr(i32)]
    #[nve_hybrid_enum]
    pub enum MenuError {
        DuplicateId = -100,
        NotFound = -101,
        LimitReached = -102,
    }

    /// POD flags enum (`#[repr(u8)]`) for command-buffer encoding & invalid-discriminant fuzzing.
    #[repr(u8)]
    #[nve_hybrid_enum]
    pub enum MenuItemKind {
        Normal = 1,
        Checkable = 2,
        Separator = 3,
    }

    /// Fixed-size POD rect struct containing a fixed array `[f32; 4]`.
    #[repr(C)]
    #[nve_hybrid_struct]
    pub struct MenuRect {
        pub bounds: [f32; 4],
        pub flags: u32,
    }

    /// Non-POD record exercising nested `String`, `Vec`, `Option`, and `[u8; 4]`.
    #[nve_hybrid_struct]
    pub struct BatchRecord {
        pub label: String,
        pub tags: Vec<u32>,
        pub note: Option<String>,
        pub magic: [u8; 4],
    }

    /// Void-only `impl = "host"` capability modeling desktop menu POD-ID construction chains.
    #[nve_hybrid_module(
        name = "DesktopMenu",
        binding = "direct",
        impl = "host",
        interface_id = 0x2101
    )]
    #[batchable]
    pub trait DesktopMenuSpec {
        fn create_submenu(&self, parent_id: u32, submenu_id: u32, title: String) -> Result<(), MenuError>;
        fn add_item(&self, menu_id: u32, item_id: u32, kind: MenuItemKind, label: String) -> Result<(), MenuError>;
        fn set_item_checked(&self, item_id: u32, checked: bool) -> Result<(), MenuError>;
        fn set_rect(&self, menu_id: u32, rect: MenuRect) -> Result<(), MenuError>;
        #[event]
        fn on_action(item_id: u32);
    }

    /// Mixed void + value-returning `impl = "host"` capability with `String` error channel,
    /// non-batchable `#[optional]` sibling, and `async fn` sibling.
    #[nve_hybrid_module(
        name = "NoteVault",
        binding = "direct",
        impl = "host",
        interface_id = 0x2102
    )]
    pub trait NoteVaultSpec {
        #[batchable]
        fn put_note(&self, key: String, body: String) -> Result<(), String>;
        #[batchable]
        fn get_note(&self, key: String) -> Result<Option<String>, String>;
        #[batchable]
        fn delete_note(&self, key: String) -> Result<bool, String>;
        #[batchable]
        fn echo_record(&self, rec: BatchRecord) -> Result<BatchRecord, String>;
        #[optional]
        fn flush_sync(&self) -> Result<(), String>;
        async fn sync_remote(&self, token: String) -> Result<u32, String>;
    }

    /// Stateful `impl = "rust"` capability mixing infallible and fallible `#[batchable]` methods
    /// alongside a non-batchable sync method.
    #[nve_hybrid_module(
        name = "BatchKv",
        binding = "direct",
        impl = "rust",
        interface_id = 0x2103
    )]
    pub trait BatchKvSpec {
        #[batchable]
        fn put(&self, key: String, value: Vec<u8>) -> Result<(), NveModStatus>;
        #[batchable]
        fn get(&self, key: String) -> Result<Option<Vec<u8>>, NveModStatus>;
        #[batchable]
        fn inc_counter(&self, delta: u64) -> u64;
        #[batchable]
        fn sum_vec(&self, xs: Vec<u32>, fixed: [u16; 4]) -> u64;
        #[batchable]
        fn echo_record(&self, rec: BatchRecord) -> Result<BatchRecord, NveModStatus>;
        fn non_batch_ping(&self) -> u32;
    }
}
pub use ffi::*;
