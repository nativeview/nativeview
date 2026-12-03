//! Tracked repository inventory extracted strictly from tracked file paths (never `fs::read_dir`).

use std::collections::{BTreeMap, BTreeSet};

use crate::model::AreaKind;
use crate::{EXAMPLE_PLATFORM_ALLOWLIST, LEAF_ALLOWLIST};

/// Tracked metadata derived for one capability module under `packages/modules/<id>/`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrackedModuleInfo {
    pub direct_spec: bool,
    pub interface_id: Option<String>,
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

impl RepoInventory {
    /// Derives the live directory, module-leaf, spec, and example-platform inventory strictly
    /// from tracked relative paths, ignoring any `*.generated.*` path.
    pub fn from_tracked_paths<'a>(
        paths: impl IntoIterator<Item = &'a str>,
        read_text: impl Fn(&str) -> Option<String>,
    ) -> Self {
        let mut inv = Self::default();
        for kind in AreaKind::ALL {
            inv.areas.insert(kind, BTreeSet::new());
        }

        let mut spec_modules = BTreeSet::new();

        for raw in paths {
            let rel = raw.replace('\\', "/");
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
                    let Some(area) = AreaKind::ALL.into_iter().find(|a| {
                        a.repo_prefix().starts_with("packages/") && a.as_str() == p1
                    }) else {
                        continue;
                    };
                    if let Some(set) = inv.areas.get_mut(&area) {
                        set.insert(p2.to_owned());
                    }
                    if area == AreaKind::Modules {
                        let info = inv.modules.entry(p2.to_owned()).or_default();
                        if let Some(p3) = parts.next() {
                            if LEAF_ALLOWLIST.contains(&p3) && parts.next().is_some() {
                                info.leaves.insert(p3.to_owned());
                            } else if p3 == "src"
                                && parts.next() == Some("spec.rs")
                                && parts.next().is_none()
                            {
                                info.direct_spec = true;
                                spec_modules.insert(p2.to_owned());
                            } else if p3 == "example"
                                && let Some(p4) = parts.next()
                                && EXAMPLE_PLATFORM_ALLOWLIST.contains(&p4)
                                && parts.next().is_some()
                            {
                                info.example_platforms.insert(p4.to_owned());
                            }
                        }
                    }
                }
                "hosts" => {
                    if let Some(set) = inv.areas.get_mut(&AreaKind::Hosts) {
                        set.insert(p1.to_owned());
                    }
                }
                "examples" => {
                    if let Some(set) = inv.areas.get_mut(&AreaKind::Examples) {
                        set.insert(p1.to_owned());
                    }
                }
                _ => {}
            }
        }

        for id in spec_modules {
            let spec_rel = format!("packages/modules/{id}/src/spec.rs");
            if let Some(src) = read_text(&spec_rel)
                && let Some(info) = inv.modules.get_mut(&id)
            {
                info.interface_id = extract_interface_id(&src);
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

fn extract_interface_id(src: &str) -> Option<String> {
    let (_, rest) = src.split_once("interface_id = 0x")?;
    let hex: String = rest
        .chars()
        .take_while(char::is_ascii_hexdigit)
        .collect();
    if hex.is_empty() {
        return None;
    }
    let val = u16::from_str_radix(&hex, 16).ok()?;
    Some(format!("0x{val:04X}"))
}
