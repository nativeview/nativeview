//! `decoration-<color>`, `decoration-<thickness>` and `underline-offset-*`, on a node and in rules.

use nativeview_abi::ColorRgba;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_style::{tw, SemanticColor, StyleEnv, StyleSpec, ThemeValues, TypedStyle};
use nativeview_tables::tables::{register_core_tables, Responsive, StyleRules, Typography};

type Lines = (Option<Option<Rgba>>, Option<Length>, Option<Length>);

fn resolve(spec: &StyleSpec, theme: &ThemeValues) -> TypedStyle {
    spec.resolve(theme, &StyleEnv::default())
}

struct Node {
    store: NodeStore,
    id: NodeId,
}

impl Node {
    fn new(style: &TypedStyle) -> Self {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let id = tx.create();
        style.apply_to_tx(&mut tx, id);
        tx.commit_into(&mut ChangeSet::default());
        Self { store, id }
    }

    /// What the row of the node says itself (`None` = not set).
    fn lines(&self) -> Lines {
        let Some(t) = self.store.try_row::<Typography>(self.id) else { return (None, None, None) };
        (
            t.is_text_decoration_color_explicit().then(|| t.text_decoration_color()),
            t.is_text_decoration_thickness_explicit().then(|| t.text_decoration_thickness()),
            t.is_text_underline_offset_explicit().then(|| t.text_underline_offset()),
        )
    }

    /// What its only rule says.
    fn rule(&self) -> Lines {
        let rules = self.store.row::<Responsive>(self.id).style_rules();
        let rules = self.store.resource::<StyleRules>(rules).expect("rules");
        let rule = rules.iter().next().expect("a rule");
        (
            rule.patch.get_prop(Typography::TEXT_DECORATION_COLOR),
            rule.patch.get_prop(Typography::TEXT_DECORATION_THICKNESS),
            rule.patch.get_prop(Typography::TEXT_UNDERLINE_OFFSET),
        )
    }
}

fn red() -> Option<Option<Rgba>> {
    Some(Some(Rgba::rgb(255, 0, 0)))
}

#[test]
fn classes_set_color_thickness_and_offset_on_a_node() {
    let light = ThemeValues::light();
    for (spec, expected) in [
        (
            tw!("underline decoration-[#ff0000] decoration-2 underline-offset-4"),
            (red(), Some(Length::points(2.0)), Some(Length::points(4.0))),
        ),
        (
            tw!("decoration-[0.1em] -underline-offset-1"),
            (None, Some(Length::percent(10.0)), Some(Length::points(-1.0))),
        ),
        (
            tw!("decoration-[0.25rem] underline-offset-[25%]"),
            (None, Some(Length::points(4.0)), Some(Length::percent(25.0))),
        ),
        (
            tw!("decoration-current decoration-auto underline-offset-auto"),
            (Some(None), Some(Length::AUTO), Some(Length::AUTO)),
        ),
    ] {
        assert_eq!(Node::new(&resolve(&spec, &light)).lines(), expected);
    }
}

#[test]
fn classes_work_in_rules() {
    let light = ThemeValues::light();
    let hover = Node::new(&resolve(
        &tw!("hover:decoration-[#ff0000] hover:decoration-[3px] hover:underline-offset-[2px]"),
        &light,
    ));
    assert_eq!(hover.rule(), (red(), Some(Length::points(3.0)), Some(Length::points(2.0))));
    let wide = Node::new(&resolve(
        &tw!("decoration-[#ff0000] md:decoration-current md:decoration-auto md:underline-offset-auto"),
        &light,
    ));
    assert_eq!(wide.lines().0, red());
    assert_eq!(wide.rule(), (Some(None), Some(Length::AUTO), Some(Length::AUTO)));
}

#[test]
fn a_color_of_the_theme_follows_the_theme() {
    let spec = tw!("decoration-primary hover:decoration-muted/50");
    for theme in [ThemeValues::light(), ThemeValues::dark()] {
        let node = Node::new(&resolve(&spec, &theme));
        let primary = Rgba::from(theme.color(SemanticColor::Primary));
        assert_eq!(node.lines().0, Some(Some(primary)));
        let muted = theme.color(SemanticColor::Muted);
        let hover = ColorRgba::from(node.rule().0.flatten().expect("a color"));
        assert_eq!((hover.r, hover.g, hover.b), (muted.r, muted.g, muted.b));
        assert!(hover.a.abs_diff(muted.a / 2) <= 1);
    }
}

#[test]
fn merging_and_taking_away() {
    let lines = TypedStyle::new()
        .text_decoration_color(ColorRgba::rgb(255, 0, 0))
        .text_decoration_thickness(Length::points(2.0))
        .text_underline_offset(Length::points(4.0));
    let merged = lines.clone().merged(&TypedStyle::new().decoration_current());
    assert_eq!(
        Node::new(&merged).lines(),
        (Some(None), Some(Length::points(2.0)), Some(Length::points(4.0)))
    );

    let mut node = Node::new(&lines);
    let mut tx = node.store.tx();
    lines.clear_diff_from(Some(&TypedStyle::new()), &mut tx, node.id, None);
    tx.commit_into(&mut ChangeSet::default());
    assert_eq!(node.lines(), (None, None, None));
}
