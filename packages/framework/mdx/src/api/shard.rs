//! Slim API manifest projection and per-`(crate, language)` shard extraction / merging for [`ApiIndex`].
//!
//! Reuses the single `ApiIndex` binary codec (`encode`/`decode`) so browsers can preload a compact
//! `api-manifest.nv-api` (retaining 100% of cross-link resolution, `⌘K` search, route lookup,
//! language availability, and breadcrumbs) on every `/docs/**` page and lazily upgrade individual
//! `(crate, language)` pairs via `api/<lang>/<crate>.nv-api` shards when visiting
//! `/docs/api/<crate>/**`.

use crate::api::{ApiCrate, ApiIndex, ApiItem, ApiLanguage, ApiMember};

impl ApiIndex {
    /// Returns a slim projection of this index suitable for `api-manifest.nv-api`.
    ///
    /// Keeps all crates (`name`, `lib_name`, `version`, `summary`, `published`, empty `docs`) and
    /// all items/members (`crate_idx`, `kind`, `name`, `module_path`, `signature`, short item
    /// `summary`, empty `docs`/`source_file`, `source_line = 0`, and member `kind`, `name`,
    /// `signature` with empty `summary`/`docs`). Retaining signatures preserves full
    /// `resolve_code_refs` type inference, quick-doc hover cards, and `⌘K` search parity with SSR.
    #[must_use]
    pub fn slim_projection(&self) -> ApiIndex {
        let crates = self
            .crates
            .iter()
            .map(|c| ApiCrate {
                name: c.name.clone(),
                lib_name: c.lib_name.clone(),
                version: c.version.clone(),
                summary: c.summary.clone(),
                docs: String::new(),
                published: c.published,
            })
            .collect();

        let items = self
            .items
            .iter()
            .map(|it| ApiItem {
                crate_idx: it.crate_idx,
                language: it.language,
                kind: it.kind,
                name: it.name.clone(),
                module_path: it.module_path.clone(),
                signature: it.signature.clone(),
                summary: it.summary.clone(),
                docs: String::new(),
                source_file: String::new(),
                source_line: 0,
                members: it
                    .members
                    .iter()
                    .map(|m| ApiMember {
                        kind: m.kind,
                        name: m.name.clone(),
                        signature: m.signature.clone(),
                        summary: String::new(),
                        docs: String::new(),
                        examples: Vec::new(),
                    })
                    .collect(),
            })
            .collect();

        ApiIndex::new(crates, items)
    }

    /// Extracts a standalone single-crate Rust [`ApiIndex`] shard for `crate_idx`.
    ///
    /// Returns `None` if `crate_idx` is out of bounds or has no Rust items.
    #[must_use]
    pub fn crate_shard(&self, crate_idx: usize) -> Option<ApiIndex> {
        self.crate_shard_in(crate_idx, ApiLanguage::Rust)
    }

    /// Extracts a standalone `(crate_idx, language)` [`ApiIndex`] shard containing full `docs`,
    /// `signatures`, `source_file`, `source_line`, and full member details for `language`.
    ///
    /// Returns `None` if `crate_idx` is out of bounds or has no items in `language`.
    #[must_use]
    pub fn crate_shard_in(&self, crate_idx: usize, language: ApiLanguage) -> Option<ApiIndex> {
        let mut krate = self.crates.get(crate_idx)?.clone();
        if language != ApiLanguage::Rust {
            krate.docs.clear();
        }
        let items: Vec<ApiItem> = self
            .items
            .iter()
            .filter(|it| usize::from(it.crate_idx) == crate_idx && it.language == language)
            .map(|it| {
                let mut cloned = it.clone();
                cloned.crate_idx = 0;
                cloned
            })
            .collect();
        if items.is_empty() {
            return None;
        }
        Some(ApiIndex::new(vec![krate], items))
    }

    /// Lists every `(crate_idx, language)` pair that has at least one indexed item, in deterministic
    /// `(crate_idx, language)` order.
    #[must_use]
    pub fn crate_language_shards(&self) -> Vec<(usize, ApiLanguage)> {
        let mut out = Vec::new();
        for crate_idx in 0..self.crates.len() {
            for lang in self.crate_languages(crate_idx) {
                out.push((crate_idx, lang));
            }
        }
        out
    }

    /// Merges a decoded full `(crate, language)` `shard` into a copy of `self`, upgrading only the
    /// `(crate, language)` pairs present in `shard` while preserving items in all other languages
    /// and crates.
    #[must_use]
    pub fn merge_crate_shard(&self, shard: &ApiIndex) -> ApiIndex {
        let mut crates = self.crates.clone();
        let mut items = self.items.clone();

        for (shard_crate_idx, shard_crate) in shard.crates.iter().enumerate() {
            let target_idx = crates
                .iter()
                .position(|c| c.name == shard_crate.name)
                .or_else(|| {
                    (!shard_crate.lib_name.is_empty())
                        .then(|| crates.iter().position(|c| c.lib_name == shard_crate.lib_name))
                        .flatten()
                })
                .unwrap_or_else(|| {
                    crates.push(shard_crate.clone());
                    crates.len() - 1
                });
            let mut merged_crate = shard_crate.clone();
            if merged_crate.docs.is_empty() && !crates[target_idx].docs.is_empty() {
                merged_crate.docs = crates[target_idx].docs.clone();
            }
            if merged_crate.summary.is_empty() && !crates[target_idx].summary.is_empty() {
                merged_crate.summary = crates[target_idx].summary.clone();
            }
            crates[target_idx] = merged_crate;

            let Ok(target_u16) = u16::try_from(target_idx) else {
                continue;
            };
            let mut lang_mask = 0u8;
            let shard_items: Vec<ApiItem> = shard
                .items
                .iter()
                .filter(|it| usize::from(it.crate_idx) == shard_crate_idx)
                .map(|it| {
                    lang_mask |= 1u8 << (it.language as u8);
                    let mut cloned = it.clone();
                    cloned.crate_idx = target_u16;
                    cloned
                })
                .collect();
            if shard_items.is_empty() {
                continue;
            }

            let matches_shard = |it: &ApiItem| {
                it.crate_idx == target_u16 && (lang_mask & (1u8 << (it.language as u8))) != 0
            };

            let mut next_items = Vec::with_capacity(items.len() + shard_items.len());
            let mut inserted = false;
            for existing in items {
                if matches_shard(&existing) {
                    if !inserted {
                        next_items.extend(shard_items.iter().cloned());
                        inserted = true;
                    }
                } else {
                    next_items.push(existing);
                }
            }
            if !inserted {
                next_items.extend(shard_items);
            }
            items = next_items;
        }

        let mut merged = ApiIndex::new(crates, items);
        merged.stored = self.stored.clone();
        for (name, stored) in &shard.stored {
            let known = merged.stored.entry(name.clone()).or_default();
            for one in stored {
                if !known.contains(one) {
                    known.push(one.clone());
                }
            }
        }
        merged
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{ApiItemKind, ApiMemberKind, ApiRouteMatch, ApiScope};

    fn sample_full_index() -> ApiIndex {
        ApiIndex::new(
            vec![
                ApiCrate {
                    name: "nativeview-camera".into(),
                    lib_name: "nativeview_camera".into(),
                    version: "0.1.0".into(),
                    summary: "Cross-platform camera capture.".into(),
                    docs: "# Camera\n\nLong crate-level documentation body with examples.".repeat(20),
                    published: true,
                },
                ApiCrate {
                    name: "nativeview-view".into(),
                    lib_name: "nativeview_view".into(),
                    version: "0.1.0".into(),
                    summary: "Declarative UI view macro.".into(),
                    docs: "# View\n\nLong view documentation body.".repeat(20),
                    published: true,
                },
            ],
            vec![
                ApiItem {
                    crate_idx: 0,
                    language: ApiLanguage::Rust,
                    kind: ApiItemKind::Struct,
                    name: "DirectCameraClient".into(),
                    module_path: String::new(),
                    signature: "pub struct DirectCameraClient { /* fields */ }".into(),
                    summary: "Direct-FFI camera client.".into(),
                    docs: "Detailed struct docs explaining lifecycle and sessions.".repeat(15),
                    source_file: "packages/modules/camera/src/spec.rs".into(),
                    source_line: 42,
                    members: vec![ApiMember {
                        kind: ApiMemberKind::Method,
                        name: "take_photo".into(),
                        signature: "pub fn take_photo(&self, session_id: u32) -> Option<u64>".into(),
                        summary: "Captures a still photo.".into(),
                        docs: "Captures a still photo asynchronously and returns a handle.".repeat(10),
                        examples: Vec::new(),
                    }],
                },
                ApiItem {
                    crate_idx: 1,
                    language: ApiLanguage::Rust,
                    kind: ApiItemKind::Macro,
                    name: "view".into(),
                    module_path: String::new(),
                    signature: "macro_rules! view { ... }".into(),
                    summary: "Declarative UI builder macro.".into(),
                    docs: "Constructs a declarative view tree.".repeat(15),
                    source_file: "packages/core/view/src/lib.rs".into(),
                    source_line: 10,
                    members: Vec::new(),
                },
            ],
        )
    }

    #[test]
    fn slim_projection_shrinks_wire_size_and_preserves_resolution_search_and_routes() {
        let full = sample_full_index();
        let slim = full.slim_projection();

        let full_bytes = full.encode().expect("encode full");
        let slim_bytes = slim.encode().expect("encode slim");
        assert!(
            slim_bytes.len() * 3 < full_bytes.len(),
            "expected slim manifest ({}) to be much smaller than full ({})",
            slim_bytes.len(),
            full_bytes.len()
        );

        let decoded_slim = ApiIndex::decode(&slim_bytes).expect("decode slim");
        assert_eq!(decoded_slim, slim);
        assert!(decoded_slim.crates.iter().all(|c| c.docs.is_empty()));
        assert!(decoded_slim.items.iter().all(|it| {
            it.docs.is_empty()
                && !it.signature.is_empty()
                && it.source_file.is_empty()
                && it.source_line == 0
                && it.members.iter().all(|m| {
                    m.docs.is_empty() && !m.signature.is_empty() && m.summary.is_empty()
                })
        }));

        // Inline code, code block refs, search, and route lookup all match full index targets.
        let scope = ApiScope::for_crate(Some("nativeview-camera"));
        for expr in ["DirectCameraClient::take_photo", "view!"] {
            let slim_link = decoded_slim.resolve_inline_code(expr, &scope).expect("slim link");
            let full_link = full.resolve_inline_code(expr, &scope).expect("full link");
            assert_eq!(slim_link.route, full_link.route);
            assert_eq!(slim_link.anchor, full_link.anchor);
            assert_eq!(slim_link.display_path, full_link.display_path);
            assert_eq!(slim_link.item_idx, full_link.item_idx);
            assert_eq!(slim_link.krate.name, full_link.krate.name);
            assert_eq!(slim_link.item.name, full_link.item.name);
            assert_eq!(
                slim_link.member.map(|m| (m.kind, m.name.as_str())),
                full_link.member.map(|m| (m.kind, m.name.as_str()))
            );
        }
        let code = "use nativeview_camera::DirectCameraClient;\nlet _ = DirectCameraClient::take_photo;";
        let project_refs = |refs: Vec<crate::api::CodeRef<'_>>| {
            refs.into_iter()
                .map(|r| {
                    let key = match r.target {
                        crate::api::CodeRefTarget::Crate(c) => format!("crate:{}", c.name),
                        crate::api::CodeRefTarget::Api(l) => {
                            format!("api:{}#{}", l.route, l.anchor.unwrap_or_default())
                        }
                        crate::api::CodeRefTarget::Std(url) => format!("std:{url}"),
                    };
                    (r.range, key)
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            project_refs(decoded_slim.resolve_code_refs(code, &scope)),
            project_refs(full.resolve_code_refs(code, &scope))
        );
        let project_hits = |hits: Vec<crate::api::ApiSearchHit<'_>>| {
            hits.into_iter()
                .map(|h| (h.route, h.anchor, h.title, h.summary.to_owned(), h.score))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            project_hits(decoded_slim.search("DirectCameraClient", 5)),
            project_hits(full.search("DirectCameraClient", 5))
        );
        assert!(matches!(
            decoded_slim.lookup_route("/api/nativeview-camera/struct.DirectCameraClient"),
            Some(ApiRouteMatch::Item { .. })
        ));
    }

    #[test]
    fn crate_shard_and_merge_crate_shard_upgrade_crate_in_place() {
        let full = sample_full_index();
        assert!(full.crate_shard(99).is_none());

        let cam_shard = full.crate_shard(0).expect("camera shard");
        assert_eq!(cam_shard.crates.len(), 1);
        assert_eq!(cam_shard.crates[0].name, "nativeview-camera");
        assert_eq!(cam_shard.items.len(), 1);
        assert_eq!(cam_shard.items[0].crate_idx, 0);

        let encoded_shard = cam_shard.encode().expect("encode shard");
        let decoded_shard = ApiIndex::decode(&encoded_shard).expect("decode shard");
        assert_eq!(decoded_shard, cam_shard);

        let slim = full.slim_projection();
        // Query slim first to ensure `ApiLookup` is populated before merging.
        assert!(slim.crate_by_name("nativeview-camera").is_some());

        let upgraded = slim.merge_crate_shard(&decoded_shard);
        // Crate 0 is now full, matching `full` identically.
        assert_eq!(upgraded.crates[0], full.crates[0]);
        assert_eq!(upgraded.items[0], full.items[0]);
        // Crate 1 stays slim.
        assert!(upgraded.crates[1].docs.is_empty());
        assert!(upgraded.items[1].docs.is_empty());

        // Merging crate 1 as well restores the exact full index.
        let view_shard = full.crate_shard(1).expect("view shard");
        let fully_upgraded = upgraded.merge_crate_shard(&view_shard);
        assert_eq!(fully_upgraded, full);
    }

    #[test]
    fn crate_shard_in_and_merge_preserve_other_languages() {
        let mut full = sample_full_index();
        full.items.push(ApiItem {
            crate_idx: 0,
            language: ApiLanguage::Swift,
            kind: ApiItemKind::Class,
            name: "CameraClient".into(),
            module_path: String::new(),
            signature: "public final class CameraClient".into(),
            summary: "Swift camera client.".into(),
            docs: "Swift camera capture docs.".repeat(10),
            source_file: "packages/modules/camera/src/spec.rs".into(),
            source_line: 42,
            members: vec![ApiMember {
                kind: ApiMemberKind::Method,
                name: "takePhoto".into(),
                signature: "public func takePhoto() async throws -> Data".into(),
                summary: "Captures a still photo.".into(),
                docs: "Swift capture method docs.".into(),
                examples: Vec::new(),
            }],
        });
        let full = ApiIndex::new(full.crates, full.items);

        assert_eq!(
            full.crate_language_shards(),
            vec![
                (0, ApiLanguage::Rust),
                (0, ApiLanguage::Swift),
                (1, ApiLanguage::Rust),
            ]
        );
        assert!(full.crate_shard_in(1, ApiLanguage::Swift).is_none());

        let swift_shard = full
            .crate_shard_in(0, ApiLanguage::Swift)
            .expect("camera swift shard");
        assert_eq!(swift_shard.items.len(), 1);
        assert_eq!(swift_shard.items[0].language, ApiLanguage::Swift);
        assert!(swift_shard.crates[0].docs.is_empty());

        let slim = full.slim_projection();
        assert_eq!(slim.items_for_crate_in(0, ApiLanguage::Rust).count(), 1);
        assert_eq!(slim.items_for_crate_in(0, ApiLanguage::Swift).count(), 1);

        // Merging Swift shard upgrades Swift item docs while preserving Rust items.
        let after_swift = slim.merge_crate_shard(&swift_shard);
        assert_eq!(after_swift.items_for_crate_in(0, ApiLanguage::Rust).count(), 1);
        assert_eq!(
            after_swift.items_for_crate_in(0, ApiLanguage::Swift).next().expect("swift").docs,
            full.items_for_crate_in(0, ApiLanguage::Swift).next().expect("swift").docs
        );
        assert!(
            after_swift.items_for_crate_in(0, ApiLanguage::Rust)
                .next()
                .expect("rust")
                .docs
                .is_empty()
        );

        // Merging Rust shard upgrades Rust items and crate docs without clobbering Swift.
        let rust_shard = full
            .crate_shard_in(0, ApiLanguage::Rust)
            .expect("camera rust shard");
        let after_both = after_swift.merge_crate_shard(&rust_shard);
        assert_eq!(after_both.crates[0].docs, full.crates[0].docs);
        assert_eq!(
            after_both.items_for_crate_in(0, ApiLanguage::Rust).next().expect("rust").docs,
            full.items_for_crate_in(0, ApiLanguage::Rust).next().expect("rust").docs
        );
        assert_eq!(
            after_both.items_for_crate_in(0, ApiLanguage::Swift).next().expect("swift").docs,
            full.items_for_crate_in(0, ApiLanguage::Swift).next().expect("swift").docs
        );
    }
}
