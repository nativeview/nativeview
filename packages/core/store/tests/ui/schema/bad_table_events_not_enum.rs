use nativeview_store::NvTable;

#[derive(Debug, Clone, Copy)]
struct NotAnEvent;

#[derive(NvTable)]
#[nv_table(name = "test.not_ev", events = NotAnEvent)]
struct BadEventsTable {
    #[effect(paint)]
    pub val: u32,
}

fn main() {}
