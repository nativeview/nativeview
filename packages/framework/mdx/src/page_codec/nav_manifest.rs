//! Lightweight navigation + route metadata manifest (`pages/manifest.nv-nav`) enabling SSG-native
//! sites to mount sidebar navigation, pagination, and route metadata on Frame 0 while fetching
//! individual `*.nv-page` bodies on demand.

use std::collections::BTreeMap;

use nativeview_codec::{ByteReader, ByteWriter};

use crate::ast::{CompiledPage, CompiledSite, Frontmatter};
use crate::nav::{NavLink, NavNode, NavTree, PrevNext};

use super::page::{read_frontmatter, write_frontmatter};
use super::{
    NAV_MANIFEST_MAGIC, NAV_MANIFEST_VERSION, PageCodecError, begin_envelope, check_depth,
    finish_envelope, open_envelope, read_compact_string, read_count, read_opt_compact_string,
    write_compact_str, write_count, write_opt_compact_str,
};

/// Metadata and remote asset path for one pre-compiled page in a [`NavManifest`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavPageMeta {
    /// Normalized site route (e.g. `"/quickstart"`).
    pub route: String,
    /// Original relative `.md`/`.mdx` path.
    pub source_path: String,
    /// Resolved page title.
    pub title: String,
    /// Resolved summary description.
    pub description: String,
    /// Parsed frontmatter metadata (stage, badge, icon, toc, tags, etc.).
    pub frontmatter: Frontmatter,
    /// Relative URL / static asset path of the page's binary blob (e.g. `"pages/quickstart.a1b2c3d4.nv-page"`).
    pub asset_path: String,
}

impl NavPageMeta {
    /// Constructs a metadata-only [`CompiledPage`] stub (empty `blocks`, `toc`, `live_blocks`, and
    /// `plain_text`) suitable for sidebar/header display before the remote `*.nv-page` arrives.
    #[must_use]
    pub fn to_stub_page(&self) -> CompiledPage {
        CompiledPage {
            route: self.route.clone(),
            source_path: self.source_path.clone(),
            frontmatter: self.frontmatter.clone(),
            title: self.title.clone(),
            description: self.description.clone(),
            toc: Vec::new(),
            blocks: Vec::new(),
            live_blocks: Vec::new(),
            plain_text: String::new(),
        }
    }
}

/// Complete site navigation manifest serialized to `pages/manifest.nv-nav`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NavManifest {
    /// Deterministic sidebar navigation tree.
    pub nav: NavTree,
    /// Previous/next pagination map keyed by content route.
    pub prev_next: BTreeMap<String, PrevNext>,
    /// Ordered metadata entries for every compiled page in the site.
    pub pages: Vec<NavPageMeta>,
}

impl NavManifest {
    /// Builds a [`NavManifest`] from a compiled site using `asset_path_for` to assign each page's
    /// content-hashed `*.nv-page` asset path.
    #[must_use]
    pub fn from_site(
        site: &CompiledSite,
        mut asset_path_for: impl FnMut(&CompiledPage) -> String,
    ) -> Self {
        let pages = site
            .pages
            .iter()
            .map(|p| NavPageMeta {
                route: p.route.clone(),
                source_path: p.source_path.clone(),
                title: p.title.clone(),
                description: p.description.clone(),
                frontmatter: p.frontmatter.clone(),
                asset_path: asset_path_for(p),
            })
            .collect();
        Self {
            nav: site.nav.clone(),
            prev_next: site.prev_next.clone(),
            pages,
        }
    }

    /// Encodes this manifest into the checksummed `pages/manifest.nv-nav` binary wire format.
    pub fn encode(&self) -> Result<Vec<u8>, PageCodecError> {
        encode_manifest(self)
    }

    /// Decodes a checksummed `pages/manifest.nv-nav` binary buffer without panicking.
    pub fn decode(bytes: &[u8]) -> Result<Self, PageCodecError> {
        decode_manifest(bytes)
    }
}

pub(crate) fn encode_manifest(manifest: &NavManifest) -> Result<Vec<u8>, PageCodecError> {
    let mut w = begin_envelope(
        NAV_MANIFEST_MAGIC,
        NAV_MANIFEST_VERSION,
        256 + manifest.pages.len() * 128,
    );
    write_nav_nodes(&mut w, &manifest.nav.items)?;

    write_count(&mut w, manifest.prev_next.len())?;
    for (route, pn) in &manifest.prev_next {
        write_compact_str(&mut w, route)?;
        write_opt_nav_link(&mut w, pn.prev.as_ref())?;
        write_opt_nav_link(&mut w, pn.next.as_ref())?;
    }

    write_count(&mut w, manifest.pages.len())?;
    for p in &manifest.pages {
        write_compact_str(&mut w, &p.route)?;
        write_compact_str(&mut w, &p.source_path)?;
        write_compact_str(&mut w, &p.title)?;
        write_compact_str(&mut w, &p.description)?;
        write_frontmatter(&mut w, &p.frontmatter)?;
        write_compact_str(&mut w, &p.asset_path)?;
    }

    Ok(finish_envelope(w))
}

pub(crate) fn decode_manifest(bytes: &[u8]) -> Result<NavManifest, PageCodecError> {
    let mut r = open_envelope(bytes, NAV_MANIFEST_MAGIC, NAV_MANIFEST_VERSION)?;
    let items = read_nav_nodes(&mut r, 0)?;

    let pn_count = read_count(&mut r, 3)?;
    let mut prev_next = BTreeMap::new();
    for _ in 0..pn_count {
        let route = read_compact_string(&mut r)?;
        let prev = read_opt_nav_link(&mut r)?;
        let next = read_opt_nav_link(&mut r)?;
        prev_next.insert(route, PrevNext { prev, next });
    }

    let page_count = read_count(&mut r, 10)?;
    let mut pages = Vec::with_capacity(page_count);
    for _ in 0..page_count {
        pages.push(NavPageMeta {
            route: read_compact_string(&mut r)?,
            source_path: read_compact_string(&mut r)?,
            title: read_compact_string(&mut r)?,
            description: read_compact_string(&mut r)?,
            frontmatter: read_frontmatter(&mut r)?,
            asset_path: read_compact_string(&mut r)?,
        });
    }

    r.finish()?;
    Ok(NavManifest {
        nav: NavTree { items },
        prev_next,
        pages,
    })
}

fn write_nav_nodes(w: &mut ByteWriter, nodes: &[NavNode]) -> Result<(), PageCodecError> {
    write_count(w, nodes.len())?;
    for node in nodes {
        match node {
            NavNode::Page {
                title,
                route,
                badge,
                icon,
            } => {
                w.write_u8(0);
                write_compact_str(w, title)?;
                write_compact_str(w, route)?;
                write_opt_compact_str(w, badge.as_deref())?;
                write_opt_compact_str(w, icon.as_deref())?;
            }
            NavNode::Folder {
                title,
                slug,
                index_route,
                collapsed,
                badge,
                icon,
                children,
            } => {
                w.write_u8(1);
                write_compact_str(w, title)?;
                write_compact_str(w, slug)?;
                write_opt_compact_str(w, index_route.as_deref())?;
                w.write_bool(*collapsed);
                write_opt_compact_str(w, badge.as_deref())?;
                write_opt_compact_str(w, icon.as_deref())?;
                write_nav_nodes(w, children)?;
            }
            NavNode::Separator { title } => {
                w.write_u8(2);
                write_opt_compact_str(w, title.as_deref())?;
            }
            NavNode::ExternalLink {
                title,
                href,
                badge,
                icon,
            } => {
                w.write_u8(3);
                write_compact_str(w, title)?;
                write_compact_str(w, href)?;
                write_opt_compact_str(w, badge.as_deref())?;
                write_opt_compact_str(w, icon.as_deref())?;
            }
        }
    }
    Ok(())
}

fn read_nav_nodes(r: &mut ByteReader<'_>, depth: usize) -> Result<Vec<NavNode>, PageCodecError> {
    check_depth(depth)?;
    let count = read_count(r, 2)?;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let node = match r.read_u8()? {
            0 => NavNode::Page {
                title: read_compact_string(r)?,
                route: read_compact_string(r)?,
                badge: read_opt_compact_string(r)?,
                icon: read_opt_compact_string(r)?,
            },
            1 => NavNode::Folder {
                title: read_compact_string(r)?,
                slug: read_compact_string(r)?,
                index_route: read_opt_compact_string(r)?,
                collapsed: r.read_bool()?,
                badge: read_opt_compact_string(r)?,
                icon: read_opt_compact_string(r)?,
                children: read_nav_nodes(r, depth + 1)?,
            },
            2 => NavNode::Separator {
                title: read_opt_compact_string(r)?,
            },
            3 => NavNode::ExternalLink {
                title: read_compact_string(r)?,
                href: read_compact_string(r)?,
                badge: read_opt_compact_string(r)?,
                icon: read_opt_compact_string(r)?,
            },
            raw => {
                return Err(PageCodecError::InvalidTag {
                    kind: "NavNode",
                    raw,
                });
            }
        };
        out.push(node);
    }
    Ok(out)
}

fn write_opt_nav_link(
    w: &mut ByteWriter,
    link: Option<&NavLink>,
) -> Result<(), PageCodecError> {
    match link {
        Some(l) => {
            w.write_bool(true);
            write_compact_str(w, &l.title)?;
            write_compact_str(w, &l.route)
        }
        None => {
            w.write_bool(false);
            Ok(())
        }
    }
}

fn read_opt_nav_link(r: &mut ByteReader<'_>) -> Result<Option<NavLink>, PageCodecError> {
    if r.read_bool()? {
        Ok(Some(NavLink {
            title: read_compact_string(r)?,
            route: read_compact_string(r)?,
        }))
    } else {
        Ok(None)
    }
}
