//! Grid clustering in projected world coordinates.
use super::{
    MAX_ZOOM, MIN_ZOOM, TILE_SIZE_PX, WorldPoint, project_lat_lon, unproject_world,
    validate_lat_lon,
};
use nativeview_abi::NvModStatus;
use std::collections::HashMap;

/// Projected centroid of the input positions in one cell.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cluster {
    pub latitude: f64,
    pub longitude: f64,
    pub count: usize,
}

/// Group points in input order. The grid wraps with a cell centred on the date line.
/// Cell size is in logical pixels and rounded up to divide the world evenly.
pub fn cluster_points(
    points: &[(f64, f64)],
    zoom: f64,
    cell_px: f64,
) -> Result<Vec<Cluster>, NvModStatus> {
    if !(MIN_ZOOM..=MAX_ZOOM).contains(&zoom) || !cell_px.is_finite() || cell_px < 1. {
        return Err(NvModStatus::InvalidArg);
    }
    let world = TILE_SIZE_PX * zoom.exp2();
    let cells = (world / cell_px).floor().max(1.) as u32;
    let size = world / f64::from(cells);
    let mut indices = HashMap::new();
    let mut sums: Vec<(WorldPoint, usize)> = Vec::new();
    for &(lat, lon) in points {
        validate_lat_lon(lat, lon)?;
        let mut point = project_lat_lon(lat, lon, zoom)?;
        let col = (point.x / size).round() as u32;
        if col == cells {
            point.x -= world;
        }
        let row = ((point.y / size).floor() as u32).min(cells - 1);
        let index = *indices.entry((col % cells, row)).or_insert_with(|| {
            sums.push((WorldPoint { x: 0., y: 0. }, 0));
            sums.len() - 1
        });
        let (sum, n) = &mut sums[index];
        sum.x += point.x;
        sum.y += point.y;
        *n += 1;
    }
    sums.into_iter()
        .map(|(sum, count)| {
            let (latitude, longitude) = unproject_world(
                WorldPoint {
                    x: sum.x / count as f64,
                    y: sum.y / count as f64,
                },
                zoom,
            )?;
            Ok(Cluster {
                latitude,
                longitude,
                count,
            })
        })
        .collect()
}
