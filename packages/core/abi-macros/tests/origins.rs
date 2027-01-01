//! `#[origins(..)]` records callers and what they set; `#[without_origins(..)]` changes nothing.
//! Builders do the same with both.

mod recorded {
    use nativeview_abi_macros::origins;
    include!("origins/library.rs");
}

mod plain {
    use nativeview_abi_macros::without_origins as origins;
    include!("origins/library.rs");
}

/// Runs the body for both versions of the library.
macro_rules! with_both {
    (|$library:ident| $body:block) => {
        {
            use recorded as $library;
            $body
        }
        {
            use plain as $library;
            $body
        }
    };
}

#[test]
fn builders_do_what_they_did_before() {
    with_both!(|library| {
        use library::{Style, Themed};
        let style = Style::new()
            .gap(4.0)
            .flag()
            .named("n", 2)
            .list([(1, 2), (3, 4)])
            .bounds("some", [Some(1), None, Some(3)])
            .early(true)
            .early(false)
            .generic([7u8, 8])
            .patterns(0, (5, 6), 0)
            .array([1, 2], core::marker::PhantomData)
            .inner(4)
            .themed("dark")
            .card()
            .both()
            .both_when(|| false)
            .with(Style::flag);
        assert_eq!(
            style.set,
            [
                "gap 4", "flag", "n", "n", "12", "34", "some 2", "late", "7", "8", "56", "[1, 2]", "8",
                "dark", "card", "gap 1", "flag", "flag", "gap 2", "flag"
            ]
        );
        assert_eq!(style.count(), 20);
        assert_eq!(Style::LIMIT, 3);
        let mut style = Style::new();
        Style::PUT(&mut style, "put");
        // SAFETY: The function is only marked unsafe.
        let style = unsafe { style.unchecked() };
        assert_eq!(style.set, ["put"]);
    });
}

#[test]
fn a_write_knows_its_line_and_what_it_sets() {
    with_both!(|library| {
        use library::{Style, Themed};
        let line = line!();
        let style = Style::new()
            .gap(4.0)
            .named("n", 2)
            .early(true)
            .patterns(0, (5, 6), 0)
            .inner(4)
            .themed("dark");
        let sets = |line: u32, set: &[&str]| (line, set.iter().map(|s| (*s).to_owned()).collect());
        let expected: Vec<(u32, Vec<String>)> = vec![
            sets(line + 2, &["gap 4"]),
            sets(line + 3, &["n", "n"]),
            sets(line + 4, &[]),
            sets(line + 5, &["56"]),
            sets(line + 6, &["8"]),
            sets(line + 7, &["dark"]),
        ];
        let records = std::any::type_name::<Style>().contains("recorded");
        assert_eq!(style.writes, if records { expected } else { Vec::new() });
    });
}

#[test]
fn a_builder_made_of_builders_is_one_write() {
    let line = line!() + 1;
    let style = recorded::Style::new().card();
    assert_eq!(style.writes, [(line, vec!["card".into(), "gap 1".into(), "flag".into()])]);
    let line = line!() + 1;
    let style = recorded::Style::new().both();
    assert_eq!(style.writes, [(line, vec!["flag".into(), "gap 2".into()])]);
}

#[test]
fn a_builder_that_passes_its_caller_on_keeps_the_line() {
    let line = line!() + 1;
    let style = recorded::Style::new().both_when(|| true);
    assert_eq!(style.writes, [(line, vec!["flag".into(), "gap 2".into()])]);
}

#[test]
fn callers_lead_out_of_the_library() {
    use recorded::Extra as _;
    let line = line!() + 1;
    let element = recorded::element(|n| n)
        .title("a")
        .extra()
        .through_c()
        .tracked();
    let places: Vec<_> = element.0.iter().map(|place| (place.file(), place.line())).collect();
    assert_eq!(places, [(file!(), line), (file!(), line + 1), (file!(), line + 2)]);
}

#[test]
fn without_the_attribute_callers_stay_in_the_library() {
    use plain::Extra as _;
    let element = plain::element(|n| n).title("a").extra().through_c().tracked();
    assert_eq!(element.0.len(), 3);
    for place in element.0 {
        assert!(place.file().ends_with("library.rs"), "{place}");
    }
}
