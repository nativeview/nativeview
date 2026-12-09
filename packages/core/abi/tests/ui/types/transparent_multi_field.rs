use nativeview_abi::NvAbi;

#[repr(transparent)]
#[derive(NvAbi)]
struct BadTransparent(pub u32, pub ());

fn main() {}
