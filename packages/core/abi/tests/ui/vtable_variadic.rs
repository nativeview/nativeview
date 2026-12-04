use nativeview_abi::NvAbi;

#[repr(C)]
#[derive(NvAbi)]
#[nativeview_abi(vtable)]
struct BadVariadic {
    pub log: unsafe extern "C" fn(x: u32, ...),
}

fn main() {}
