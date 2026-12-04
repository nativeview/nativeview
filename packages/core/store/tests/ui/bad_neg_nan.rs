use nativeview_store::NvTable;

#[derive(NvTable)]
#[nv_table(name = "ui.bad_neg_nan", storage = "sparse")]
struct BadNegNan {
    #[effect(paint)]
    #[default(-f32::NAN)]
    x: f32,
}

fn main() {}
