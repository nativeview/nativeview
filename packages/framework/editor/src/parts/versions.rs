//! Constructing [`Version`]s for open passages (rewrite versions, old-passage versions, and
//! contested `Beside` keep-both versions).

use nativeview_crdt::PeerId;
use nativeview_crdt::text::IdSpan;

use crate::FastMap;
use crate::log::{BesideOrder, text_of_entry};
use crate::replace::{BesideEntry, Version, VersionPart, push_unique_peer, without};

use super::conflict::group_ignored_deletes;
use super::{Parts, Source};

impl Parts {
    /// Builds one `Version` of an open passage (for a rewrite `Some(r)` or the old passage `None`).
    pub(super) fn build_version(
        &self,
        source: &Source<'_>,
        group: &[usize],
        passage: &[usize],
        chars_cache: &FastMap<usize, Vec<IdSpan>>,
        only: Option<usize>,
    ) -> Version {
        let group_deletes = group_ignored_deletes(source, group);
        let mut parts: Vec<VersionPart> = Vec::new();
        let mut add = |ix: usize, chars: &[IdSpan], ignore_deletes: &[IdSpan]| {
            let text_raw = self.all[ix].id.text;
            let seq = source.text(text_raw);
            let gone: Vec<IdSpan> = seq
                .deletes_on(chars)
                .into_iter()
                .filter(|d| !without(&[d.ops], ignore_deletes).is_empty())
                .flat_map(|d| d.chars)
                .collect();
            parts.push(VersionPart {
                text: text_raw,
                chars: without(chars, &gone),
                breaks: self.all[ix].is_split(),
                inherited: self.all[ix].inherited_marks.clone(),
            });
        };

        let brought = only.and_then(|r| self.brought.get(&r));
        let inside = |ix: &usize| brought.is_some_and(|b| self.flow[b.clone()].contains(ix));
        let is_open = self.open.iter().any(|(ix, _)| inside(ix));
        let undo_deletes: &[IdSpan] = only.map_or(&[], |r| &source.rewrites[r].undo_deletes);

        let mut written = false;
        for &ix in passage {
            match only {
                Some(r) if self.all[ix].covers.contains(&r) => {
                    if !written {
                        if let Some(range) = brought {
                            for &bix in &self.flow[range.clone()] {
                                if !self.all[bix].dropped {
                                    let bchars = self.chars(source, bix);
                                    let ignore = if self.all[bix].id.text == source.text_of(r) {
                                        undo_deletes
                                    } else {
                                        &[]
                                    };
                                    add(bix, &bchars, ignore);
                                }
                            }
                        }
                        written = true;
                    }
                }
                _ => add(ix, &chars_cache[&ix], &group_deletes),
            }
        }

        let mut authors = collect_authors(&parts);
        let chosen_by = match only {
            Some(r) => {
                let rw = &source.rewrites[r];
                if authors.is_empty() {
                    authors.push(PeerId(rw.id.peer));
                }
                rw.chosen_by.clone()
            }
            None => {
                let mut by: Vec<PeerId> = Vec::new();
                for &r in group {
                    for &p in &source.rewrites[r].chosen_none_by {
                        push_unique_peer(&mut by, p);
                    }
                    for &p in &source.rewrites[r].declined_by {
                        push_unique_peer(&mut by, p);
                    }
                }
                by
            }
        };

        Version {
            id: only.map(|r| source.rewrites[r].id),
            authors,
            chosen_by,
            parts,
            is_open,
        }
    }

    /// Builds a `Version` representing a `Beside` (keep-both) choice in a contested keep-mode
    /// passage (P7 row 5: `14 30` or `30 14`).
    pub(super) fn build_beside_version(
        &self,
        source: &Source<'_>,
        group: &[usize],
        passage: &[usize],
        chars_cache: &FastMap<usize, Vec<IdSpan>>,
        r: usize,
        beside: BesideEntry,
    ) -> Version {
        let group_deletes = group_ignored_deletes(source, group);
        let mut old_parts: Vec<VersionPart> = Vec::new();
        for &ix in passage {
            let text_raw = self.all[ix].id.text;
            let seq = source.text(text_raw);
            let chars = &chars_cache[&ix];
            let gone: Vec<IdSpan> = seq
                .deletes_on(chars)
                .into_iter()
                .filter(|d| !without(&[d.ops], &group_deletes).is_empty())
                .flat_map(|d| d.chars)
                .collect();
            old_parts.push(VersionPart {
                text: text_raw,
                chars: without(chars, &gone),
                breaks: self.all[ix].is_split(),
                inherited: self.all[ix].inherited_marks.clone(),
            });
        }
        let joint_text = text_of_entry(source.key, beside.id);
        let joint_chars: Vec<IdSpan> = source.text(joint_text).visible_spans().collect();
        let joint_part = (!joint_chars.is_empty()).then(|| VersionPart {
            text: joint_text,
            chars: joint_chars,
            breaks: false,
            inherited: Vec::new(),
        });
        let mut new_parts: Vec<VersionPart> = Vec::new();
        let undo_deletes = &source.rewrites[r].undo_deletes;
        if let Some(range) = self.brought.get(&r) {
            for &bix in &self.flow[range.clone()] {
                if !self.all[bix].dropped {
                    let bchars = self.chars(source, bix);
                    let seq = source.text(self.all[bix].id.text);
                    let ignore = if self.all[bix].id.text == source.text_of(r) {
                        undo_deletes.as_slice()
                    } else {
                        &[]
                    };
                    let gone: Vec<IdSpan> = seq
                        .deletes_on(&bchars)
                        .into_iter()
                        .filter(|d| !without(&[d.ops], ignore).is_empty())
                        .flat_map(|d| d.chars)
                        .collect();
                    new_parts.push(VersionPart {
                        text: self.all[bix].id.text,
                        chars: without(&bchars, &gone),
                        breaks: self.all[bix].is_split(),
                        inherited: self.all[bix].inherited_marks.clone(),
                    });
                }
            }
        }
        let mut parts = Vec::new();
        match beside.order {
            BesideOrder::Before => {
                parts.extend(new_parts);
                parts.extend(joint_part);
                parts.extend(old_parts);
            }
            BesideOrder::After => {
                parts.extend(old_parts);
                parts.extend(joint_part);
                parts.extend(new_parts);
            }
        }
        let mut authors = collect_authors(&parts);
        if authors.is_empty() {
            authors.push(PeerId(source.rewrites[r].id.peer));
        }
        Version {
            id: Some(beside.id),
            authors,
            chosen_by: vec![beside.author],
            parts,
            is_open: false,
        }
    }
}

fn collect_authors(parts: &[VersionPart]) -> Vec<PeerId> {
    let mut authors: Vec<PeerId> = Vec::new();
    for part in parts {
        for span in &part.chars {
            push_unique_peer(&mut authors, span.id.peer);
        }
    }
    authors
}
