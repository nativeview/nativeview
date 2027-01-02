use nativeview_map::MapSource;
#[test]
fn each_source_owns_both_styles() {
    let source = MapSource::versatiles("https://maps.example.org/tiles/");
    assert_eq!(
        source.style_url(false),
        "https://maps.example.org/tiles/assets/styles/colorful/style.json"
    );
    assert_eq!(
        source.style_url(true),
        "https://maps.example.org/tiles/assets/styles/colorful-dark/style.json"
    );
    assert_eq!(
        MapSource::default().style_url(false),
        "https://tiles.openfreemap.org/styles/liberty"
    );
    assert_eq!(
        MapSource::default().style_url(true),
        "https://tiles.openfreemap.org/styles/dark"
    );
    let app = MapSource::Style {
        light: "a.json".into(),
        dark: "b.json".into(),
        credit: "Map data".into(),
    };
    assert_eq!(app.style_url(true), "b.json");
    assert_eq!(app.style_url(false), "a.json");
}
