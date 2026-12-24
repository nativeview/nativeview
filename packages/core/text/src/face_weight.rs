//! The weight a font family can give when it is asked for one it does not have.

use cosmic_text::fontdb;
use cosmic_text::skrifa::{FontRef, MetadataProvider, Tag};
use cosmic_text::{Attrs, Family, Style, Weight};

use crate::cache::sanitize_font_weight;
use crate::fallback::FontSystemSlot;

/// The weight to ask for per `(weight, style)` and family, valid for a database of `faces` faces.
#[derive(Default)]
pub(crate) struct FaceWeights {
    faces: usize,
    found: Vec<((u16, Style), String, u16)>,
}

/// Whether the face is a variable one that can take on `weight`.
fn covers_weight(db: &fontdb::Database, face: fontdb::ID, weight: u16) -> bool {
    let covers = db.with_face_data(face, |data, index| {
        let axes = FontRef::from_index(data, index).ok()?.axes();
        let axis = axes.get_by_tag(Tag::new(b"wght"))?;
        Some((axis.min_value()..=axis.max_value()).contains(&f32::from(weight)))
    });
    covers.flatten() == Some(true)
}

impl FontSystemSlot {
    /// The attributes of text in `family`, `weight`, and `style`: every shaping path starts here.
    ///
    /// The weight is the nearest one the family has, as CSS chooses it (Fonts Level 4, § 5.2).
    /// `cosmic-text` itself would leave the family for a foreign one that has exactly this weight.
    pub(crate) fn attrs<'a>(&self, family: Family<'a>, weight: u16, style: Style) -> Attrs<'a> {
        let weight = self.face_weight(&family, sanitize_font_weight(weight), style);
        Attrs::new()
            .family(family)
            .weight(Weight(weight))
            .style(style)
    }

    fn face_weight(&self, family: &Family<'_>, weight: u16, style: Style) -> u16 {
        let db = self.fs.db();
        let name = db.family_name(family);
        let mut known = self.face_weights.borrow_mut();
        // A font loaded since may have what was missing; a rebound generic has another name.
        if known.faces != db.len() {
            known.faces = db.len();
            known.found.clear();
        }
        let hit = known
            .found
            .iter()
            .find(|f| f.0 == (weight, style) && f.1 == name);
        if let Some(found) = hit {
            return found.2;
        }
        let query = fontdb::Query {
            families: &[Family::Name(name)],
            weight: Weight(weight),
            stretch: fontdb::Stretch::Normal,
            style,
        };
        let face = db.query(&query).and_then(|id| db.face(id));
        let nearest = match face {
            Some(face) if face.weight.0 != weight && !covers_weight(db, face.id, weight) => {
                face.weight.0
            }
            _ => weight,
        };
        known
            .found
            .push(((weight, style), name.to_owned(), nearest));
        nearest
    }
}
