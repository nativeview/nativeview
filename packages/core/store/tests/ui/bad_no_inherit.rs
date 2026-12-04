use nativeview_store::NvTable;

#[derive(NvTable)]
#[nv_table(name = "ui.bad_no_inherit", storage = "sparse")]
struct BadNoInherit {
    #[effect(paint)]
    #[no_inherit]
    x: u32,
}

fn main() {}
