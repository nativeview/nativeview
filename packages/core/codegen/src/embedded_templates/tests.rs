use std::path::{Path, PathBuf};

use super::{EMBEDDED_TEMPLATES, TemplateDrift, template_drift, verify_embedded_templates};
use crate::CodegenError;

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "nve_embedded_templates_{name}_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn write(&self, name: &str, bytes: &[u8]) {
        let path = self.0.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const EMBEDDED: &[(&str, &[u8])] = &[
    ("c/abi.h", b"abi {{ x }}\n"),
    ("dart/abi.dart", b"dart\n"),
    ("top.txt", b"top"),
];

fn checkout_matching(name: &str) -> TempDir {
    let dir = TempDir::new(name);
    for &(file, bytes) in EMBEDDED {
        dir.write(file, bytes);
    }
    dir
}

fn drift(dir: &Path) -> TemplateDrift {
    template_drift(EMBEDDED, dir).unwrap().expect("drift")
}

#[test]
fn this_build_embeds_exactly_the_crate_templates() {
    let templates = Path::new(env!("CARGO_MANIFEST_DIR")).join("templates");
    verify_embedded_templates(&templates).unwrap();
    assert!(
        EMBEDDED_TEMPLATES.len() > 30,
        "every Askama template is embedded"
    );
    assert!(
        EMBEDDED_TEMPLATES.windows(2).all(|w| w[0].0 < w[1].0),
        "sorted, no duplicates"
    );
    assert!(
        EMBEDDED_TEMPLATES
            .iter()
            .all(|(name, _)| !name.contains('\\') && !name.starts_with('/'))
    );
}

#[test]
fn identical_checkout_has_no_drift() {
    let dir = checkout_matching("identical");
    assert_eq!(template_drift(EMBEDDED, &dir.0).unwrap(), None);
}

#[test]
fn dotfiles_are_not_templates() {
    let dir = checkout_matching("dotfiles");
    dir.write(".DS_Store", b"finder");
    dir.write("c/.abi.h.swp", b"vim");
    dir.write(".cache/x", b"dot dir");
    assert_eq!(template_drift(EMBEDDED, &dir.0).unwrap(), None);
}

#[test]
fn changed_bytes_are_reported() {
    let dir = checkout_matching("changed");
    dir.write("c/abi.h", b"abi {{ x }}\r\n");
    let drift = drift(&dir.0);
    assert_eq!(drift.changed, ["c/abi.h"]);
    assert!(drift.not_embedded.is_empty() && drift.removed.is_empty());
}

#[test]
fn template_added_after_the_build_is_reported() {
    // The 2026-11-29 case: a replayed binary lacking a newly added template.
    let dir = checkout_matching("added");
    dir.write("c/new_template.h", b"new");
    let drift = drift(&dir.0);
    assert_eq!(drift.not_embedded, ["c/new_template.h"]);
    assert!(drift.changed.is_empty() && drift.removed.is_empty());
}

#[test]
fn template_removed_on_disk_is_reported() {
    let dir = checkout_matching("removed");
    std::fs::remove_file(dir.0.join("dart/abi.dart")).unwrap();
    let drift = drift(&dir.0);
    assert_eq!(drift.removed, ["dart/abi.dart"]);
    assert!(drift.changed.is_empty() && drift.not_embedded.is_empty());
}

#[test]
fn template_moved_to_another_dir_is_both_removed_and_not_embedded() {
    let dir = checkout_matching("moved");
    std::fs::remove_file(dir.0.join("top.txt")).unwrap();
    dir.write("c/top.txt", b"top");
    let drift = drift(&dir.0);
    assert_eq!(
        (drift.removed.as_slice(), drift.not_embedded.as_slice()),
        (&["top.txt".to_owned()][..], &["c/top.txt".to_owned()][..])
    );
}

#[test]
fn drift_message_names_every_file_and_the_escape_hatch() {
    let dir = checkout_matching("message");
    dir.write("c/abi.h", b"changed");
    dir.write("ts/new.ts", b"new");
    std::fs::remove_file(dir.0.join("top.txt")).unwrap();
    let message = CodegenError::StaleTemplates(drift(&dir.0)).to_string();
    for needle in [
        "changed: c/abi.h",
        "not embedded: ts/new.ts",
        "removed on disk: top.txt",
        "RUSTC_WRAPPER= CARGO_INCREMENTAL=0",
        "CARGO_TARGET_DIR",
    ] {
        assert!(
            message.contains(needle),
            "{needle:?} missing from {message}"
        );
    }
}

#[test]
fn missing_templates_dir_is_an_io_error() {
    let dir = TempDir::new("missing");
    let err = template_drift(EMBEDDED, &dir.0.join("nope")).unwrap_err();
    assert!(matches!(err, CodegenError::Io { .. }), "{err:?}");
}
