//! Pictures on cards and beside names.

use nativeview_image::{Image, ImageSrcView, read_image_src};
use nativeview_tables::tables::Visual;

use super::*;

/// Deals with the address of a picture.
fn with_photos() -> Schema {
    let mut fields = deals().fields().to_vec();
    fields.push(Field::new("photo", FieldType::Text));
    Schema::new("deals", fields).expect("the fields have different ids")
}

fn roles(roles: &[(&str, &str)], fields: &[&str]) -> ViewSpec {
    let mut spec = seeing(fields);
    spec.layout.roles = roles.iter().map(|(role, field)| ((*role).to_owned(), (*field).to_owned())).collect();
    spec
}

fn photos(spec: ViewSpec, width: f32) -> Phone {
    let mut gallery = drawn(width, with_photos(), spec, english(), CollectionLook::default());
    gallery.act(|table| table.set(&"a".into(), "photo", &text(PHOTO)));
    gallery.settle();
    gallery
}

const PHOTO: &str = "https://example.com/a.jpg";

impl Sheet {
    /// What people see in something: the addresses of its pictures, and its texts.
    pub(in super::super) fn pictures_and_texts(&self, id: &str) -> (Vec<String>, Vec<String>) {
        let store = self.surface.store();
        let (mut pictures, mut texts) = (Vec::new(), Vec::new());
        let mut nodes = vec![self.node(id)];
        while let Some(node) = nodes.pop() {
            if let Some(image) = store.try_row::<Image>(node)
                && let Some(ImageSrcView::Url(address)) = read_image_src(store, image.src())
            {
                pictures.push(address.to_owned());
            }
            let children = store.children(node);
            if children.is_empty() {
                texts.push(subtree_text(store, node, TextScope::All));
            }
            nodes.extend(children.iter().rev());
        }
        texts.retain(|text| !text.is_empty());
        (pictures, texts)
    }
}

fn card(gallery: &Phone, at: usize) -> (Vec<String>, Vec<String>) {
    gallery.pictures_and_texts(&format!("deals-line-{at}"))
}

#[test]
fn a_view_names_the_field_with_the_picture() {
    let gallery = photos(roles(&[("cover", "photo")], &["title", "photo", "amount"]), 1_000.0);
    // The picture, and not its address.
    assert_eq!(card(&gallery, 0), (vec![PHOTO.to_owned()], strings(&["A", "10"])));
    // A card without one has the initials there, and its name is next to that of the others.
    let (pictures, texts) = card(&gallery, 1);
    assert_eq!((pictures, &texts[..2]), (Vec::new(), &strings(&["B", "B"])[..]));
    let title = |at: usize| gallery.rect_of(*gallery.find_all(&format!("deals-card-{at}"), ["A", "B"][at]).last().expect("a name"));
    assert_eq!(title(0).y, title(1).y);
    let heights = [0, 1].map(|at| gallery.rect(&format!("deals-ground-{at}")).height);
    assert!(heights[0] > 232.0 / 2.0 + 30.0 && heights[0] == heights[1], "{heights:?}");
    // The record says what it is. Nobody has said what is in the picture.
    assert!(gallery.html().contains("data-slot=\"collection-cover\" aria-hidden=\"true\""));
    assert_eq!(gallery.labels()[0], "A, Amount 10");
}

#[test]
fn a_view_without_a_field_for_it_has_no_pictures() {
    for spec in [seeing(&["title"]), roles(&[("cover", "gone")], &["title"])] {
        let gallery = photos(spec, 1_000.0);
        assert!(!gallery.html().contains("collection-cover"));
        assert!(gallery.rect("deals-card-0").height < 80.0);
    }
}

/// A picture has a greatest height. It fills the width of its card also then.
#[test]
fn a_picture_is_as_wide_as_its_card() {
    for width in [300.0, 484.0, 1_000.0] {
        let gallery = photos(roles(&[("cover", "photo")], &["title"]), width);
        let store = gallery.surface.store();
        let mut nodes = vec![gallery.node("deals-line-0")];
        let picture = loop {
            let node = nodes.pop().expect("a picture");
            if store.try_row::<Image>(node).is_some() {
                break gallery.rect_of(node);
            }
            nodes.extend(store.children(node));
        };
        let card = gallery.rect("deals-ground-0");
        assert!(picture.height <= 220.5 && (card.width - 2.0 - picture.width).abs() < 1.0, "{width}: {picture:?} {card:?}");
        assert!(width != 484.0 || card.width > 442.0, "the limit is reached: {card:?}");
    }
}

#[test]
fn a_round_picture_is_beside_the_name() {
    for kind in ["gallery", "list", "board"] {
        let mut spec = roles(&[("avatar", "photo")], &["title", "photo", "amount"]);
        spec.groups = vec![Group::new("stage")];
        spec.layout.kind = kind.to_owned();
        let mut sheet = Phone::on(
            Some(screen(1_000.0, 700.0)), Theme::LIGHT, with_photos(), spec, english(), CollectionLook::default(),
        );
        sheet.act(|table| table.set(&"a".into(), "photo", &text(PHOTO)));
        sheet.settle();
        // The initials are there until the picture is.
        let ((pictures, a), (none, b)) = (card(&sheet, 1), card(&sheet, 2));
        assert_eq!((pictures, &a[..2]), (vec![PHOTO.to_owned()], &strings(&["A", "A"])[..]), "{kind}");
        assert_eq!((none, &b[..2]), (Vec::new(), &strings(&["B", "B"])[..]), "{kind}");
        assert!(a.iter().all(|text| !text.contains("https")), "{kind}");
    }
}

/// What is in it is no address, and nothing is looked for there.
#[test]
fn only_a_text_can_be_the_address_of_a_picture() {
    for field in ["amount", "owner", "stage"] {
        let gallery = photos(roles(&[("cover", field)], &["title"]), 1_000.0);
        let (pictures, texts) = card(&gallery, 0);
        assert_eq!((pictures, texts), (Vec::new(), strings(&["A", "A"])), "{field}");
    }
}

/// Then nobody has to have a picture, and everybody has a face.
#[test]
fn the_name_itself_makes_initials() {
    let mut gallery = photos(roles(&[("avatar", "title")], &["title"]), 1_000.0);
    gallery.act(|table| table.set(&"a".into(), "title", &text("Harbour bridge")));
    gallery.settle();
    assert_eq!(card(&gallery, 0), (Vec::new(), strings(&["HB", "Harbour bridge"])));
    let ground = |(at, initials): (usize, &str)| {
        let store = gallery.surface.store();
        let name = gallery.find_all(&format!("deals-card-{at}"), initials)[0];
        store.try_row::<Visual>(store.parent(name).expect("a circle")).map(|row| row.background())
    };
    let grounds: Vec<_> = [(0, "HB"), (1, "B"), (2, "C"), (3, "D"), (4, "E")].map(ground).into();
    assert!(grounds.iter().any(|ground| *ground != grounds[0]), "people know somebody by the colour, too: {grounds:?}");
}

#[test]
fn an_app_draws_the_pictures_itself() {
    let mut spec = roles(&[("cover", "stage")], &["title"]);
    spec.layout.kind = "gallery".to_owned();
    let sheet = Sheet::on(Some(screen(1_000.0, 700.0)), deals(), spec, |table| {
        let drawn = Column::new("stage").render(|cell: CellContext| {
            let name = cell.value().as_str().unwrap_or_default().to_owned();
            nativeview_view::Node::new().test_id(format!("drawn-{}-{name}", cell.record.as_str())).into_any_view()
        });
        CollectionView::builder().table(table).test_id("deals").columns(vec![drawn]).build().into_any_view()
    });
    let mut gallery = Phone::from(sheet);
    gallery.settle();
    assert!(gallery.has("drawn-a-lead") && gallery.has("drawn-c-won"));
    gallery.act(|table| table.set(&"a".into(), "stage", &EntityValue::Null));
    gallery.settle();
    assert!(!gallery.has("drawn-a-lead"), "without a value, there is nothing to draw");
}

fn strings(texts: &[&str]) -> Vec<String> {
    texts.iter().map(|text| (*text).to_owned()).collect()
}

impl Phone {
    /// The nodes with this text below another one, in the order in which people read them.
    fn find_all(&self, below: &str, text: &str) -> Vec<NodeId> {
        let store = self.surface.store();
        let (mut found, mut nodes) = (Vec::new(), vec![self.node(below)]);
        while let Some(node) = nodes.pop() {
            if store.children(node).is_empty() && subtree_text(store, node, TextScope::All) == text {
                found.push(node);
            }
            nodes.extend(store.children(node).iter().rev());
        }
        found
    }
}
