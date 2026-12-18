//! Tracked repository inventory extracted strictly from tracked file paths (never `fs::read_dir`).

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use crate::model::AreaKind;
use crate::{EXAMPLE_PLATFORM_ALLOWLIST, LEAF_ALLOWLIST};

/// Tracked metadata derived for one capability module under `packages/modules/<id>/`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrackedModuleInfo {
    pub direct_spec: bool,
    pub leaves: BTreeSet<String>,
    pub example_platforms: BTreeSet<String>,
}

/// Repository tree facts derived strictly from tracked file paths (never `fs::read_dir`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RepoInventory {
    areas: BTreeMap<AreaKind, BTreeSet<String>>,
    modules: BTreeMap<String, TrackedModuleInfo>,
    crate_count: usize,
}

#[inline]
fn insert_str(set: &mut BTreeSet<String>, seg: &str) {
    if !set.contains(seg) {
        set.insert(seg.to_owned());
    }
}

impl RepoInventory {
    /// Derives the live directory, module-leaf, spec, and example-platform inventory strictly
    /// from tracked relative paths, ignoring any `*.generated.*` path.
    pub fn from_tracked_paths<'a>(
        paths: impl IntoIterator<Item = &'a str>,
        _read_text: impl Fn(&str) -> Option<String>,
    ) -> Self {
        let mut inv = Self::default();
        for kind in AreaKind::ALL {
            inv.areas.insert(kind, BTreeSet::new());
        }

        for raw in paths {
            let rel: Cow<'_, str> = if raw.contains('\\') {
                Cow::Owned(raw.replace('\\', "/"))
            } else {
                Cow::Borrowed(raw)
            };
            if rel.contains(".generated.") {
                continue;
            }
            if rel.starts_with("packages/") && rel.ends_with("/Cargo.toml") {
                inv.crate_count += 1;
            }

            let mut parts = rel.split('/');
            let Some(p0) = parts.next() else { continue };
            let Some(p1) = parts.next() else { continue };
            let Some(p2) = parts.next() else { continue };

            match p0 {
                "packages" => {
                    // Require a fourth path component (`packages/<area>/<dir>/<file...>`) so
                    // direct files such as `packages/core/README.md` are never misclassified as
                    // tracked directories or capability modules.
                    let Some(p3) = parts.next() else { continue };
                    let Some(area) = AreaKind::ALL.into_iter().find(|a| {
                        a.repo_prefix().starts_with("packages/") && a.as_str() == p1
                    }) else {
                        continue;
                    };
                    if let Some(set) = inv.areas.get_mut(&area) {
                        insert_str(set, p2);
                    }
                    if area == AreaKind::Modules {
                        let info = if let Some(existing) = inv.modules.get_mut(p2) {
                            existing
                        } else {
                            inv.modules.entry(p2.to_owned()).or_default()
                        };
                        if LEAF_ALLOWLIST.contains(&p3) && parts.next().is_some() {
                            insert_str(&mut info.leaves, p3);
                        } else if p3 == "src"
                            && parts.next() == Some("spec.rs")
                            && parts.next().is_none()
                        {
                            info.direct_spec = true;
                        } else if p3 == "example"
                            && let Some(p4) = parts.next()
                            && EXAMPLE_PLATFORM_ALLOWLIST.contains(&p4)
                            && parts.next().is_some()
                        {
                            insert_str(&mut info.example_platforms, p4);
                        }
                    }
                }
                "hosts" => {
                    if let Some(set) = inv.areas.get_mut(&AreaKind::Hosts) {
                        insert_str(set, p1);
                    }
                }
                "examples" => {
                    if let Some(set) = inv.areas.get_mut(&AreaKind::Examples) {
                        insert_str(set, p1);
                    }
                }
                _ => {}
            }
        }

        inv
    }

    pub fn area_dirs(&self, area: AreaKind) -> &BTreeSet<String> {
        static EMPTY: BTreeSet<String> = BTreeSet::new();
        self.areas.get(&area).unwrap_or(&EMPTY)
    }

    pub fn module_info(&self, id: &str) -> Option<&TrackedModuleInfo> {
        self.modules.get(id)
    }

    pub fn tracked_dir_count(&self) -> usize {
        self.areas.values().map(BTreeSet::len).sum()
    }

    pub const fn crate_count(&self) -> usize {
        self.crate_count
    }
}

pub use nativeview_codec::is_ident_byte;
