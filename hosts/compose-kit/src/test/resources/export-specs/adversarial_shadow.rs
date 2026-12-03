#[nve_hybrid_spec(namespace = "dev.nve.components")]
pub mod adversarial_shadow {
    #[nve_hybrid_enum]
    #[repr(u32)]
    pub enum ShadowMark {
        V0 = 0,
        V1 = 1,
        V2 = 2,
    }

    /// Adversarial spec exercising shadowing locals, nested arrays, nullable defaults, and $/quote escaping.
    #[nve_hybrid_view(name = "AdversarialShadow")]
    pub trait AdversarialShadowSpec {
        #[prop(default = 3)]
        fn count(&self) -> Option<i32>;

        #[prop(default = "$price \"quoted\"")]
        fn w(&self) -> String;

        #[prop(default = ShadowMark::V1)]
        fn mark(&self) -> ShadowMark;

        #[prop(default = "$a")]
        fn reader(&self) -> String;

        #[prop(default = false)]
        fn am(&self) -> bool;

        #[prop]
        fn list(&self) -> Vec<Vec<i32>>;

        #[prop]
        fn view(&self) -> Option<String>;

        #[prop]
        fn arr(&self) -> Option<Vec<String>>;

        #[prop]
        fn m(&self) -> Option<Vec<NveHybridValue>>;

        #[prop(default = 1.5)]
        fn i(&self) -> f32;

        #[prop(default = 2.25)]
        fn j(&self) -> f64;

        #[prop]
        fn obj(&self) -> Option<NveHybridValue>;

        #[event]
        fn on_matrix(
            &self,
            count: i32,
            w: String,
            mark: i32,
            reader: String,
            am: bool,
            list: Vec<Vec<i32>>,
            view: Option<String>,
            arr: Vec<String>,
            m: Option<NveHybridValue>,
            i: f32,
            j: f64,
        );

        fn apply_all(
            &self,
            count: i32,
            w: String,
            mark: Option<bool>,
            view: Option<String>,
            list: Option<Vec<Vec<i32>>>,
            obj: Option<NveHybridValue>,
        );
    }
}
