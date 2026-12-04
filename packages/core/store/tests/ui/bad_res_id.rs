use nativeview_store::{NvTable, ResourceId};

#[derive(NvTable)]
#[nv_table(name = "ui.bad_res", storage = "sparse")]
struct BadRes {
    #[effect(paint)]
    raw: ResourceId,
}

fn main() {}
