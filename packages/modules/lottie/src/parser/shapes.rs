//! Parsing of Lottie shape items (`gr`, `tr`, `sh`, `rc`, `el`, `sr`, `fl`, `st`, `gf`, `gs`, `tm`).

use nativeview_codec::json::{JsonScanner, JsonValueKind};

use crate::builder::{
    BezierPath, BezierVertex, Easing, LottieFillRule, LottieGradientKind, LottieStrokeCap,
    LottieStrokeJoin, LottieTrimMode,
};
use crate::format::MAX_LOTTIE_WORDS;
use crate::parser::gradients::{
    parse_dashes_array, parse_gradient_obj, ParsedDashList, ParsedGradientStops,
};
use crate::parser::tracks::{parse_easing_handle, parse_num_prop, ParsedProp, ParsedTransform};
use crate::parser::{
    parse_bool_tolerant, parse_f32_tolerant, parse_i64_tolerant, LottieParseError, ParseBudget,
};
use crate::policy::LOTTIE_PATH_KF_WORDS;

const MAX_PATH_KEYFRAMES: usize = MAX_LOTTIE_WORDS / LOTTIE_PATH_KF_WORDS;
const MAX_PATH_VERTICES: usize = MAX_LOTTIE_WORDS / 6;

#[derive(Debug, Clone)]
pub(crate) struct ParsedPathKf {
    pub time: f32,
    pub path: BezierPath,
    pub easing: Easing,
}

#[derive(Debug, Clone)]
pub(crate) enum ParsedShape {
    Group {
        items: Vec<ParsedShape>,
        transform: ParsedTransform,
        hidden: bool,
    },
    Path {
        keyframes: Vec<ParsedPathKf>,
        hidden: bool,
    },
    Rect {
        pos: ParsedProp,
        size: ParsedProp,
        radius: ParsedProp,
        dir: u32,
        hidden: bool,
    },
    Ellipse {
        pos: ParsedProp,
        size: ParsedProp,
        dir: u32,
        hidden: bool,
    },
    Polystar {
        is_star: bool,
        pos: ParsedProp,
        points: ParsedProp,
        rotation: ParsedProp,
        inner_r: ParsedProp,
        outer_r: ParsedProp,
        inner_round: ParsedProp,
        outer_round: ParsedProp,
        hidden: bool,
    },
    Fill {
        color: ParsedProp,
        opacity: ParsedProp,
        rule: LottieFillRule,
        hidden: bool,
    },
    Stroke {
        color: ParsedProp,
        opacity: ParsedProp,
        width: ParsedProp,
        cap: LottieStrokeCap,
        join: LottieStrokeJoin,
        miter_limit: f32,
        dashes: ParsedDashList,
        hidden: bool,
    },
    GradientFill {
        kind: LottieGradientKind,
        start: ParsedProp,
        end: ParsedProp,
        opacity: ParsedProp,
        highlight_len: Option<ParsedProp>,
        highlight_angle: Option<ParsedProp>,
        stops: ParsedGradientStops,
        rule: LottieFillRule,
        hidden: bool,
    },
    GradientStroke {
        kind: LottieGradientKind,
        start: ParsedProp,
        end: ParsedProp,
        opacity: ParsedProp,
        width: ParsedProp,
        cap: LottieStrokeCap,
        join: LottieStrokeJoin,
        miter_limit: f32,
        dashes: ParsedDashList,
        highlight_len: Option<ParsedProp>,
        highlight_angle: Option<ParsedProp>,
        stops: ParsedGradientStops,
        hidden: bool,
    },
    Trim {
        start: ParsedProp,
        end: ParsedProp,
        offset: ParsedProp,
        mode: LottieTrimMode,
        hidden: bool,
    },
    /// Group transform item extracted while collecting a `gr` group's `it` array.
    GroupTransform(ParsedTransform),
}

pub(crate) fn parse_shapes_array(
    s: &mut JsonScanner<'_>,
    budget: &mut ParseBudget,
) -> Result<Vec<ParsedShape>, LottieParseError> {
    if s.peek_kind()? != JsonValueKind::Array {
        s.skip_value()?;
        return Ok(Vec::new());
    }
    s.begin_array()?;
    let mut out = Vec::new();
    while s.next_element()? {
        if let Some(item) = parse_shape_item(s, budget)? {
            out.push(item);
        }
    }
    Ok(out)
}

fn parse_shape_item(
    s: &mut JsonScanner<'_>,
    budget: &mut ParseBudget,
) -> Result<Option<ParsedShape>, LottieParseError> {
    if s.peek_kind()? != JsonValueKind::Object {
        s.skip_value()?;
        return Ok(None);
    }
    budget.charge_shape_item()?;
    s.begin_object()?;
    let mut ty = String::new();
    let mut hidden = false;

    let mut items: Vec<ParsedShape> = Vec::new();

    let mut tr_anchor = ParsedProp::static_vec2(0.0, 0.0);
    let mut tr_pos = ParsedProp::static_vec2(0.0, 0.0);
    let mut tr_scale = ParsedProp::static_vec2(100.0, 100.0);
    let mut tr_rot = ParsedProp::static_scalar(0.0);
    let mut tr_opacity = ParsedProp::static_scalar(100.0);

    let mut path_kfs: Vec<ParsedPathKf> = Vec::new();

    let mut prop_a: Option<ParsedProp> = None;
    let mut prop_h: Option<ParsedProp> = None;
    let mut prop_p: Option<ParsedProp> = None;
    let mut prop_s: Option<ParsedProp> = None;
    let mut prop_r: Option<ParsedProp> = None;
    let mut prop_c: Option<ParsedProp> = None;
    let mut prop_o: Option<ParsedProp> = None;
    let mut prop_w: Option<ParsedProp> = None;
    let mut prop_e: Option<ParsedProp> = None;
    let mut prop_pt: Option<ParsedProp> = None;
    let mut prop_ir: Option<ParsedProp> = None;
    let mut prop_or: Option<ParsedProp> = None;
    let mut prop_is: Option<ParsedProp> = None;
    let mut prop_os: Option<ParsedProp> = None;
    let mut grad_stops: Option<ParsedGradientStops> = None;
    let mut dashes = ParsedDashList::default();

    let mut fill_rule_raw: Option<i64> = None;
    let mut grad_type_raw: i64 = 1;
    let mut dir: u32 = 1;
    let mut star_type: i64 = 1;
    let mut line_cap: i64 = 2;
    let mut line_join: i64 = 2;
    let mut miter_limit: f32 = 4.0;
    let mut trim_mode: i64 = 1;

    while let Some(key) = s.next_key()? {
        match &*key {
            "ty" => ty = s.parse_str()?.into_owned(),
            "hd" => hidden = parse_bool_tolerant(s)?,
            "it" => items = parse_shapes_array(s, budget)?,
            "a" => {
                let prop = parse_num_prop(s, [0.0; 4])?;
                tr_anchor = prop.clone();
                prop_a = Some(prop);
            }
            "h" => prop_h = Some(parse_num_prop(s, [0.0; 4])?),
            "g" => grad_stops = Some(parse_gradient_obj(s, budget)?),
            "t" => grad_type_raw = parse_i64_tolerant(s)?,
            "ks" => path_kfs = parse_path_prop(s, budget)?,
            "p" => {
                let prop = parse_num_prop(s, [0.0; 4])?;
                tr_pos = prop.clone();
                prop_p = Some(prop);
            }
            "s" => {
                let prop = parse_num_prop(s, [0.0; 4])?;
                tr_scale = prop.clone();
                prop_s = Some(prop);
            }
            "r" => {
                if s.peek_kind()? == JsonValueKind::Number {
                    let v = s.parse_f64()?;
                    fill_rule_raw = Some(v as i64);
                    let p = ParsedProp::static_scalar(v as f32);
                    tr_rot = p.clone();
                    prop_r = Some(p);
                } else {
                    let p = parse_num_prop(s, [0.0; 4])?;
                    tr_rot = p.clone();
                    prop_r = Some(p);
                }
            }
            "c" => {
                let mut color = parse_num_prop(s, [0.0, 0.0, 0.0, 1.0])?;
                color.normalize_color();
                prop_c = Some(color);
            }
            "o" => {
                let p = parse_num_prop(s, [100.0, 0.0, 0.0, 0.0])?;
                tr_opacity = p.clone();
                prop_o = Some(p);
            }
            "w" => prop_w = Some(parse_num_prop(s, [1.0, 0.0, 0.0, 0.0])?),
            "e" => prop_e = Some(parse_num_prop(s, [100.0, 0.0, 0.0, 0.0])?),
            "pt" => prop_pt = Some(parse_num_prop(s, [5.0, 0.0, 0.0, 0.0])?),
            "ir" => prop_ir = Some(parse_num_prop(s, [20.0, 0.0, 0.0, 0.0])?),
            "or" => prop_or = Some(parse_num_prop(s, [50.0, 0.0, 0.0, 0.0])?),
            "is" => prop_is = Some(parse_num_prop(s, [0.0; 4])?),
            "os" => prop_os = Some(parse_num_prop(s, [0.0; 4])?),
            "d" => {
                if s.peek_kind()? == JsonValueKind::Array {
                    dashes = parse_dashes_array(s)?;
                } else {
                    dir = if parse_i64_tolerant(s)? == 3 { 3 } else { 1 };
                }
            }
            "sy" => star_type = parse_i64_tolerant(s)?,
            "lc" => line_cap = parse_i64_tolerant(s)?,
            "lj" => line_join = parse_i64_tolerant(s)?,
            "ml" => miter_limit = parse_f32_tolerant(s)?,
            "m" => trim_mode = parse_i64_tolerant(s)?,
            _ => s.skip_value()?,
        }
    }

    let cap = match line_cap {
        1 => LottieStrokeCap::Butt,
        3 => LottieStrokeCap::Square,
        _ => LottieStrokeCap::Round,
    };
    let join = match line_join {
        1 => LottieStrokeJoin::Miter,
        3 => LottieStrokeJoin::Bevel,
        _ => LottieStrokeJoin::Round,
    };
    let safe_ml = if miter_limit.is_finite() && miter_limit >= 1.0 {
        miter_limit
    } else {
        4.0
    };
    let grad_kind = if grad_type_raw == 2 {
        LottieGradientKind::Radial
    } else {
        LottieGradientKind::Linear
    };
    let fill_rule = if fill_rule_raw == Some(2) {
        LottieFillRule::EvenOdd
    } else {
        LottieFillRule::NonZero
    };

    match ty.as_str() {
        "gr" => budget.charge_shapes(2)?,
        "sh" | "rc" | "el" | "sr" | "fl" | "st" | "gf" | "gs" | "tm" => budget.charge_shapes(1)?,
        "tr" => budget.charge_transform()?,
        _ => {}
    }

    let shape = match ty.as_str() {
        "gr" => {
            let mut transform = ParsedTransform::default();
            let mut filtered = Vec::with_capacity(items.len());
            for it in items {
                if let ParsedShape::GroupTransform(tr) = it {
                    transform = tr;
                } else {
                    filtered.push(it);
                }
            }
            Some(ParsedShape::Group {
                items: filtered,
                transform,
                hidden,
            })
        }
        "tr" => Some(ParsedShape::GroupTransform(ParsedTransform {
            anchor: tr_anchor,
            position: tr_pos,
            scale: if prop_s.is_some() {
                tr_scale
            } else {
                ParsedProp::static_vec2(100.0, 100.0)
            },
            rotation: tr_rot,
            opacity: tr_opacity,
        })),
        "sh" => Some(ParsedShape::Path {
            keyframes: path_kfs,
            hidden,
        }),
        "rc" => Some(ParsedShape::Rect {
            pos: prop_p.unwrap_or_else(|| ParsedProp::static_vec2(0.0, 0.0)),
            size: prop_s.unwrap_or_else(|| ParsedProp::static_vec2(0.0, 0.0)),
            radius: prop_r.unwrap_or_else(|| ParsedProp::static_scalar(0.0)),
            dir,
            hidden,
        }),
        "el" => Some(ParsedShape::Ellipse {
            pos: prop_p.unwrap_or_else(|| ParsedProp::static_vec2(0.0, 0.0)),
            size: prop_s.unwrap_or_else(|| ParsedProp::static_vec2(0.0, 0.0)),
            dir,
            hidden,
        }),
        "sr" => Some(ParsedShape::Polystar {
            is_star: star_type != 2,
            pos: prop_p.unwrap_or_else(|| ParsedProp::static_vec2(0.0, 0.0)),
            points: prop_pt.unwrap_or_else(|| ParsedProp::static_scalar(5.0)),
            rotation: prop_r.unwrap_or_else(|| ParsedProp::static_scalar(0.0)),
            inner_r: prop_ir.unwrap_or_else(|| ParsedProp::static_scalar(25.0)),
            outer_r: prop_or.unwrap_or_else(|| ParsedProp::static_scalar(50.0)),
            inner_round: prop_is.unwrap_or_else(|| ParsedProp::static_scalar(0.0)),
            outer_round: prop_os.unwrap_or_else(|| ParsedProp::static_scalar(0.0)),
            hidden,
        }),
        "fl" => Some(ParsedShape::Fill {
            color: prop_c.unwrap_or_else(|| ParsedProp::static_rgb(0.0, 0.0, 0.0)),
            opacity: prop_o.unwrap_or_else(|| ParsedProp::static_scalar(100.0)),
            rule: fill_rule,
            hidden,
        }),
        "st" => Some(ParsedShape::Stroke {
            color: prop_c.unwrap_or_else(|| ParsedProp::static_rgb(0.0, 0.0, 0.0)),
            opacity: prop_o.unwrap_or_else(|| ParsedProp::static_scalar(100.0)),
            width: prop_w.unwrap_or_else(|| ParsedProp::static_scalar(1.0)),
            cap,
            join,
            miter_limit: safe_ml,
            dashes,
            hidden,
        }),
        "gf" => Some(ParsedShape::GradientFill {
            kind: grad_kind,
            start: prop_s.unwrap_or_else(|| ParsedProp::static_vec2(0.0, 0.0)),
            end: prop_e.unwrap_or_else(|| ParsedProp::static_vec2(100.0, 0.0)),
            opacity: prop_o.unwrap_or_else(|| ParsedProp::static_scalar(100.0)),
            highlight_len: prop_h,
            highlight_angle: prop_a,
            stops: grad_stops.unwrap_or_default(),
            rule: fill_rule,
            hidden,
        }),
        "gs" => Some(ParsedShape::GradientStroke {
            kind: grad_kind,
            start: prop_s.unwrap_or_else(|| ParsedProp::static_vec2(0.0, 0.0)),
            end: prop_e.unwrap_or_else(|| ParsedProp::static_vec2(100.0, 0.0)),
            opacity: prop_o.unwrap_or_else(|| ParsedProp::static_scalar(100.0)),
            width: prop_w.unwrap_or_else(|| ParsedProp::static_scalar(1.0)),
            cap,
            join,
            miter_limit: safe_ml,
            dashes,
            highlight_len: prop_h,
            highlight_angle: prop_a,
            stops: grad_stops.unwrap_or_default(),
            hidden,
        }),
        "tm" => Some(ParsedShape::Trim {
            start: prop_s.unwrap_or_else(|| ParsedProp::static_scalar(0.0)),
            end: prop_e.unwrap_or_else(|| ParsedProp::static_scalar(100.0)),
            offset: prop_o.unwrap_or_else(|| ParsedProp::static_scalar(0.0)),
            mode: if trim_mode == 2 {
                LottieTrimMode::Individual
            } else {
                LottieTrimMode::Simultaneous
            },
            hidden,
        }),
        _ => None,
    };
    Ok(shape)
}

pub(crate) fn parse_path_prop(
    s: &mut JsonScanner<'_>,
    budget: &mut ParseBudget,
) -> Result<Vec<ParsedPathKf>, LottieParseError> {
    if s.peek_kind()? != JsonValueKind::Object {
        s.skip_value()?;
        return Ok(Vec::new());
    }
    s.begin_object()?;
    let mut kfs: Vec<ParsedPathKf> = Vec::new();
    while let Some(key) = s.next_key()? {
        if &*key == "k" {
            match s.peek_kind()? {
                JsonValueKind::Object => {
                    let path = parse_bezier_obj(s, budget)?;
                    budget.charge_path_words(LOTTIE_PATH_KF_WORDS)?;
                    kfs.push(ParsedPathKf {
                        time: 0.0,
                        path,
                        easing: Easing::LINEAR,
                    });
                }
                JsonValueKind::Array => {
                    s.begin_array()?;
                    let mut raw_kfs: Vec<(f32, Option<BezierPath>, Option<BezierPath>, Easing)> =
                        Vec::new();
                    while s.next_element()? {
                        if s.peek_kind()? != JsonValueKind::Object {
                            s.skip_value()?;
                            continue;
                        }
                        if raw_kfs.len() >= MAX_PATH_KEYFRAMES {
                            return Err(LottieParseError::new(
                                "Lottie path exceeds maximum keyframe limit",
                            ));
                        }
                        budget.charge_path_words(LOTTIE_PATH_KF_WORDS)?;
                        raw_kfs.push(parse_path_keyframe(s, budget)?);
                    }
                    for i in 0..raw_kfs.len() {
                        let (t, start, _end, ease) = &raw_kfs[i];
                        let resolved = if let Some(p) = start {
                            p.clone()
                        } else if i > 0 {
                            let fallback = raw_kfs[i - 1]
                                .2
                                .clone()
                                .or_else(|| raw_kfs[i - 1].1.clone())
                                .unwrap_or(BezierPath {
                                    vertices: Vec::new(),
                                    closed: false,
                                });
                            budget.charge_path_words(fallback.vertices.len().saturating_mul(6))?;
                            fallback
                        } else {
                            BezierPath {
                                vertices: Vec::new(),
                                closed: false,
                            }
                        };
                        kfs.push(ParsedPathKf {
                            time: *t,
                            path: resolved,
                            easing: *ease,
                        });
                    }
                    kfs.sort_by(|a, b| a.time.total_cmp(&b.time));
                }
                _ => s.skip_value()?,
            }
        } else {
            s.skip_value()?;
        }
    }
    Ok(kfs)
}

fn parse_path_keyframe(
    s: &mut JsonScanner<'_>,
    budget: &mut ParseBudget,
) -> Result<(f32, Option<BezierPath>, Option<BezierPath>, Easing), LottieParseError> {
    s.begin_object()?;
    let mut time = 0.0f32;
    let mut start: Option<BezierPath> = None;
    let mut end: Option<BezierPath> = None;
    let mut easing = Easing::LINEAR;
    while let Some(key) = s.next_key()? {
        match &*key {
            "t" => time = parse_f32_tolerant(s)?,
            "s" => start = parse_bezier_or_wrapped(s, budget)?,
            "e" => end = parse_bezier_or_wrapped(s, budget)?,
            "h" => easing.hold = parse_bool_tolerant(s)?,
            "o" => {
                let (ox, oy) = parse_easing_handle(s, 0.0, 0.0)?;
                easing.ox = ox;
                easing.oy = oy;
            }
            "i" => {
                let (ix, iy) = parse_easing_handle(s, 1.0, 1.0)?;
                easing.ix = ix;
                easing.iy = iy;
            }
            _ => s.skip_value()?,
        }
    }
    Ok((time, start, end, easing))
}

fn parse_bezier_or_wrapped(
    s: &mut JsonScanner<'_>,
    budget: &mut ParseBudget,
) -> Result<Option<BezierPath>, LottieParseError> {
    match s.peek_kind()? {
        JsonValueKind::Object => Ok(Some(parse_bezier_obj(s, budget)?)),
        JsonValueKind::Array => {
            s.begin_array()?;
            let mut out = None;
            while s.next_element()? {
                if out.is_none() && s.peek_kind()? == JsonValueKind::Object {
                    out = Some(parse_bezier_obj(s, budget)?);
                } else {
                    s.skip_value()?;
                }
            }
            Ok(out)
        }
        _ => {
            s.skip_value()?;
            Ok(None)
        }
    }
}

fn parse_bezier_obj(
    s: &mut JsonScanner<'_>,
    budget: &mut ParseBudget,
) -> Result<BezierPath, LottieParseError> {
    s.begin_object()?;
    let mut verts: Vec<[f32; 2]> = Vec::new();
    let mut ins: Vec<[f32; 2]> = Vec::new();
    let mut outs: Vec<[f32; 2]> = Vec::new();
    let mut closed = false;

    while let Some(key) = s.next_key()? {
        match &*key {
            "v" => verts = parse_point_list(s)?,
            "i" => ins = parse_point_list(s)?,
            "o" => outs = parse_point_list(s)?,
            "c" => closed = parse_bool_tolerant(s)?,
            _ => s.skip_value()?,
        }
    }

    budget.charge_path_words(verts.len().saturating_mul(6))?;
    let mut vertices = Vec::with_capacity(verts.len());
    for (idx, pos) in verts.into_iter().enumerate() {
        vertices.push(BezierVertex {
            pos,
            in_tan: ins.get(idx).copied().unwrap_or([0.0, 0.0]),
            out_tan: outs.get(idx).copied().unwrap_or([0.0, 0.0]),
        });
    }
    Ok(BezierPath { vertices, closed })
}

fn parse_point_list(s: &mut JsonScanner<'_>) -> Result<Vec<[f32; 2]>, LottieParseError> {
    if s.peek_kind()? != JsonValueKind::Array {
        s.skip_value()?;
        return Ok(Vec::new());
    }
    s.begin_array()?;
    let mut pts = Vec::new();
    while s.next_element()? {
        if s.peek_kind()? != JsonValueKind::Array {
            s.skip_value()?;
            continue;
        }
        s.begin_array()?;
        let mut x = 0.0f32;
        let mut y = 0.0f32;
        let mut idx = 0usize;
        while s.next_element()? {
            let v = parse_f32_tolerant(s)?;
            if idx == 0 {
                x = v;
            } else if idx == 1 {
                y = v;
            }
            idx += 1;
        }
        if pts.len() >= MAX_PATH_VERTICES {
            return Err(LottieParseError::new(
                "Lottie path exceeds maximum vertex limit",
            ));
        }
        pts.push([x, y]);
    }
    Ok(pts)
}
