use nativeview_abi::{NvAbi, ReprEnum};

#[repr(C)]
#[derive(NvAbi)]
struct CfgField {
    #[cfg(all())]
    pub x: u32,
}

#[repr(u8)]
#[derive(NvAbi)]
enum CfgAbiVariant {
    #[cfg(all())]
    A = 0,
}

#[repr(u8)]
#[derive(ReprEnum)]
enum CfgReprVariant {
    #[cfg(all())]
    A = 0,
}

fn main() {}
