//! Interaction attributes, compositor fast lane followed by a full sync, and plugin-driven retags:
//! every step is checked against the SSR rendering by `Live::commit`.

use nativeview_store::{NodeId, Rgba};
use nativeview_tables::tables::{Accessibility, DebugId, Interaction, PointerCaptureMode, TextContent, Visual};
use nativeview_web_html::WebHtml;

use super::{mount_nodes, Live};
use crate::fixture::{check, Probe};

/// `disabled`, `aria-disabled`, `tabindex`, `data-nv-capture`, `data-nv-keep-focus` and
/// `autofocus` through every on/off transition, including removing the `Interaction` row.
pub(super) fn interaction_attributes() -> Probe {
    let mut live = Live::mount()?;
    let n = mount_nodes(&mut live, 1, |tx, id, _| {
        tx.edit::<TextContent>(id).text("control");
        tx.edit::<Interaction>(id).focusable(true);
    })?[0];
    let steps: [fn(&mut nativeview_store::Transaction<'_>, NodeId); 8] = [
        |tx, n| {
            tx.edit::<Interaction>(n).tab_index(Some(3));
        },
        |tx, n| {
            tx.edit::<Interaction>(n).disabled(true);
        },
        |tx, n| {
            tx.edit::<Interaction>(n).disabled(false).capture_mode(PointerCaptureMode::OnPrimaryDown);
        },
        |tx, n| {
            tx.edit::<Interaction>(n).keep_focus_on_press(true).autofocus(true);
        },
        |tx, n| {
            tx.edit::<Interaction>(n).tab_index(Some(-1)).autofocus(false);
        },
        |tx, n| {
            tx.edit::<Interaction>(n).focusable(false).tab_index(None).keep_focus_on_press(false);
        },
        |tx, n| {
            tx.detach::<Interaction>(n);
        },
        |tx, n| {
            tx.edit::<Interaction>(n).disabled(true).focusable(true);
        },
    ];
    for step in steps {
        live.commit(|tx| step(tx, n))?;
    }
    Ok(())
}

/// A compositor-only change (`opacity`, `z_index`) writes the `style` property through CSSOM;
/// the next full sync of the node must still leave exactly the store's inline style.
pub(super) fn composite_then_full_sync() -> Probe {
    let mut live = Live::mount()?;
    let n = mount_nodes(&mut live, 1, |tx, id, _| {
        tx.edit::<Visual>(id).background(Rgba::rgb(9, 9, 9)).opacity(0.5);
        tx.edit::<TextContent>(id).text("fading");
    })?[0];
    for opacity in [0.25, 0.5, 1.0, 0.75] {
        live.commit(|tx| {
            tx.edit::<Visual>(n).opacity(opacity);
        })?;
    }
    live.commit(|tx| {
        tx.edit::<Visual>(n).z_index(Some(3));
    })?;
    // Back to the value of the last full sync, then a full sync: the shadow must not skip it.
    live.commit(|tx| {
        tx.edit::<Visual>(n).opacity(0.5).z_index(None);
    })?;
    live.commit(|tx| {
        tx.edit::<Accessibility>(n).label("full sync");
    })?;
    live.commit(|tx| {
        tx.edit::<Visual>(n).opacity(0.5);
        tx.edit::<DebugId>(n).test_id("both");
    })
}

/// A plugin changing the element's tag (`nv.web_html` `tag`) swaps in a fresh element that must
/// carry the core attributes, classes, ARIA and text, and the plugin's inner HTML.
pub(super) fn plugin_tag_retag() -> Probe {
    let mut live = Live::mount()?;
    let n = mount_nodes(&mut live, 1, |tx, id, _| {
        tx.edit::<WebHtml>(id).tag("section").html("<b>inner</b>");
        tx.edit::<Accessibility>(id).label("region");
        tx.edit::<DebugId>(id).test_id("retag-me").id("anchor-id");
        tx.edit::<Visual>(id).background(Rgba::rgb(1, 1, 1));
    })?[0];
    for tag in ["article", "section", "aside"] {
        live.commit(|tx| {
            tx.edit::<WebHtml>(n).tag(tag);
        })?;
        let el = live.el(n)?;
        check(el.tag_name().eq_ignore_ascii_case(tag), || format!("tag {} != {tag}", el.tag_name()))?;
    }
    live.commit(|tx| {
        tx.edit::<Accessibility>(n).label("region 2");
    })
}

/// An auto-sized canvas at devicePixelRatio 2 pins its CSS size (`canvas` `lock.rs`); a later
/// full sync that rewrites the element's `style` must keep the pin, or the canvas shows at 2x.
pub(super) fn canvas_css_lock_survives_style_writes() -> Probe {
    let mut live = Live::mount()?;
    // Absolutely positioned: both CSS axes shrink to the canvas' intrinsic (backing) size.
    let n = mount_nodes(&mut live, 1, |tx, id, _| {
        tx.edit::<nativeview_canvas::Canvas>(id);
        tx.edit::<nativeview_tables::tables::Layout>(id).position(nativeview_tables::tables::Position::Absolute);
    })?[0];
    let width = |live: &Live| -> Probe<i32> { Ok(live.el(n)?.client_width()) };
    let pinned = width(&live)?;
    let style = live.attr(n, "style")?.unwrap_or_default();
    check(style.contains("width"), || format!("auto canvas was not pinned at dpr 2: style {style:?}"))?;
    // `opacity` (+ a non-compositor change: a full sync) rewrites the inline style attribute.
    for (opacity, bg) in [(0.5, Rgba::rgb(1, 2, 3)), (1.0, Rgba::rgb(3, 2, 1))] {
        live.commit_unchecked(|tx| {
            tx.edit::<Visual>(n).opacity(opacity).background(bg);
        })?;
        let w = width(&live)?;
        check(w == pinned, || format!("canvas CSS width {w} after a style write, want {pinned}"))?;
    }
    Ok(())
}
