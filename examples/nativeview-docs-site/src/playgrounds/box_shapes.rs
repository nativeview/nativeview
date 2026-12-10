//! Interactive `"box-shapes"` demo: one card whose `TypedStyle::border_shape` switches between
//! corner cutouts, corner kinds, edge notches, callouts, and rounded polygons, with live border,
//! shadow, and child-clip toggles.

use core::f32::consts::SQRT_2;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_reactive::{LocalSignal, Signal};
use nativeview_style::{BoxShape, Callout, Corner, Cutout, EdgeNotch, Side, TypedStyle};
use nativeview_tables::tables::{BoxShadow, FlexWrap, Overflow};
use nativeview_ui::{
    Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, FontStack, Switch, use_theme, with_alpha,
};
use nativeview_view::{component, AnyView, Match, Node, Text, View};

pub const BOX_SHAPES_SOURCE: &str = r#"use nativeview::prelude::*;

// Card with a 180° circular cutout hugging a 44px badge (6px clearance).
let card = TypedStyle::new()
    .border_shape(
        BoxShape::rect(20.0)
            .cutout(Corner::TopLeft, Cutout::circle(44.0).gap(6.0).hug_deg(180.0)),
    )
    .border(2.0, theme.status.accent.border)
    .overflow(Overflow::Hidden); // children clip to the shape

// Ticket punch, speech bubble, and rounded hexagon.
let ticket = BoxShape::rect(16.0).edge_notch(Side::Left, EdgeNotch::circle(18.0));
let bubble = BoxShape::rect(14.0).callout(Side::Bottom, Callout::triangle(16.0, 10.0).round(3.0));
let hexagon = BoxShape::regular_polygon(6, 8.0);"#;

/// Badge diameter and clearance of the cutout card (`Cutout::circle(BADGE).gap(GAP)`).
const BADGE: f32 = 44.0;
const GAP: f32 = 6.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShapeChoice {
    Cutout,
    Squircle,
    Scoop,
    Bevel,
    Notch,
    Ticket,
    Callout,
    Hexagon,
}

impl ShapeChoice {
    const ALL: [Self; 8] = [
        Self::Cutout,
        Self::Squircle,
        Self::Scoop,
        Self::Bevel,
        Self::Notch,
        Self::Ticket,
        Self::Callout,
        Self::Hexagon,
    ];

    const fn id(self) -> &'static str {
        match self {
            Self::Cutout => "cutout",
            Self::Squircle => "squircle",
            Self::Scoop => "scoop",
            Self::Bevel => "bevel",
            Self::Notch => "notch",
            Self::Ticket => "ticket",
            Self::Callout => "callout",
            Self::Hexagon => "hexagon",
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Cutout => "Cutout card",
            Self::Squircle => "Squircle",
            Self::Scoop => "Scoop",
            Self::Bevel => "Bevel",
            Self::Notch => "Notch",
            Self::Ticket => "Ticket",
            Self::Callout => "Callout",
            Self::Hexagon => "Hexagon",
        }
    }

    const fn title(self) -> &'static str {
        match self {
            Self::Cutout => "Team sync",
            Self::Squircle | Self::Scoop | Self::Bevel | Self::Notch => "Corner styles",
            Self::Ticket => "Boarding pass",
            Self::Callout => "New message",
            Self::Hexagon => "Badge",
        }
    }

    const fn subtitle(self) -> &'static str {
        match self {
            Self::Cutout => "The avatar sits inside a 180° cutout.",
            Self::Squircle => "Continuous G2 corners on all four sides.",
            Self::Scoop => "Concave quarter-circle corners.",
            Self::Bevel => "Straight chamfered corners.",
            Self::Notch => "Square inward notches.",
            Self::Ticket => "Punched notch on the left edge.",
            Self::Callout => "The arrow stays inside the box.",
            Self::Hexagon => "Six rounded vertices.",
        }
    }

    /// Card box size `(width, height)` in logical px.
    const fn size(self) -> (f32, f32) {
        match self {
            Self::Hexagon => (176.0, 176.0),
            Self::Callout => (260.0, 150.0),
            _ => (280.0, 160.0),
        }
    }

    fn shape(self) -> BoxShape {
        match self {
            Self::Cutout => BoxShape::rect(20.0)
                .cutout(Corner::TopLeft, Cutout::circle(BADGE).gap(GAP).hug_deg(180.0)),
            Self::Squircle => BoxShape::squircle(32.0),
            Self::Scoop => BoxShape::scoop(22.0),
            Self::Bevel => BoxShape::bevel(22.0),
            Self::Notch => BoxShape::notch(18.0),
            Self::Ticket => BoxShape::rect(16.0).edge_notch(Side::Left, EdgeNotch::circle(18.0)),
            Self::Callout => BoxShape::rect(14.0)
                .callout(Side::Bottom, Callout::triangle(16.0, 10.0).round(3.0)),
            Self::Hexagon => BoxShape::regular_polygon(6, 8.0),
        }
    }

    const fn code(self) -> &'static str {
        match self {
            Self::Cutout => "BoxShape::rect(20.0).cutout(Corner::TopLeft, Cutout::circle(44.0).gap(6.0).hug_deg(180.0))",
            Self::Squircle => "BoxShape::squircle(32.0)",
            Self::Scoop => "BoxShape::scoop(22.0)",
            Self::Bevel => "BoxShape::bevel(22.0)",
            Self::Notch => "BoxShape::notch(18.0)",
            Self::Ticket => "BoxShape::rect(16.0).edge_notch(Side::Left, EdgeNotch::circle(18.0))",
            Self::Callout => "BoxShape::rect(14.0).callout(Side::Bottom, Callout::triangle(16.0, 10.0).round(3.0))",
            Self::Hexagon => "BoxShape::regular_polygon(6, 8.0)",
        }
    }

    /// Left padding that keeps the text clear of the shape's left-side feature.
    const fn content_inset(self) -> (f32, f32) {
        match self {
            Self::Cutout => (18.0, 70.0),
            Self::Hexagon => (34.0, 64.0),
            Self::Ticket => (30.0, 66.0),
            _ => (20.0, 64.0),
        }
    }
}

fn shape_button(choice: ShapeChoice, shape: LocalSignal<ShapeChoice>) -> AnyView {
    AnyView::new(
        Button::new()
            .test_id(format!("pg-shape-{}", choice.id()))
            .variant(move || {
                if shape.get() == choice {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Secondary
                }
            })
            .size(ButtonSize::Sm)
            .on_press(move |_| shape.set(choice))
            .children(Text(choice.label())),
    )
}

/// Avatar badge centered in the cutout: the 180° arc of radius `BADGE / 2 + GAP` is centered at
/// `(r·√2, r·√2)` from the corner.
fn cutout_badge() -> impl View {
    let r = BADGE * 0.5 + GAP;
    let offset = r * SQRT_2 - BADGE * 0.5;
    Node::new()
        .test_id("pg-shape-badge")
        .style(move || {
            let theme = use_theme();
            TypedStyle::row()
                .position_absolute()
                .inset_left_px(offset)
                .inset_top_px(offset)
                .width_px(BADGE)
                .height_px(BADGE)
                .radius(BADGE * 0.5)
                .justify(FlexJustify::Center)
                .align(FlexAlign::Center)
                .bg(theme.status.success.solid)
                .border(2.0, theme.surface.raised)
        })
        .child(Text("AK").style(move || {
            let theme = use_theme();
            TypedStyle::new().font_size(14.0).font_weight(700).text_color(theme.status.success.on_solid)
        }))
}

#[component]
pub fn BoxShapesDemo() -> impl View {
    let shape = LocalSignal::new(ShapeChoice::Cutout);
    let border = Signal::new(true);
    let shadow = Signal::new(true);
    let clip = Signal::new(true);

    let buttons: Vec<AnyView> = ShapeChoice::ALL.into_iter().map(|c| shape_button(c, shape)).collect();

    let toggles = Node::new()
        .style(TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(16.0).align(FlexAlign::Center))
        .child(
            Switch::new()
                .test_id("pg-shape-border")
                .checked(move || border.get())
                .label("Border")
                .on_change(move |v: bool| border.set(v)),
        )
        .child(
            Switch::new()
                .test_id("pg-shape-shadow")
                .checked(move || shadow.get())
                .label("Shadow")
                .on_change(move |v: bool| shadow.set(v)),
        )
        .child(
            Switch::new()
                .test_id("pg-shape-clip")
                .checked(move || clip.get())
                .label("Clip children")
                .on_change(move |v: bool| clip.set(v)),
        );

    let card = Node::new()
        .test_id("pg-shape-card")
        .style(move || {
            let theme = use_theme();
            let s = shape.get();
            let (w, h) = s.size();
            let mut style = TypedStyle::col()
                .position_absolute()
                .inset_left_px(0.0)
                .inset_top_px(0.0)
                .width_px(w)
                .height_px(h)
                .bg(theme.surface.raised)
                .border_shape(s.shape())
                .overflow(if clip.get() { Overflow::Hidden } else { Overflow::Visible });
            if border.get() {
                style = style.border(2.0, theme.status.accent.border);
            }
            if shadow.get() {
                style = style.box_shadows([
                    BoxShadow::new(0.0, 10.0, 24.0, with_alpha(theme.status.accent.solid, 70).into()),
                    BoxShadow::new(0.0, -6.0, 14.0, with_alpha(theme.status.accent.solid, 40).into())
                        .inset(),
                ]);
            }
            style
        })
        // Full-bleed header band: shows where `overflow: hidden` clips children to the shape.
        .child(Node::new().style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .position_absolute()
                .inset_left_px(-12.0)
                .inset_top_px(-12.0)
                .width_px(shape.get().size().0 + 24.0)
                .height_px(58.0)
                .bg(theme.status.accent.solid)
        }))
        .child(
            Node::new()
                .style(move || {
                    let (left, top) = shape.get().content_inset();
                    TypedStyle::col()
                        .position_absolute()
                        .inset_left_px(left)
                        .inset_top_px(top)
                        .inset_right_px(18.0)
                        .gap(4.0)
                })
                .child(
                    Text(move || shape.get().title())
                        .test_id("pg-shape-title")
                        .style(move || {
                            let theme = use_theme();
                            TypedStyle::new().font_size(16.0).font_weight(650).text_color(theme.text.primary)
                        }),
                )
                .child(Text(move || shape.get().subtitle()).style(move || {
                    let theme = use_theme();
                    TypedStyle::new().font_size(13.0).text_color(theme.text.secondary)
                })),
        );

    let badge = Match::new(
        move || shape.get() == ShapeChoice::Cutout,
        |on: &bool| on.then(cutout_badge),
    );

    let stage = Node::new()
        .test_id("pg-shape-stage")
        .style(move || {
            let theme = use_theme();
            TypedStyle::row()
                .width_pct(100.0)
                .height_px(220.0)
                .justify(FlexJustify::Center)
                .align(FlexAlign::Center)
                .radius(10.0)
                .bg(theme.surface.sunken)
                .border(1.0, theme.border.subtle)
        })
        .child(
            Node::new()
                .style(move || {
                    let (w, h) = shape.get().size();
                    TypedStyle::new().position_relative().width_px(w).height_px(h)
                })
                .child(card)
                .child(badge),
        );

    let code = Node::new()
        .style(move || {
            let theme = use_theme();
            TypedStyle::row()
                .width_pct(100.0)
                .padding(10.0)
                .radius(8.0)
                .bg(theme.surface.raised)
                .border(1.0, theme.border.default)
        })
        .child(Text(move || shape.get().code()).test_id("pg-shape-code").style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .font_family(FontStack::Mono.css())
                .font_size(theme.typography.code.size)
                .text_color(theme.text.primary)
        }));

    Node::new()
        .test_id("pg-shape-root")
        .style(TypedStyle::col().width_pct(100.0).gap(12.0))
        .child(
            Node::new()
                .style(
                    TypedStyle::row()
                        .width_pct(100.0)
                        .justify(FlexJustify::SpaceBetween)
                        .align(FlexAlign::Center)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                )
                .child(
                    Node::new()
                        .style(TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(6.0))
                        .children(buttons),
                )
                .child(
                    Badge::new(move || format!("border_shape: {}", shape.get().label()))
                        .test_id("pg-shape-name")
                        .variant(BadgeVariant::Accent),
                ),
        )
        .child(toggles)
        .child(stage)
        .child(code)
}
