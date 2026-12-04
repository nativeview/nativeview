use nativeview_store::NvTable;

#[derive(NvTable)]
#[nv_table(name = "ui.bad_opt_def_ty", storage = "sparse")]
struct BadOptDefTy {
    #[effect(paint)]
    #[default(Some(2.5))]
    x: Option<u32>,
}

fn main() {}
