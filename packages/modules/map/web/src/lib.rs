//! MapLibre web view with geographic child views and a server-rendered location link.
use nativeview_abi::{BinValueView, BinWriter, DecodeError};
use nativeview_linking::LinkValue;
use nativeview_map::{MapCamera, MapPadding, MapSource};
use nativeview_native_component::{Callback, NativeComponentView, TypedStyle};
use nativeview_view::{
    ChildTarget, ChildrenFn, MountCx, Node, Prop, Text, View, component, table_value,
};

#[cfg(target_arch = "wasm32")]
mod browser;

struct Surface(NativeComponentView);
impl View for Surface {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        nativeview_backend_web::register_lazy_web_systems(cx, "nv-map", |registry| {
            nativeview_native_component_web::ensure_registered(registry);
            nativeview_linking_web::register_linking_web_tables(registry);
        });
        #[cfg(target_arch = "wasm32")]
        browser::setup();
        self.0.mount(cx, target);
    }
}

/// Geographic position of a tap or long press, in degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MapPoint {
    pub latitude: f64,
    pub longitude: f64,
}

/// Camera and gesture origin reported by the host.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MapMovement {
    pub camera: MapCamera,
    pub by_hand: bool,
}

fn movement(bytes: &[u8]) -> Option<MapMovement> {
    let array = BinValueView::parse(bytes).ok()?;
    let number = |i| array.array_at(i)?.as_f64();
    let camera = MapCamera {
        center_lat: number(0)?,
        center_lon: number(1)?,
        zoom: number(2)?,
        bearing_deg: number(3)?,
        pitch_deg: number(4)?,
    };
    camera.validate().ok()?;
    Some(MapMovement {
        camera,
        by_hand: number(5)? != 0.,
    })
}
fn point(bytes: &[u8]) -> Option<MapPoint> {
    let camera = movement(bytes)?.camera;
    Some(MapPoint {
        latitude: camera.center_lat,
        longitude: camera.center_lon,
    })
}

/// Mount a map with a controlled camera. User gestures persist across unrelated commits.
#[component]
pub fn Map(
    camera: Prop<MapCamera>,
    #[prop(default)] source: Prop<MapSource>,
    #[prop(default)] padding: Prop<MapPadding>,
    #[prop(default)] duration_ms: Prop<u32>,
    #[prop(default)] buildings: Prop<bool>,
    #[prop(default)] heat: Prop<bool>,
    #[prop(default)] geojson: Prop<std::sync::Arc<str>>,
    #[prop(optional, strip_option, into)] on_moved: Option<Callback<MapMovement>>,
    #[prop(optional, strip_option, into)] on_idle: Option<Callback<MapMovement>>,
    #[prop(optional, strip_option, into)] on_tap: Option<Callback<MapPoint>>,
    #[prop(optional, strip_option, into)] on_long_press: Option<Callback<MapPoint>>,
    #[prop(default = TypedStyle::col().width_pct(100.).height_px(320.))] style: Prop<TypedStyle>,
    children: ChildrenFn,
) -> impl View {
    let camera = camera.into_copy();
    let fallback = ChildrenFn::new(move || {
        let url = Prop::Derived(Box::new(move || {
            let c = camera.get();
            LinkValue::new(format!(
                "https://www.openstreetmap.org/#map={}/{}/{}",
                c.zoom, c.center_lat, c.center_lon
            ))
        }));
        let link = Node::new()
            .with(table_value::<LinkValue, _>(url))
            .child(Text(move || {
                let c = camera.get();
                format!("{:.5}°, {:.5}°", c.center_lat, c.center_lon)
            }));
        (link, children.call())
    });
    #[cfg(target_arch = "wasm32")]
    let data = browser::Data::default();
    #[cfg(not(target_arch = "wasm32"))]
    let _ = geojson;
    let surface = NativeComponentView::new(nativeview_map::MAP_VIEW_COMPONENT, move || {
        let c = camera.get();
        c.validate()
            .map_err(|_| DecodeError::OutOfRange("camera"))?;
        let p = padding.get();
        if [p.left, p.right, p.top, p.bottom]
            .iter()
            .any(|v| !v.is_finite() || *v < 0.)
        {
            return Err(DecodeError::OutOfRange("padding"));
        }
        let mut w = BinWriter::new();
        w.map(|m| {
            let source = source.get();
            m.key("lightStyle").str(&source.style_url(false));
            m.key("darkStyle").str(&source.style_url(true));
            m.key("openMapTiles")
                .bool(matches!(source, MapSource::OpenFreeMap));
            match &source {
                MapSource::Style { credit, .. } => m.key("credit").str(credit),
                MapSource::VersaTiles(root) => m.key("versatiles").str(root),
                MapSource::OpenFreeMap => m.key("openFreeMap").bool(true),
            };
            c.write_props(m);
            m.key("left").f64(p.left);
            m.key("right").f64(p.right);
            m.key("top").f64(p.top);
            m.key("bottom").f64(p.bottom);
            m.key("duration").f64(f64::from(duration_ms.get()));
            m.key("buildings").bool(buildings.get());
            m.key("heat").bool(heat.get());
            #[cfg(target_arch = "wasm32")]
            m.key("dataId").f64(f64::from(data.set(geojson.get())));
        });
        w.finish()
    })
    .style(style.into_copy())
    .children(fallback)
    .on_payload("moved", on_moved, movement)
    .on_payload("idle", on_idle, movement)
    .on_payload("tap", on_tap, point)
    .on_payload("longpress", on_long_press, point);
    Surface(surface)
}

/// Anchor ordinary child views at a geographic coordinate.
#[component]
pub fn Marker(latitude: Prop<f64>, longitude: Prop<f64>, children: ChildrenFn) -> impl View {
    NativeComponentView::new("nv-map-marker", move || {
        let lat = latitude.get();
        let lon = longitude.get();
        if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
            return Err(DecodeError::OutOfRange("marker"));
        }
        let mut w = BinWriter::new();
        w.map(|m| {
            m.key("latitude").f64(lat);
            m.key("longitude").f64(lon);
        });
        w.finish()
    })
    .style(TypedStyle::col().position_absolute())
    .children(children)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_invalid_event_coordinates_and_missing_fields() {
        assert_eq!(movement(&[]), None);
        for (lat, expected) in [(0., true), (f64::NAN, false), (91., false)] {
            let mut writer = BinWriter::new();
            writer.array(|array| {
                for n in [lat, 179., 3., 5., 12., 1.] {
                    array.item().f64(n);
                }
            });
            let bytes = writer.finish().unwrap();
            assert_eq!(
                movement(&bytes).is_some_and(|event| event.by_hand),
                expected
            );
            assert_eq!(point(&bytes).is_some(), expected);
            assert_eq!(point(&bytes[..bytes.len() - 1]), None);
        }
    }
}
