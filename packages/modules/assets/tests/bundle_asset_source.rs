//! `BundleAssetSource` edge cases (on Apple through the NSBundle C core, elsewhere through
//! `read_contained_file`) and registration in the process-wide chain.

use std::path::PathBuf;

use nativeview_assets::{
    bundle_asset_root, register_bundle_assets, strip_asset_scheme, BundleAssetSource, BUNDLE_ASSET_SOURCE_NAME,
};
use nativeview_resources::{AssetError, AssetSource, AssetSourceChain};

struct TempRoot(PathBuf);

impl TempRoot {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("nv_assets_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("root/icons")).expect("create temp root");
        Self(dir)
    }

    fn root(&self) -> PathBuf {
        self.0.join("root")
    }

    fn write(&self, rel: &str, bytes: &[u8]) {
        std::fs::write(self.0.join(rel), bytes).expect("write temp file");
    }
}

impl Drop for TempRoot {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn load(src: &BundleAssetSource, uri: &str) -> Result<Vec<u8>, AssetError> {
    src.load(uri).expect("asset:// handled").map(|p| p.bytes.into_vec())
}

#[test]
fn scheme_is_case_insensitive_trimmed_and_exclusive() {
    assert_eq!(strip_asset_scheme("  AsSeT://a/b.png\t"), Some("a/b.png"));
    for other in ["file:///a", "assets://a", "asset:/a", "nv-path://data/a", "", "asset:"] {
        assert_eq!(strip_asset_scheme(other), None, "{other:?}");
        let src = BundleAssetSource::from_dir("/nonexistent");
        assert!(!src.can_load(other));
        assert!(src.load(other).is_none());
    }
}

#[test]
fn loads_files_and_rejects_traversal_in_every_encoding() {
    let tmp = TempRoot::new("load");
    tmp.write("root/icons/mark.bin", b"hello-bundle");
    tmp.write("root/a b.bin", b"space");
    tmp.write("secret.bin", b"outside");
    let src = BundleAssetSource::from_dir(tmp.root());

    assert_eq!(load(&src, "asset://icons/mark.bin").unwrap(), b"hello-bundle");
    assert_eq!(load(&src, " ASSET://icons/mark.bin ").unwrap(), b"hello-bundle");
    assert_eq!(load(&src, "asset://a%20b.bin").unwrap(), b"space");
    assert!(src.can_load("Asset://icons/mark.bin"));

    for uri in [
        "asset://../secret.bin",
        "asset://icons/../../secret.bin",
        "asset:///etc/passwd",
        "asset://%2Fetc%2Fpasswd",
        "asset://icons\\mark.bin",
        "asset://icons%5Cmark.bin",
        "asset://%2e%2e/secret.bin",
        "asset://%2E%2E%2Fsecret.bin",
        "asset://icons/mark.bin%00.png",
        "asset://C:/Windows/win.ini",
    ] {
        assert_eq!(load(&src, uri), Err(AssetError::PathTraversal), "{uri}");
    }
    for uri in ["asset://", "asset://icons//mark.bin", "asset://%zz", "asset://a%"] {
        assert!(matches!(load(&src, uri), Err(AssetError::InvalidUri(_))), "{uri}");
    }
    assert_eq!(load(&src, "asset://%ff.bin"), Err(AssetError::InvalidEncoding));
}

#[test]
fn missing_files_roots_and_non_regular_files() {
    let tmp = TempRoot::new("kinds");
    let src = BundleAssetSource::from_dir(tmp.root());
    assert_eq!(load(&src, "asset://missing.bin"), Err(AssetError::NotFound));
    assert_eq!(load(&src, "asset://missing/dir/x.bin"), Err(AssetError::NotFound));
    assert_eq!(load(&src, "asset://icons"), Err(AssetError::NotRegularFile));

    let gone = BundleAssetSource::from_dir(tmp.0.join("no-such-root"));
    assert_eq!(load(&gone, "asset://icons/mark.bin"), Err(AssetError::NotFound));
    // Traversal is reported before the missing root is touched.
    assert_eq!(load(&gone, "asset://../x"), Err(AssetError::PathTraversal));

    #[cfg(unix)]
    {
        let fifo = tmp.root().join("pipe");
        let made = std::process::Command::new("mkfifo").arg(&fifo).status().unwrap();
        assert!(made.success());
        // Must return at once instead of blocking on a writer.
        assert_eq!(load(&src, "asset://pipe"), Err(AssetError::NotRegularFile));
    }
}

#[cfg(unix)]
#[test]
fn symlinks_resolve_inside_root_only() {
    use std::os::unix::fs::symlink;
    let tmp = TempRoot::new("links");
    tmp.write("root/icons/real.bin", b"real");
    tmp.write("secret.bin", b"outside");
    symlink(tmp.0.join("secret.bin"), tmp.root().join("escape.bin")).unwrap();
    symlink(&tmp.0, tmp.root().join("up")).unwrap();
    symlink(tmp.root().join("icons/real.bin"), tmp.root().join("alias.bin")).unwrap();
    symlink(tmp.root(), tmp.root().join("self")).unwrap();
    let src = BundleAssetSource::from_dir(tmp.root());

    assert_eq!(load(&src, "asset://escape.bin"), Err(AssetError::PathTraversal));
    assert_eq!(load(&src, "asset://up/secret.bin"), Err(AssetError::PathTraversal));
    assert_eq!(load(&src, "asset://alias.bin").unwrap(), b"real");
    assert_eq!(load(&src, "asset://self/icons/real.bin").unwrap(), b"real");
    assert_eq!(load(&src, "asset://self"), Err(AssetError::NotRegularFile));

    // A root that is itself a symlink is canonicalized, not rejected.
    let linked_root = tmp.0.join("linked-root");
    symlink(tmp.root(), &linked_root).unwrap();
    assert_eq!(load(&BundleAssetSource::from_dir(linked_root), "asset://icons/real.bin").unwrap(), b"real");

    // A sibling sharing the root's name prefix is outside the root.
    std::fs::create_dir_all(tmp.0.join("root-evil")).unwrap();
    tmp.write("root-evil/x.bin", b"evil");
    symlink(tmp.0.join("root-evil/x.bin"), tmp.root().join("prefix.bin")).unwrap();
    assert_eq!(load(&src, "asset://prefix.bin"), Err(AssetError::PathTraversal));
}

#[test]
fn byte_cap_is_inclusive() {
    let tmp = TempRoot::new("cap");
    tmp.write("root/exact.bin", &[7u8; 32]);
    tmp.write("root/big.bin", &[7u8; 33]);
    tmp.write("root/empty.bin", b"");
    let src = BundleAssetSource::from_dir(tmp.root()).with_max_bytes(32);
    assert_eq!(src.max_bytes(), 32);
    assert_eq!(load(&src, "asset://exact.bin").unwrap().len(), 32);
    assert_eq!(load(&src, "asset://empty.bin").unwrap(), b"");
    assert_eq!(load(&src, "asset://big.bin"), Err(AssetError::TooLarge { size: 33, limit: 32 }));
    let zero = BundleAssetSource::from_dir(tmp.root()).with_max_bytes(0);
    assert_eq!(load(&zero, "asset://empty.bin").unwrap(), b"");
    assert_eq!(load(&zero, "asset://exact.bin"), Err(AssetError::TooLarge { size: 32, limit: 0 }));
}

#[test]
fn discovered_root_is_exe_adjacent_outside_app_bundles() {
    let exe_dir = std::env::current_exe().unwrap().parent().unwrap().to_path_buf();
    // `cargo test` binaries are never inside an `.app`, so every desktop platform (and Apple's
    // NSBundle core) falls back to `<exe dir>/assets`.
    let root = bundle_asset_root().expect("desktop root");
    assert_eq!(std::fs::canonicalize(root.parent().unwrap()).unwrap(), std::fs::canonicalize(&exe_dir).unwrap());
    assert_eq!(root.file_name(), Some("assets".as_ref()));
    assert_eq!(BundleAssetSource::discover().root(), Some(root.as_path()));
}

#[test]
fn register_bundle_assets_serves_the_global_chain() {
    let root = bundle_asset_root().unwrap();
    let name = format!("nv_assets_global_{}.bin", std::process::id());
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join(&name), b"global").unwrap();
    let uri = format!("asset://{name}");

    let first = register_bundle_assets();
    let second = register_bundle_assets();
    assert_eq!(second.name(), BUNDLE_ASSET_SOURCE_NAME);
    assert_eq!(second.root(), Some(root.as_path()));
    let global = AssetSourceChain::global();
    let payload = global.load(&uri).expect("handled").expect("loaded");
    assert_eq!(&*payload.bytes, b"global");
    assert_eq!(global.load("asset://../escape"), Some(Err(AssetError::PathTraversal)));

    // Re-registration replaced the first instance rather than stacking a duplicate.
    assert!(global.unregister(BUNDLE_ASSET_SOURCE_NAME));
    assert!(!global.unregister(BUNDLE_ASSET_SOURCE_NAME));
    assert!(global.load(&uri).is_none());
    drop((first, second));
    let _ = std::fs::remove_file(root.join(&name));
    let _ = std::fs::remove_dir(&root);
}
