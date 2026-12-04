use nativeview_store::NvTable;

#[derive(NvTable)]
#[nv_table(name = "ui.bad_inherited_events", storage = "sparse", inherited, events = DummyEv)]
struct BadInheritedEvents {
    #[effect(paint)]
    x: u32,
}

fn main() {}
