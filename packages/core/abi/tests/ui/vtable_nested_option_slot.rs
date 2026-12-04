use nativeview_abi::NvAbi;

#[repr(C)]
#[derive(NvAbi)]
#[nativeview_abi(vtable)]
struct BadNestedOption {
    pub ping: Option<Option<extern "C" fn(x: u32)>>,
}

fn main() {}
