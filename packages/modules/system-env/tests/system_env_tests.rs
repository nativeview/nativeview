use std::sync::{Arc, Mutex};

use nve_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
use nve_abi::{NveModStatus, SurfaceToken};
use nve_host_services::{ServiceSlotsBuilder, TypedEventBus};
use nve_system_env::generated::wire::{dispatch_system_env_wire, WireSystemEnvClient};
use nve_system_env::generated::SystemEnvBackend as GeneratedSystemEnvBackend;
use nve_system_env::{
    box_system_env_backend_host_ops, decode_locale_changed_event, encode_locale_changed_event,
    parse_locale_tag, ColorScheme, ContrastLevel, DirectSystemEnvClient, LocaleSnapshot,
    MemorySystemEnv, NativeSystemEnv, RawThemeSnapshot, SystemEnvBackend, SystemEnvBridge,
    SystemEnvEvent, TextDirection, ThemeSnapshot, NVE_MOD_SYSTEM_ENV_SERVICE_ID,
    THEME_SNAPSHOT_REPR_C_LEN,
};

struct GenAdapter(Arc<MemorySystemEnv>);

impl GeneratedSystemEnvBackend for GenAdapter {
    fn get_theme(&self) -> Result<RawThemeSnapshot, NveModStatus> {
        self.0
            .get_theme()
            .map(RawThemeSnapshot::from)
            .map_err(NveModStatus::from)
    }

    fn get_locale(&self) -> Result<LocaleSnapshot, NveModStatus> {
        self.0.get_locale().map_err(NveModStatus::from)
    }
}

struct DirectWireLoopback(GenAdapter);

impl ByteTransport for DirectWireLoopback {
    fn call_sync(
        &self,
        service_id: u32,
        method_id: u32,
        req: &[u8],
        on_reply: &mut dyn FnMut(&[u8]),
    ) -> Result<(), TransportError> {
        if service_id != NVE_MOD_SYSTEM_ENV_SERVICE_ID.0 {
            return Err(TransportError::Unsupported);
        }
        dispatch_system_env_wire(&self.0, method_id, req, on_reply)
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
    let nt = native.get_theme().unwrap();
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

    let wire = WireSystemEnvClient::new(DirectWireLoopback(GenAdapter(sys_mem.clone())));
    assert_eq!(ThemeSnapshot::from(wire.get_theme().unwrap()), updated_theme);
    assert_eq!(wire.get_locale().unwrap(), ja_locale);

    let slots = ServiceSlotsBuilder::new()
        .set::<dyn SystemEnvBackend>(sys_mem.clone())
        .build();
    let handle = slots
        .get::<dyn SystemEnvBackend>()
        .expect("system_env slot");
    assert_eq!(handle.get_theme().unwrap(), updated_theme);

    let owned_ops = box_system_env_backend_host_ops(sys_mem);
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
            let wire_bytes = nve_abi::codec::try_write_fixed::<THEME_SNAPSHOT_REPR_C_LEN>(|w| {
                raw.encode_wire(w)
            })
            .unwrap();
            assert_eq!(snap.to_repr_c_bytes(), wire_bytes);
            assert_eq!(ThemeSnapshot::from_repr_c_bytes(&wire_bytes).unwrap(), snap);
        }
    }
}
