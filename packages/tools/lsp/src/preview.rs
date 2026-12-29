//! Resolve declarations through the hot-reload compiler with the built-in theme.
use nativeview_abi::ColorRgba;
use nativeview_style::{StyleEnv, ThemeValues, TypedStyle};
use nativeview_style_syntax::{
    Axis2D, ColorSchemeVariant, ParsedClass, SpacingEdge, UtilityDecl as U, Variant,
};

fn resolve(source: &str, p: &ParsedClass) -> Option<TypedStyle> {
    let program = nativeview_style_live::class_program(p.utility_span.slice(source)).ok()?;
    let dark = p
        .variants
        .iter()
        .any(|v| matches!(v.kind, Variant::ColorScheme(ColorSchemeVariant::Dark)));
    let theme = if dark {
        ThemeValues::dark()
    } else {
        ThemeValues::light()
    };
    program
        .apply(TypedStyle::new(), &theme, &StyleEnv::default())
        .ok()
}

pub fn color(source: &str, p: &ParsedClass) -> Option<(&'static str, ColorRgba)> {
    let (prop, spec) = match &p.utility {
        U::BgColor(c) => ("background-color", c),
        U::TextColor(c) => ("color", c),
        U::BorderColor(c) => ("border-color", c),
        U::OutlineColor(c) => ("outline-color", c),
        _ => return None,
    };
    use nativeview_style_syntax::ColorValue;
    if matches!(
        spec.color,
        ColorValue::CustomVar(_) | ColorValue::Current | ColorValue::Inherit
    ) {
        return None;
    }
    let style = resolve(source, p)?;
    let v = style.style();
    let value = match &p.utility {
        U::BgColor(_) => v.background,
        U::TextColor(_) => v.text_color,
        U::BorderColor(_) => v.border_color,
        _ => v.outline_color,
    };
    Some((prop, value))
}

pub fn describe(source: &str, p: &ParsedClass) -> String {
    if let Some((property, color)) = color(source, p) {
        let alpha = if color.a == 255 {
            String::new()
        } else {
            format!("{:02x}", color.a)
        };
        return format!("{property}: {}{alpha};\nDefault theme", color.hex_rgb());
    }
    if let Some(style) = resolve(source, p) {
        let l = style.layout();
        let v = style.style();
        match &p.utility {
            U::Gap {
                axis: Axis2D::Both, ..
            } => return format!("gap: {}px;", l.gap),
            U::Padding {
                edge: SpacingEdge::All,
                ..
            } => return format!("padding: {}px;", l.padding.top),
            U::Margin {
                edge: SpacingEdge::All,
                ..
            } => return format!("margin: {}px;", l.margin.top),
            U::FontSize { .. } => return format!("font-size: {}px;", v.font_size),
            U::FontWeight(w) => return format!("font-weight: {w};"),
            U::Opacity(_) => return format!("opacity: {};", v.opacity),
            U::BorderRadius(_) => return format!("border-radius: {}px;", v.border_radius),
            U::FlexDirection(_) => {
                return format!(
                    "flex-direction: {};",
                    p.utility_span
                        .slice(source)
                        .trim_start_matches("flex-")
                        .replace("col", "column")
                );
            }
            U::AlignItems(_) => {
                return format!(
                    "align-items: {};",
                    p.utility_span.slice(source).trim_start_matches("items-")
                );
            }
            _ => {}
        }
    }
    format!("NativeView utility\n{:?}", p.utility)
}
