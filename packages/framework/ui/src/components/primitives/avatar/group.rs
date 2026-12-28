//! Overlapping [`AvatarGroup`] stack with transparent crescent cutouts (`MaskImage::cutout_one`)
//! and structured [`AvatarItem`] entries.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{ColorRgba, FlexAlign};
use nativeview_reactive::{CopyProp, Memo};
use nativeview_style::{BoxShape, DimCoord, MaskImage, TypedStyle};
use nativeview_tables::layout_ext::LayoutDirection;
use nativeview_tables::tables::AriaRole;
use nativeview_view::{
    AnyView, AriaProps, KeyedRemount, Node, OptProp, OptTextProp, Prop, Text, View, component,
};

use crate::components::primitives::avatar::{Avatar, circle, lettering};
use crate::parts::use_is_rtl;
use crate::theme::use_theme;

/// Repeatable portrait view factory stored on [`AvatarItem`] so items remain cheaply [`Clone`]
/// across reactive signals and `max` updates without losing portrait views.
pub type AvatarPictureFn = Rc<dyn Fn() -> AnyView>;

/// One person entry for [`AvatarGroup`], pairing a display name with an optional repeatable
/// portrait view factory and backdrop fill color.
#[derive(Clone)]
pub struct AvatarItem {
    /// Person's full name (used for initials fallback and group accessibility label).
    pub name: Cow<'static, str>,
    /// Optional repeatable portrait view factory (for example an `Image` or `Icon` holding a
    /// vector portrait).
    pub picture: Option<AvatarPictureFn>,
    /// Optional pastel backdrop fill color overriding the default theme accent.
    pub bg: Option<ColorRgba>,
}

impl PartialEq for AvatarItem {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
            && self.bg == other.bg
            && match (&self.picture, &other.picture) {
                (None, None) => true,
                (Some(a), Some(b)) => Rc::ptr_eq(a, b),
                _ => false,
            }
    }
}

impl AvatarItem {
    /// Creates an [`AvatarItem`] with only a name (renders initials on theme accent).
    #[inline]
    #[must_use]
    pub fn new(name: impl Into<Cow<'static, str>>) -> Self {
        Self {
            name: name.into(),
            picture: None,
            bg: None,
        }
    }

    /// Attaches a repeatable portrait view factory layered over the initials fallback.
    #[inline]
    #[must_use]
    pub fn picture<V: View + 'static>(mut self, picture: impl Fn() -> V + 'static) -> Self {
        self.picture = Some(Rc::new(move || AnyView::new(picture())));
        self
    }

    /// Sets an explicit pastel backdrop fill color behind the portrait or initials.
    #[inline]
    #[must_use]
    pub const fn bg(mut self, color: ColorRgba) -> Self {
        self.bg = Some(color);
        self
    }
}

impl From<Cow<'static, str>> for AvatarItem {
    #[inline]
    fn from(name: Cow<'static, str>) -> Self {
        Self::new(name)
    }
}
impl From<&'static str> for AvatarItem {
    #[inline]
    fn from(name: &'static str) -> Self {
        Self::new(Cow::Borrowed(name))
    }
}
impl From<String> for AvatarItem {
    #[inline]
    fn from(name: String) -> Self {
        Self::new(Cow::Owned(name))
    }
}

/// Computes the transparent crescent cutout [`BoxShape`] punched out of circle `at` in an
/// [`AvatarGroup`] so the next overlapping circle (`at + 1`) sits in clean negative space.
///
/// Returns `None` when `has_next` is `false` or `cutout_gap <= 0.0`.
#[must_use]
pub fn overlap_cutout_shape(
    overlap_ratio: f32,
    cutout_gap: f32,
    has_next: bool,
    rtl: bool,
) -> Option<BoxShape> {
    if !has_next || !cutout_gap.is_finite() || cutout_gap <= 0.0 {
        return None;
    }
    let ratio = if overlap_ratio.is_finite() {
        overlap_ratio.clamp(0.0, 0.75)
    } else {
        0.26
    };
    let ltr_cx = DimCoord::frac(1.5 - ratio);
    let cx = if rtl { ltr_cx.mirror() } else { ltr_cx };
    Some(BoxShape::circle(
        cx,
        DimCoord::HALF,
        DimCoord::new(0.5, cutout_gap),
    ))
}

#[derive(Clone, Copy)]
struct GroupRenderCfg {
    size: CopyProp<f32>,
    overlap_ratio: CopyProp<f32>,
    cutout_gap: CopyProp<f32>,
    inset_ring: CopyProp<bool>,
    overflow_bg: CopyProp<Option<ColorRgba>>,
    overflow_color: CopyProp<Option<ColorRgba>>,
    direction: CopyProp<Option<LayoutDirection>>,
}

fn item_overlap_style(at: usize, has_next: bool, cfg: GroupRenderCfg) -> TypedStyle {
    let ratio = cfg.overlap_ratio.get();
    let ratio = if ratio.is_finite() {
        ratio.clamp(0.0, 0.75)
    } else {
        0.26
    };
    let rtl = use_is_rtl(cfg.direction.get());
    let mut st = TypedStyle::new();
    if at > 0 {
        st = st.margin_inline_start(-cfg.size.get() * ratio);
    }
    if let Some(shape) = overlap_cutout_shape(ratio, cfg.cutout_gap.get(), has_next, rtl) {
        st = st.mask_image(MaskImage::cutout_one(shape));
    } else {
        st = st.mask_none();
    }
    st
}

#[inline]
pub(super) fn group_layout(count: usize, max: usize, has_extra: bool) -> (usize, bool) {
    if count == 0 && !has_extra {
        return (0, false);
    }
    if has_extra {
        (count.min(max.max(1).saturating_sub(1)), true)
    } else {
        let (shown, more) = room(count, max);
        (shown, more > 0)
    }
}

#[allow(clippy::too_many_arguments)]
fn render_group_nodes(
    items: &[AvatarItem],
    shown: usize,
    has_overflow: bool,
    extra_count: CopyProp<usize>,
    cfg: GroupRenderCfg,
    label: CopyProp<Option<Cow<'static, str>>>,
    test_id: CopyProp<Option<Cow<'static, str>>>,
    nv_style: CopyProp<Option<TypedStyle>>,
) -> AnyView {
    if shown == 0 && !has_overflow {
        return AnyView::new(());
    }
    let all_names = items
        .iter()
        .map(|i| i.name.as_ref())
        .collect::<Vec<_>>()
        .join(", ");
    let hidden_items = items.len().saturating_sub(shown);
    let total_circles = shown + usize::from(has_overflow);

    let mut circles: Vec<AnyView> = items
        .iter()
        .take(shown)
        .enumerate()
        .map(|(at, item)| {
            let has_next = at + 1 < total_circles;
            let mut b = Avatar::builder()
                .name(item.name.clone())
                .size(move || cfg.size.get())
                .inset_ring(move || cfg.inset_ring.get())
                .decorative(true)
                .nv_style(move || item_overlap_style(at, has_next, cfg));
            if let Some(pic_fn) = item.picture.as_ref() {
                b = b.picture(pic_fn());
            }
            if let Some(bg) = item.bg {
                b = b.bg(bg);
            }
            AnyView::new(b.build())
        })
        .collect();

    if has_overflow {
        circles.push(AnyView::new(
            Node::new()
                .data_slot("avatar-group-overflow")
                .style(move || {
                    let theme = use_theme();
                    circle(cfg.size.get())
                        .bg(cfg.overflow_bg.get().unwrap_or(theme.surface.sunken))
                        .color(cfg.overflow_color.get().unwrap_or(theme.text.primary))
                        .merge_opt(Some(&item_overlap_style(shown, false, cfg)))
                })
                .child(
                    Text(move || format!("+{}", hidden_items + extra_count.get()))
                        .style(move || lettering(cfg.size.get())),
                ),
        ));
    }

    AnyView::new(
        Node::new()
            .test_id(OptTextProp::Derived(Box::new(move || test_id.get())))
            .data_slot("avatar-group")
            .aria(AriaProps::new().role(AriaRole::Image).label(move || {
                if let Some(custom) = label.get() {
                    return custom;
                }
                let extra = extra_count.get();
                if extra > 0 && !all_names.is_empty() {
                    Cow::Owned(format!("{all_names} and {extra} more"))
                } else if all_names.is_empty() {
                    Cow::Owned(format!("{extra} people"))
                } else {
                    Cow::Owned(all_names.clone())
                }
            }))
            .style(move || {
                let mut st = TypedStyle::row().align(FlexAlign::Center);
                if let Some(dir) = cfg.direction.get() {
                    st = st.direction(dir);
                }
                st.merge_opt(nv_style.get().as_ref())
            })
            .child(
                Node::new()
                    .aria(AriaProps::new().hidden(true))
                    .style(move || {
                        let mut st = TypedStyle::row().align(FlexAlign::Center);
                        if let Some(dir) = cfg.direction.get() {
                            st = st.direction(dir);
                        }
                        st
                    })
                    .child(AnyView::new(circles)),
            ),
    )
}

/// People side by side, overlapping with transparent crescent cutouts, plus an optional overflow
/// counter circle (`+N`).
///
/// Assistive technology hears one group with every name, not a row of pictures. Without people the
/// group is not there at all.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn AvatarGroup(
    /// Display names when rendering initials-only avatars.
    #[prop(default)]
    names: Prop<Vec<Cow<'static, str>>>,
    /// Structured avatar items with optional portrait views and pastel backdrops. Takes precedence
    /// over `names` when provided.
    #[prop(default)]
    items: OptProp<Vec<AvatarItem>>,
    /// How many circles there are at most, the overflow counter circle included.
    #[prop(default = 4)]
    max: Prop<usize>,
    /// Additional unlisted people beyond `items`/`names` folded into the trailing `+N` counter.
    #[prop(default = 0)]
    extra_count: Prop<usize>,
    /// Diameter of each circle in logical pixels.
    #[prop(default = 32.0)]
    size: Prop<f32>,
    /// Fraction of `size` that each subsequent circle overlaps the previous circle (`0.0..=0.75`).
    #[prop(default = 0.26)]
    overlap_ratio: Prop<f32>,
    /// Width of the true transparent crescent gap punched between adjacent circles in logical px.
    #[prop(default = 2.5)]
    cutout_gap: Prop<f32>,
    /// Subtle translucent inset perimeter ring on pictured avatars (defaults to `false` so pastel
    /// portrait edges stay crisp inside crescent-cutout stacks over saturated cards).
    #[prop(default = false)]
    inset_ring: Prop<bool>,
    /// Optional fill color for the trailing `+N` overflow circle (defaults to `theme.surface.sunken`).
    #[prop(default)]
    overflow_bg: OptProp<ColorRgba>,
    /// Optional foreground text color for the trailing `+N` counter (defaults to `theme.text.primary`).
    #[prop(default)]
    overflow_color: OptProp<ColorRgba>,
    /// Optional explicit layout direction override; defaults to ambient locale direction.
    #[prop(default)]
    direction: OptProp<LayoutDirection>,
    /// Said instead of the names.
    #[prop(default)]
    accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
) -> impl View {
    let (names, max, extra_count) = (names.into_copy(), max.into_copy(), extra_count.into_copy());
    let cfg = GroupRenderCfg {
        size: size.into_copy(),
        overlap_ratio: overlap_ratio.into_copy(),
        cutout_gap: cutout_gap.into_copy(),
        inset_ring: inset_ring.into_copy(),
        overflow_bg: overflow_bg.into_copy(),
        overflow_color: overflow_color.into_copy(),
        direction: direction.into_copy(),
    };
    let (label, test_id, nv_style) = (
        accessibility_label.into_copy(),
        test_id.into_copy(),
        nv_style.into_copy(),
    );

    match items {
        OptProp::Static(Some(static_items)) => {
            let items_rc = Rc::new(static_items);
            let item_len = items_rc.len();
            AnyView::new(KeyedRemount::new(
                move || group_layout(item_len, max.get(), extra_count.get() > 0),
                move |&(shown, has_overflow)| {
                    render_group_nodes(
                        &items_rc,
                        shown,
                        has_overflow,
                        extra_count,
                        cfg,
                        label,
                        test_id,
                        nv_style,
                    )
                },
            ))
        }
        OptProp::Derived(build_items) => {
            let has_extra = Memo::new(move || extra_count.get() > 0);
            let stashed: Rc<RefCell<Option<Vec<AvatarItem>>>> = Rc::new(RefCell::new(None));
            let stashed_key = Rc::clone(&stashed);
            let generation = Cell::new(0_u64);
            AnyView::new(KeyedRemount::new(
                move || {
                    let list = build_items()
                        .unwrap_or_else(|| names.get().into_iter().map(AvatarItem::from).collect());
                    let (shown, has_overflow) =
                        group_layout(list.len(), max.get(), has_extra.get());
                    *stashed_key.borrow_mut() = Some(list);
                    let next = generation.get().wrapping_add(1);
                    generation.set(next);
                    (next, shown, has_overflow)
                },
                move |&(_, shown, has_overflow)| {
                    let list = stashed.borrow_mut().take().unwrap_or_default();
                    render_group_nodes(
                        &list,
                        shown,
                        has_overflow,
                        extra_count,
                        cfg,
                        label,
                        test_id,
                        nv_style,
                    )
                },
            ))
        }
        OptProp::Static(None) => AnyView::new(KeyedRemount::new(
            move || {
                let list = names.get();
                let (shown, has_overflow) =
                    group_layout(list.len(), max.get(), extra_count.get() > 0);
                (list, shown, has_overflow)
            },
            move |(names_val, shown, has_overflow): &(Vec<Cow<'static, str>>, usize, bool)| {
                let list: Vec<AvatarItem> =
                    names_val.iter().cloned().map(AvatarItem::from).collect();
                render_group_nodes(
                    &list,
                    *shown,
                    *has_overflow,
                    extra_count,
                    cfg,
                    label,
                    test_id,
                    nv_style,
                )
            },
        )),
        signal_prop => {
            let items_copy = signal_prop.into_copy();
            AnyView::new(KeyedRemount::new(
                move || {
                    let list = items_copy
                        .get()
                        .unwrap_or_else(|| names.get().into_iter().map(AvatarItem::from).collect());
                    let (shown, has_overflow) =
                        group_layout(list.len(), max.get(), extra_count.get() > 0);
                    (list, shown, has_overflow)
                },
                move |(list, shown, has_overflow): &(Vec<AvatarItem>, usize, bool)| {
                    render_group_nodes(
                        list,
                        *shown,
                        *has_overflow,
                        extra_count,
                        cfg,
                        label,
                        test_id,
                        nv_style,
                    )
                },
            ))
        }
    }
}

/// How many of `count` people have a circle of their own, and the number for the last one. A last
/// circle saying "+1" would take the room of the person it stands for.
pub(super) fn room(count: usize, max: usize) -> (usize, usize) {
    let max = max.max(1);
    if count <= max {
        (count, 0)
    } else {
        (max - 1, count - (max - 1))
    }
}
