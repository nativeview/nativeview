use super::*;

fn edges(d: &str, x: f32, size: f32) -> Vec<Edge> {
    let shape = BoxShape::from_svg_path(d);
    let rect = LayoutRect { x, y: 0., width: size, height: size };
    let mut edges = Vec::new();
    classify_edges(&mut edges, Contour::new(rect, &shape, 0.));
    edges
}

#[test]
fn closing_gaps_on_a_one_pixel_icon_are_real_edges() {
    for gap in ["0.0001", "0.001"] {
        let edges = edges(&format!("M0 0H1V1H0V{gap}Z"), 0., 1.);
        assert_eq!(edges.len(), 5);
        assert_eq!(edges[4].b, edges[0].a);
        assert_eq!(edges[4].normal, (1., 0.));
    }
}

#[test]
fn relative_bow_ties_point_into_the_filled_face_at_every_origin() {
    let mut seed = 7u32;
    let mut hundredths = |lo: u32, span: u32| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        f64::from(lo + (seed >> 8) % span) / 100.
    };
    let mut failures = [0; 6];
    for _ in 0..4000 {
        let (x, y) = (hundredths(0, 1000), hundredths(0, 1000));
        let (a, b) = (hundredths(3500, 4000), hundredths(3500, 4000));
        let d = format!("m{x} {y}l{a} {b}l{a} {b}v-{:.2}l-{a} {b}l-{a} {b}z", 2. * b);
        for (i, origin) in [0., 8., 16., 1100., 2500., 20_000.].into_iter().enumerate() {
            let edges = edges(&d, origin, 160.);
            // Discard any microscopic pieces split off by a near-endpoint intersection.
            let mut large = edges.iter().filter(|e| (e.b.1 - e.a.1).abs() > 1.);
            let normals = [(-1., 1.), (1., -1.), (-1., 0.), (1., 1.), (-1., -1.), (1., 0.)];
            for sign in normals {
                let (nx, ny) = large.next().expect("one edge per side of each lobe").normal;
                if (nx * sign.0 <= 0.) || (sign.1 != 0. && ny * sign.1 <= 0.) {
                    failures[i] += 1;
                    break;
                }
            }
        }
    }
    assert_eq!(failures, [0; 6], "misclassified bow-ties by origin");
}
