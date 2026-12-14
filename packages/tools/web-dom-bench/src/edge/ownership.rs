//! Disjoint attribute ownership between the core sync and plugins: a name a plugin wrote
//! (`nv.web_element` attributes here, any case) is the plugin's until it releases it, then the
//! core writes its own value again. Every step is also checked against the SSR rendering.

use std::sync::Arc;

use nativeview_backend_web::{WebBackend, ssr::CUSTOM_CLASS_HASH_ATTR};
use nativeview_store::NodeId;
use nativeview_tables::tables::{Accessibility, DebugId, Interaction, TextContent};
use nativeview_web_element::{WebElement, WebElementAttrs};
use nativeview_web_element_web::WebElementWebSystem;

use super::{mount_nodes, Live};
use crate::fixture::{append_host, check, new_store, transact, Probe};

fn attrs(pairs: &[(&str, &str)]) -> WebElementAttrs {
    WebElementAttrs(Arc::from(
        pairs.iter().map(|&(k, v)| (k.to_owned(), v.to_owned())).collect::<Vec<_>>(),
    ))
}

fn expect(live: &Live, n: NodeId, name: &str, want: Option<&str>) -> Probe {
    let got = live.attr(n, name)?;
    check(got.as_deref() == want, || format!("{name}={got:?}, want {want:?}"))
}

pub(super) fn plugin_attribute_ownership() -> Probe {
    let mut live = Live::mount()?;
    let n = mount_nodes(&mut live, 1, |tx, id, _| {
        tx.edit::<WebElement>(id).tag("x-card").attrs(Some(&attrs(&[
            ("data-slot", "plugin-slot"),
            ("TabIndex", "5"),
            ("aria-label", "plugin label"),
        ])));
        tx.edit::<DebugId>(id).slot("core-slot");
        tx.edit::<Accessibility>(id).label("core label");
        tx.edit::<Interaction>(id).focusable(true);
        tx.edit::<TextContent>(id).text("card");
    })?[0];
    expect(&live, n, "data-slot", Some("plugin-slot"))?;
    expect(&live, n, "tabindex", Some("5"))?;
    expect(&live, n, "aria-label", Some("plugin label"))?;

    // Core changes to plugin-owned names never reach the DOM.
    live.commit(|tx| {
        tx.edit::<DebugId>(n).slot("core-slot-2");
        tx.edit::<Accessibility>(n).label("core label 2");
        tx.edit::<Interaction>(n).tab_index(Some(2));
    })?;
    expect(&live, n, "data-slot", Some("plugin-slot"))?;
    expect(&live, n, "tabindex", Some("5"))?;
    expect(&live, n, "aria-label", Some("plugin label"))?;

    // Released names go back to the core in the same commit.
    live.commit(|tx| {
        tx.edit::<WebElement>(n).attrs(Some(&attrs(&[("TabIndex", "5")])));
    })?;
    expect(&live, n, "data-slot", Some("core-slot-2"))?;
    expect(&live, n, "aria-label", Some("core label 2"))?;
    expect(&live, n, "tabindex", Some("5"))?;

    // A retag (new custom tag) carries the plugin's attributes and the core's.
    live.commit(|tx| {
        tx.edit::<WebElement>(n).tag("x-panel").attrs(Some(&attrs(&[("TabIndex", "7"), ("data-slot", "s2")])));
    })?;
    let el = live.el(n)?;
    check(el.tag_name().eq_ignore_ascii_case("x-panel"), || format!("tag {}", el.tag_name()))?;
    expect(&live, n, "data-slot", Some("s2"))?;
    expect(&live, n, "tabindex", Some("7"))?;
    expect(&live, n, "aria-label", Some("core label 2"))?;

    // Dropping the plugin row hands every name back.
    live.commit(|tx| {
        tx.detach::<WebElement>(n);
    })?;
    expect(&live, n, "data-slot", Some("core-slot-2"))?;
    expect(&live, n, "tabindex", Some("2"))
}

/// A custom element's own code adds class tokens (`hydrated`, state classes): the core swaps only
/// its own tokens on a class change instead of replacing the attribute.
pub(super) fn custom_element_class_tokens() -> Probe {
    use nativeview_store::Rgba;
    use nativeview_tables::tables::Visual;
    let mut live = Live::mount()?;
    let n = mount_nodes(&mut live, 1, |tx, id, _| {
        tx.edit::<WebElement>(id).tag("x-chip").classes("chip  pending chip").attrs(Some(&attrs(&[
            ("ClAsS", "override"), ("STYLE", "display:none"), ("onclick", "alert(1)"),
        ])));
        tx.edit::<Visual>(id).background(Rgba::rgb(1, 1, 1));
    })?[0];
    let el = live.el(n)?;
    let classes = el.class_list();
    check(classes.contains("chip") && classes.contains("pending") && !classes.contains("override"), || {
        format!("initial classes {:?}", el.get_attribute("class"))
    })?;
    expect(&live, n, "style", None)?;
    expect(&live, n, "onclick", None)?;
    let _ = classes.add_1("hydrated");
    let tokens = |el: &web_sys::Element| el.get_attribute("class").unwrap_or_default();
    let before = tokens(&el);
    live.commit_unchecked(|tx| {
        tx.edit::<Visual>(n).background(Rgba::rgb(2, 2, 2));
    })?;
    let after = tokens(&el);
    check(after.split_ascii_whitespace().any(|t| t == "hydrated"), || format!("foreign token wiped: {before:?} -> {after:?}"))?;
    check(after != before, || format!("core class tokens did not change: {after:?}"))?;
    live.commit_unchecked(|tx| {
        tx.edit::<WebElement>(n).classes("chip\tready sm:w-1/2");
    })?;
    check(!classes.contains("pending") && ["chip", "ready", "sm:w-1/2", "hydrated", "nv"].iter().all(|s| classes.contains(s)), || {
        format!("class-only update {:?}", tokens(&el))
    })?;
    live.commit_unchecked(|tx| {
        tx.edit::<WebElement>(n).classes("");
    })?;
    let mut retained = after.split_ascii_whitespace().filter(|t| !matches!(*t, "chip" | "pending"));
    check(retained.all(|t| classes.contains(t)) && ["chip", "ready", "sm:w-1/2"].iter().all(|t| !classes.contains(t)), || {
        format!("clearing app classes {:?}", tokens(&el))
    })?;
    // Without the foreign token the element matches the SSR rendering exactly.
    let _ = classes.remove_1("hydrated");
    live.commit(|tx| {
        tx.edit::<Visual>(n).background(Rgba::rgb(3, 3, 3));
    })?;
    live.commit(|tx| {
        tx.edit::<WebElement>(n).tag("section").classes("card opened");
    })?;
    let section = live.el(n)?;
    live.commit(|tx| {
        tx.edit::<WebElement>(n).classes("card closed");
    })?;
    check(section.class_list().contains("closed") && !section.class_list().contains("opened"), || {
        format!("regular element update {:?}", tokens(&section))
    })?;
    live.commit(|tx| tx.detach::<WebElement>(n))
}

/// A custom element may upgrade and append tokens before the WASM bundle hydrates it.
pub(super) fn custom_element_class_hydration() -> Probe {
    use nativeview_store::Transaction;

    let node = NodeId::new(2, 0);
    let build = |classes: &'static str| {
        move |tx: &mut Transaction<'_>| {
            let _ = tx.create_at(NodeId::ROOT);
            let _ = tx.create_at(node);
            tx.edit::<WebElement>(node).tag("x-chip").classes(classes);
            tx.set_children(NodeId::ROOT, &[node]);
        }
    };
    let mut store = new_store();
    transact(&mut store, build("chip bientôt"));
    let mut server = WebBackend::new();
    server.register_table_system(WebElementWebSystem);
    let host = append_host()?;
    host.set_inner_html(&server.render_html(&store));
    let chip = host.query_selector("x-chip").ok().flatten().ok_or("missing SSR chip")?;
    let classes = chip.class_list();
    let _ = classes.add_1("hydrated");
    let mut live = Live { web: WebBackend::hydrate_into(host.clone()), host, store: new_store() };
    live.web.register_table_system(WebElementWebSystem);
    live.commit_unchecked(build("chip ready"))?;
    check(live.el(node)? == chip, || "hydration replaced the custom element".into())?;
    check(classes.contains("hydrated") && classes.contains("ready") && !classes.contains("bientôt"), || {
        format!("hydrated classes {:?}", chip.get_attribute("class"))
    })?;
    expect(&live, node, CUSTOM_CLASS_HASH_ATTR, None)?;
    live.commit_unchecked(|tx| { tx.edit::<WebElement>(node).classes(""); })?;
    check(classes.contains("nv") && classes.contains("hydrated") && !classes.contains("chip") && !classes.contains("ready"), || {
        format!("classes after hydration and clear {:?}", chip.get_attribute("class"))
    })
}

/// Chrome's attributeChangedCallback fires even for setAttribute(name, oldValue). Counting
/// reactions catches writes that a final-value comparison against SSR cannot see.
pub(super) fn observed_attributes() -> Probe {
    let mut live = Live::mount()?;
    let node = mount_nodes(&mut live, 1, |tx, id, _| {
        tx.edit::<WebElement>(id).tag("x-observed").classes("before")
            .attrs(Some(&attrs(&[("tone", "info")])));
    })?[0];
    let reactions = |el: &web_sys::Element, want: f64| {
        let count = js_sys::Reflect::get(el, &"toneChanges".into()).ok().and_then(|v| v.as_f64());
        check(count == Some(want), || format!("tone changes {count:?}, expected {want}"))
    };
    let el = live.el(node)?;
    reactions(&el, 1.0)?;
    live.commit(|tx| { tx.edit::<WebElement>(node).classes("after"); })?;
    reactions(&el, 1.0)?;
    live.commit(|tx| {
        tx.edit::<WebElement>(node).classes("open")
            .attrs(Some(&attrs(&[("count", "1"), ("tone", "info")])));
    })?;
    reactions(&el, 1.0)?;
    live.commit(|tx| { tx.edit::<WebElement>(node).attrs(Some(&attrs(&[("tone", "warning")]))); })?;
    reactions(&el, 2.0)?;
    live.commit_unchecked(|tx| { tx.edit::<WebElement>(node).tag("x-observed-alt").classes("new"); })?;
    let fresh = live.el(node)?;
    reactions(&fresh, 1.0)?;
    check(fresh.class_list().contains("hydrated"), || format!("retag lost connected class: {}", fresh.outer_html()))?;
    let _ = fresh.class_list().remove_1("hydrated");
    live.commit(|tx| { tx.edit::<WebElement>(node).attrs(None); })?;
    reactions(&fresh, 2.0)
}

fn ssr_root() -> Probe<web_sys::Element> {
    let mut store = new_store();
    transact(&mut store, |tx| {
        let _ = tx.create_at(NodeId::ROOT);
        tx.edit::<WebElement>(NodeId::ROOT).tag("x-app").classes("before");
    });
    let mut server = WebBackend::new();
    server.register_table_system(WebElementWebSystem);
    let host = append_host()?;
    host.set_inner_html(&server.render_html(&store));
    Ok(host)
}

pub(super) fn custom_root() -> Probe {
    for mount_on_root in [false, true] {
        let host = ssr_root()?;
        let root = host.first_element_child().ok_or("missing SSR root")?;
        let classes = root.class_list();
        if mount_on_root {
            root.set_id("existing-mount");
            let _ = root.set_attribute("class", &format!("{}\thydrated", root.class_name()));
        } else {
            let _ = classes.add_1("hydrated");
        }
        let mount = if mount_on_root { &root } else { &host };
        let mut live = Live { web: WebBackend::hydrate_into(mount.clone()), host, store: new_store() };
        live.web.register_table_system(WebElementWebSystem);
        for (prev, next) in [("before", "first"), ("first", "second")] {
            live.commit_unchecked(|tx| { tx.edit::<WebElement>(NodeId::ROOT).tag("x-app").classes(next); })?;
            check(live.el(NodeId::ROOT)? == root && !root.has_attribute(CUSTOM_CLASS_HASH_ATTR)
                && classes.contains("hydrated") && classes.contains(next) && !classes.contains(prev), || {
                format!("custom root on {next}: {}", root.outer_html())
            })?;
        }
        if mount_on_root {
            check(root.id() == "existing-mount" && root.is_connected(), || "lost mount container".into())?;
            // The caller owns the hydrated mount element. Changing the requested tag cannot
            // replace it, so app class updates must still preserve the element's own tokens.
            for (tag, old, new) in [("main", "second", "third"), ("x-app", "third", "fourth")] {
                live.commit_unchecked(|tx| { tx.edit::<WebElement>(NodeId::ROOT).tag(tag).classes(new); })?;
                check(live.el(NodeId::ROOT)? == root && classes.contains("hydrated")
                    && classes.contains(new) && !classes.contains(old), || {
                    format!("retained mount on {tag}: {}", root.outer_html())
                })?;
            }
        } else {
            live.commit(|tx| { tx.edit::<WebElement>(NodeId::ROOT).tag("main"); })?;
            check(!root.is_connected(), || "nested custom root did not retag".into())?;
        }
    }
    Ok(())
}

pub(super) fn demoted_root() -> Probe {
    let host = ssr_root()?;
    let root = host.first_element_child().ok_or("missing SSR root")?;
    let _ = root.class_list().add_1("hydrated");
    let _ = root.set_attribute("data-nv-html-hash", "1234");
    let mut live = Live { web: WebBackend::hydrate_into(root.clone()), host, store: new_store() };
    live.web.register_table_system(WebElementWebSystem);
    live.commit_unchecked(|tx| {
        let _ = tx.create_at(NodeId::ROOT);
        tx.edit::<WebElement>(NodeId::ROOT).tag("section");
    })?;
    let stale = [CUSTOM_CLASS_HASH_ATTR, "data-nv-id", "data-nv-ssr-hash", "data-nv-html-hash", "style"];
    check(stale.iter().all(|attr| !root.has_attribute(attr)) && root.is_connected() && root.class_name() == "hydrated"
        && root.first_element_child().is_some_and(|e| e.local_name() == "section"),
        || format!("stale root {}", root.outer_html()))
}

/// Exercise the small/large transition, overlap, reordering and more than one
/// variadic DOM batch. Unicode space inside a class is part of the token.
pub(super) fn long_class_list() -> Probe {
    let mut live = Live::mount()?;
    let node = mount_nodes(&mut live, 1, |tx, id, _| {
        tx.edit::<WebElement>(id).tag("x-list").classes("short");
    })?[0];
    let el = live.el(node)?;
    let classes = el.class_list();
    let _ = classes.add_1("hydrated");
    for start in [0, 1300, 1100] {
        let mut tokens = (start..start + 2048).map(|i| format!("item-{i}")).collect::<Vec<_>>();
        if start == 1100 { tokens.reverse(); }
        let input = format!("{}\titem-{start} Café\u{a0}au-lait", tokens.join(" "));
        live.commit_unchecked(|tx| { tx.edit::<WebElement>(node).classes(&input); })?;
        check(classes.length() == 2051 && classes.contains("nv") && classes.contains("hydrated")
            && classes.contains("Café\u{a0}au-lait") && tokens.iter().all(|t| classes.contains(t)),
            || format!("long class update at {start}: {} tokens", classes.length()))?;
    }
    live.commit_unchecked(|tx| { tx.edit::<WebElement>(node).classes(""); })?;
    check(classes.length() == 2 && classes.contains("nv") && classes.contains("hydrated"),
        || format!("clear left {} tokens", classes.length()))
}

/// Transfer one name between a third-party rule and the app while a component
/// keeps a separate token. A DOMTokenList alone hides duplicate raw tokens.
pub(super) fn shared_class_name() -> Probe {
    use nativeview_backend_web::{ResolvedNodeStyle, WebTableCaps, WebTableSystem};
    use nativeview_store::{NodeStore, NvTable, TableSlot};

    struct CardRule;
    impl WebTableSystem for CardRule {
        fn slot(&self) -> TableSlot { DebugId::slot() }
        fn capabilities(&self) -> WebTableCaps { WebTableCaps::STYLE }
        fn resolve_style(&self, _: &NodeStore, _: NodeId, _: Option<&str>, out: &mut ResolvedNodeStyle) {
            out.push_class_rule("card".into(), "--card:1;".into());
        }
    }

    let mut live = Live::mount()?;
    live.web.register_table_system(CardRule);
    let node = mount_nodes(&mut live, 1, |tx, id, _| {
        tx.edit::<DebugId>(id).test_id("rule");
        tx.edit::<WebElement>(id).tag("x-card").classes("card");
    })?[0];
    let el = live.el(node)?;
    check(el.class_name() == "nv card", || format!("duplicate class {}", el.outer_html()))?;
    let fragment = live.web.renderer().render_ssr(&live.store, node);
    check(fragment.contains(r#"class="card""#), || format!("lost app class in {fragment}"))?;
    let classes = el.class_list();
    let _ = classes.add_1("hydrated");
    live.commit_unchecked(|tx| { tx.edit::<WebElement>(node).classes(""); })?;
    check(classes.contains("card"), || "app clear removed an active rule token".into())?;
    live.commit_unchecked(|tx| {
        tx.detach::<DebugId>(node);
        tx.edit::<WebElement>(node).classes("card");
    })?;
    check(classes.contains("card"), || "rule detach removed an app token".into())?;
    live.commit_unchecked(|tx| { tx.edit::<WebElement>(node).classes(""); })?;
    check(!classes.contains("card") && classes.contains("hydrated"),
        || format!("final owner release {}", el.outer_html()))
}
