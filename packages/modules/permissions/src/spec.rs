#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "permissions")]
pub mod ffi {
    /// Runtime permissions named by the application's manifest.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum Permission {
        Camera = 0,
        Microphone = 1,
        Location = 2,
        Notifications = 3,
        Photos = 4,
        Contacts = 5,
        Bluetooth = 6,
        PhotosAdd = 7,
        LocationAlways = 8,
        Calendars = 9,
        Motion = 10,
        LocalNetwork = 11,
    }

    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum PermissionState {
        NotDetermined = 0,
        Granted = 1,
        Denied = 2,
        PermanentlyDenied = 3,
        Restricted = 4,
        Limited = 5,
        Unsupported = 6,
        Provisional = 7,
    }

    #[nv_hybrid_module(name = "Permissions", binding = "direct", impl = "host")]
    pub trait PermissionsSpec {
        /// Check without presenting a prompt. Starts observing this permission.
        async fn check(&self, permission: Permission) -> Result<PermissionState, NvModStatus>;
        /// Request access, sharing an existing prompt for this permission.
        async fn request(&self, permission: Permission) -> Result<PermissionState, NvModStatus>;
        /// Open the application's settings page when the OS exposes one.
        async fn open_app_settings(&self) -> Result<bool, NvModStatus>;
        /// A previously checked permission changed.
        #[event]
        fn changed(&self, permission: Permission, state: PermissionState);
    }
}
pub use ffi::*;
