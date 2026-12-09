use nativeview_abi::EventEnum;
use nativeview_store::NvTable;

#[derive(Debug, Clone, Copy, PartialEq, Eq, EventEnum)]
#[repr(u8)]
enum MyEv {
    Tap = 0,
}

#[derive(NvTable)]
#[nv_table(name = "test.ev_collision", events = MyEv)]
struct CollidingTable {
    #[effect(paint)]
    pub listeners: u32,
}

fn main() {}
