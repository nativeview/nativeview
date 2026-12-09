use nativeview_abi::NvAbi;

#[repr(C, packed)]
#[derive(NvAbi)]
struct PackedStruct {
    pub a: u8,
    pub b: u32,
}

fn main() {}
