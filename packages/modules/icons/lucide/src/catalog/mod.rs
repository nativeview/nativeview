//! Curated ISC-licensed Lucide 24x24 vector stroke specifications.

mod files;
mod status;
mod ui;

/// Pure 24x24 stroked SVG `d="..."` path specification for one Lucide icon.
#[derive(Debug, Clone, Copy)]
pub(crate) struct IconSpec {
    pub name: &'static str,
    pub paths: &'static [&'static str],
}

/// Iterates over every curated icon specification across all category modules.
pub(crate) fn all_specs() -> impl Iterator<Item = &'static IconSpec> {
    ui::SPECS
        .iter()
        .chain(files::SPECS.iter())
        .chain(status::SPECS.iter())
}
