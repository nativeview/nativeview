use nativeview_store::NvTable;

#[derive(NvTable)]
#[nv_table(name = "ui.bad_def_ty", storage = "sparse")]
struct BadDefTy {
    #[effect(paint)]
    #[default(true)]
    x: u8,
}

fn main() {}
