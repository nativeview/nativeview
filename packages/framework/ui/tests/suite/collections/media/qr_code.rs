use nativeview_abi::{FrameId, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_ui::{
    QrCodeView, QrEncodeError, QrErrorCorrection, QrMatrix, QrMode, Theme, ThemeProvider,
    DEFAULT_QR_QUIET_ZONE,
};
use nativeview_view::{view, ReactiveSurface};

#[test]
fn qr_matrix_modes_ec_levels_and_structural_invariants() {
    let num = QrMatrix::encode_text("0123456789", QrErrorCorrection::Low).expect("numeric");
    assert_eq!(num.mode(), QrMode::Numeric);
    assert!(!num.uses_utf8_eci());
    assert_eq!(num.version(), 1);
    assert_eq!(num.size(), 21);

    let alpha = QrMatrix::encode_text("HELLO WORLD 2026", QrErrorCorrection::Medium)
        .expect("alphanumeric");
    assert_eq!(alpha.mode(), QrMode::Alphanumeric);
    assert!(!alpha.uses_utf8_eci());

    let totp = "otpauth://totp/NativeView:ada@example.com?secret=JBSWY3DPEHPK3PXP&issuer=NativeView";
    for ecc in [
        QrErrorCorrection::Low,
        QrErrorCorrection::Medium,
        QrErrorCorrection::Quartile,
        QrErrorCorrection::High,
    ] {
        let m = QrMatrix::encode_text(totp, ecc).expect("totp qr");
        assert_eq!(m.ecc(), ecc);
        assert_eq!(m.size(), (m.version() as usize) * 4 + 17);
        for (fx, fy) in [(0, 0), (m.size() - 7, 0), (0, m.size() - 7)] {
            assert!(m.is_dark(fx, fy));
            assert!(m.is_dark(fx + 6, fy + 6));
            assert!(!m.is_dark(fx + 1, fy + 1));
            assert!(m.is_dark(fx + 3, fy + 3));
        }
        assert!(m.is_dark(8, m.size() - 8), "dark module invariant");
        assert!(!m.is_dark(m.size(), 0), "out-of-bounds is light");
    }
}

#[test]
fn qr_matrix_utf8_eci_raw_bytes_and_oversized_edge_cases() {
    let empty = QrMatrix::encode_text("", QrErrorCorrection::Medium).expect("empty byte qr");
    assert_eq!(empty.mode(), QrMode::Byte);
    assert!(!empty.uses_utf8_eci());
    assert_eq!(empty.version(), 1);

    // Non-ASCII UTF-8 text emits UTF-8 ECI assignment 26; raw encode_bytes keeps raw byte mode.
    let utf8 = QrMatrix::encode_text("Grüezi 🚀 日本語", QrErrorCorrection::Quartile)
        .expect("utf8 qr");
    assert_eq!(utf8.mode(), QrMode::Byte);
    assert!(utf8.uses_utf8_eci());

    let raw = QrMatrix::encode_bytes("Grüezi 🚀 日本語".as_bytes(), QrErrorCorrection::Quartile)
        .expect("raw bytes");
    assert_eq!(raw.mode(), QrMode::Byte);
    assert!(!raw.uses_utf8_eci());
    assert_ne!(utf8, raw, "ECI UTF-8 header must be encoded into the bitstream");

    let long_url = format!("nv://open?url={}", "a".repeat(320));
    let long_m = QrMatrix::encode_text(&long_url, QrErrorCorrection::High).expect("long qr");
    assert!(long_m.version() >= 10);

    assert!(matches!(
        QrMatrix::encode_text(&"x".repeat(4000), QrErrorCorrection::High),
        Err(QrEncodeError::PayloadTooLong { .. })
    ));
    assert!(matches!(
        QrMatrix::encode_alphanumeric("lowercase", QrErrorCorrection::Low),
        Err(QrEncodeError::InvalidAlphanumericChar('l'))
    ));
}

#[test]
fn qr_svg_path_coalescing_bounded_quiet_zone_and_dpr_snapping() {
    let m = QrMatrix::encode_text("https://nativeview.org", QrErrorCorrection::Medium).expect("qr");
    assert_eq!(m.view_size(DEFAULT_QR_QUIET_ZONE), m.size() + 8);
    // Huge quiet zone clamps safely to MAX_QR_QUIET_ZONE (32) without overflow.
    assert_eq!(m.view_size(1_000_000), m.size() + 64);

    let path = m.svg_path(DEFAULT_QR_QUIET_ZONE);
    let dark_count = (0..m.size())
        .flat_map(|y| (0..m.size()).map(move |x| (x, y)))
        .filter(|&(x, y)| m.is_dark(x, y))
        .count();
    let covered: usize = path
        .split('M')
        .filter(|s| !s.is_empty())
        .map(|seg| {
            seg.split('h')
                .nth(1)
                .and_then(|rest| rest.split('v').next())
                .and_then(|w| w.parse::<usize>().ok())
                .expect("valid horizontal run")
        })
        .sum();
    assert_eq!(covered, dark_count);

    let snapped = m.snapped_px(200.0, DEFAULT_QR_QUIET_ZONE);
    let view = m.view_size(DEFAULT_QR_QUIET_ZONE) as f32;
    assert_eq!(snapped % view, 0.0);
    assert!(snapped <= 200.0 && snapped >= view);

    let snapped_2x = m.snapped_px_for_dpr(200.0, DEFAULT_QR_QUIET_ZONE, 2.0);
    assert_eq!((snapped_2x * 2.0) % view, 0.0);

    let pic = m.to_svg_picture(DEFAULT_QR_QUIET_ZONE);
    assert_eq!(pic.shape_count(), 1);
    let colored = m.to_svg_picture_with_colors(
        DEFAULT_QR_QUIET_ZONE,
        nativeview_abi::ColorRgba::BLACK,
        nativeview_abi::ColorRgba::WHITE,
    );
    assert_eq!(colored.shape_count(), 2);
}

#[test]
fn qr_code_view_mounts_valid_and_fallback_states_in_light_and_dark_themes() {
    for theme in [Theme::LIGHT, Theme::DARK] {
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            view! {
                ThemeProvider(theme: theme) {
                    QrCodeView(
                        value: "otpauth://totp/Test?secret=JBSWY3DPEHPK3PXP",
                        caption: "Scan in authenticator",
                        dpr: 2.0,
                        test_id: "totp-qr",
                    )
                    QrCodeView(
                        value: "z".repeat(4500),
                        fallback_text: "Payload too large",
                        test_id: "too-long-qr",
                    )
                }
            }
        });
        let mut headless = HeadlessBackend::new();
        surface.commit_to(FrameId(1), &mut headless).expect("mount qr view");
        assert!(surface.store().live_nodes().count() > 4);
    }
}
