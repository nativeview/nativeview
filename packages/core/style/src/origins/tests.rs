use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use nativeview_abi::ColorRgba;
use nativeview_store::origins::{Edited, Place};
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::shape::{Corner, CornerKind};
use nativeview_tables::StylePatchExt;

use super::{StyleCode, STYLE_EDITS};
use crate::__macro_support::{CalcExpr, CalcOp};
use crate::{
    recipe, tw, IntoStyleSpec, PendingStylePatch, SlotRecipe, StyleEnv, StyleSpec, ThemeStyleCache,
    ThemeValues, TypedStyle,
};

/// The edits belong to the process: one test at a time, and nothing is left behind.
struct Edits(#[expect(dead_code, reason = "held")] MutexGuard<'static, ()>);

impl Edits {
    fn none() -> Self {
        static ONE: Mutex<()> = Mutex::new(());
        let guard = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        STYLE_EDITS.set(Vec::new());
        Self(guard)
    }

    fn set(&self, edits: &[(Place, StyleCode)]) {
        let edit = |(place, code): &(Place, StyleCode)| Edited {
            file: place.file().into(),
            line: place.line(),
            column: place.column(),
            code: code.clone(),
        };
        STYLE_EDITS.set(edits.iter().map(edit).collect());
    }
}

impl Drop for Edits {
    fn drop(&mut self) {
        STYLE_EDITS.set(Vec::new());
    }
}

fn code(write: impl Fn(TypedStyle) -> TypedStyle + Send + Sync + 'static) -> StyleCode {
    Arc::new(move |style, _, _| write(style))
}

fn places(style: &TypedStyle) -> Vec<Place> {
    style.writes().iter().map(|w| w.place).collect()
}

fn light() -> (ThemeValues, StyleEnv) {
    (ThemeValues::light(), StyleEnv::default())
}

/// Styles whose builders read what is set already, and one of every way to write a style.
fn styles() -> Vec<TypedStyle> {
    let (theme, env) = light();
    let resolve = |spec: StyleSpec| spec.resolve(&theme, &env);
    let mut merged = TypedStyle::new().padding(1.0).blur(3.0);
    merged.merge(&resolve(tw!("bg-primary p-4 hover:opacity-50")));
    merged.merge(&resolve(tw!("opacity-50 flex")));
    vec![
        TypedStyle::new(),
        TypedStyle::new().padding(4.0).padding_inline_start(9.0).padding_left(2.0),
        TypedStyle::new().rtl().padding_inline_end(9.0).margin_inline_start(3.0),
        TypedStyle::new().blur(2.0).brightness(1.5).blur(4.0).drop_shadow(1.0, 2.0, 3.0, ColorRgba::BLACK),
        TypedStyle::new().radius(4.0).corner_kind(Corner::TopLeft, CornerKind::Notch).rounded_top(9.0),
        TypedStyle::new().font_family("Inter").grid_cols(vec![]).group_named("card"),
        TypedStyle::new()
            .on_state_with(InteractionState::HOVER, |p| p.opacity(0.5))
            .on_state_with(InteractionState::HOVER, |p| p.scale(2.0)),
        merged,
        resolve(tw!("p-4 ps-2 text-lg dark:text-sm hover:bg-accent rounded-lg shadow-md")),
        resolve(tw!("flex opacity-50 z-10")),
        resolve(tw!("font-[450] duration-150 blur-[2px]")),
    ]
}

#[test]
fn a_style_can_be_made_again() {
    let _edits = Edits::none();
    let (theme, env) = light();
    for style in styles() {
        let again = style.again(&theme, &env);
        assert_eq!(again, style);
        assert_eq!(places(&again), places(&style));
        // The copy can be made again as well.
        assert_eq!(again.again(&theme, &env), style);
    }
}

#[test]
fn a_literal_is_made_again_for_another_theme() {
    let _edits = Edits::none();
    let (theme, env) = light();
    let (dark, ios) = (ThemeValues::dark(), StyleEnv { is_rtl: true, text_scale: 1.5, ..env });
    for spec in [tw!("text-lg ps-3 dark:p-4 bg-primary"), tw!("bg-primary opacity-50"), tw!("flex")] {
        assert_eq!(spec.resolve(&theme, &env).again(&dark, &ios), spec.resolve(&dark, &ios));
    }
}

#[test]
fn an_edited_place_is_the_only_thing_that_changes() {
    let edits = Edits::none();
    let (theme, env) = light();
    let style = TypedStyle::new()
        .blur(2.0)
        .padding(4.0)
        .brightness(1.5)
        .padding_left(1.0);
    let place = places(&style)[1];
    assert!(!STYLE_EDITS.any() && !STYLE_EDITS.is_edited(place));
    assert_eq!(style.edited(&theme, &env), None);

    edits.set(&[(place, code(|s| s.padding(9.0)))]);
    assert!(STYLE_EDITS.is_edited(place) && !STYLE_EDITS.is_edited(places(&style)[0]));
    let edited = style.edited(&theme, &env).unwrap();
    let expected = TypedStyle::new().blur(2.0).padding(9.0).brightness(1.5).padding_left(1.0);
    assert_eq!(edited, expected);
    assert_eq!(places(&edited), places(&style), "the places stay those of the build");
    assert_eq!(edited.writes()[1].place, place);

    // A second edit of the same place starts from the build, not from the first edit.
    edits.set(&[(place, code(|s| s.gap(3.0)))]);
    assert_eq!(edited.edited(&theme, &env), style.edited(&theme, &env));
    assert_eq!(
        style.edited(&theme, &env).unwrap(),
        TypedStyle::new().blur(2.0).gap(3.0).brightness(1.5).padding_left(1.0)
    );

    edits.set(&[]);
    assert_eq!(style.edited(&theme, &env), None);
    assert_eq!(edited.again(&theme, &env), style, "undone");
}

/// `flex_1` sets three fields. An edit of it runs once all the same.
#[test]
fn a_builder_made_of_others_is_edited_as_one() {
    let edits = Edits::none();
    let (theme, env) = light();
    let half = CalcExpr::new([CalcOp::Pct(50.0)]);
    for style in [
        TypedStyle::new().flex_1(),
        TypedStyle::new().gap_calc(half.clone()),
        TypedStyle::new().width_calc(half),
        TypedStyle::new().on_hover_with(|p| p.opacity(0.5)),
        TypedStyle::new().on_hover(PendingStylePatch::new().opacity(0.5)),
    ] {
        assert_eq!(style.writes().len(), 1, "{style:?}");
        edits.set(&[(places(&style)[0], code(|s| s.on_focus_with(|p| p.opacity(0.1))))]);
        assert_eq!(style.edited(&theme, &env).unwrap().style_rules().len(), 1);
        edits.set(&[]);
    }
}

#[test]
fn several_places_are_edited_at_once() {
    let edits = Edits::none();
    let (theme, env) = light();
    let style = TypedStyle::new()
        .padding(4.0)
        .gap(2.0)
        .opacity(0.5);
    let at = places(&style);
    edits.set(&[(at[2], code(|s| s.opacity(1.0))), (at[0], code(|s| s.padding(8.0).gap(7.0)))]);
    // In the order of the source: the `gap` below still wins.
    assert_eq!(style.edited(&theme, &env).unwrap(), TypedStyle::new().padding(8.0).gap(2.0).opacity(1.0));
}

#[test]
fn every_kind_of_class_literal_can_be_edited() {
    let edits = Edits::none();
    let cache = ThemeStyleCache::default();
    let (theme, env) = light();
    let dark = ThemeValues::dark();
    // A constant, one that is made once, one with colors of the theme, one for each theme.
    for spec in [tw!("flex"), tw!("font-[450] blur-[2px]"), tw!("bg-primary"), tw!("p-4 dark:p-2")] {
        assert_eq!(spec.edited(&cache, &theme, &env), None);
        let place = places(&spec.resolve(&theme, &env))[0];
        let themed: StyleCode = Arc::new(|style, theme, _| style.padding(if theme.is_dark { 1.0 } else { 2.0 }));
        edits.set(&[(place, themed)]);
        assert_eq!(spec.edited(&cache, &theme, &env), Some(TypedStyle::new().padding(2.0)));
        assert_eq!(spec.edited(&cache, &dark, &env), Some(TypedStyle::new().padding(1.0)));
        // Merged into something else.
        let merged = StyleSpec::merge(TypedStyle::new().gap(3.0).into_style_spec(), spec.clone());
        assert_eq!(merged.edited(&cache, &dark, &env), Some(TypedStyle::new().gap(3.0).padding(1.0)));
        edits.set(&[]);
    }
}

recipe! {
    struct ChipRecipe {
        slots: { root },
        base: { root: "flex opacity-50" },
        variants: {
            large: bool {
                true => { root: "z-20 text-lg" },
                false => { root: "z-10" },
            },
        },
        default_variants: { large: false },
    }
}

#[test]
fn a_layer_of_a_recipe_is_edited_wherever_it_is_used() {
    let edits = Edits::none();
    let cache = ThemeStyleCache::default();
    let (theme, env) = light();
    for large in [false, true] {
        for spec in [
            ChipRecipe.resolve_slots(&ChipRecipeProps { large }).root,
            ChipRecipe.root(ChipRecipeProps { large }),
        ] {
            let built = spec.resolve(&theme, &env);
            assert_eq!(built.again(&theme, &env), built);
            assert_eq!(built.writes().len(), 2);
            edits.set(&[(places(&built)[0], code(|s| s.gap(1.0)))]);
            let mut expected = TypedStyle::new().gap(1.0);
            let variant = if large { tw!("z-20 text-lg") } else { tw!("z-10") };
            expected.merge(&variant.resolve(&theme, &env));
            assert_eq!(spec.edited(&cache, &theme, &env).unwrap(), expected);
            edits.set(&[]);
        }
    }
}
