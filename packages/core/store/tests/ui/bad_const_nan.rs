use nativeview_store::NvTable;

const BAD_SENTINEL: f32 = f32::NAN;

#[derive(NvTable)]
#[nv_table(name = "ui.bad_const_nan", storage = "sparse")]
struct BadConstNan {
    #[effect(paint)]
    #[default(BAD_SENTINEL)]
    x: f32,
}

fn main() {}
