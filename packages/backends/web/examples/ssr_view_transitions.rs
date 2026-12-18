//! Multi-page SSR Cross-Document View Transitions showcase (`WebBackend::render_ssr_document`
//! + `SharedTransition`).
//!
//! Run with:
//!   cargo run -p nativeview-backend-web --features ssr --example ssr_view_transitions -- 127.0.0.1:4173
//!
//! Routes served:
//!   /                — Gallery grid with 3 `SharedTransition` hero thumbnails (`alpine`, `coastal`, `desert`)
//!   /detail/alpine   — Detail page with matching `view-transition-name: nv-vt-alpine`
//!   /detail/coastal  — Detail page with matching `view-transition-name: nv-vt-coastal`
//!   /detail/desert   — Detail page with matching `view-transition-name: nv-vt-desert`
//!   /duplicates      — Duplicate-tag test page (verifies `nv-vt-cover` + `nv-vt-cover--dup2` + skipped hidden node)

use std::io::{Read, Write};
use std::net::TcpListener;

use nativeview_abi::{ColorRgba, FlexAlign, FlexDirection, FlexJustify};
use nativeview_backend_web::ssr::SsrDocumentOptions;
use nativeview_backend_web::table::WebTableSystem;
use nativeview_backend_web::WebBackend;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, NvTable, Rgba, Str, TableSlot, TxCore};
use nativeview_tables::tables::{
    Display, HeroTransitionMode, Layout, SharedTransition, SharedTransitionRole, TextContent,
    Typography, Visual,
};
use nativeview_tables::FlexWrap;

#[derive(NvTable)]
#[nv_table(name = "nv.demo.href", storage = "sparse", flags = "publish")]
struct DemoHref {
    #[effect(paint)]
    pub href: Str,
}

struct DemoHrefWebSystem;

impl WebTableSystem for DemoHrefWebSystem {
    fn slot(&self) -> TableSlot {
        DemoHref::slot()
    }

    fn tag_name<'a>(&self, _store: &'a NodeStore, _node: NodeId) -> Option<&'a str> {
        Some("a")
    }

    fn write_ssr_attrs(&self, store: &NodeStore, node: NodeId, _id_scope: Option<&str>, out: &mut String) {
        if let Some(row) = store.try_row::<DemoHref>(node) {
            let href = row.href();
            if !href.is_empty() {
                out.push_str(" href=\"");
                out.push_str(href);
                out.push_str("\" style=\"text-decoration:none;color:inherit\"");
            }
        }
    }
}

struct Item {
    slug: &'static str,
    title: &'static str,
    subtitle: &'static str,
    body: &'static str,
    color: ColorRgba,
}

const ITEMS: [Item; 3] = [
    Item {
        slug: "alpine",
        title: "Alpine Dawn",
        subtitle: "2,480 m · Dolomites",
        body: "Cross-document CSS View Transitions morph the matching Hero box between SSR HTML documents without a client bundle.",
        color: ColorRgba::rgb(44, 107, 179),
    },
    Item {
        slug: "coastal",
        title: "Coastal Fog",
        subtitle: "Pacific Headlands",
        body: "pageswap and pagereveal classify forward, back, traverse, replace, and reload navigations via NavigationActivation with sessionStorage fallback.",
        color: ColorRgba::rgb(28, 128, 114),
    },
    Item {
        slug: "desert",
        title: "Desert Dusk",
        subtitle: "Red Rock Basin",
        body: "Under prefers-reduced-motion: reduce, cross-document animations are disabled cleanly in both CSS and the pageswap/pagereveal script.",
        color: ColorRgba::rgb(189, 91, 49),
    },
];

fn make_backend() -> WebBackend {
    let mut b = WebBackend::new();
    b.register_table_system(DemoHrefWebSystem);
    b
}

fn new_store() -> NodeStore {
    NodeStore::new()
}

fn rgba(c: ColorRgba) -> Rgba {
    c.into()
}

fn add_text(tx: &mut TxCore<'_>, text: &str, size: f32, weight: u16, color: ColorRgba) -> NodeId {
    let id = tx.create();
    tx.edit::<TextContent>(id).text(text);
    tx.edit::<Typography>(id).font_size(size).font_weight(weight).color(rgba(color));
    id
}

fn render_gallery_page(backend: &WebBackend) -> String {
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        let root = NodeId::ROOT;
        tx.edit::<Layout>(root)
            .flex_direction(FlexDirection::Column)
            .padding_top(Length::points(32.0))
            .padding_right(Length::points(32.0))
            .padding_bottom(Length::points(32.0))
            .padding_left(Length::points(32.0))
            .row_gap(Length::points(24.0));
        tx.edit::<Visual>(root).background(rgba(ColorRgba::rgb(248, 250, 252)));

        let heading = add_text(&mut tx, "SSR Hero View Transitions", 28.0, 700, ColorRgba::rgb(15, 23, 42));
        let sub = add_text(
            &mut tx,
            "Click any card to navigate to its SSR detail page with cross-document view-transition-name.",
            15.0,
            400,
            ColorRgba::rgb(71, 85, 105),
        );

        let grid = tx.create();
        tx.edit::<Layout>(grid)
            .flex_direction(FlexDirection::Row)
            .flex_wrap(FlexWrap::Wrap)
            .column_gap(Length::points(16.0))
            .row_gap(Length::points(16.0));

        let mut grid_children = Vec::new();
        for item in &ITEMS {
            let link = tx.create();
            tx.edit::<DemoHref>(link).href(&format!("/detail/{}", item.slug));
            tx.edit::<Layout>(link)
                .width(Length::points(220.0))
                .flex_direction(FlexDirection::Column)
                .padding_top(Length::points(12.0))
                .padding_right(Length::points(12.0))
                .padding_bottom(Length::points(12.0))
                .padding_left(Length::points(12.0))
                .row_gap(Length::points(8.0));
            tx.edit::<Visual>(link)
                .background(rgba(ColorRgba::WHITE))
                .border_radius(14.0)
                .border_width(1.0)
                .border_color(rgba(ColorRgba::rgb(226, 232, 240)));

            let hero = tx.create();
            tx.edit::<Layout>(hero)
                .width(Length::percent(100.0))
                .height(Length::points(120.0))
                .flex_direction(FlexDirection::Column)
                .justify_content(FlexJustify::FlexEnd)
                .padding_top(Length::points(12.0))
                .padding_right(Length::points(12.0))
                .padding_bottom(Length::points(12.0))
                .padding_left(Length::points(12.0));
            tx.edit::<Visual>(hero).background(rgba(item.color)).border_radius(10.0);
            tx.edit::<SharedTransition>(hero)
                .tag(item.slug)
                .mode(HeroTransitionMode::Native)
                .role(SharedTransitionRole::Element);

            let title = add_text(&mut tx, item.title, 16.0, 600, ColorRgba::WHITE);
            tx.set_children(hero, &[title]);

            let subtitle = add_text(&mut tx, item.subtitle, 13.0, 400, ColorRgba::rgb(100, 116, 139));
            tx.set_children(link, &[hero, subtitle]);
            grid_children.push(link);
        }
        tx.set_children(grid, &grid_children);

        let dup_link = tx.create();
        tx.edit::<DemoHref>(dup_link).href("/duplicates");
        tx.edit::<Layout>(dup_link)
            .width(Length::points(260.0))
            .padding_top(Length::points(10.0))
            .padding_right(Length::points(14.0))
            .padding_bottom(Length::points(10.0))
            .padding_left(Length::points(14.0));
        tx.edit::<Visual>(dup_link)
            .background(rgba(ColorRgba::rgb(226, 232, 240)))
            .border_radius(8.0);
        let dup_label = add_text(&mut tx, "Open Duplicate-Tag Test Page ->", 14.0, 600, ColorRgba::rgb(15, 23, 42));
        tx.set_children(dup_link, &[dup_label]);

        tx.set_children(root, &[heading, sub, grid, dup_link]);
        tx.commit_into(&mut changes);
    }

    let opts = SsrDocumentOptions {
        title: "SSR Hero View Transitions".to_owned(),
        ..SsrDocumentOptions::default()
    };
    backend.render_ssr_document(&store, &opts)
}

fn render_detail_page(backend: &WebBackend, item: &Item) -> String {
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        let root = NodeId::ROOT;
        tx.edit::<Layout>(root)
            .flex_direction(FlexDirection::Column)
            .padding_top(Length::points(32.0))
            .padding_right(Length::points(32.0))
            .padding_bottom(Length::points(32.0))
            .padding_left(Length::points(32.0))
            .row_gap(Length::points(20.0));
        tx.edit::<Visual>(root).background(rgba(ColorRgba::rgb(248, 250, 252)));

        let back = tx.create();
        tx.edit::<DemoHref>(back).href("/");
        tx.edit::<Layout>(back)
            .width(Length::points(170.0))
            .align_items(FlexAlign::Center)
            .padding_top(Length::points(8.0))
            .padding_right(Length::points(14.0))
            .padding_bottom(Length::points(8.0))
            .padding_left(Length::points(14.0));
        tx.edit::<Visual>(back)
            .background(rgba(ColorRgba::WHITE))
            .border_radius(8.0)
            .border_width(1.0)
            .border_color(rgba(ColorRgba::rgb(203, 213, 225)));
        let back_txt = add_text(&mut tx, "<- Back to Gallery", 14.0, 600, ColorRgba::rgb(15, 23, 42));
        tx.set_children(back, &[back_txt]);

        let hero = tx.create();
        tx.edit::<Layout>(hero)
            .width(Length::points(640.0))
            .height(Length::points(240.0))
            .flex_direction(FlexDirection::Column)
            .justify_content(FlexJustify::FlexEnd)
            .padding_top(Length::points(24.0))
            .padding_right(Length::points(24.0))
            .padding_bottom(Length::points(24.0))
            .padding_left(Length::points(24.0))
            .row_gap(Length::points(6.0));
        tx.edit::<Visual>(hero).background(rgba(item.color)).border_radius(18.0);
        tx.edit::<SharedTransition>(hero)
            .tag(item.slug)
            .mode(HeroTransitionMode::Native)
            .role(SharedTransitionRole::Element);
        let h_title = add_text(&mut tx, item.title, 32.0, 700, ColorRgba::WHITE);
        let h_sub = add_text(&mut tx, item.subtitle, 16.0, 500, ColorRgba::rgba(255, 255, 255, 220));
        tx.set_children(hero, &[h_title, h_sub]);

        let body = add_text(&mut tx, item.body, 16.0, 400, ColorRgba::rgb(51, 65, 85));
        tx.set_children(root, &[back, hero, body]);
        tx.commit_into(&mut changes);
    }

    let opts = SsrDocumentOptions {
        title: format!("{} — SSR Hero View Transitions", item.title),
        ..SsrDocumentOptions::default()
    };
    backend.render_ssr_document(&store, &opts)
}

fn render_duplicates_page(backend: &WebBackend) -> String {
    let mut store = new_store();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        let root = NodeId::ROOT;
        tx.edit::<Layout>(root)
            .flex_direction(FlexDirection::Column)
            .padding_top(Length::points(32.0))
            .padding_right(Length::points(32.0))
            .padding_bottom(Length::points(32.0))
            .padding_left(Length::points(32.0))
            .row_gap(Length::points(16.0));
        tx.edit::<Visual>(root).background(rgba(ColorRgba::rgb(248, 250, 252)));

        let heading = add_text(&mut tx, "Duplicate Hero Tag Disambiguation", 24.0, 700, ColorRgba::rgb(15, 23, 42));

        // Hidden node with tag "cover" must NOT claim `nv-vt-cover`.
        let hidden = tx.create();
        tx.edit::<Layout>(hidden).display(Display::None);
        tx.edit::<SharedTransition>(hidden).tag("cover");

        let mut root_kids = vec![heading, hidden];
        // Two visible nodes sharing tag "cover" get `nv-vt-cover` and `nv-vt-cover--dup2`.
        for (idx, color) in [(1, ColorRgba::rgb(79, 70, 229)), (2, ColorRgba::rgb(14, 165, 233))] {
            let card = tx.create();
            tx.edit::<Layout>(card)
                .width(Length::points(380.0))
                .height(Length::points(72.0))
                .flex_direction(FlexDirection::Row)
                .align_items(FlexAlign::Center)
                .padding_left(Length::points(16.0));
            tx.edit::<Visual>(card).background(rgba(color)).border_radius(10.0);
            tx.edit::<SharedTransition>(card).tag("cover");
            let label = add_text(&mut tx, &format!("Visible Hero #{idx} (tag=\"cover\")"), 15.0, 600, ColorRgba::WHITE);
            tx.set_children(card, &[label]);
            root_kids.push(card);
        }

        tx.set_children(root, &root_kids);
        tx.commit_into(&mut changes);
    }

    let opts = SsrDocumentOptions {
        title: "Duplicate Tags — SSR Hero View Transitions".to_owned(),
        ..SsrDocumentOptions::default()
    };
    backend.render_ssr_document(&store, &opts)
}

fn main() {
    let addr = std::env::args().nth(1).unwrap_or_else(|| "127.0.0.1:4173".to_owned());
    let backend = make_backend();
    let listener = TcpListener::bind(&addr).expect("bind ssr_view_transitions listener");
    eprintln!("SSR View Transitions demo listening on http://{addr}");

    for stream in listener.incoming().flatten() {
        let mut stream = stream;
        let mut buf = [0u8; 2048];
        let n = stream.read(&mut buf).unwrap_or(0);
        let req = std::str::from_utf8(&buf[..n]).unwrap_or("");
        let path = req
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .unwrap_or("/");
        let (status, body) = match path {
            "/" | "/index.html" => ("200 OK", render_gallery_page(&backend)),
            "/detail/alpine" => ("200 OK", render_detail_page(&backend, &ITEMS[0])),
            "/detail/coastal" => ("200 OK", render_detail_page(&backend, &ITEMS[1])),
            "/detail/desert" => ("200 OK", render_detail_page(&backend, &ITEMS[2])),
            "/duplicates" => ("200 OK", render_duplicates_page(&backend)),
            _ => ("404 Not Found", "<h1>404 Not Found</h1>".to_owned()),
        };
        let resp = format!(
            "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = stream.write_all(resp.as_bytes());
    }
}
