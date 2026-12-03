#[nve_hybrid_spec(namespace = "dev.nve.flutter.fixture")]
pub mod nve_fixture_card {
    #[nve_hybrid_enum]
    #[repr(u32)]
    pub enum FixtureVariant {
        Solid = 0,
        Outline = 1,
        Ghost = 2,
    }

    #[nve_hybrid_struct]
    pub struct FixtureMeta {
        pub id: i32,
        pub label: String,
    }

    /// Exercise props, enums, structs, events, and commands emitted by Flutter export codegen.
    #[nve_hybrid_view(name = "NveFixtureCard", symbol = "nve_get_interface_fixture_card")]
    pub trait NveFixtureCardSpec {
        /// Counter value.
        #[prop(default = 3)]
        fn count(&self) -> i32;

        #[prop]
        fn label(&self) -> String;

        #[prop]
        fn subtitle(&self) -> Option<String>;

        #[prop(default = FixtureVariant::Outline)]
        fn variant(&self) -> FixtureVariant;

        #[prop(default = 2.0)]
        fn scale(&self) -> f64;

        #[prop(default = true)]
        fn enabled(&self) -> bool;

        #[prop]
        fn meta(&self) -> Option<FixtureMeta>;

        #[event]
        fn on_change(&self, count: i32, progress: f64, done: bool, text: String, note: Option<String>);

        #[event]
        fn on_reset(&self);

        fn reset(&self);

        fn set_count(&self, value: i32, animated: bool);
    }
}
