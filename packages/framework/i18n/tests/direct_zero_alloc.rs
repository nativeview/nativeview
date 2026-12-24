//! Zero-allocation steady-state wire dispatch & full round-trip verification for `nativeview-i18n`.

use nativeview_codec::{ByteReader, ByteWriter, NvDecode, NvEncode, SliceWriter};
use nativeview_i18n::direct::DirectI18nEngine;
use nativeview_i18n::spec::wire::dispatch_i18n_wire;
use nativeview_i18n::spec::{
    CalendarDate, CalendarTime, DateStyle, IconMirrorPolicy, LocaleDirection, LocaleInfo,
    LocaleMetadata, MessageArg, MessageEntry, MissingKeyDiagnostic, NV_MOD_I18N_METHOD_BEST_MATCH,
    NV_MOD_I18N_METHOD_CREATE_TRANSLATOR, NV_MOD_I18N_METHOD_DESTROY_TRANSLATOR,
    NV_MOD_I18N_METHOD_FALLBACK_CHAIN, NV_MOD_I18N_METHOD_FIRST_DAY_OF_WEEK,
    NV_MOD_I18N_METHOD_FORMAT_CURRENCY, NV_MOD_I18N_METHOD_FORMAT_DATE,
    NV_MOD_I18N_METHOD_FORMAT_NUMBER, NV_MOD_I18N_METHOD_FORMAT_RELATIVE_TIME,
    NV_MOD_I18N_METHOD_FORMAT_TIME, NV_MOD_I18N_METHOD_INSERT_MESSAGES,
    NV_MOD_I18N_METHOD_LIVE_TRANSLATOR_COUNT, NV_MOD_I18N_METHOD_LOCALE_METADATA,
    NV_MOD_I18N_METHOD_PARSE_LOCALE, NV_MOD_I18N_METHOD_PLURAL_CATEGORY,
    NV_MOD_I18N_METHOD_PLURAL_CATEGORY_INT, NV_MOD_I18N_METHOD_PSEUDO_LOCALIZE,
    NV_MOD_I18N_METHOD_SET_LOCALE, NV_MOD_I18N_METHOD_SET_PSEUDO_LOCALIZE,
    NV_MOD_I18N_METHOD_SHOULD_MIRROR_ICON, NV_MOD_I18N_METHOD_TAKE_MISSING_DIAGNOSTICS,
    NV_MOD_I18N_METHOD_TRANSLATE, NumberFormatOptions, NumberStyle, PluralCategory, PluralKind,
    RelativeUnit, RoundingMode, TimeStyle, TranslatorHandle, Weekday,
};
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

fn encode_req(f: impl FnOnce(&mut ByteWriter)) -> Vec<u8> {
    let mut w = ByteWriter::new();
    f(&mut w);
    w.into_bytes()
}

#[test]
fn i18n_wire_dispatch_zero_alloc_steady_state_and_tagged_enum_roundtrip() {
    let mut engine = DirectI18nEngine::new();

    // Positive control: prove CountingAlloc observes real allocations.
    let (_, probe_allocs) = count_allocs(|| {
        let v = vec![1u8; 64];
        std::hint::black_box(&v);
    });
    assert!(probe_allocs > 0, "CountingAlloc positive control must observe allocations");

    // 1. Steady-state zero-alloc POD wire dispatches x64:
    //    should_mirror_icon, live_translator_count, plural_category_int
    let mut buf = [0u8; 64];
    let mirror_len = {
        let mut w = SliceWriter::new(&mut buf);
        LocaleDirection::Rtl.encode(&mut w).unwrap();
        IconMirrorPolicy::Directional.encode(&mut w).unwrap();
        w.written().len()
    };
    let mut mirrored = false;
    let (_, mirror_allocs) = count_allocs(|| {
        for _ in 0..64 {
            dispatch_i18n_wire(
                &mut engine,
                NV_MOD_I18N_METHOD_SHOULD_MIRROR_ICON,
                &buf[..mirror_len],
                |reply| {
                    let mut r = ByteReader::new(reply);
                    mirrored = bool::decode(&mut r).unwrap();
                    r.finish().unwrap();
                },
            )
            .unwrap();
        }
    });
    assert_eq!(mirror_allocs, 0, "should_mirror_icon must allocate 0 bytes");
    assert!(mirrored);

    let mut live_count = 99u32;
    let (_, live_allocs) = count_allocs(|| {
        for _ in 0..64 {
            dispatch_i18n_wire(
                &mut engine,
                NV_MOD_I18N_METHOD_LIVE_TRANSLATOR_COUNT,
                &[],
                |reply| {
                    let mut r = ByteReader::new(reply);
                    live_count = u32::decode(&mut r).unwrap();
                    r.finish().unwrap();
                },
            )
            .unwrap();
        }
    });
    assert_eq!(live_allocs, 0, "live_translator_count must allocate 0 bytes");
    assert_eq!(live_count, 0);

    let plural_len = {
        let mut w = SliceWriter::new(&mut buf);
        "pl-PL".encode(&mut w).unwrap();
        PluralKind::Cardinal.encode(&mut w).unwrap();
        3i64.encode(&mut w).unwrap();
        w.written().len()
    };
    let mut cat = PluralCategory::Other;
    let mut plural = || {
        dispatch_i18n_wire(
            &mut engine,
            NV_MOD_I18N_METHOD_PLURAL_CATEGORY_INT,
            &buf[..plural_len],
            |reply| {
                let mut r = ByteReader::new(reply);
                cat = PluralCategory::decode(&mut r).unwrap();
                r.finish().unwrap();
            },
        )
        .unwrap();
    };
    // The first call opens the rules of the locale.
    plural();
    let (_, plural_allocs) = count_allocs(|| (0..64).for_each(|_| plural()));
    assert_eq!(plural_allocs, 0, "plural_category_int must allocate 0 bytes");
    assert_eq!(cat, PluralCategory::Few);

    // 2. Locale parsing, fallback chain, and negotiation
    let mut loc_info: Option<LocaleInfo> = None;
    dispatch_i18n_wire(&mut engine, NV_MOD_I18N_METHOD_PARSE_LOCALE, b"ar_EG", |reply| {
        let mut r = ByteReader::new(reply);
        loc_info = Some(LocaleInfo::decode(&mut r).unwrap());
        r.finish().unwrap();
    })
    .unwrap();
    let loc_info = loc_info.unwrap();
    assert_eq!(loc_info.canonical_tag, "ar-EG");
    assert_eq!(loc_info.direction, LocaleDirection::Rtl);
    assert!(loc_info.is_rtl);

    let fb_req = encode_req(|w| {
        "zh-Hans-CN".encode(w).unwrap();
        Some("en".to_owned()).encode(w).unwrap();
    });
    let mut chain: Vec<String> = Vec::new();
    dispatch_i18n_wire(&mut engine, NV_MOD_I18N_METHOD_FALLBACK_CHAIN, &fb_req, |reply| {
        let mut r = ByteReader::new(reply);
        chain = Vec::<String>::decode(&mut r).unwrap();
        r.finish().unwrap();
    })
    .unwrap();
    assert_eq!(chain, vec!["zh-Hans-CN", "zh-Hans", "zh", "en"]);

    let bm_req = encode_req(|w| {
        "de-AT".encode(w).unwrap();
        vec!["en-US".to_owned(), "de-DE".to_owned()].encode(w).unwrap();
    });
    let mut matched: Option<String> = None;
    dispatch_i18n_wire(&mut engine, NV_MOD_I18N_METHOD_BEST_MATCH, &bm_req, |reply| {
        matched = if reply.first() == Some(&1) {
            Some(core::str::from_utf8(&reply[1..]).unwrap().to_owned())
        } else {
            None
        };
    })
    .unwrap();
    assert_eq!(matched.as_deref(), Some("de-DE"));

    // 3. Translator lifecycle + EXT-5 MessageArg tagged-union variants
    let ct_req = encode_req(|w| {
        "en-US".encode(w).unwrap();
        "en-US".encode(w).unwrap();
    });
    let mut handle = TranslatorHandle(0);
    dispatch_i18n_wire(&mut engine, NV_MOD_I18N_METHOD_CREATE_TRANSLATOR, &ct_req, |reply| {
        let mut r = ByteReader::new(reply);
        handle = TranslatorHandle::decode(&mut r).unwrap();
        r.finish().unwrap();
    })
    .unwrap();
    assert_ne!(handle.raw(), 0);

    // Zero-alloc steady-state set_pseudo_localize
    let pseudo_toggle_len = {
        let mut w = SliceWriter::new(&mut buf);
        handle.encode(&mut w).unwrap();
        false.encode(&mut w).unwrap();
        w.written().len()
    };
    let (_, toggle_allocs) = count_allocs(|| {
        for _ in 0..64 {
            dispatch_i18n_wire(
                &mut engine,
                NV_MOD_I18N_METHOD_SET_PSEUDO_LOCALIZE,
                &buf[..pseudo_toggle_len],
                |_| {},
            )
            .unwrap();
        }
    });
    assert_eq!(toggle_allocs, 0, "set_pseudo_localize must allocate 0 bytes");

    let ins_req = encode_req(|w| {
        handle.encode(w).unwrap();
        "en-US".encode(w).unwrap();
        vec![
            MessageEntry {
                key: "items".to_owned(),
                template: "Hi {user}, {count, plural, =0 {no items} one {# item} other {# items}} (ratio {ratio}, exact {exact}, u {u}, f {f})".to_owned(),
            },
        ]
        .encode(w)
        .unwrap();
    });
    dispatch_i18n_wire(&mut engine, NV_MOD_I18N_METHOD_INSERT_MESSAGES, &ins_req, |_| {}).unwrap();

    let tr_req = encode_req(|w| {
        handle.encode(w).unwrap();
        "items".encode(w).unwrap();
        vec![
            MessageArg::Text {
                name: "user".to_owned(),
                value: "Ada".to_owned(),
            },
            MessageArg::Integer {
                name: "count".to_owned(),
                value: 3,
            },
            MessageArg::FixedDecimal {
                name: "ratio".to_owned(),
                value: 1.5,
                fraction_digits: 2,
            },
            MessageArg::DecimalText {
                name: "exact".to_owned(),
                value: "2.50".to_owned(),
            },
            MessageArg::Unsigned {
                name: "u".to_owned(),
                value: 7,
            },
            MessageArg::Number {
                name: "f".to_owned(),
                value: 4.25,
            },
        ]
        .encode(w)
        .unwrap();
    });
    let mut rendered = String::new();
    dispatch_i18n_wire(&mut engine, NV_MOD_I18N_METHOD_TRANSLATE, &tr_req, |reply| {
        rendered = String::from_utf8(reply.to_vec()).unwrap();
    })
    .unwrap();
    assert_eq!(rendered, "Hi Ada, 3 items (ratio 1.50, exact 2.50, u 7, f 4.25)");

    // Missing key triggers diagnostic
    let miss_req = encode_req(|w| {
        handle.encode(w).unwrap();
        "missing.key".encode(w).unwrap();
        Vec::<MessageArg>::new().encode(w).unwrap();
    });
    dispatch_i18n_wire(&mut engine, NV_MOD_I18N_METHOD_TRANSLATE, &miss_req, |reply| {
        assert_eq!(reply, b"missing.key");
    })
    .unwrap();
    let handle_req = encode_req(|w| handle.encode(w).unwrap());
    let mut diags: Vec<MissingKeyDiagnostic> = Vec::new();
    dispatch_i18n_wire(
        &mut engine,
        NV_MOD_I18N_METHOD_TAKE_MISSING_DIAGNOSTICS,
        &handle_req,
        |reply| {
            let mut r = ByteReader::new(reply);
            diags = Vec::<MissingKeyDiagnostic>::decode(&mut r).unwrap();
            r.finish().unwrap();
        },
    )
    .unwrap();
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].key, "missing.key");

    // set_locale
    let sl_req = encode_req(|w| {
        handle.encode(w).unwrap();
        "de-DE".encode(w).unwrap();
    });
    dispatch_i18n_wire(&mut engine, NV_MOD_I18N_METHOD_SET_LOCALE, &sl_req, |_| {}).unwrap();

    // 4. Formatting & metadata
    let num_req = encode_req(|w| {
        "en-US".encode(w).unwrap();
        1234.5f64.encode(w).unwrap();
        NumberFormatOptions {
            style: NumberStyle::Decimal,
            rounding_mode: RoundingMode::HalfAwayFromZero,
            min_fraction_digits: Some(2),
            max_fraction_digits: Some(2),
            use_grouping: true,
        }
        .encode(w)
        .unwrap();
    });
    dispatch_i18n_wire(&mut engine, NV_MOD_I18N_METHOD_FORMAT_NUMBER, &num_req, |reply| {
        assert_eq!(core::str::from_utf8(reply).unwrap(), "1,234.50");
    })
    .unwrap();

    let cur_req = encode_req(|w| {
        "en-US".encode(w).unwrap();
        12.5f64.encode(w).unwrap();
        "USD".encode(w).unwrap();
    });
    dispatch_i18n_wire(&mut engine, NV_MOD_I18N_METHOD_FORMAT_CURRENCY, &cur_req, |reply| {
        assert!(core::str::from_utf8(reply).unwrap().contains("12.50"));
    })
    .unwrap();

    let date_req = encode_req(|w| {
        "en-US".encode(w).unwrap();
        CalendarDate {
            year: 2026,
            month: 3,
            day: 15,
        }
        .encode(w)
        .unwrap();
        DateStyle::Short.encode(w).unwrap();
    });
    dispatch_i18n_wire(&mut engine, NV_MOD_I18N_METHOD_FORMAT_DATE, &date_req, |reply| {
        assert!(!reply.is_empty());
    })
    .unwrap();

    let time_req = encode_req(|w| {
        "de-DE".encode(w).unwrap();
        CalendarTime {
            hour: 14,
            minute: 30,
            second: 5,
        }
        .encode(w)
        .unwrap();
        TimeStyle::Short.encode(w).unwrap();
    });
    dispatch_i18n_wire(&mut engine, NV_MOD_I18N_METHOD_FORMAT_TIME, &time_req, |reply| {
        assert!(core::str::from_utf8(reply).unwrap().contains("14:30"));
    })
    .unwrap();

    let rel_req = encode_req(|w| {
        "en-US".encode(w).unwrap();
        (-2i64).encode(w).unwrap();
        RelativeUnit::Hour.encode(w).unwrap();
    });
    dispatch_i18n_wire(&mut engine, NV_MOD_I18N_METHOD_FORMAT_RELATIVE_TIME, &rel_req, |reply| {
        assert!(core::str::from_utf8(reply).unwrap().contains("2"));
    })
    .unwrap();

    let plf_req = encode_req(|w| {
        "en-US".encode(w).unwrap();
        PluralKind::Ordinal.encode(w).unwrap();
        2.0f64.encode(w).unwrap();
    });
    dispatch_i18n_wire(&mut engine, NV_MOD_I18N_METHOD_PLURAL_CATEGORY, &plf_req, |reply| {
        let mut r = ByteReader::new(reply);
        assert_eq!(PluralCategory::decode(&mut r).unwrap(), PluralCategory::Two);
    })
    .unwrap();

    dispatch_i18n_wire(&mut engine, NV_MOD_I18N_METHOD_FIRST_DAY_OF_WEEK, b"de-DE", |reply| {
        let mut r = ByteReader::new(reply);
        assert_eq!(Weekday::decode(&mut r).unwrap(), Weekday::Monday);
    })
    .unwrap();

    dispatch_i18n_wire(&mut engine, NV_MOD_I18N_METHOD_LOCALE_METADATA, b"en-US", |reply| {
        let mut r = ByteReader::new(reply);
        let meta = LocaleMetadata::decode(&mut r).unwrap();
        assert_eq!(meta.decimal_separator, ".");
    })
    .unwrap();

    dispatch_i18n_wire(&mut engine, NV_MOD_I18N_METHOD_PSEUDO_LOCALIZE, b"Hello {name}", |reply| {
        let s = core::str::from_utf8(reply).unwrap();
        assert!(s.starts_with('[') && s.ends_with(']') && s.contains("{name}"));
    })
    .unwrap();

    // 5. Destroy handle + double-close / use-after-close rejection
    dispatch_i18n_wire(&mut engine, NV_MOD_I18N_METHOD_DESTROY_TRANSLATOR, &handle_req, |_| {}).unwrap();
    assert!(
        dispatch_i18n_wire(&mut engine, NV_MOD_I18N_METHOD_DESTROY_TRANSLATOR, &handle_req, |_| unreachable!())
            .is_err()
    );
    assert!(
        dispatch_i18n_wire(&mut engine, NV_MOD_I18N_METHOD_SET_LOCALE, &sl_req, |_| unreachable!())
            .is_err()
    );
}
