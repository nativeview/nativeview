//! An edited class has to look like the same class after a build.

use std::collections::HashSet;
use std::path::Path;

use nativeview_codec::{NvDecode, NvEncode};
use nativeview_style::{tw, PlatformKind, StyleEnv, StyleSpec, ThemeValues, TypedStyle};
use nativeview_style_live::{class_program, Expr};

macro_rules! compiled {
    ($($classes:literal)*) => {
        &[$(($classes, || tw!($classes))),*]
    };
}

type CompiledClass = (&'static str, fn() -> StyleSpec);

/// The classes, and what the compiler makes of them.
const CLASSES: &[CompiledClass] = classes!(compiled);

/// Every platform once, with everything else different too.
fn surroundings() -> Vec<(ThemeValues, StyleEnv)> {
    use PlatformKind::*;
    let themes = [
        ThemeValues::light,
        ThemeValues::dark,
        ThemeValues::high_contrast_light,
        ThemeValues::high_contrast_dark,
    ];
    [Macos, Ios, Android, Web, Windows, Linux, Tv]
        .into_iter()
        .enumerate()
        .map(|(i, platform)| {
            let n = i as f32;
            let env = StyleEnv {
                platform,
                is_rtl: i % 2 == 1,
                safe_insets: [n * 11.0, n * 2.0, n * 7.0, n * 3.0],
                keyboard_bottom: if i % 3 == 1 { 301.0 } else { 0.0 },
                dpr: 1.0 + n * 0.5,
                text_scale: 1.0 + n * 0.1,
                density_scale: 1.0 - n * 0.05,
                reduced_motion: i % 2 == 0,
                coarse_pointer: i % 2 == 1,
            };
            (themes[i % themes.len()](), env)
        })
        .collect()
}

/// The program as the app gets it.
fn sent(classes: &str) -> Expr {
    let program = class_program(classes).expect(classes);
    let sent = Expr::decode_exact(&program.encode_to_vec().expect("encode")).expect("decode");
    assert_eq!(sent, program, "{classes}");
    sent
}

#[test]
fn a_program_sets_what_the_compiled_class_sets() {
    let surroundings = surroundings();
    let mut wrong = Vec::new();
    for (classes, compiled) in CLASSES {
        let program = sent(classes);
        assert_eq!(program.check(), Ok(()), "{classes}");
        for (theme, env) in &surroundings {
            let compiled = compiled().resolve(theme, env);
            match program.apply(TypedStyle::new(), theme, env) {
                Ok(run) if run == compiled => {}
                Ok(run) => {
                    wrong.push(format!("{classes} ({:?}):\n  tw! {compiled:?}\n  run {run:?}", env.platform));
                    break;
                }
                Err(e) => {
                    wrong.push(format!("{classes}: {e}"));
                    break;
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} of {} differ:\n{}", wrong.len(), CLASSES.len(), wrong.join("\n"));
}

/// The classes an edit does not touch stay in the style: the program runs on top of them.
#[test]
fn a_program_runs_on_the_style_before_it() {
    let (theme, env) = (ThemeValues::light(), StyleEnv::default());
    let before = TypedStyle::new().padding(4.0).blur(2.0).opacity(0.5);
    let after = sent("brightness-50 pl-[10px]").apply(before.clone(), &theme, &env).unwrap();
    assert_eq!(after, before.brightness(0.5).padding_left(10.0));
}

/// A new utility is documented in `docs/STYLE-SUPPORT.md`, and compared here.
#[test]
fn every_documented_class_is_compared() {
    let document = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/STYLE-SUPPORT.md");
    let Ok(document) = std::fs::read_to_string(&document) else {
        // A packaged crate has no documentation of the workspace.
        return;
    };
    let compared: HashSet<&str> = CLASSES.iter().flat_map(|(classes, _)| classes.split_whitespace()).collect();
    let supported = document.split("\n## ").filter(|section| !section.contains("Non-Goals"));
    let rows = supported.flat_map(str::lines).filter(|line| line.starts_with('|'));
    let examples = rows.filter_map(|row| row.split('|').nth(2));
    let documented: Vec<&str> = examples.flat_map(|cell| cell.split('`').skip(1).step_by(2)).collect();
    assert!(documented.len() > 700, "{}", documented.len());
    let missing: Vec<&&str> = documented.iter().filter(|class| !compared.contains(**class)).collect();
    assert!(missing.is_empty(), "add them to `classes.rs`: {missing:?}");
}
