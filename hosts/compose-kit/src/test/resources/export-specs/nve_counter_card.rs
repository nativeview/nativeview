#[nve_hybrid_spec(namespace = "dev.nve.components")]
pub mod nve_counter_card {
    #[nve_hybrid_enum]
    #[repr(u32)]
    pub enum CounterVariant {
        Solid = 0,
        Outline = 1,
        Ghost = 2,
    }

    /// Interactive counter card rendered natively by NVE.
    #[nve_hybrid_view(name = "NveCounterCard", symbol = "nve_counter_card_vtable")]
    pub trait NveCounterCardSpec {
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

        #[event]
        fn on_count_change(&self, count: i32, delta: i32);

        #[event]
        fn on_reset(&self);

        fn set_count(&self, value: i32);
    }
}
