use super::*;
use nativeview_store::{ChangeSet, NodeId, NodeStore};

#[test]
fn image_table_wire_layout_and_roundtrip() {
    assert_eq!(Image::DESC.name, "nv.image");
    assert_eq!(Image::DESC.key, Key64::of("nv.image"));
    assert_eq!(Image::DESC.words(), 19, "Image must stay 19 words (76 bytes)");
    assert_eq!(ImageSrc::KIND, Key64::of("nv.res.image_src"));

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let n = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        let src = ImageSrc::Url("https://example.com/a.png".into());
        tx.edit::<Image>(n)
            .src(Some(&src))
            .alt("logo")
            .fit(ImageFit::Contain)
            .intrinsic_width(Some(320))
            .intrinsic_height(Some(180));
        tx.commit_into(&mut changes);
        n
    };
    let row = store.try_row::<Image>(n).expect("image row");
    assert_eq!(row.fit(), ImageFit::Contain);
    assert_eq!(row.framing(), Framing::new(ImageFit::Contain));
    assert_eq!(row.sampling(), ImageSampling::Auto);
    assert_eq!(row.intrinsic_width(), Some(320));
    assert_eq!(row.intrinsic_height(), Some(180));
    assert_eq!(row.alt(), "logo");
    assert_eq!(
        store.resource::<ImageSrc>(row.src()),
        Some(ImageSrcView::Url("https://example.com/a.png"))
    );

    for mode in [
        ImageSampling::Nearest,
        ImageSampling::Linear,
        ImageSampling::High,
        ImageSampling::Auto,
    ] {
        let mut tx = store.tx();
        tx.edit::<Image>(n).sampling(mode);
        tx.commit_into(&mut changes);
        let updated = store.try_row::<Image>(n).expect("updated row");
        assert_eq!(updated.sampling(), mode);
        assert_eq!(updated.fit(), ImageFit::Contain);
    }

    let cropped = Framing::new(ImageFit::Cover)
        .with_position(ObjectPosition::new(0.2, 0.8))
        .with_view_box(ViewBox::from_px(10.0, 20.0, 30.0, 40.0, 320.0, 180.0));
    let mut tx = store.tx();
    tx.edit::<Image>(n).framing(cropped);
    tx.commit_into(&mut changes);
    let row = store.try_row::<Image>(n).expect("cropped row");
    assert_eq!(row.framing(), cropped);
    assert_eq!(row.sampling(), ImageSampling::Auto, "framing leaves other fields alone");
}

#[test]
fn image_src_flat_resource_validates_tags_padding_and_utf8() {
    let mut words = Vec::new();
    assert!(ImageSrc::EncodedBytes(Arc::from(&b"\x89PNG\r\n"[..])).write_words(&mut words));
    assert!(ImageSrc::validate(&words));

    // Unknown tag rejected.
    let mut bad_tag = words.clone();
    bad_tag[0] = 2;
    assert!(!ImageSrc::validate(&bad_tag));

    // Empty rejected.
    assert!(!ImageSrc::validate(&[]));

    // Invalid UTF-8 in URL rejected.
    let bad_utf8 = vec![0u32, 2u32, 0x0000_FFFFu32];
    assert!(!ImageSrc::validate(&bad_utf8));
}

#[test]
fn image_src_from_string_and_str() {
    assert_eq!(
        ImageSrc::from("https://example.com/x.png"),
        ImageSrc::Url("https://example.com/x.png".into())
    );
    assert_eq!(
        ImageSrc::from(String::from("asset://icon.png")),
        ImageSrc::Url("asset://icon.png".into())
    );
}

#[test]
fn image_row_write_covers_tint_dims_fit_sampling_encoded_and_empty_url() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (n_encoded, n_empty) = {
        let mut tx = store.tx();
        let n_encoded = tx.create();
        let n_empty = tx.create();
        tx.set_children(NodeId::ROOT, &[n_encoded, n_empty]);

        let encoded_row = ImageValue {
            src: Some(ImageSrc::EncodedBytes(Arc::from(&b"\x89PNG\r\n\x1a\n"[..]))),
            alt: "badge".into(),
            fit: ImageFit::ScaleDown,
            sampling: ImageSampling::Nearest,
            tint: Some(Rgba::new(0x11, 0x22, 0x33, 0xCC)),
            intrinsic_width: Some(48),
            intrinsic_height: Some(32),
            ..ImageValue::default()
        }
        .with_framing(
            Framing::new(ImageFit::ScaleDown)
                .with_position(ObjectPosition::BOTTOM_RIGHT)
                .with_view_box(ViewBox::grid_cell(4, 2, 1, 1)),
        );
        encoded_row.write(&mut tx, n_encoded);

        let empty_row = ImageValue {
            src: Some(ImageSrc::Url(String::new())),
            alt: String::new(),
            fit: ImageFit::None,
            sampling: ImageSampling::High,
            tint: None,
            intrinsic_width: None,
            intrinsic_height: None,
            ..ImageValue::default()
        };
        empty_row.write(&mut tx, n_empty);

        tx.commit_into(&mut changes);
        (n_encoded, n_empty)
    };

    let enc = store.try_row::<Image>(n_encoded).expect("encoded image row");
    assert_eq!(enc.alt(), "badge");
    assert_eq!(
        enc.framing(),
        Framing::new(ImageFit::ScaleDown)
            .with_position(ObjectPosition::BOTTOM_RIGHT)
            .with_view_box(ViewBox::new(0.25, 0.5, 0.25, 0.5))
    );
    let plain = store.try_row::<Image>(n_empty).expect("empty image row");
    assert_eq!(plain.framing(), Framing::new(ImageFit::None), "defaults frame the whole image, centered");
    assert_eq!(enc.fit(), ImageFit::ScaleDown);
    assert_eq!(enc.sampling(), ImageSampling::Nearest);
    assert_eq!(enc.tint(), Some(Rgba::new(0x11, 0x22, 0x33, 0xCC)));
    assert_eq!(enc.intrinsic_width(), Some(48));
    assert_eq!(enc.intrinsic_height(), Some(32));
    assert_eq!(
        read_image_src(&store, enc.src()),
        Some(ImageSrcView::EncodedBytes(&b"\x89PNG\r\n\x1a\n"[..]))
    );

    let empty = store.try_row::<Image>(n_empty).expect("empty url image row");
    assert_eq!(empty.alt(), "");
    assert_eq!(empty.fit(), ImageFit::None);
    assert_eq!(empty.sampling(), ImageSampling::High);
    assert_eq!(empty.tint(), None);
    assert_eq!(empty.intrinsic_width(), None);
    assert_eq!(empty.intrinsic_height(), None);
    assert_eq!(read_image_src(&store, empty.src()), Some(ImageSrcView::Url("")));

    // Clearing `src` to `None` clears the resource slot cleanly.
    let mut tx = store.tx();
    ImageValue::default().write(&mut tx, n_empty);
    tx.commit_into(&mut changes);
    let cleared = store.try_row::<Image>(n_empty).expect("cleared row");
    assert_eq!(read_image_src(&store, cleared.src()), None);
}

#[test]
fn resource_owned_shared_bytes_handles_520_delayed_reads_moves_replacement_and_auto_drop() {
    let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
    let (mut nodes, mut ptrs, mut weaks) = (
        Vec::with_capacity(520),
        Vec::with_capacity(520),
        Vec::with_capacity(520),
    );
    {
        let mut tx = store.tx();
        for i in 0..520u32 {
            let mut payload = vec![0x89, b'P', b'N', b'G', 0, 0, 0, 0];
            payload.extend_from_slice(&i.to_le_bytes());
            let arc: Arc<[u8]> = Arc::from(payload);
            ptrs.push(Arc::as_ptr(&arc) as *const u8 as usize);
            weaks.push(Arc::downgrade(&arc));
            let n = tx.create();
            tx.edit::<Image>(n).src(Some(&ImageSrc::EncodedBytes(arc)));
            nodes.push(n);
        }
        tx.set_children(NodeId::ROOT, &nodes);
        tx.commit_into(&mut changes);
    }
    let mut moved = store;
    for (i, &n) in nodes.iter().enumerate() {
        let shared = read_image_src_shared(&moved, moved.try_row::<Image>(n).unwrap().src()).unwrap();
        assert_eq!(shared.as_slice().as_ptr() as usize, ptrs[i]);
    }
    {
        let mut tx = moved.tx();
        tx.edit::<Image>(nodes[0]).src(None);
        tx.commit_into(&mut changes);
    }
    assert_eq!(weaks[0].strong_count(), 0);
    assert_eq!(weaks[1].strong_count(), 1);

    // One caller Arc shared across two distinct stores + in-place store replacement + overwrite.
    let shared: Arc<[u8]> = Arc::from(&b"\x89PNG\r\n\x1a\nshared-two-stores"[..]);
    let shared_ptr = Arc::as_ptr(&shared) as *const u8 as usize;
    let shared_weak = Arc::downgrade(&shared);
    let (mut store_a, mut store_b) = (NodeStore::new(), NodeStore::new());
    let write_one = |s: &mut NodeStore, ch: &mut ChangeSet, bytes: Arc<[u8]>| {
        let mut tx = s.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Image>(n).src(Some(&ImageSrc::EncodedBytes(bytes)));
        tx.commit_into(ch);
        n
    };
    let na = write_one(&mut store_a, &mut changes, Arc::clone(&shared));
    let nb = write_one(&mut store_b, &mut changes, shared);
    assert_eq!(
        read_image_src_shared(&store_a, store_a.try_row::<Image>(na).unwrap().src())
            .unwrap()
            .as_slice()
            .as_ptr() as usize,
        shared_ptr
    );
    assert_eq!(
        read_image_src_shared(&store_b, store_b.try_row::<Image>(nb).unwrap().src())
            .unwrap()
            .as_slice()
            .as_ptr() as usize,
        shared_ptr
    );

    // In-place replacement (`*store_a = NodeStore::new()`) isolates stores & releases old Arc.
    store_a = NodeStore::new();
    let other: Arc<[u8]> = Arc::from(&b"\x89PNG\r\n\x1a\nreplaced-store"[..]);
    let other_ptr = Arc::as_ptr(&other) as *const u8 as usize;
    let na2 = write_one(&mut store_a, &mut changes, other);
    let got = read_image_src_shared(&store_a, store_a.try_row::<Image>(na2).unwrap().src()).unwrap();
    assert_eq!(got.as_slice().as_ptr() as usize, other_ptr);
    assert_eq!(got.as_slice(), &b"\x89PNG\r\n\x1a\nreplaced-store"[..]);

    drop(store_b);
    assert_eq!(shared_weak.strong_count(), 0);
    drop(moved);
    assert_eq!(weaks[1].strong_count(), 0);
}
