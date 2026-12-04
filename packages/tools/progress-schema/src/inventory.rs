//! Tracked repository inventory extracted strictly from tracked file paths (never `fs::read_dir`).

use std::borrow::Cow;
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
        read_text: impl Fn(&str) -> Option<String>,
    ) -> Self {
        let mut inv = Self::default();
        for kind in AreaKind::ALL {
            inv.areas.insert(kind, BTreeSet::new());
        }

        let mut spec_modules = BTreeSet::new();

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
                            insert_str(&mut spec_modules, p2);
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

        for id in spec_modules {
            let spec_rel = format!("packages/modules/{id}/src/spec.rs");
            if let Some(src) = read_text(&spec_rel)
                && let Some(info) = inv.modules.get_mut(&id)
            {
                info.interface_id = extract_interface_id(&src).map(|val| format!("0x{val:04X}"));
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

/// Returns `true` when `b` is an ASCII identifier byte (`[A-Za-z0-9_]`).
#[inline]
pub const fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Extracts the first `interface_id = 0x…` integer literal from a Rust `spec.rs` source string,
/// ignoring line comments (`//`), nested block comments (`/* … */`), and string literals (`"…"`),
/// while allowing arbitrary ASCII whitespace around `=` and `_` digit separators.
pub fn extract_interface_id(src: &str) -> Option<u16> {
    const KEY: &[u8] = b"interface_id";
    let b = src.as_bytes();
    let mut i = 0;
    while i < b.len() {
        // Line comment `// ... \n`
        if b[i] == b'/' && b.get(i + 1) == Some(&b'/') {
            i += 2;
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        // Nested block comment `/* ... */`
        if b[i] == b'/' && b.get(i + 1) == Some(&b'*') {
            i += 2;
            let mut depth = 1usize;
            while i < b.len() && depth > 0 {
                if b[i] == b'/' && b.get(i + 1) == Some(&b'*') {
                    depth += 1;
                    i += 2;
                } else if b[i] == b'*' && b.get(i + 1) == Some(&b'/') {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            continue;
        }
        // String literal `"..."` (skip escaped quotes/backslashes)
        if b[i] == b'"' {
            i += 1;
            while i < b.len() {
                if b[i] == b'\\' {
                    i += 2;
                } else if b[i] == b'"' {
                    i += 1;
                    break;
                } else {
                    i += 1;
                }
            }
            continue;
        }
        if b[i..].starts_with(KEY)
            && (i == 0 || !is_ident_byte(b[i - 1]))
            && b.get(i + KEY.len()).is_none_or(|&next| !is_ident_byte(next))
        {
            let mut j = i + KEY.len();
            while j < b.len() && b[j].is_ascii_whitespace() {
                j += 1;
            }
            if b.get(j) == Some(&b'=') {
                j += 1;
                while j < b.len() && b[j].is_ascii_whitespace() {
                    j += 1;
                }
                if b.get(j) == Some(&b'0') && matches!(b.get(j + 1), Some(b'x' | b'X')) {
                    j += 2;
                    let mut hex = String::new();
                    while j < b.len() {
                        if b[j].is_ascii_hexdigit() {
                            hex.push(b[j] as char);
                            j += 1;
                        } else if b[j] == b'_' {
                            j += 1;
                        } else {
                            break;
                        }
                    }
                    if !hex.is_empty()
                        && let Ok(val) = u16::from_str_radix(&hex, 16)
                    {
                        return Some(val);
                    }
                }
            }
            i += KEY.len();
            continue;
        }
        i += 1;
    }
    None
}
