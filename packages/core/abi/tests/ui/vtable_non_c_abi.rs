use nativeview_abi::NvAbi;

#[repr(C)]
#[derive(NvAbi)]
#[nativeview_abi(vtable)]
struct BadBareFn {
    pub a: fn(x: u32),
}

#[repr(C)]
#[derive(NvAbi)]
#[nativeview_abi(vtable)]
struct BadRustAbi {
    pub b: extern "Rust" fn(x: u32),
}

fn main() {}
