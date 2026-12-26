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
