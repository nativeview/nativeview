//! Feature-gated `HtmlDataAttrs` helpers for [`super`] (`web-html`).

use nativeview_view::ModifierList;

use super::context::PinInputContext;
#[cfg(feature = "web-html")]
use super::state::PinInputStatus;

#[cfg(feature = "web-html")]
#[inline]
const fn bool_str(v: bool) -> &'static str {
    if v { "true" } else { "false" }
}

#[cfg(feature = "web-html")]
fn bind_data_attrs<S: Copy + PartialEq + 'static>(
    state: nativeview_view::Prop<S>,
    build: fn(S) -> Vec<(String, String)>,
) -> ModifierList {
    use nativeview_view::table_effect;
    use nativeview_web_html::{DataAttrList, HtmlDataAttrs};
    let mut prev: Option<S> = None;
    ModifierList::new().with(table_effect(state, move |tx, node, next: &S| {
        if prev == Some(*next) {
            return;
        }
        prev = Some(*next);
        let list = DataAttrList::from_pairs(build(*next));
        tx.edit::<HtmlDataAttrs>(node).entries(Some(&list));
    }))
}

#[cfg(feature = "web-html")]
pub(super) fn root_data_attrs(ctx: PinInputContext) -> ModifierList {
    use nativeview_view::Prop;
    let state = Prop::Derived(Box::new(move || {
        (
            ctx.status(),
            ctx.is_invalid(),
            ctx.disabled(),
            ctx.read_only(),
            ctx.is_complete(),
        )
    }));
    bind_data_attrs(state, |(status, invalid, disabled, readonly, complete)| {
        vec![
            ("status".to_owned(), status.as_str().to_owned()),
            ("invalid".to_owned(), bool_str(invalid).to_owned()),
            ("disabled".to_owned(), bool_str(disabled).to_owned()),
            ("readonly".to_owned(), bool_str(readonly).to_owned()),
            ("complete".to_owned(), bool_str(complete).to_owned()),
        ]
    })
}

#[cfg(not(feature = "web-html"))]
#[inline]
pub(super) fn root_data_attrs(_ctx: PinInputContext) -> ModifierList {
    ModifierList::new()
}

#[cfg(feature = "web-html")]
pub(super) fn group_data_attrs(ctx: PinInputContext, start: usize, end: usize) -> ModifierList {
    use nativeview_view::Prop;
    let state = Prop::Derived(Box::new(move || {
        (
            ctx.is_group_active(start, end),
            ctx.is_group_filled(start, end),
            ctx.status(),
            ctx.is_invalid(),
            ctx.disabled(),
            ctx.read_only(),
        )
    }));
    bind_data_attrs(
        state,
        |(active, filled, status, invalid, disabled, readonly)| {
            vec![
                ("active".to_owned(), bool_str(active).to_owned()),
                ("filled".to_owned(), bool_str(filled).to_owned()),
                ("status".to_owned(), status.as_str().to_owned()),
                ("invalid".to_owned(), bool_str(invalid).to_owned()),
                ("disabled".to_owned(), bool_str(disabled).to_owned()),
                ("readonly".to_owned(), bool_str(readonly).to_owned()),
            ]
        },
    )
}

#[cfg(not(feature = "web-html"))]
#[inline]
pub(super) fn group_data_attrs(_ctx: PinInputContext, _start: usize, _end: usize) -> ModifierList {
    ModifierList::new()
}

#[cfg(feature = "web-html")]
pub(super) fn slot_data_attrs(ctx: PinInputContext, index: usize) -> ModifierList {
    use nativeview_view::Prop;
    type SlotAttrs = (bool, bool, bool, PinInputStatus, bool, bool, bool);
    let state: Prop<SlotAttrs> = Prop::Derived(Box::new(move || {
        let is_focused = ctx.focused();
        let active = is_focused && ctx.active_index() == index;
        let filled = ctx.slot(index).is_some();
        (
            active,
            filled,
            ctx.is_invalid(),
            ctx.status(),
            ctx.disabled(),
            ctx.read_only(),
            ctx.is_complete(),
        )
    }));
    bind_data_attrs(
        state,
        |(active, filled, invalid, status, disabled, readonly, complete)| {
            vec![
                ("active".to_owned(), bool_str(active).to_owned()),
                ("filled".to_owned(), bool_str(filled).to_owned()),
                ("invalid".to_owned(), bool_str(invalid).to_owned()),
                ("status".to_owned(), status.as_str().to_owned()),
                ("disabled".to_owned(), bool_str(disabled).to_owned()),
                ("readonly".to_owned(), bool_str(readonly).to_owned()),
                ("complete".to_owned(), bool_str(complete).to_owned()),
            ]
        },
    )
}

#[cfg(not(feature = "web-html"))]
#[inline]
pub(super) fn slot_data_attrs(_ctx: PinInputContext, _index: usize) -> ModifierList {
    ModifierList::new()
}
