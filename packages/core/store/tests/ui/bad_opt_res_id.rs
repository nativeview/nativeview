use nativeview_store::{NvTable, ResourceId};

#[derive(NvTable)]
#[nv_table(name = "ui.bad_opt_res", storage = "sparse")]
struct BadOptRes {
    #[effect(paint)]
    raw: Option<ResourceId>,
}

fn main() {}
