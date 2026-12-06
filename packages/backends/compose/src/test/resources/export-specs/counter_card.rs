#[nativeview_hybrid_spec(namespace = "io.github.nativeview.components")]
pub mod nv_counter_card {
    #[nv_hybrid_enum]
    #[repr(u32)]
    pub enum CounterVariant {
        Solid = 0,
        Outline = 1,
        Ghost = 2,
    }

    #[nv_hybrid_struct]
    pub struct CounterBadge {
        pub badge_label: String,
        pub badge_color: u32,
        pub variant: CounterVariant,
    }

    /// Interactive counter card rendered natively by NV.
    #[nv_hybrid_view(name = "NvCounterCard", symbol = "nv_get_interface_counter_card")]
    pub trait NvCounterCardSpec {
        /// Initial counter value.
        #[prop(default = 0)]
        fn initial_count(&self) -> i32;

        /// Optional accent tint color (`#RRGGBB` / `#AARRGGBB`).
        #[prop]
        fn accent_color(&self) -> Option<String>;

        /// Visual button style variant.
        #[prop(default = CounterVariant::Solid)]
        fn variant(&self) -> CounterVariant;

        #[prop(default = 1.0)]
        fn step_scale(&self) -> f32;

        #[prop(default = false)]
        fn disabled(&self) -> bool;

        #[prop]
        fn badge(&self) -> Option<CounterBadge>;

        #[event]
        fn on_count_change(&self, count: i32, delta: i32, badge: Option<CounterBadge>);

        #[event]
        fn on_reset(&self);

        fn set_count(&self, value: i32);
    }
}
