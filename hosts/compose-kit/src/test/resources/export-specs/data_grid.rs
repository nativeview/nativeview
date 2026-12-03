#[nve_hybrid_spec(namespace = "dev.nve.components")]
pub mod data_grid {
    #[nve_hybrid_enum]
    #[repr(u32)]
    pub enum GridDensity {
        Compact = 0,
        Normal = 1,
        Relaxed = 2,
    }

    #[nve_hybrid_view(name = "DataGrid")]
    pub trait DataGridSpec {
        #[prop(default = GridDensity::Normal)]
        fn density(&self) -> GridDensity;

        #[prop(default = 44.5)]
        fn row_height(&self) -> f64;

        #[prop]
        fn columns(&self) -> Vec<String>;

        #[prop]
        fn meta(&self) -> Option<NveHybridValue>;

        #[event]
        fn on_row_select(&self, row_index: i32, note: Option<String>, extra: Option<NveHybridValue>);

        fn scroll_to_row(&self, index: i32, animated: Option<bool>);
    }
}
