//! Style-slot setters and scroll-anchor fast-lane methods split from [`super::fast_lanes`].

use crate::origins;
use nativeview_abi::ColorRgba;
use nativeview_store::{NodeId, Rgba, Transaction};
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{MaintainVisibleContentPosition, Responsive, Scroll};

use crate::prop::{IntoOptProp, IntoProp, OptProp, Prop};

use super::{ElementCore, ElementStyle, Node, mount_static_style_only, mount_style_only};

#[inline]
pub(super) fn color_to_rgba(c: ColorRgba) -> Rgba {
    Rgba::new(c.r, c.g, c.b, c.a)
}

pub(super) fn write_show_on(tx: &mut Transaction<'_>, node: NodeId, q: Option<MediaQuery>) {
    match q {
        Some(mq) => {
            let (w, env) = Responsive::pack_media_query(mq);
            tx.edit::<Responsive>(node)
                .show_on_widths(w)
                .show_on_env(env);
        }
        None => {
            if tx.store().has::<Responsive>(node) {
                tx.edit::<Responsive>(node).show_on_widths(0).show_on_env(0);
            }
        }
    }
}

#[origins(callers)]
impl ElementCore {
    #[cfg_attr(target_arch = "wasm32", inline(never))]
    pub(crate) fn set_style_static(&mut self, style: TypedStyle) {
        self.style = ElementStyle::Static(style);
        if self.class.is_none() {
            self.style_hook = Some(mount_static_style_only);
        }
    }

    #[cfg_attr(target_arch = "wasm32", inline(never))]
    pub(crate) fn set_style_prop(&mut self, prop: Prop<TypedStyle>) {
        self.style = ElementStyle::Required(prop);
        if self.class.is_none() {
            self.style_hook = Some(mount_style_only);
        }
    }

    #[cfg_attr(target_arch = "wasm32", inline(never))]
    pub(crate) fn set_style_none(&mut self) {
        self.style = ElementStyle::None;
        if self.class.is_none() {
            self.style_hook = None;
        }
    }

    #[cfg_attr(target_arch = "wasm32", inline(never))]
    pub(crate) fn set_style_opt_prop(&mut self, prop: OptProp<TypedStyle>) {
        self.style = ElementStyle::Optional(prop);
        if self.class.is_none() {
            self.style_hook = Some(mount_style_only);
        }
    }

    #[inline(always)]
    pub(crate) fn set_style<M>(&mut self, prop: impl IntoProp<TypedStyle, M>) {
        match prop.into_static_or_prop() {
            Ok(style) => self.set_style_static(style),
            Err(prop) => self.set_style_prop(prop),
        }
    }
}

#[origins(callers)]
impl Node {
    /// Configures synchronous pre-paint `maintainVisibleContentPosition` scroll-anchor preservation.
    #[inline]
    pub fn maintain_visible_content_position<M>(
        mut self,
        value: impl IntoOptProp<MaintainVisibleContentPosition, M>,
    ) -> Self {
        self.core.push_fast(value.into_opt_fast_op(|tx, n, v| {
            tx.edit::<Scroll>(n)
                .set_maintain_visible_content_position(v);
        }));
        self
    }
}
