use nativeview_abi::ColorScheme;
use nativeview_backend_tui::TuiBackend;
use nativeview_blur::{BlurMaterial, BlurSurface};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{Layout, Position, Visual};

fn setup_blur_over_split_backdrop(
    material: BlurMaterial,
    intensity: f32,
    tint: Option<Rgba>,
) -> (NodeStore, ChangeSet, NodeId) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let blur_node;
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(16.0 * 8.0))
            .height(Length::points(6.0 * 16.0));

        // Left half vivid red, right half vivid blue.
        let left = tx.create();
        tx.edit::<Layout>(left)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(8.0 * 8.0))
            .height(Length::points(6.0 * 16.0));
        tx.edit::<Visual>(left).background(Rgba::rgb(220, 40, 40));

        let right = tx.create();
        tx.edit::<Layout>(right)
            .position(Position::Absolute)
            .inset_left(Length::points(8.0 * 8.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(8.0 * 8.0))
            .height(Length::points(6.0 * 16.0));
        tx.edit::<Visual>(right).background(Rgba::rgb(40, 80, 220));

        blur_node = tx.create();
        tx.edit::<Layout>(blur_node)
            .position(Position::Absolute)
            .inset_left(Length::points(4.0 * 8.0))
            .inset_top(Length::points(1.0 * 16.0))
            .width(Length::points(8.0 * 8.0))
            .height(Length::points(4.0 * 16.0));
        tx.edit::<BlurSurface>(blur_node)
            .material(material)
            .intensity(intensity)
            .tint(tint);

        tx.set_children(NodeId::ROOT, &[left, right, blur_node]);
        tx.commit_into(&mut changes);
    }
    (store, changes, blur_node)
}

#[test]
fn blurs_seam_across_underlying_cells_and_applies_dark_vs_light_frost() {
    let (store, changes, _) = setup_blur_over_split_backdrop(
        BlurMaterial::Regular,
        1.0,
        Some(Rgba::new(255, 255, 255, 32)),
    );

    let mut dark_backend = TuiBackend::new(16, 6);
    dark_backend.set_color_scheme(ColorScheme::Dark);
    crate::register_on(&mut dark_backend);
    dark_backend.commit(&store, &changes).expect("commit");
    dark_backend.paint_with_store(&store);

    // At the seam (x=7 red side, x=8 blue side inside blur box y=2), spatial blur mixes R and B.
    let seam_left = dark_backend.grid().cell_bg_rgba(7, 2);
    let outside_red = dark_backend.grid().cell_bg_rgba(1, 2);
    assert!(
        seam_left.b > outside_red.b + 10,
        "blur should blend blue across seam into red side: seam={seam_left:?}, outside={outside_red:?}"
    );
    assert!(
        seam_left.r < outside_red.r,
        "dark frosted blur should dim/desaturate red: seam={seam_left:?}, outside={outside_red:?}"
    );

    // Light mode frosting produces a brighter backdrop than dark mode.
    let mut light_backend = TuiBackend::new(16, 6);
    light_backend.set_color_scheme(ColorScheme::Light);
    crate::register_on(&mut light_backend);
    light_backend.commit(&store, &changes).expect("commit");
    light_backend.paint_with_store(&store);

    let light_seam = light_backend.grid().cell_bg_rgba(7, 2);
    let dark_sum = u16::from(seam_left.r) + u16::from(seam_left.g) + u16::from(seam_left.b);
    let light_sum = u16::from(light_seam.r) + u16::from(light_seam.g) + u16::from(light_seam.b);
    assert!(
        light_sum > dark_sum + 80,
        "light frost ({light_seam:?}) should be noticeably brighter than dark frost ({seam_left:?})"
    );
}

#[test]
fn zero_intensity_no_tint_is_noop_and_tint_only_blends() {
    let (store, changes, _) = setup_blur_over_split_backdrop(BlurMaterial::Regular, 0.0, None);
    let mut backend = TuiBackend::new(16, 6);
    crate::register_on(&mut backend);
    backend.commit(&store, &changes).expect("commit");
    backend.paint_with_store(&store);
    assert_eq!(backend.grid().cell_bg_rgba(7, 2), backend.grid().cell_bg_rgba(1, 2));

    let (t_store, t_changes, _) = setup_blur_over_split_backdrop(
        BlurMaterial::Regular,
        0.0,
        Some(Rgba::new(0, 255, 0, 128)),
    );
    let mut t_backend = TuiBackend::new(16, 6);
    crate::register_on(&mut t_backend);
    t_backend.commit(&t_store, &t_changes).expect("commit");
    t_backend.paint_with_store(&t_store);
    let tinted = t_backend.grid().cell_bg_rgba(7, 2);
    assert!(tinted.g > 100, "zero-intensity tint-only should still blend green tint: {tinted:?}");
}
