use nativeview_abi::NvAbi;

#[repr(C, align(16))]
#[derive(NvAbi)]
#[nativeview_abi(vtable)]
struct AlignedVtable {
    pub ping: extern "C" fn(x: u32),
}

#[repr(u8, align(4))]
#[derive(NvAbi)]
enum AlignedEnum {
    A = 0,
}

fn main() {}
