use std::collections::HashSet;

use crate::{Check, Host, MIN_SKIP_REASON, SKIPS, cases};

#[test]
fn cases_are_unique_deterministic_and_cover_every_check_kind() {
    let a = cases();
    assert_eq!(a, cases(), "cases must build byte-identical frames every time");
    let mut names = HashSet::new();
    for c in &a {
        assert!(names.insert(c.name), "duplicate case `{}`", c.name);
        assert!(c.name.split_once('/').is_some_and(|(f, s)| !f.is_empty() && !s.is_empty()), "`{}`: <family>/<scenario>", c.name);
        let delivered = c.checks.iter().filter(|k| matches!(k, Check::Frame(_))).count();
        assert_eq!(delivered, c.frames.len(), "`{}` delivers every frame once", c.name);
        assert!(c.frames.iter().all(|f| f.starts_with(b"NV02")), "`{}`: NV02 frames", c.name);
    }
    let kinds: HashSet<&str> = a.iter().flat_map(|c| c.checks.iter().map(Check::kind)).collect();
    for kind in [
        "frame",
        "expect_frame",
        "expect_absent",
        "expect_hit",
        "click",
        "key",
        "expect_events",
        "expect_a11y",
        "expect_a11y_checked",
        "expect_a11y_value",
        "expect_pixel",
        "focus",
        "expect_focus",
        "expect_close_events",
        "scroll",
        "expect_scroll_offset",
    ] {
        assert!(kinds.contains(kind), "no case uses `{kind}`");
    }
}

#[test]
fn skips_name_known_cases_with_reasons() {
    let names: HashSet<&str> = cases().iter().map(|c| c.name).collect();
    for s in SKIPS {
        assert!(names.contains(s.case), "skip of unknown case `{}`", s.case);
        assert!(s.reason.len() >= MIN_SKIP_REASON, "skip `{}` on {} needs a reason", s.case, s.host.id());
    }
    for h in Host::ALL {
        assert_eq!(Host::from_id(h.id()), Some(h));
    }
}

#[cfg(feature = "pack-probes")]
#[test]
fn pack_cases_are_unique_deterministic_and_nv02() {
    let a = crate::pack_cases();
    assert_eq!(a, crate::pack_cases(), "pack_cases must build byte-identical frames");
    let core_names: HashSet<&str> = cases().iter().map(|c| c.name).collect();
    let mut pack_names = HashSet::new();
    for c in &a {
        assert!(c.name.starts_with("pack/"), "`{}` must live under `pack/`", c.name);
        assert!(pack_names.insert(c.name), "duplicate pack case `{}`", c.name);
        assert!(!core_names.contains(c.name), "pack case `{}` collides with core case", c.name);
        let delivered = c.checks.iter().filter(|k| matches!(k, Check::Frame(_))).count();
        assert_eq!(delivered, c.frames.len(), "`{}` delivers every frame once", c.name);
        assert!(c.frames.iter().all(|f| f.starts_with(b"NV02")), "`{}`: NV02 frames", c.name);
    }
}
