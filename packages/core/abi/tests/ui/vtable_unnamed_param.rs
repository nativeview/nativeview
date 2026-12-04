use nativeview_abi::NvAbi;

#[repr(C)]
#[derive(NvAbi)]
#[nativeview_abi(vtable)]
struct BadUnnamed {
    pub ping: extern "C" fn(u32),
}

fn main() {}
