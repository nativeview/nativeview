use super::super::*;

fn sample_info() -> ManifestAppInfo {
    ManifestAppInfo::new("nv-splash-demo", "1.2.3", "nv_splash_demo")
}

#[test]
fn parses_splash_defaults_and_full_schema() {
    let minimal = NvManifest::parse_toml(
        r##"
[app]
name = "Splash Demo"

[app.splash]
background = "#1e40ff"
"##,
    )
    .expect("valid minimal [app.splash]");
    let sp = minimal.app.splash.as_ref().expect("splash present");
    assert_eq!(sp.background, "#1E40FF");
    assert_eq!(sp.dark_background, None);
    assert_eq!(sp.effective_dark_background(), "#1E40FF");
    assert_eq!(sp.image, None);
    assert_eq!(sp.dark_image, None);
    assert!(!sp.has_any_image());
    assert_eq!(sp.image_width, DEFAULT_SPLASH_IMAGE_WIDTH);
    assert_eq!(sp.hold, SplashHold::FirstFrame);
    assert_eq!(SplashSection::parse_hex_rgb(&sp.background), Some((0x1E, 0x40, 0xFF)));

    let full = NvManifest::parse_toml(
        r##"
[app]
name = "Splash Demo"
id = "io.github.nativeview.splashdemo"

[app.splash]
background = "#1E40FF"
dark_background = "#0f172a"
image = "assets/splash-mark.svg"
dark_image = "assets/splash-dark.png"
image_width = 160
hold = "manual"
"##,
    )
    .expect("valid full [app.splash]");
    let sp = full.app.splash.as_ref().expect("splash present");
    assert_eq!(sp.background, "#1E40FF");
    assert_eq!(sp.dark_background.as_deref(), Some("#0F172A"));
    assert_eq!(sp.effective_dark_background(), "#0F172A");
    assert_eq!(sp.image.as_deref(), Some("assets/splash-mark.svg"));
    assert_eq!(sp.dark_image.as_deref(), Some("assets/splash-dark.png"));
    assert!(sp.has_any_image());
    assert_eq!(sp.image_width, 160);
    assert_eq!(sp.hold, SplashHold::Manual);

    // Standalone dark_image (without light image) and boundary widths 24 / 512 are valid.
    for width in [MIN_SPLASH_IMAGE_WIDTH, MAX_SPLASH_IMAGE_WIDTH] {
        let toml = format!(
            "[app.splash]\nbackground = \"#FFFFFF\"\ndark_image = \"branding/dark.SVG\"\nimage_width = {width}\n"
        );
        let m = NvManifest::parse_toml(&toml).expect("standalone dark_image and boundary width");
        let s = m.app.splash.unwrap();
        assert_eq!(s.image, None);
        assert_eq!(s.dark_image.as_deref(), Some("branding/dark.SVG"));
        assert!(s.has_any_image());
        assert_eq!(s.image_width, width);
    }
}

#[test]
fn rejects_invalid_splash_fields_and_unknown_keys() {
    let cases = [
        // Missing background
        ("[app.splash]\nimage_width = 120\n", "app.splash.background"),
        // Bad hex variants
        ("[app.splash]\nbackground = \"#FFF\"\n", "app.splash.background"),
        ("[app.splash]\nbackground = \"1E40FF\"\n", "app.splash.background"),
        ("[app.splash]\nbackground = \"#1E40FF00\"\n", "app.splash.background"),
        ("[app.splash]\nbackground = \"#GGGGGG\"\n", "app.splash.background"),
        (
            "[app.splash]\nbackground = \"#1E40FF\"\ndark_background = \"#12345\"\n",
            "app.splash.dark_background",
        ),
        // Path traversal / absolute / bad chars
        (
            "[app.splash]\nbackground = \"#1E40FF\"\nimage = \"../escape.svg\"\n",
            "app.splash.image",
        ),
        (
            "[app.splash]\nbackground = \"#1E40FF\"\nimage = \"/abs/logo.svg\"\n",
            "app.splash.image",
        ),
        (
            "[app.splash]\nbackground = \"#1E40FF\"\ndark_image = \"a\\\\b.png\"\n",
            "app.splash.dark_image",
        ),
        (
            "[app.splash]\nbackground = \"#1E40FF\"\nimage = \"assets/logo.svg?v=1\"\n",
            "app.splash.image",
        ),
        // Unsupported extensions
        (
            "[app.splash]\nbackground = \"#1E40FF\"\nimage = \"assets/logo.jpg\"\n",
            "app.splash.image",
        ),
        (
            "[app.splash]\nbackground = \"#1E40FF\"\ndark_image = \"assets/logo.webp\"\n",
            "app.splash.dark_image",
        ),
        (
            "[app.splash]\nbackground = \"#1E40FF\"\nimage = \"assets/logo\"\n",
            "app.splash.image",
        ),
        // Out-of-range image_width
        ("[app.splash]\nbackground = \"#1E40FF\"\nimage_width = 0\n", "app.splash.image_width"),
        ("[app.splash]\nbackground = \"#1E40FF\"\nimage_width = 23\n", "app.splash.image_width"),
        ("[app.splash]\nbackground = \"#1E40FF\"\nimage_width = 513\n", "app.splash.image_width"),
        // Invalid hold policy
        (
            "[app.splash]\nbackground = \"#1E40FF\"\nhold = \"auto\"\n",
            "app.splash.hold",
        ),
    ];
    for (toml, expected_field) in cases {
        let err = NvManifest::parse_toml(toml)
            .expect_err(&format!("expected failure for:\n{toml}"));
        match err {
            ManifestError::InvalidField { field, .. } => {
                assert_eq!(field, expected_field, "wrong error field for:\n{toml}");
            }
            other => panic!("expected InvalidField({expected_field}), got {other:?} for:\n{toml}"),
        }
    }

    // deny_unknown_fields on [app.splash]
    let unknown = "[app.splash]\nbackground = \"#1E40FF\"\nfade_ms = 250\n";
    assert!(matches!(NvManifest::parse_toml(unknown), Err(ManifestError::TomlParse(_))));
}

#[test]
fn emits_deterministic_ios_macos_android_and_web_manifests_with_splash() {
    let info = sample_info();

    // Without [app.splash]: exact baseline preserved.
    let plain = NvManifest::default();
    let plain_ios = plain.emit_ios_info_plist(&info);
    assert!(plain_ios.contains("  <key>UILaunchScreen</key>\n  <dict/>\n"));
    assert!(!plain_ios.contains("NvSplashBackground"));
    let plain_macos = plain.emit_macos_info_plist(&info, None);
    assert!(!plain_macos.contains("NvSplashBackground"));
    let plain_android = plain.emit_android_manifest_xml(&info).expect("plain android manifest");
    assert!(plain_android.contains("android:theme=\"@android:style/Theme.Material.NoActionBar\""));
    assert!(!plain_android.contains("nv.splash.hold"));

    // With full [app.splash]:
    let manifest = NvManifest::parse_toml(
        r##"
[app]
name = "Splash Demo"
id = "io.github.nativeview.splashdemo"

[app.splash]
background = "#1E40FF"
dark_background = "#0F172A"
image = "assets/splash-mark.svg"
dark_image = "assets/splash-dark.svg"
image_width = 144
hold = "manual"
"##,
    )
    .unwrap();

    // iOS Info.plist
    let ios_plist = manifest.emit_ios_info_plist(&info);
    assert_eq!(ios_plist, manifest.emit_ios_info_plist(&info));
    assert!(ios_plist.contains("<key>UILaunchScreen</key>\n  <dict>\n"));
    assert!(ios_plist.contains("<key>UIColorName</key>\n    <string>NvSplashBackground</string>"));
    assert!(ios_plist.contains("<key>UIImageName</key>\n    <string>NvSplashImage</string>"));
    assert!(ios_plist.contains("<key>UIImageRespectsSafeAreaInsets</key>\n    <false/>"));
    assert!(ios_plist.contains("<key>NvSplashBackground</key>\n  <string>#1E40FF</string>"));
    assert!(ios_plist.contains("<key>NvSplashDarkBackground</key>\n  <string>#0F172A</string>"));
    assert!(ios_plist.contains("<key>NvSplashImageWidth</key>\n  <integer>144</integer>"));
    assert!(ios_plist.contains("<key>NvSplashHold</key>\n  <string>manual</string>"));
    assert!(ios_plist.contains("<key>NvSplashImage</key>\n  <string>NvSplashImage</string>"));

    // macOS Info.plist
    let macos_plist = manifest.emit_macos_info_plist(&info, None);
    assert!(macos_plist.contains("<key>NvSplashBackground</key>\n  <string>#1E40FF</string>"));
    assert!(macos_plist.contains("<key>NvSplashDarkBackground</key>\n  <string>#0F172A</string>"));
    assert!(macos_plist.contains("<key>NvSplashImageWidth</key>\n  <integer>144</integer>"));
    assert!(macos_plist.contains("<key>NvSplashHold</key>\n  <string>manual</string>"));
    assert!(macos_plist.contains("<key>NvSplashImage</key>\n  <string>NvSplashImage</string>"));
    assert!(macos_plist.contains("<key>NvSplashDarkImage</key>\n  <string>NvSplashImageDark</string>"));

    // AndroidManifest.xml (Compose + View)
    for shell in [AndroidShell::Compose, AndroidShell::View] {
        let xml = manifest.emit_android_manifest_xml_for(&info, shell).expect("android manifest");
        assert!(xml.contains("android:theme=\"@style/Theme.NvSplash\""));
        assert!(!xml.contains("@android:style/Theme.Material.NoActionBar"));
        assert!(xml.contains("android:name=\"nv.splash.hold\""));
        assert!(xml.contains("android:value=\"manual\""));
        assert!(xml.contains("android:name=\"nv.splash.background\""));
        assert!(xml.contains("android:value=\"#1E40FF\""));
        assert!(xml.contains("android:name=\"nv.splash.dark_background\""));
        assert!(xml.contains("android:value=\"#0F172A\""));
        assert!(xml.contains("android:name=\"nv.splash.image_width\""));
        assert!(xml.contains("android:value=\"144\""));
    }

    // Web PWA manifest helper
    let pwa_json: serde_json::Value =
        serde_json::from_str(&manifest.emit_web_pwa_manifest_json(&info).unwrap()).unwrap();
    assert_eq!(pwa_json["name"], "Splash Demo");
    assert_eq!(pwa_json["background_color"], "#1E40FF");
    assert_eq!(pwa_json["theme_color"], "#1E40FF");

    // Color-only splash omits UIImageName, NvSplashImage, and dark_background metadata.
    let color_only = NvManifest::parse_toml("[app.splash]\nbackground = \"#112233\"\n").unwrap();
    let ios_color = color_only.emit_ios_info_plist(&info);
    assert!(ios_color.contains("<key>UIColorName</key>\n    <string>NvSplashBackground</string>"));
    assert!(!ios_color.contains("UIImageName"));
    assert!(!ios_color.contains("<key>NvSplashImage</key>"));
    assert!(!ios_color.contains("NvSplashDarkBackground"));
    let android_color = color_only.emit_android_manifest_xml(&info).expect("color android manifest");
    assert!(!android_color.contains("nv.splash.dark_background"));
    assert!(android_color.contains("android:value=\"first-frame\""));
}

#[test]
fn injects_web_splash_html_for_light_dark_picture_and_is_idempotent() {
    let base_html = "<!doctype html>\n<html>\n<head>\n  <meta charset=\"utf-8\">\n</head>\n<body class=\"nv\">\n  <div id=\"root\"></div>\n</body>\n</html>\n";

    // Light + dark background + light + dark image (<picture>)
    let full = SplashSection {
        background: "#1E40FF".into(),
        dark_background: Some("#0F172A".into()),
        image: Some("assets/splash-mark.svg".into()),
        dark_image: Some("branding/splash-dark.svg".into()),
        image_width: 120,
        hold: SplashHold::Manual,
    };
    let injected = inject_web_splash_html(base_html, &full);
    assert!(injected.contains("<style id=\"nv-splash-style\">"));
    assert!(injected.contains("position:fixed;inset:0;z-index:2147483647"));
    assert!(injected.contains("background:#1E40FF"));
    assert!(injected.contains("@media (prefers-color-scheme:dark){#nv-splash{background:#0F172A}}"));
    assert!(injected.contains("width:120px"));
    assert!(injected.contains("<div id=\"nv-splash\" data-nv-splash-hold=\"manual\">"));
    assert!(injected.contains("<picture><source media=\"(prefers-color-scheme: dark)\" srcset=\"assets/branding/splash-dark.svg\"><img id=\"nv-splash-image\" src=\"assets/splash-mark.svg\" alt=\"\" width=\"120\"></picture>"));

    // Idempotent on second call.
    assert_eq!(inject_web_splash_html(&injected, &full), injected);

    // User-authored custom #nv-splash is never double-injected.
    let custom = "<html><head></head><body><div id='nv-splash'>Custom</div></body></html>";
    assert_eq!(inject_web_splash_html(custom, &full), custom);

    // Single light image emits plain <img> (no <picture>).
    let light_only = SplashSection {
        background: "#FFFFFF".into(),
        dark_background: None,
        image: Some("assets/logo.png".into()),
        dark_image: None,
        image_width: 96,
        hold: SplashHold::FirstFrame,
    };
    let light_html = inject_web_splash_html(base_html, &light_only);
    assert!(!light_html.contains("<picture>"));
    assert!(light_html.contains("<img id=\"nv-splash-image\" src=\"assets/logo.png\" alt=\"\" width=\"96\">"));
    assert!(!light_html.contains("prefers-color-scheme:dark"));

    // Standalone dark_image hides image in light mode.
    let dark_only = SplashSection {
        background: "#000000".into(),
        dark_background: None,
        image: None,
        dark_image: Some("assets/dark.svg".into()),
        image_width: 80,
        hold: SplashHold::FirstFrame,
    };
    let dark_html = inject_web_splash_html(base_html, &dark_only);
    assert!(dark_html.contains("@media (prefers-color-scheme:light){#nv-splash-image{display:none}}"));
    assert!(dark_html.contains("src=\"assets/dark.svg\""));
}

#[test]
fn web_splash_percent_encodes_spaces_commas_and_ignores_comments_and_scripts() {
    // Spaces and commas in asset filenames must be percent-encoded for srcset/src while keeping
    // unencoded filesystem relative paths for staging copies.
    assert_eq!(
        SplashSection::web_asset_rel_path("branding/my logo,2x.png"),
        "assets/branding/my logo,2x.png"
    );
    assert_eq!(
        SplashSection::web_asset_url("branding/my logo,2x.png"),
        "assets/branding/my%20logo%2C2x.png"
    );
    let spaced = SplashSection {
        background: "#1E40FF".into(),
        dark_background: Some("#0F172A".into()),
        image: Some("assets/brand mark,light.svg".into()),
        dark_image: Some("branding/dark logo,2x.png".into()),
        image_width: 120,
        hold: SplashHold::FirstFrame,
    };

    // Commented-out #nv-splash, fake </head>/<body> inside <script>, and commented rel="manifest"
    // must all be ignored cleanly.
    let tricky_html = concat!(
        "<!doctype html>\n<html>\n<head>\n",
        "  <!-- <div id=\"nv-splash\"></div> <link rel=\"manifest\" href=\"old.json\"> </head> -->\n",
        "  <script>const tmpl = '<div id=\"nv-splash\"></div></head><body><link rel=\"manifest\">';</script>\n",
        "  <style>/* </head> <body id=\"fake\"> */</style>\n",
        "  <title>Tricky</title>\n",
        "</head>\n",
        "<body>\n  <div id=\"app\"></div>\n</body>\n</html>\n",
    );
    let injected = inject_web_splash_html(tricky_html, &spaced);
    assert!(injected.contains("src=\"assets/brand%20mark%2Clight.svg\""));
    assert!(injected.contains("srcset=\"assets/branding/dark%20logo%2C2x.png\""));
    // Style must be injected right before the real </head>, not inside the comment/script/style.
    let style_pos = injected.find("<style id=\"nv-splash-style\">").expect("style tag");
    let title_pos = injected.find("<title>Tricky</title>").expect("title tag");
    let head_close_pos = injected.rfind("</head>").expect("real </head>");
    assert!(style_pos > title_pos && style_pos < head_close_pos);

    // Div must be injected right after the real <body>, not inside <script>.
    let real_body_pos = injected.rfind("<body>").expect("real <body>");
    let div_pos = injected.find("<div id=\"nv-splash\" data-nv-splash-hold=\"first-frame\">").expect("div");
    assert!(div_pos > real_body_pos);

    // inject_web_manifest_link ignores commented/scripted rel="manifest" and is idempotent.
    let linked = inject_web_manifest_link(&injected, "manifest.webmanifest");
    let link_pos = linked.find("<link rel=\"manifest\" href=\"manifest.webmanifest\">").expect("manifest link");
    assert!(link_pos > title_pos && link_pos < linked.rfind("</head>").unwrap());
    assert_eq!(inject_web_manifest_link(&linked, "manifest.webmanifest"), linked);
}
