use nativeview_abi::NvAbi;

#[repr(C)]
#[derive(NvAbi)]
#[nativeview_abi(interface = nativeview_abi::NV_IFACE_SURFACE)]
struct Foo {
    pub ping: extern "C" fn(x: u32),
}

fn main() {}
