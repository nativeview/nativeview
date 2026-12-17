use super::*;

fn words<K: FontSettingKind>(s: &FontSettings<K>) -> Vec<u32> {
    let mut out = Vec::new();
    assert!(s.write_words(&mut out));
    out
}

#[test]
fn tags_validate_and_build_numbered_features() {
    assert!(FontTag::from_str_ascii("wght").is_some());
    assert!(FontTag::from_str_ascii("wgt").is_none());
    assert!(FontTag::new([0x1F, b'a', b'b', b'c']).is_none());
    assert_eq!(FontTag::stylistic_set(1).unwrap().as_str(), "ss01");
    assert_eq!(FontTag::stylistic_set(20).unwrap().as_str(), "ss20");
    assert!(FontTag::stylistic_set(0).is_none());
    assert!(FontTag::stylistic_set(21).is_none());
    assert_eq!(FontTag::character_variant(7).unwrap().as_str(), "cv07");
    assert_eq!(FontTag::character_variant(99).unwrap().as_str(), "cv99");
    assert!(FontTag::character_variant(100).is_none());
}

#[test]
fn variations_canonicalize_validate_escape_and_reject_malformed_words() {
    let vars = FontVariations::new([
        FontVariationAxis::new(FontTag::OPSZ, 24.0).unwrap(),
        FontVariationAxis::new(FontTag::WGHT, 400.0).unwrap(),
        FontVariationAxis::new(FontTag::WGHT, 650.0).unwrap(),
    ]);
    assert_eq!(vars.as_slice().len(), 2);
    assert_eq!(vars.as_slice()[0].tag, FontTag::OPSZ);
    assert_eq!(vars.get(FontTag::WGHT), Some(650.0));
    assert_eq!(vars.to_css_string(), "\"opsz\" 24, \"wght\" 650");

    let w = words(&vars);
    assert!(FontVariations::validate(&w));
    let view = FontVariationsView::from_words(&w);
    assert_eq!(view.len(), 2);
    assert_eq!(view.get(1).unwrap().value, 650.0);
    assert_eq!(view.to_css_string(), "\"opsz\" 24, \"wght\" 650");

    // CSS escaping for `"` and `\` prevents CSS/HTML attribute breakout.
    let tricky = FontTag::new(*b"a\"\\z").unwrap();
    let tricky_vars = FontVariations::new([FontVariationAxis::new(tricky, 1.0).unwrap()]);
    assert_eq!(tricky_vars.to_css_string(), "\"a\\\"\\\\z\" 1");

    // `-0.0` canonicalizes to `+0.0` bits so wire deduplication matches PartialEq.
    let neg = FontVariations::new([FontVariationAxis::new(FontTag::SLNT, -0.0).unwrap()]);
    let pos = FontVariations::new([FontVariationAxis::new(FontTag::SLNT, 0.0).unwrap()]);
    assert_eq!(words(&neg), words(&pos));
    assert!(!FontVariations::validate(&[1, FontTag::SLNT.to_be_u32(), (-0.0_f32).to_bits()]));

    // Duplicate or unsorted tags are rejected.
    let (wght, opsz) = (FontTag::WGHT.to_be_u32(), FontTag::OPSZ.to_be_u32());
    assert!(!FontVariations::validate(&[2, wght, 400f32.to_bits(), wght, 700f32.to_bits()]));
    assert!(!FontVariations::validate(&[2, wght, 400f32.to_bits(), opsz, 16f32.to_bits()]));

    // 33 unique axes cap at 32.
    let many = (0u8..33).map(|i| {
        let tag = FontTag::new([b'a', b'a', b'a' + (i / 26), b'a' + (i % 26)]).unwrap();
        FontVariationAxis::new(tag, f32::from(i)).unwrap()
    });
    assert_eq!(FontVariations::new(many).as_slice().len(), MAX_FONT_SETTINGS);

    // Truncated views degrade without panicking.
    let raw = [5, wght];
    let trunc = FontVariationsView::from_words(&raw);
    assert_eq!(trunc.len(), 0);
    assert!(trunc.get(0).is_none());

    // NaN coordinates and non-ASCII tags are rejected; NaN never enters a list.
    assert!(!FontVariations::validate(&[1, wght, f32::NAN.to_bits()]));
    assert!(!FontVariations::validate(&[1, u32::from_be_bytes([0, b'a', b'b', b'c']), 1f32.to_bits()]));
    assert!(FontVariationAxis::new(FontTag::WGHT, f32::INFINITY).is_none());
}

#[test]
fn features_share_the_wire_format_and_keep_integer_values() {
    let feats = FontFeatures::new([
        FontFeature::on(FontTag::TNUM),
        FontFeature::new(FontTag::stylistic_set(1).unwrap(), 1).unwrap(),
        FontFeature::off(FontTag::LIGA),
        FontFeature::new(FontTag::character_variant(11).unwrap(), 3).unwrap(),
        FontFeature::off(FontTag::TNUM),
        FontFeature::on(FontTag::TNUM),
    ]);
    let tags: Vec<_> = feats.as_slice().iter().map(|f| f.tag.as_str().to_owned()).collect();
    assert_eq!(tags, ["cv11", "liga", "ss01", "tnum"]);
    assert_eq!(feats.get(FontTag::TNUM), Some(1));
    assert_eq!(feats.to_css_string(), "\"cv11\" 3, \"liga\" 0, \"ss01\" 1, \"tnum\" 1");

    // Feature values travel as exact `f32` integers, the same words an axis list would use.
    let w = words(&feats);
    assert_eq!(w[0], 4);
    assert_eq!(f32::from_bits(w[2]), 3.0);
    assert!(FontFeatures::validate(&w));
    assert!(FontVariations::validate(&w), "one wire format, one host decoder");
    let view = FontFeaturesView::from_words(&w);
    assert_eq!(view.iter().map(|f| f.value).collect::<Vec<_>>(), [3, 0, 1, 1]);

    // Out-of-range, fractional, negative and NaN feature words are rejected.
    let tnum = FontTag::TNUM.to_be_u32();
    for bad in [1.5f32, -1.0, -0.0, f32::NAN, 65536.0, f32::INFINITY] {
        assert!(!FontFeatures::validate(&[1, tnum, bad.to_bits()]), "{bad}");
    }
    assert!(FontFeatures::validate(&[1, tnum, 65535f32.to_bits()]));
    assert!(FontFeature::new(FontTag::TNUM, MAX_FONT_FEATURE_VALUE + 1).is_none());

    // Distinct kinds keep identical payloads apart in the resource store.
    assert_ne!(FontFeatures::KIND, FontVariations::KIND);

    // Editing helpers.
    let edited = feats.with(FontFeature::on(FontTag::ZERO)).without(|t| t == FontTag::LIGA);
    assert_eq!(edited.get(FontTag::ZERO), Some(1));
    assert_eq!(edited.get(FontTag::LIGA), None);
    assert_eq!(FontFeatures::default().to_css_string(), "normal");
}

#[test]
fn numeric_keywords_replace_their_opposites_and_normal_clears_only_numeric_tags() {
    let base = FontFeatures::new([FontFeature::on(FontTag::SMCP)]);
    let tab = FontNumeric::Tabular.apply(&base);
    assert_eq!(tab.get(FontTag::TNUM), Some(1));
    let prop = FontNumeric::Proportional.apply(&tab);
    assert_eq!((prop.get(FontTag::TNUM), prop.get(FontTag::PNUM)), (None, Some(1)));
    let all = [FontNumeric::Oldstyle, FontNumeric::SlashedZero, FontNumeric::DiagonalFractions, FontNumeric::Ordinal]
        .iter()
        .fold(prop, |f, k| k.apply(&f));
    let lining = FontNumeric::Lining.apply(&all);
    assert_eq!((lining.get(FontTag::ONUM), lining.get(FontTag::LNUM)), (None, Some(1)));
    let stacked = FontNumeric::StackedFractions.apply(&lining);
    assert_eq!((stacked.get(FontTag::FRAC), stacked.get(FontTag::AFRC)), (None, Some(1)));
    let normal = FontNumeric::Normal.apply(&stacked);
    assert_eq!(normal.as_slice(), &[FontFeature::on(FontTag::SMCP)]);
    for kw in ["normal-nums", "tabular-nums", "proportional-nums", "lining-nums", "oldstyle-nums",
        "slashed-zero", "diagonal-fractions", "stacked-fractions", "ordinal"] {
        assert!(FontNumeric::parse(kw).is_some(), "{kw}");
    }
    assert!(FontNumeric::parse("tabular").is_none());
}
