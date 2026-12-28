#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "network")]
pub mod ffi {
    /// Transport of the default route, independent of internet validation.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum InterfaceType {
        None = 0,
        Wifi = 1,
        Cellular = 2,
        Ethernet = 3,
        Loopback = 4,
        Other = 5,
    }

    /// The latest route reported by the OS. False cost flags include unknown cost.
    #[repr(C)]
    #[nv_hybrid_struct(size = 5)]
    pub struct NetworkStatus {
        #[offset(0)]
        pub online: bool,
        #[offset(1)]
        pub link: InterfaceType,
        #[offset(2)]
        pub metered: bool,
        #[offset(3)]
        pub constrained: bool,
        #[offset(4)]
        pub expensive: bool,
    }

    #[nv_hybrid_module(name = "Network", binding = "direct", impl = "host")]
    pub trait NetworkSpec {
        /// Read the cached route without making an internet request.
        fn status(&self) -> Result<NetworkStatus, NvModStatus>;
        /// A route, reachability or cost flag changed.
        #[event(retained)]
        fn changed(&self, snapshot: NetworkStatus);
    }
}
pub use ffi::*;
