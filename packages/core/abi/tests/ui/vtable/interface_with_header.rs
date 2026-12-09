use nativeview_abi::NvAbi;

#[repr(C)]
#[derive(NvAbi)]
#[nativeview_abi(interface = nativeview_abi::NV_IFACE_SURFACE)]
struct NvBadApi {
    pub header: u32,
    pub ping: extern "C" fn(x: u32),
}

fn main() {}
