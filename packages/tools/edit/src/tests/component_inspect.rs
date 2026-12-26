//! Tests for `Project::find_component_by_name` and `Project::inspect_component`
//! (`nv_get_component` / `SourceRequest::Component`).

use std::path::Path;

use crate::Project;

#[test]
fn inspect_component_returns_props_recipe_axes_slots_uses_and_shared() {
    let card_path = Path::new("app/src/card.rs");
    let page_path = Path::new("app/src/page.rs");

    let card_src = r#"use nativeview_style::{recipe, TypedStyle};
use nativeview_view::{component, view, AnyView, Node, Text, TextProp, View};

recipe! {
    pub struct KpiCardRecipe {
        slots: { root, title, body },
        base: {
            root: "flex-col rounded-lg border border-border",
            title: "text-sm font-semibold",
            body: "text-xs text-muted-foreground",
        },
        variants: {
            variant: {
                Default => { root: "p-4 bg-card" },
                Compact => { root: "p-2 bg-muted" },
            },
            elevated: bool {
                true => { root: "shadow-md" },
            },
        },
        default_variants: { variant: Default, elevated: false },
    }
}

#[component]
pub fn KpiCard(
    title: TextProp,
    #[prop(default = KpiCardVariant::Default)] variant: KpiCardVariant,
    #[prop(default)] elevated: bool,
    children: AnyView,
) -> impl View {
    let look = KpiCardRecipeProps { variant, elevated };
    view! {
        Node(class: KpiCardRecipe.root(look), style: TypedStyle::new().gap(6.0)) {
            Text(title, class: KpiCardRecipe.title(look))
            Node(class: KpiCardRecipe.body(look)) { {children} }
        }
    }
}
"#;

    let page_src = r#"use crate::card::{KpiCard, KpiCardVariant};
use nativeview_view::{view, View};

pub fn dashboard() -> impl View {
    let built = KpiCard::builder()
        .title("Latency")
        .variant(KpiCardVariant::Compact)
        .elevated(true)
        .build();
    view! {
        Node {
            {built}
            KpiCard(title: "Revenue", elevated: false)
            KpiCard(title: "Errors", variant: KpiCardVariant::Compact)
        }
    }
}
"#;

    let mut project = Project::new();
    project.insert(card_path, card_src);
    project.insert(page_path, page_src);

    let (found_path, found_offset) = project
        .find_component_by_name("KpiCard")
        .expect("find KpiCard");
    assert_eq!(found_path, card_path);

    let info = project
        .inspect_component(&found_path, found_offset)
        .expect("inspect KpiCard");
    assert_eq!(info.name, "KpiCard");
    assert_eq!(info.path, card_path);
    assert!(info.line > 20);

    // Props
    assert_eq!(info.props.len(), 4);
    assert_eq!(info.props[0].name, "title");
    assert_eq!(info.props[0].ty, "TextProp");
    assert!(info.props[0].required);
    assert_eq!(info.props[0].default, None);

    assert_eq!(info.props[1].name, "variant");
    assert!(!info.props[1].required);
    assert_eq!(info.props[1].default.as_deref(), Some("KpiCardVariant::Default"));

    assert_eq!(info.props[2].name, "elevated");
    assert!(!info.props[2].required);

    assert_eq!(info.props[3].name, "children");
    assert!(!info.props[3].required);

    // Recipe
    let recipe = info.recipe.as_ref().expect("recipe metadata");
    assert_eq!(recipe.name, "KpiCardRecipe");
    assert_eq!(recipe.slots, vec!["root", "title", "body"]);
    assert_eq!(recipe.axes.len(), 2);
    assert_eq!(recipe.axes[0].name, "variant");
    assert_eq!(recipe.axes[0].enum_name, "KpiCardVariant");
    assert_eq!(recipe.axes[0].cases, vec!["Default", "Compact"]);
    assert_eq!(recipe.axes[0].default.as_deref(), Some("Default"));
    assert_eq!(recipe.axes[1].name, "elevated");
    assert_eq!(recipe.axes[1].enum_name, "bool");
    assert_eq!(recipe.axes[1].cases, vec!["false", "true"]);
    assert_eq!(recipe.axes[1].default.as_deref(), Some("false"));

    // Uses across project (1 builder + 2 view! uses = 3)
    assert_eq!(info.uses.len(), 3, "uses: {:?}", info.uses);
    assert!(info.uses.iter().all(|u| u.path == page_path));
    assert_eq!(
        info.uses[0].args,
        vec![
            ("title".into(), "\"Latency\"".into()),
            ("variant".into(), "KpiCardVariant::Compact".into()),
            ("elevated".into(), "true".into()),
        ]
    );
    assert_eq!(
        info.uses[1].args,
        vec![
            ("title".into(), "\"Revenue\"".into()),
            ("elevated".into(), "false".into()),
        ]
    );
    assert_eq!(
        info.uses[2].args,
        vec![
            ("title".into(), "\"Errors\"".into()),
            ("variant".into(), "KpiCardVariant::Compact".into()),
        ]
    );

    // Shared styles (`TypedStyle::new().gap(6.0)`)
    assert_eq!(info.shared.len(), 1, "shared: {:?}", info.shared);
    assert!(info.shared[0].code.contains("TypedStyle::new().gap(6.0)"));
}

#[test]
fn inspect_component_without_recipe_and_unknown_name_error() {
    let path = Path::new("app/src/badge.rs");
    let src = r#"#[component]
pub fn PlainBadge(label: TextProp) -> impl View {
    view! { Node(class: "px-2 py-1") { Text(label) } }
}
"#;
    let mut project = Project::new();
    project.insert(path, src);

    let (p, off) = project.find_component_by_name("PlainBadge").unwrap();
    let info = project.inspect_component(&p, off).unwrap();
    assert_eq!(info.name, "PlainBadge");
    assert!(info.recipe.is_none());
    assert!(info.uses.is_empty());
    assert_eq!(info.props.len(), 1);
    assert!(info.props[0].required);

    assert!(project.find_component_by_name("DoesNotExist").is_err());
}

#[test]
fn inspect_component_picks_owned_recipe_over_earlier_child_recipe_in_same_file() {
    let path = Path::new("app/src/cards.rs");
    let src = r#"
use nativeview_style::recipe;
use nativeview_view::{component, view, TextProp, View};

recipe! {
    pub struct BadgeRecipe {
        slots: { root },
        base: { root: "px-2" },
        variants: {
            tone: {
                Neutral => { root: "bg-muted" },
                Accent => { root: "bg-primary" },
            },
        },
    }
}

recipe! {
    pub struct CardRecipe {
        slots: { root, header },
        base: { root: "p-4", header: "font-bold" },
        variants: {
            variant: {
                Default => { root: "bg-card" },
                Compact => { root: "p-2" },
            },
        },
    }
}

#[component]
pub fn Card(
    title: TextProp,
    #[prop(default = CardVariant::Default)] variant: CardVariant,
) -> impl View {
    let badge_look = BadgeRecipeProps { tone: BadgeTone::Accent };
    let look = CardRecipeProps { variant };
    view! {
        Node(class: CardRecipe.root(look)) {
            Node(class: BadgeRecipe.root(badge_look))
            Text(title, class: CardRecipe.header(look))
        }
    }
}
"#;
    let mut project = Project::new();
    project.insert(path, src);
    let (p, off) = project.find_component_by_name("Card").unwrap();
    let info = project.inspect_component(&p, off).unwrap();
    let recipe = info.recipe.expect("Card should resolve its own recipe");
    assert_eq!(recipe.name, "CardRecipe", "must pick CardRecipe over earlier BadgeRecipe");
    assert_eq!(recipe.slots, vec!["root", "header"]);
}

#[test]
fn inspect_component_separates_same_name_components_and_captures_aliases_and_nested_calls() {
    let billing_card = Path::new("app/src/billing/card.rs");
    let marketing_card = Path::new("app/src/marketing/card.rs");
    let billing_page = Path::new("app/src/billing/page.rs");
    let marketing_page = Path::new("app/src/marketing/page.rs");

    let mut project = Project::new();
    project.insert(
        billing_card,
        r#"
use nativeview_view::{component, view, AnyView, View};
#[component]
pub fn Card(children: AnyView) -> impl View {
    view! { Node { {children} } }
}
"#,
    );
    project.insert(
        marketing_card,
        r#"
use nativeview_view::{component, view, TextProp, View};
#[component]
pub fn Card(headline: TextProp) -> impl View {
    view! { Node { Text(headline) } }
}
"#,
    );
    project.insert(
        billing_page,
        r#"
use crate::billing::card::Card as BillingCard;
use nativeview_view::{view, View};
pub fn view_billing() -> impl View {
    let nested = BillingCard::new(BillingCard::new(view! { Node {} }.into_any()));
    view! {
        Node {
            BillingCard {}
            crate::billing::card::Card {}
            {nested}
        }
    }
}
"#,
    );
    project.insert(
        marketing_page,
        r#"
use crate::marketing::card::Card;
use nativeview_view::{view, View};
pub fn view_marketing() -> impl View {
    let direct = Card::new("Launch");
    view! {
        Node {
            Card(headline: "Hero")
            {direct}
        }
    }
}
"#,
    );

    let billing_off = project.document(billing_card).unwrap().text().find("fn Card").unwrap() + 3;
    let info = project.inspect_component(billing_card, billing_off).unwrap();
    assert!(
        info.uses.iter().all(|u| u.path == billing_page),
        "must NOT include marketing::Card uses: {:?}",
        info.uses
    );
    assert_eq!(info.uses.len(), 4, "expected alias + qualified + outer & inner nested uses: {:?}", info.uses);
}

#[test]
fn inspect_component_resolves_for_and_extends_target_recipe_slots_and_axes() {
    let base_path = Path::new("app/src/base.rs");
    let override_path = Path::new("app/src/flat.rs");
    let mut project = Project::new();
    project.insert(
        base_path,
        r#"
use nativeview_style::recipe;
recipe! {
    pub struct BasePanelRecipe {
        slots: { root, title },
        base: { root: "p-4", title: "text-sm" },
        variants: {
            variant: {
                Default => { root: "bg-card" },
                Elevated => { root: "shadow-md" },
            },
            dense: bool {
                true => { root: "p-2" },
            },
        },
    }
}
"#,
    );
    project.insert(
        override_path,
        r#"
use nativeview_style::recipe;
use nativeview_view::{component, view, View};
use crate::base::BasePanelRecipe;

recipe! {
    pub struct FlatPanelRecipe for BasePanelRecipe {
        base: { root: "p-3 border", title: "font-semibold" },
        variants: {
            variant: {
                Elevated => { root: "border-primary" },
            },
        },
    }
}

#[component]
pub fn FlatPanel(#[prop(default)] variant: BasePanelVariant) -> impl View {
    let look = FlatPanelRecipeProps { variant, dense: false };
    view! { Node(class: FlatPanelRecipe.root(look)) }
}

recipe! {
    pub struct ExtendedPanelRecipe extends BasePanelRecipe {
        extra_slots: { footer },
        base: { footer: "pt-2" },
    }
}

#[component]
pub fn ExtendedPanel() -> impl View {
    let look = ExtendedPanelRecipeProps::default();
    view! { Node(class: ExtendedPanelRecipe.root(look)) }
}
"#,
    );

    let (p1, off1) = project.find_component_by_name("FlatPanel").unwrap();
    let flat_info = project.inspect_component(&p1, off1).unwrap();
    let flat_rec = flat_info.recipe.expect("FlatPanel recipe");
    assert_eq!(flat_rec.name, "FlatPanelRecipe");
    assert_eq!(flat_rec.slots, vec!["root", "title"]);
    assert_eq!(flat_rec.axes.len(), 2, "must inherit both variant and dense axes: {:?}", flat_rec.axes);
    assert_eq!(flat_rec.axes[0].cases, vec!["Default", "Elevated"]);

    let (p2, off2) = project.find_component_by_name("ExtendedPanel").unwrap();
    let ext_info = project.inspect_component(&p2, off2).unwrap();
    let ext_rec = ext_info.recipe.expect("ExtendedPanel recipe");
    assert_eq!(ext_rec.slots, vec!["root", "title", "footer"]);
    assert_eq!(ext_rec.axes.len(), 2);
}

#[test]
fn inspect_component_reexports_local_imports_inline_mods_for_target_and_library_sources() {
    // 1. Re-exports (`pub use`), local `use` inside fn body, and same-file inline `mod` separation!
    let mut project = Project::new();
    let ui_inner = Path::new("app/src/ui/inner.rs");
    let ui_mod = Path::new("app/src/ui/mod.rs");
    let page = Path::new("app/src/page.rs");
    let dual_inline = Path::new("app/src/dual.rs");

    project.insert(
        ui_inner,
        r#"
use nativeview_view::{component, view, View};
#[component]
pub fn Card(title: &'static str) -> impl View {
    view! { Node { Text(title) } }
}
"#,
    );
    project.insert(
        ui_mod,
        r#"
pub mod inner;
pub use inner::Card;
"#,
    );
    project.insert(
        page,
        r#"
use nativeview_view::view;

fn uses_reexport_locally() {
    use crate::ui::Card;
    let _ = view! { Card(title: "local-use") };
}

fn uses_reexport_qualified() {
    let _ = view! { crate::ui::Card(title: "qualified-reexport") };
}
"#,
    );
    project.insert(
        dual_inline,
        r#"
mod alpha {
    use nativeview_view::{component, view, View};
    #[component]
    pub fn Card(title: &'static str) -> impl View {
        view! { Node { Text(title) } }
    }
    pub fn demo() {
        let _ = view! { Card(title: "alpha-only") };
    }
}

mod beta {
    use nativeview_view::{component, view, View};
    #[component]
    pub fn Card(title: &'static str) -> impl View {
        view! { Node { Text(title) } }
    }
    pub fn demo() {
        let _ = view! { Card(title: "beta-only") };
    }
}
"#,
    );

    let inner_off = project.document(ui_inner).unwrap().text().find("fn Card").unwrap() + 3;
    let ui_info = project.inspect_component(ui_inner, inner_off).unwrap();
    assert_eq!(
        ui_info.uses.len(),
        2,
        "must find both local `use crate::ui::Card` and qualified `crate::ui::Card` through `pub use`: {:?}",
        ui_info.uses
    );
    assert!(ui_info.uses.iter().all(|u| u.path == page));

    let dual_text = project.document(dual_inline).unwrap().text();
    let alpha_off = dual_text.find("fn Card").unwrap() + 3;
    let alpha_info = project.inspect_component(dual_inline, alpha_off).unwrap();
    assert_eq!(alpha_info.uses.len(), 1, "alpha::Card must not include beta::Card uses: {:?}", alpha_info.uses);
    assert_eq!(alpha_info.uses[0].args, vec![("title".into(), "\"alpha-only\"".into())]);

    // 2. `for Target` override preserves `Target`'s `default` AND `enum_name` even on full override!
    let mut rec_proj = Project::new();
    let base = Path::new("app/src/base_rec.rs");
    let over = Path::new("app/src/over_rec.rs");
    rec_proj.insert(
        base,
        r#"
use nativeview_style::recipe;
recipe! {
    pub struct BaseRecipe {
        slots: { root, icon },
        base: { root: "p-2" },
        variants: {
            variant: {
                Primary => { root: "bg-primary" },
                Secondary => { root: "bg-secondary" },
            },
        },
        default_variants: {
            variant: Secondary,
        },
    }
}
"#,
    );
    rec_proj.insert(
        over,
        r#"
use nativeview_style::recipe;
use nativeview_view::{component, view, View};
use crate::base_rec::BaseRecipe;

recipe! {
    pub struct FullRecipe for BaseRecipe {
        variants: {
            variant: {
                Primary => { root: "bg-primary/90" },
                Secondary => { root: "bg-secondary/90" },
            },
        },
    }
}

#[component]
pub fn FullChip() -> impl View {
    let look = FullRecipeProps::default();
    view! { Node(class: FullRecipe.root(look)) }
}
"#,
    );
    let (fp, foff) = rec_proj.find_component_by_name("FullChip").unwrap();
    let full_info = rec_proj.inspect_component(&fp, foff).unwrap();
    let full_rec = full_info.recipe.expect("FullRecipe");
    assert_eq!(full_rec.axes[0].enum_name, "BaseVariant", "for Target must preserve Target's enum_name");
    assert_eq!(
        full_rec.axes[0].default.as_deref(),
        Some("Secondary"),
        "for Target must preserve Target's default variant"
    );

    // 3. Single-source library recipe resolution via caller-provided source slices (zero hand-copied tables!).
    let mut lib_proj = Project::new();
    let app_btn = Path::new("app/src/my_btn.rs");
    lib_proj.insert(
        app_btn,
        r#"
use nativeview_style::recipe;
use nativeview_view::{component, view, View};
recipe! {
    pub struct MyButtonRecipe for nativeview_ui::recipes::ButtonRecipe {
        base: { root: "rounded-full" },
    }
}
#[component]
pub fn MyButton() -> impl View {
    let look = MyButtonRecipeProps::default();
    view! { Node(class: MyButtonRecipe.root(look)) }
}
"#,
    );
    let lib_src = r#"
use nativeview_style::recipe;
recipe! {
    pub struct ButtonRecipe {
        slots: { root, label, icon, spinner },
        base: { root: "flex" },
        variants: {
            variant: crate::ButtonVariant { Primary => {}, Ghost => {} },
            skin: crate::Skin { Shadcn => {}, Soft => {} },
            terminal: bool { false => {}, true => {} },
        },
        default_variants: { variant: Primary, terminal: false },
    }
}
"#;
    let (bp, boff) = lib_proj.find_component_by_name("MyButton").unwrap();
    let lib_info = lib_proj
        .inspect_component_with_library_recipes(&bp, boff, &[lib_src])
        .unwrap();
    let lib_rec = lib_info.recipe.expect("MyButtonRecipe");
    assert_eq!(lib_rec.slots, vec!["root", "label", "icon", "spinner"]);
    assert!(lib_rec.axes.iter().any(|a| a.name == "skin"));
    assert!(lib_rec.axes.iter().any(|a| a.name == "terminal"));
}

#[test]
fn inspect_component_does_not_overcount_library_calls_under_prelude_glob() {
    let mut project = Project::new();
    let card_file = Path::new("app/src/card.rs");
    let dash_file = Path::new("app/src/dash.rs");
    let own_file = Path::new("app/src/own.rs");

    project.insert(
        card_file,
        r#"
use nativeview_view::{component, view, View};
#[component]
pub fn Card(title: &'static str) -> impl View {
    view! { Node { Text(title) } }
}
"#,
    );
    project.insert(
        dash_file,
        r#"
use nativeview_ui::prelude::*;
use nativeview_view::view;

pub fn dashboard() {
    let _ = view! { Card { Text("library card") } };
}
"#,
    );
    project.insert(
        own_file,
        r#"
use nativeview_ui::prelude::*;
use crate::card::Card;
use nativeview_view::view;

pub fn own_page() {
    let _ = view! { Card(title: "app card") };
}
"#,
    );

    let off = project.document(card_file).unwrap().text().find("fn Card").unwrap() + 3;
    let info = project.inspect_component(card_file, off).unwrap();
    assert_eq!(
        info.uses.len(),
        1,
        "must NOT count library Card under `use nativeview_ui::prelude::*;`, only explicit import in own.rs: {:?}",
        info.uses
    );
    assert_eq!(info.uses[0].path, own_file);

    // Inline child module with `use super::*;` inheriting outer file's `use crate::card::Card;`
    let super_file = Path::new("app/src/with_inner.rs");
    project.insert(
        super_file,
        r#"
use crate::card::Card;
mod inner {
    use super::*;
    use nativeview_view::view;
    pub fn panel() {
        let _ = view! { Card(title: "via-super-glob") };
    }
}
"#,
    );
    let info2 = project.inspect_component(card_file, off).unwrap();
    assert_eq!(info2.uses.len(), 2, "expected own.rs + inner super::* use: {:?}", info2.uses);
    assert!(info2.uses.iter().any(|u| u.path == super_file));
}
