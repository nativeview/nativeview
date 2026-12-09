use nativeview_store::NvTable;

#[derive(NvTable)]
#[nv_table(name = "ui.bad_sentinel_max", storage = "sparse")]
struct BadSentinelMax {
    #[effect(paint)]
    #[default(u32::MAX)]
    x: u32,
}

fn main() {}
