//! Random nodes in two appearances: the page of the one with the rules of the other, against the page
//! rendered in the other. Finds what the chosen nodes of `wasm_ssr_variants.rs` do not have. The
//! seeds are fixed, so a failure comes back.
//!
//! `scripts/backend-web-browser-tests.sh` runs this.

#![cfg(target_arch = "wasm32")]

use core::num::NonZeroU16;

use nativeview_backend_web::WebBackend;
use nativeview_backend_web::ssr_variants::{ssr_style_overrides, write_scoped_overrides};
use nativeview_store::{
    ChangeSet, Length, NodeId, NodeStore, Rgba, RowPatch, RowPatchView, TempResources,
};
use nativeview_tables::container::ContainerQuery;
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::paint::{BackgroundFill, GradientStop};
use nativeview_tables::rules::{StyleRule, StyleRules};
use nativeview_tables::tables::{
    BackgroundFillRes, BorderStyle, BoxBorders, BoxShadow, BoxShadows, ContainerType, Display,
    Interaction, Layout, Responsive, TextContent, Transform, Typography, Visual, register_core_tables,
};
use wasm_bindgen::JsValue;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

mod patch_fields;
use patch_fields::browser::{Page, breathe};

wasm_bindgen_test_configure!(run_in_browser);

const NODES: usize = 250;

struct Random(u64);

impl Random {
    fn below(&mut self, end: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % end
    }

    fn one_in(&mut self, count: usize) -> bool {
        self.below(count) == 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Field {
    Color,
    Background,
    BorderColor,
    Outline,
    Gradient,
    Opacity,
    Side,
    Shadow,
    // The ones from here on have no color, and keep their value in the other appearance.
    BorderWidth,
    Translate,
    MaxLines,
    BorderStyle,
    FontSize,
    Radius,
    Padding,
    Display,
}

use Field::{
    Background, BorderColor, BorderWidth, Color, FontSize, Gradient, MaxLines, Opacity, Outline,
    Padding, Radius, Shadow, Side, Translate,
};
const COLORS: [Field; 8] = [Color, Background, BorderColor, Outline, Gradient, Opacity, Side, Shadow];
const OTHERS: [Field; 8] = [BorderWidth, Translate, MaxLines, Field::BorderStyle, FontSize, Radius, Padding, Field::Display];

type Fields = Vec<(Field, usize)>;

#[derive(Clone, Debug)]
struct Node {
    base: Fields,
    rules: Vec<(usize, Fields)>,
}

impl Node {
    fn random(random: &mut Random, only_colors: bool) -> Self {
        // `hidden` stands in the HTML for a node without a box, which no rule can take back.
        let base = fields(random, only_colors).into_iter().filter(|(f, _)| *f != Field::Display).collect();
        let rules = (0..random.below(4))
            .map(|_| (random.below(8), fields(random, only_colors)))
            .collect();
        Self { base, rules }
    }

    /// The node in the other appearance: other colors, and with `sets` also other rules.
    fn other(&self, random: &mut Random, only_colors: bool, sets: bool) -> Self {
        let mut node = self.clone();
        let all = node.rules.iter_mut().map(|(_, fields)| fields);
        for (field, value) in all.chain([&mut node.base]).flatten() {
            if COLORS.contains(field) && random.one_in(2) {
                *value = random.below(6);
            }
        }
        if sets {
            if random.one_in(4) && !node.rules.is_empty() {
                node.rules.remove(random.below(node.rules.len()));
            }
            if random.one_in(4) {
                let at = random.below(node.rules.len() + 1);
                node.rules.insert(at, (random.below(8), fields(random, only_colors)));
            }
            if random.one_in(5) {
                node.base.pop();
            }
        }
        node
    }
}

fn fields(random: &mut Random, only_colors: bool) -> Fields {
    let count = 1 + random.below(3);
    let mut field = || match random.below(if only_colors { 8 } else { 16 }) {
        i @ 0..8 => (COLORS[i], random.below(6)),
        i => (OTHERS[i - 8], random.below(6)),
    };
    (0..count).map(|_| field()).collect()
}

fn patch(fields: &Fields, res: &mut TempResources<'_>) -> RowPatch {
    let mut patch = RowPatch::new();
    for &(field, value) in fields {
        let (r, g, b) =
            [(255, 0, 0), (0, 160, 0), (0, 0, 255), (200, 200, 0), (0, 200, 200), (90, 90, 90)][value];
        let color = Rgba::rgb(r, g, b);
        patch = match field {
            Color => patch.with(Typography::COLOR, color),
            Background => patch.with(Visual::BACKGROUND, color),
            BorderColor => patch.with(Visual::BORDER_COLOR, color),
            Outline => patch.with(Visual::OUTLINE_WIDTH, 2.0).with(Visual::OUTLINE_COLOR, color),
            Gradient => {
                let end = Rgba::rgb(1, 2, 3).into();
                let stops = [GradientStop::new(0.0, color.into()), GradientStop::new(1.0, end)];
                let fill = res.intern(&BackgroundFillRes(BackgroundFill::linear(45.0, stops)));
                patch.with_res_id(Visual::BACKGROUND_FILL, fill)
            }
            Opacity => patch.with(Visual::OPACITY, [1.0, 0.5, 0.25, 0.75, 0.9, 0.1][value]),
            Side => {
                let mut sides = BoxBorders::EMPTY;
                sides.set_side_width(value % 4, 3.0);
                sides.set_side_color(value % 4, color);
                patch.with_res_id(Visual::BOX_BORDERS, res.intern(&sides))
            }
            Shadow => {
                let shadow = BoxShadow {
                    offset_x: 1.0,
                    offset_y: 2.0,
                    blur_radius: 3.0,
                    spread_radius: 0.0,
                    color,
                    inset: value % 2 == 0,
                };
                patch.with_res_id(Visual::BOX_SHADOWS, res.intern(&BoxShadows::new([shadow])))
            }
            BorderWidth => patch.with(Visual::BORDER_WIDTH, (value % 3) as f32),
            Translate => patch.with(Transform::TRANSLATE_X, (value % 3) as f32 * 5.0),
            MaxLines => patch.with(Typography::MAX_LINES, NonZeroU16::new((value % 3) as u16)),
            Field::BorderStyle => {
                let style = if value % 2 == 0 { BorderStyle::Dashed } else { BorderStyle::None };
                patch.with(Visual::BORDER_STYLE, style)
            }
            FontSize => patch.with(Typography::FONT_SIZE, 12.0 + value as f32),
            Radius => patch.with(Visual::BORDER_RADIUS, value as f32 * 3.0),
            Padding => patch.with(Layout::PADDING_TOP, Length::points(value as f32)),
            Field::Display => {
                let display = if value % 2 == 0 { Display::None } else { Display::Flex };
                patch.with(Layout::DISPLAY, display)
            }
        };
    }
    patch
}

fn rule(kind: usize, patch: RowPatch) -> StyleRule {
    match kind {
        0 => StyleRule::media(MediaQuery::max_width(700), patch),
        1 => StyleRule::media(MediaQuery::min_width(300), patch),
        2 => StyleRule::media(MediaQuery::min_width(900), patch),
        3 => StyleRule::container(ContainerQuery::min_width(600), patch),
        4 => StyleRule::state(InteractionState::HOVER, patch),
        5 => StyleRule::state(InteractionState::FOCUS_VISIBLE, patch),
        6 => StyleRule::state(InteractionState::SELECTED, patch),
        _ => StyleRule::state(InteractionState::GROUP_HOVER, patch),
    }
}

/// The nodes in a container, which is their group too.
fn store(nodes: &[Node]) -> (NodeStore, Vec<NodeId>) {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let outer = tx.create();
    tx.edit::<Layout>(outer).container_type(ContainerType::InlineSize);
    tx.edit::<Interaction>(outer).is_group(true);
    let mut ids = Vec::new();
    tx.with_temp_resources(|res| {
        for node in nodes {
            let id = res.tx().create();
            res.tx().edit::<TextContent>(id).text("text");
            let words = patch_fields::patch_words(&patch(&node.base, res));
            if let Some(base) = RowPatchView::from_words(&words) {
                res.tx().apply_row_patch(id, base);
            }
            let rules: Vec<_> = node.rules.iter().map(|(kind, f)| rule(*kind, patch(f, res))).collect();
            if !rules.is_empty() {
                res.tx().edit::<Responsive>(id).style_rules(Some(&StyleRules::new(rules)));
            }
            ids.push(id);
        }
    });
    tx.set_children(outer, &ids);
    tx.set_children(NodeId::ROOT, &[outer]);
    tx.commit_into(&mut ChangeSet::default());
    (store, ids)
}

/// The document with attributes for the states, which a script cannot switch on.
fn page(store: &NodeStore, css: &str) -> Page {
    let web = WebBackend::new();
    let html = web.render_ssr_document(store, &Default::default()) + "<style>" + css + "</style>";
    let html = html
        .replace("(hover:hover)", "(min-width:1px)")
        .replace(":focus-visible", "[data-focus]")
        .replace(":hover", "[data-hover]")
        .replacen("<html", "<html data-look=\"dark\"", 1);
    Page::from_html(&html, web)
}

/// What each child of the container computes to while `state` is on, a line per node.
fn computed(page: &Page, state: &str) -> Vec<String> {
    const PROPERTIES: &str = "color background-color background-image background-origin border-top \
        border-right border-bottom border-left outline opacity transform display font-size box-shadow \
        border-top-left-radius overflow-x -webkit-line-clamp max-height padding-top";
    let read = js_sys::Function::new_with_args(
        "root,state,properties",
        "const nodes = [...root.querySelectorAll('[data-nv-id] > [data-nv-id] > [data-nv-id]')];
         const on = (e, name, value) => value === null ? e.removeAttribute(name) : e.setAttribute(name, value);
         const set = (value) => {
           if (state === 'group') on(nodes[0].parentElement, 'data-hover', value && '');
           else if (state) for (const e of nodes) on(e, state, value);
         };
         set('true');
         const out = nodes.map((e) => {
           const style = getComputedStyle(e);
           return properties.split(/ +/).map((p) => `${p}: ${style.getPropertyValue(p)}`).join('; ');
         });
         set(null);
         return out.join('\\n');",
    );
    let out = read
        .call3(&JsValue::NULL, &page.root, &state.into(), &PROPERTIES.into())
        .expect("computed styles")
        .as_string()
        .expect("text");
    out.lines().map(str::to_owned).collect()
}

#[wasm_bindgen_test]
async fn random_pages_look_like_the_variant_too() {
    register_core_tables();
    patch_fields::mark_all_used();
    let mut wrong = Vec::new();
    for seed in 0..6_u64 {
        let (only_colors, sets) = (seed % 2 == 0, seed % 3 != 0);
        let mut random = Random(0x9E37_79B9_7F4A_7C15 ^ (seed * 7919));
        let light: Vec<Node> = (0..NODES).map(|_| Node::random(&mut random, only_colors)).collect();
        // A third of them has the classes of another one.
        let light: Vec<Node> = (0..NODES).map(|i| light[if i % 3 == 0 { i % 30 } else { i }].clone()).collect();
        let dark: Vec<Node> = light.iter().map(|n| n.other(&mut random, only_colors, sets)).collect();
        let ((light_store, ids), (dark_store, _)) = (store(&light), store(&dark));
        let systems = WebBackend::new();
        let rules = ssr_style_overrides(&light_store, &dark_store, systems.table_registry());
        let mut css = String::new();
        write_scoped_overrides(&rules.expect("the same tree"), "[data-look=\"dark\"]", &mut css);
        let (over, goal) = (page(&light_store, &css), page(&dark_store, ""));
        for width in [400, 800, 1280] {
            over.resize(width);
            goal.resize(width);
            for state in ["", "data-hover", "data-focus", "aria-selected", "group"] {
                breathe().await;
                let (a, b) = (computed(&over, state), computed(&goal, state));
                assert_eq!((a.len(), b.len()), (NODES, NODES));
                for (i, (a, b)) in a.iter().zip(&b).enumerate().filter(|(_, (a, b))| a != b) {
                    let parts = a.split("; ").zip(b.split("; ")).filter(|(a, b)| a != b);
                    let parts: Vec<_> = parts.map(|(a, b)| format!("{a} / {b}")).collect();
                    wrong.push(format!(
                        "seed {seed}, {width}px {state}, node {}: {}\n  {:?}\n  {:?}",
                        ids[i].raw(), parts.join("; "), light[i], dark[i]
                    ));
                }
            }
        }
    }
    let some = wrong.iter().take(8).cloned().collect::<Vec<_>>().join("\n");
    assert!(wrong.is_empty(), "{} differences\n{some}", wrong.len());
}
