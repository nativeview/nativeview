use nativeview_abi::NvAbi;

#[repr(C)]
#[derive(NvAbi)]
#[nativeview_abi(vtable)]
struct BadDataAfterSlot {
    pub header: u32,
    pub ping: extern "C" fn(x: u32),
    pub trailing_data: u32,
}

fn main() {}
