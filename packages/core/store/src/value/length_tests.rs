use super::{ContainerUnit, Length, ViewportUnit, WordValue};

#[test]
fn length_and_opt_length_roundtrip() {
    for v in [0.0f32, 1.0, 16.0, 0.5, 1234.0, -8.0] {
        assert_eq!(Length::points(v).value(), v);
        assert_eq!(Length::percent(v).value(), v);
        assert!(Length::points(v).is_points());
        assert!(Length::percent(v).is_percent());

        let p = Length::points(v);
        let pb = Some(p).to_bits();
        assert_ne!(pb, 0);
        assert_eq!(<Option<Length> as WordValue>::from_bits(pb), Some(p));

        let pct = Length::percent(v);
        let pcb = Some(pct).to_bits();
        assert_ne!(pcb, 0);
        assert_eq!(<Option<Length> as WordValue>::from_bits(pcb), Some(pct));
    }
    let third = Length::percent(100.0 / 3.0).value();
    assert!((third - 100.0 / 3.0).abs() < 1e-4);
    assert!(Length::AUTO.is_auto());
    assert_eq!(Length::from_bits(0b11), Length::AUTO);
    assert_eq!(Length::percent(50.0).resolve(200.0), Some(100.0));
    assert_eq!(Length::AUTO.resolve(200.0), None);

    assert_eq!(<Option<Length> as WordValue>::to_bits(None), 0);
    assert_eq!(<Option<Length> as WordValue>::from_bits(0), None);
    assert_eq!(<Option<Length> as WordValue>::from_bits(0x1234_5600), None);
    assert_eq!(
        <Option<Length> as WordValue>::from_bits(Some(Length::AUTO).to_bits()),
        Some(Length::AUTO)
    );
    assert_eq!(
        <Option<Length> as WordValue>::from_bits(Some(Length::ZERO).to_bits()),
        Some(Length::ZERO)
    );
    // Raw invalid tag 0b11 normalizes to AUTO and never aliases None.
    assert_eq!(
        <Option<Length> as WordValue>::from_bits(Some(Length(0b11)).to_bits()),
        Some(Length::AUTO)
    );
    assert_eq!(Length::points(12.5).to_dimension(), nativeview_abi::Dimension::Points(12.5));
    assert_eq!(Length::percent(75.0).to_dimension(), nativeview_abi::Dimension::Percent(75.0));
    assert_eq!(Length::AUTO.to_dimension(), nativeview_abi::Dimension::Auto);
    assert_eq!(Length(0b11).to_dimension(), nativeview_abi::Dimension::Auto);
}

#[test]
fn container_relative_units_roundtrip_and_resolve() {
    let cases = [
        (Length::cqw(50.0), ContainerUnit::Cqw, 50.0f32, 200.0f32),
        (Length::cqh(25.0), ContainerUnit::Cqh, 25.0f32, 50.0f32),
        (Length::cqi(10.0), ContainerUnit::Cqi, 10.0f32, 40.0f32),
        (Length::cqb(75.0), ContainerUnit::Cqb, 75.0f32, 150.0f32),
    ];
    for (len, unit, val, expected_px) in cases {
        assert_eq!(len.container_unit(), Some(unit));
        assert!(len.is_container_relative());
        assert!(!len.is_auto());
        assert!(!len.is_points());
        assert!(!len.is_percent());
        assert_eq!(len.value(), val);
        assert_eq!(Length::from_word(len.to_word()), len);
        let opt_bits = Some(len).to_bits();
        assert_ne!(opt_bits, 0);
        assert_eq!(<Option<Length> as WordValue>::from_bits(opt_bits), Some(len));
        assert_eq!(
            len.to_dimension(),
            match unit {
                ContainerUnit::Cqw => nativeview_abi::Dimension::Cqw(val),
                ContainerUnit::Cqh => nativeview_abi::Dimension::Cqh(val),
                ContainerUnit::Cqi => nativeview_abi::Dimension::Cqi(val),
                ContainerUnit::Cqb => nativeview_abi::Dimension::Cqb(val),
            }
        );
        assert_eq!(len.resolve(100.0), None);
        assert_eq!(len.resolve_with_container(100.0, 400.0, 200.0), Some(expected_px));
    }
    // All 16 6-bit sub-tags under low tag `10` are assigned; tag `11` normalizes to AUTO.
    assert_eq!(Length::from_word(0b11), Length::AUTO);
    assert_eq!(Length::from_word(0xFFFF_FFFF), Length::AUTO);
    assert_eq!(Length::cqw(f32::NAN).value(), 0.0);
    assert_eq!(Length::cqh(-0.0).value().to_bits(), 0.0f32.to_bits());
    // Quantization near f32::MAX must never overflow into +/-Inf.
    assert!(Length::vw(f32::MAX).value().is_finite());
    assert!(Length::vw(-f32::MAX).value().is_finite());
    // Exact integer fidelity up to 131,072 (17-bit mantissa).
    for exact in [0.0f32, 1.0, 100.0, 4096.0, 65_535.0, 131_072.0, -131_072.0] {
        assert_eq!(Length::vw(exact).value(), exact);
    }
}

#[test]
fn viewport_intrinsic_and_calc_units_roundtrip() {
    let vp_cases = [
        (Length::vw(100.0), ViewportUnit::Vw, 100.0f32, 1200.0f32),
        (Length::vh(50.0), ViewportUnit::Vh, 50.0, 400.0),
        (Length::dvh(100.0), ViewportUnit::Dvh, 100.0, 740.0),
        (Length::svh(100.0), ViewportUnit::Svh, 100.0, 700.0),
        (Length::lvh(100.0), ViewportUnit::Lvh, 100.0, 820.0),
        (Length::vmin(25.0), ViewportUnit::Vmin, 25.0, 200.0),
        (Length::vmax(10.0), ViewportUnit::Vmax, 10.0, 120.0),
    ];
    for (len, unit, val, expected_px) in vp_cases {
        assert_eq!(len.viewport_unit(), Some(unit));
        assert!(len.is_viewport_relative());
        assert!(!len.is_container_relative());
        assert!(!len.is_auto());
        assert_eq!(len.value(), val);
        assert_eq!(Length::from_word(len.to_word()), len);
        assert_eq!(len.resolve_viewport(1200.0, 800.0, 740.0, 700.0, 820.0), Some(expected_px));
        let opt_bits = Some(len).to_bits();
        assert_ne!(opt_bits, 0);
        assert_eq!(<Option<Length> as WordValue>::from_bits(opt_bits), Some(len));
    }

    // Intrinsic sizing keywords
    assert!(Length::MIN_CONTENT.is_min_content());
    assert!(Length::MIN_CONTENT.is_intrinsic_keyword());
    assert_eq!(Length::MIN_CONTENT.value(), 0.0);
    assert_eq!(Length::MIN_CONTENT.to_dimension(), nativeview_abi::Dimension::MinContent);
    assert!(Length::MAX_CONTENT.is_max_content());
    assert!(Length::MAX_CONTENT.is_intrinsic_keyword());
    assert_eq!(Length::MAX_CONTENT.value(), 0.0);
    assert_eq!(Length::MAX_CONTENT.to_dimension(), nativeview_abi::Dimension::MaxContent);

    // FitContent: unconstrained (0.0) and constrained (> 0.0)
    assert!(Length::FIT_CONTENT.is_fit_content());
    assert_eq!(Length::FIT_CONTENT.fit_content_limit(), None);
    assert_eq!(Length::fit_content(-5.0), Length::FIT_CONTENT);
    assert_eq!(Length::fit_content(f32::NAN), Length::FIT_CONTENT);
    let fc = Length::fit_content(320.0);
    assert!(fc.is_fit_content());
    assert_eq!(fc.fit_content_limit(), Some(320.0));
    assert_eq!(fc.to_dimension(), nativeview_abi::Dimension::FitContent(320.0));
    assert_eq!(<Option<Length> as WordValue>::from_bits(Some(fc).to_bits()), Some(fc));

    // Calc slot u16 roundtrip (0, arbitrary, u16::MAX) + canonical padding strip
    for slot in [0u16, 1, 7, 255, 0xABCD, u16::MAX] {
        let c = Length::calc(slot);
        assert!(c.is_calc());
        assert_eq!(c.calc_slot(), Some(slot));
        assert_eq!(c.value(), 0.0);
        assert_eq!(c.to_dimension(), nativeview_abi::Dimension::Calc(slot));
        assert_eq!(Length::from_word(c.to_word()), c);
        assert_eq!(Length::from_word(c.to_word() | 0x0000_FFC0), c);
        let opt_bits = Some(c).to_bits();
        assert_ne!(opt_bits, 0);
        assert_eq!(<Option<Length> as WordValue>::from_bits(opt_bits), Some(c));
    }

    // Raw reserved primary tag `0b11` returns 0.0 from `value()` rather than interpreting bits as f32.
    assert_eq!(Length(0x3F80_0003).value(), 0.0);
    assert_eq!(Length(0x42C8_0003).value(), 0.0);
}
