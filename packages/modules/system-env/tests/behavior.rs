use std::sync::{Arc, Mutex};

use nativeview_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
use nativeview_abi::SurfaceToken;
use nativeview_host_services::{ServiceSlotsBuilder, TypedEventBus};
use nativeview_system_env::spec::wire::{dispatch_system_env_wire, WireSystemEnvClient};
use nativeview_system_env::{
    box_system_env_host_ops, clamp_font_scale_x1000, decode_locale_changed_event,
    encode_locale_changed_event, parse_linux_text_scale, parse_locale_tag, ColorScheme,
    ContrastLevel, DirectSystemEnvClient, LocaleSnapshot, MemorySystemEnv, NativeSystemEnv,
    RawThemeSnapshot, SystemEnvBackend, SystemEnvBridge, SystemEnvEvent, SystemEnvService,
    TextDirection, ThemeSnapshot, NV_MOD_SYSTEM_ENV_SERVICE_ID, THEME_SNAPSHOT_REPR_C_LEN,
};

struct DirectWireLoopback(Arc<MemorySystemEnv>);

impl ByteTransport for DirectWireLoopback {
    fn call_sync(
        &self,
        service_id: u32,
        method_id: u32,
        req: &[u8],
        on_reply: &mut dyn FnMut(&[u8]),
    ) -> Result<(), TransportError> {
        if service_id != NV_MOD_SYSTEM_ENV_SERVICE_ID.0 {
            return Err(TransportError::Unsupported);
        }
        dispatch_system_env_wire(&*self.0, method_id, req, on_reply)
    }

    fn call_async(
        &self,
        _service_id: u32,
        _method_id: u32,
        _req: &[u8],
        on_done: TransportDoneFn,
    ) {
        on_done(Err(TransportError::Unsupported));
    }
}

#[test]
fn system_env_direct_typed_bridge_retained_replay_listeners_and_native() {
    let sys_mem = Arc::new(MemorySystemEnv::new());

    let direct_events = Arc::new(Mutex::new(Vec::<SystemEnvEvent>::new()));
    let de_clone = Arc::clone(&direct_events);
    sys_mem.add_listener(move |ev| {
        de_clone.lock().unwrap().push(ev.clone());
    });

    let initial_theme = ThemeSnapshot {
        color_scheme: Some(ColorScheme::Dark),
        contrast: ContrastLevel::High,
        reduced_motion: true,
        reduced_transparency: true,
        accent_rgba: 0x10B9_81FF,
        font_scale_x1000: 1100,
        scale_factor_x100: 200,
    };
    let initial_locale = LocaleSnapshot {
        tag: "de-DE".into(),
        language: "de".into(),
        region: "DE".into(),
        text_direction: TextDirection::Ltr,
        uses_24h_clock: true,
        timezone: "Europe/Berlin".into(),
    };
    sys_mem.set_theme(initial_theme);
    sys_mem.set_locale(initial_locale.clone());
    assert_eq!(
        *direct_events.lock().unwrap(),
        vec![
            SystemEnvEvent::ThemeChanged(initial_theme),
            SystemEnvEvent::LocaleChanged(initial_locale.clone()),
        ]
    );

    let bus = TypedEventBus::new();
    let bridge = SystemEnvBridge::new();
    let (t, l) = bridge.sync_from_backend(sys_mem.as_ref(), &bus).unwrap();
    assert_eq!(t, initial_theme);
    assert_eq!(l, initial_locale);

    // Late subscribers with replay_retained=true receive typed snapshots directly (zero bytes).
    let seen_themes = Arc::new(Mutex::new(Vec::<ThemeSnapshot>::new()));
    let seen_locales = Arc::new(Mutex::new(Vec::<LocaleSnapshot>::new()));
    let st_clone = Arc::clone(&seen_themes);
    let sl_clone = Arc::clone(&seen_locales);

    let _sub_t = SystemEnvBridge::subscribe_theme(&bus, true, move |snap| {
        st_clone.lock().unwrap().push(*snap);
    });
    let _sub_l = SystemEnvBridge::subscribe_locale(&bus, true, move |snap| {
        sl_clone.lock().unwrap().push(snap.clone());
    });
    assert_eq!(*seen_themes.lock().unwrap(), vec![initial_theme]);
    assert_eq!(*seen_locales.lock().unwrap(), vec![initial_locale]);

    // Live updates flow directly as typed Rust structs without byte codecs.
    let updated_theme = ThemeSnapshot {
        color_scheme: Some(ColorScheme::Light),
        ..initial_theme
    };
    let ja_locale = LocaleSnapshot {
        tag: "ja-JP".into(),
        language: "ja".into(),
        region: "JP".into(),
        text_direction: TextDirection::Ltr,
        uses_24h_clock: true,
        timezone: "Asia/Tokyo".into(),
    };
    sys_mem.set_theme_and_publish(&bus, updated_theme);
    sys_mem.set_locale_and_publish(&bus, ja_locale.clone());

    assert_eq!(
        *seen_themes.lock().unwrap(),
        vec![initial_theme, updated_theme]
    );
    assert_eq!(seen_locales.lock().unwrap().len(), 2);
    assert_eq!(seen_locales.lock().unwrap()[1], ja_locale);

    let retained_theme = bus
        .retained::<ThemeSnapshot>()
        .expect("retained ThemeSnapshot");
    assert_eq!(*retained_theme, updated_theme);
    let retained_locale = bus
        .retained::<LocaleSnapshot>()
        .expect("retained LocaleSnapshot");
    assert_eq!(*retained_locale, ja_locale);

    // Locale tag parser + safe native OS query.
    let ar = parse_locale_tag("ar_EG.UTF-8", None, true);
    assert_eq!(ar.tag, "ar-EG");
    assert_eq!(ar.text_direction, TextDirection::Rtl);
    assert_eq!(parse_locale_tag("POSIX", None, false).tag, "en-US");

    let native = NativeSystemEnv::new();
    let nt = ThemeSnapshot::from(native.get_theme().unwrap());
    let repr_c = nt.to_repr_c_bytes();
    assert_eq!(repr_c.len(), THEME_SNAPSHOT_REPR_C_LEN);
    assert_eq!(ThemeSnapshot::from_repr_c_bytes(&repr_c).unwrap(), nt);
    let nl = native.get_locale().unwrap();
    assert!(!nl.tag.is_empty());

    // Invalid C-ABI POD lengths & enum discriminants rejected cleanly.
    for len in 0..THEME_SNAPSHOT_REPR_C_LEN {
        assert!(ThemeSnapshot::from_repr_c_bytes(&repr_c[..len]).is_err());
    }
    let mut bad = repr_c;
    bad[0] = 99;
    assert!(ThemeSnapshot::from_repr_c_bytes(&bad).is_err());

    // Generated locale event payload + Wire + Direct C-ABI + ServiceSlots.
    let encoded_locale = encode_locale_changed_event(&ja_locale).unwrap();
    assert_eq!(
        decode_locale_changed_event(&encoded_locale).unwrap(),
        ja_locale
    );

    let wire = WireSystemEnvClient::new(DirectWireLoopback(sys_mem.clone()));
    assert_eq!(ThemeSnapshot::from(wire.get_theme().unwrap()), updated_theme);
    assert_eq!(wire.get_locale().unwrap(), ja_locale);

    let slots = ServiceSlotsBuilder::new()
        .set_value(SystemEnvService::new(sys_mem.clone()))
        .build();
    let handle = slots
        .get::<SystemEnvService>()
        .expect("system_env slot");
    assert_eq!(handle.theme_snapshot().unwrap(), updated_theme);

    let owned_ops = box_system_env_host_ops(sys_mem);
    let direct =
        DirectSystemEnvClient::from_owned_ops(&owned_ops, SurfaceToken::NULL).expect("valid ops");
    assert_eq!(
        ThemeSnapshot::from(direct.get_theme().unwrap()),
        updated_theme
    );
    assert_eq!(direct.get_locale().unwrap(), ja_locale);
}

#[test]
fn theme_snapshot_const_to_repr_c_bytes_matches_generated_wire_codec() {
    const CONST_SNAP: ThemeSnapshot = ThemeSnapshot {
        color_scheme: Some(ColorScheme::Dark),
        contrast: ContrastLevel::High,
        reduced_motion: true,
        reduced_transparency: false,
        accent_rgba: 0x10B9_81FF,
        font_scale_x1000: 1250,
        scale_factor_x100: 250,
    };
    const CONST_BYTES: [u8; THEME_SNAPSHOT_REPR_C_LEN] = CONST_SNAP.to_repr_c_bytes();
    assert_eq!(
        ThemeSnapshot::from_repr_c_bytes(&CONST_BYTES).unwrap(),
        CONST_SNAP
    );

    for scheme in [None, Some(ColorScheme::Light), Some(ColorScheme::Dark)] {
        for contrast in [ContrastLevel::Standard, ContrastLevel::High] {
            let snap = ThemeSnapshot {
                color_scheme: scheme,
                contrast,
                ..CONST_SNAP
            };
            let raw = RawThemeSnapshot::from(snap);
            let wire_bytes = nativeview_abi::codec::try_write_fixed::<THEME_SNAPSHOT_REPR_C_LEN>(|w| {
                nativeview_abi::codec::NvEncode::encode(&raw, w)
            })
            .unwrap();
            assert_eq!(snap.to_repr_c_bytes(), wire_bytes);
            assert_eq!(ThemeSnapshot::from_repr_c_bytes(&wire_bytes).unwrap(), snap);
        }
    }
}

#[test]
fn font_scale_clamping_linux_parser_and_native_query_are_sanitized() {
    assert_eq!(clamp_font_scale_x1000(f64::NAN), 1000);
    assert_eq!(clamp_font_scale_x1000(f64::INFINITY), 1000);
    assert_eq!(clamp_font_scale_x1000(f64::NEG_INFINITY), 1000);
    assert_eq!(clamp_font_scale_x1000(0.0), 1000);
    assert_eq!(clamp_font_scale_x1000(-1.5), 1000);
    assert_eq!(clamp_font_scale_x1000(0.25), 500);
    assert_eq!(clamp_font_scale_x1000(1.0), 1000);
    assert_eq!(clamp_font_scale_x1000(1.5), 1500);
    assert_eq!(clamp_font_scale_x1000(2.0), 2000);
    assert_eq!(clamp_font_scale_x1000(3.0), 3000);
    assert_eq!(clamp_font_scale_x1000(6.0), 3500);

    // ThemeSnapshot::font_scale sanitizes 0 -> 1.0 and clamps extremes.
    let zero_snap = ThemeSnapshot {
        font_scale_x1000: 0,
        ..ThemeSnapshot::default()
    };
    assert_eq!(zero_snap.font_scale(), 1.0);
    let extreme_snap = ThemeSnapshot {
        font_scale_x1000: 9000,
        ..ThemeSnapshot::default()
    };
    assert_eq!(extreme_snap.font_scale(), 3.5);

    // Pure Linux parser priority: NV_TEXT_SCALE > GTK_TEXT_SCALE > gtk-xft-dpi > default 1000.
    assert_eq!(parse_linux_text_scale(Some("2.0"), Some("1.5"), None), 2000);
    assert_eq!(parse_linux_text_scale(Some("bad"), Some("1.25"), None), 1250);
    let ini = "[Settings]\n# comment\ngtk-xft-dpi = 147456\n";
    assert_eq!(parse_linux_text_scale(None, None, Some(ini)), 1500);
    assert_eq!(parse_linux_text_scale(None, None, Some("[Settings]\n")), 1000);
    // Empty / malformed env vars fall back to settings.ini.
    assert_eq!(parse_linux_text_scale(Some(""), Some("0"), Some(ini)), 1500);
    assert_eq!(parse_linux_text_scale(Some("bad"), Some("-1"), Some(ini)), 1500);
    // INI keys outside `[Settings]` are ignored, and trailing `#`/`;` inline comments are stripped.
    let ini_other_section = "[Other]\ngtk-xft-dpi = 196608\n[Settings]\ngtk-xft-dpi = 147456 # 1.5x\n";
    assert_eq!(parse_linux_text_scale(None, None, Some(ini_other_section)), 1500);
    let ini_semi_comment = "[Settings]\ngtk-xft-dpi = 196608 ; 2.0x\n[Other]\ngtk-xft-dpi = 98304\n";
    assert_eq!(parse_linux_text_scale(None, None, Some(ini_semi_comment)), 2000);
    let ini_only_other = "[Other]\ngtk-xft-dpi = 196608\n";
    assert_eq!(parse_linux_text_scale(None, None, Some(ini_only_other)), 1000);

    // Live native OS query always returns a finite sanitized scale in [0.5, 3.5].
    let live = ThemeSnapshot::from(NativeSystemEnv::new().get_theme().unwrap());
    let s = live.font_scale();
    assert!(s.is_finite() && (0.5..=3.5).contains(&s), "unexpected live font_scale: {s}");
}

#[test]
fn theme_snapshot_matches_raw_theme_snapshot_layout() {
    use core::mem::{offset_of, size_of};

    assert_eq!(size_of::<ThemeSnapshot>(), THEME_SNAPSHOT_REPR_C_LEN);
    assert_eq!(offset_of!(ThemeSnapshot, color_scheme), offset_of!(RawThemeSnapshot, color_scheme));
    assert_eq!(offset_of!(ThemeSnapshot, contrast), offset_of!(RawThemeSnapshot, contrast));
    assert_eq!(
        offset_of!(ThemeSnapshot, reduced_motion),
        offset_of!(RawThemeSnapshot, reduced_motion)
    );
    assert_eq!(
        offset_of!(ThemeSnapshot, reduced_transparency),
        offset_of!(RawThemeSnapshot, reduced_transparency)
    );
    assert_eq!(offset_of!(ThemeSnapshot, accent_rgba), offset_of!(RawThemeSnapshot, accent_rgba));
    assert_eq!(
        offset_of!(ThemeSnapshot, font_scale_x1000),
        offset_of!(RawThemeSnapshot, font_scale_x1000)
    );
    assert_eq!(
        offset_of!(ThemeSnapshot, scale_factor_x100),
        offset_of!(RawThemeSnapshot, scale_factor_x100)
    );
}
