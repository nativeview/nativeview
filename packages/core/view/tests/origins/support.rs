//! Finds nodes on a surface, and places by a comment at the end of their line: `// @name`.

use nativeview_abi::{FrameId, NodeId, SurfaceId};
use nativeview_engine::devtools::{NodeOrigin, SourcePlace};
use nativeview_store::NvTable;
use nativeview_tables::tables::{DebugId, TextContent};
use nativeview_view::{ReactiveSurface, View};

/// A test file, whose lines are named by comments.
pub struct Source {
    pub file: &'static str,
    pub text: &'static str,
}

/// The test file that holds this call. `$file` is its name.
macro_rules! this_file {
    ($file:literal) => {
        crate::support::Source { file: file!(), text: include_str!($file) }
    };
}

impl Source {
    /// Line with the comment `// @marker`.
    #[track_caller]
    pub fn line_of(&self, marker: &str) -> u32 {
        let comment = format!("// @{marker}");
        let mut lines = self.text.lines().enumerate().filter(|(_, l)| l.trim_end().ends_with(&comment));
        let (index, _) = lines.next().unwrap_or_else(|| panic!("no line is marked {marker}"));
        assert!(lines.next().is_none(), "two lines are marked {marker}");
        index as u32 + 1
    }

    /// `place` is in the line `marker`, where the text starts with `starts_with`.
    #[track_caller]
    pub fn assert_at(&self, place: &SourcePlace, marker: &str, starts_with: &str) {
        assert_eq!(place.file, self.file, "{marker}: {place}");
        assert_eq!(place.line, self.line_of(marker), "{marker}");
        let line = self.text.lines().nth(place.line as usize - 1).unwrap();
        let start = line.char_indices().nth(place.col as usize - 1).map_or(line.len(), |(i, _)| i);
        let text = &line[start..];
        assert!(text.starts_with(starts_with), "{marker}: `{text}` starts with `{starts_with}`");
    }

    /// The element `id` was written in the line `marker`.
    #[track_caller]
    pub fn assert_node(&self, surface: &ReactiveSurface, id: NodeId, marker: &str, text: &str) {
        self.assert_at(&surface.origin_of(id, false).place.unwrap(), marker, text);
    }

    /// The value of `field` on `id` was written in the line `marker`.
    #[track_caller]
    pub fn assert_field<T: NvTable>(
        &self,
        surface: &ReactiveSurface,
        id: NodeId,
        field: &str,
        marker: &str,
        text: &str,
    ) {
        self.assert_at(&places::<T>(&surface.origin_of(id, true), field)[0], marker, text);
    }

    /// Every value on `id` was written in the line `marker`.
    #[track_caller]
    pub fn assert_all_fields(&self, surface: &ReactiveSurface, id: NodeId, marker: &str) {
        let origin = surface.origin_of(id, true);
        assert!(!origin.fields.is_empty(), "{marker}: nothing is set");
        for field in &origin.fields {
            let place = &field.places[0];
            assert_eq!((place.file.as_str(), place.line), (self.file, self.line_of(marker)), "{}", field.field);
        }
    }
}

pub fn mount<V: View + 'static>(root: impl FnOnce() -> V + 'static) -> ReactiveSurface {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, root);
    surface.reconcile(FrameId(1));
    surface
}

#[track_caller]
pub fn node(surface: &ReactiveSurface, test_id: &str) -> NodeId {
    let store = surface.store();
    store
        .live_nodes()
        .find(|&id| store.try_row::<DebugId>(id).is_some_and(|r| r.test_id() == test_id))
        .unwrap_or_else(|| panic!("no node `{test_id}`"))
}

#[track_caller]
pub fn text(surface: &ReactiveSurface, content: &str) -> NodeId {
    let store = surface.store();
    store
        .live_nodes()
        .find(|&id| store.try_row::<TextContent>(id).is_some_and(|r| r.text() == content))
        .unwrap_or_else(|| panic!("no text `{content}`"))
}

#[track_caller]
pub fn places<T: NvTable>(origin: &NodeOrigin, field: &str) -> Vec<SourcePlace> {
    origin
        .fields
        .iter()
        .find(|f| f.table == T::DESC.key.0 && f.field == field)
        .unwrap_or_else(|| panic!("nothing set {}.{field}", T::DESC.name))
        .places
        .clone()
}
