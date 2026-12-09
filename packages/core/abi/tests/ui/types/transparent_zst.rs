use nativeview_abi::NvAbi;

#[repr(transparent)]
#[derive(NvAbi)]
struct EmptyTransparent(pub ());

fn main() {}
