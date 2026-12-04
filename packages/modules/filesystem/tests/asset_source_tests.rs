//! Tests for [`StandardPathAssetSource`] (`nv-path://<category>/<rel>`).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use nativeview_filesystem::{
    register_standard_path_assets, MemoryFilesystem, StandardPathAssetSource, StandardPathKind,
};
use nativeview_resources::{AssetError, AssetSource, AssetSourceChain};

const APP: &str = "com.example.app";

struct Fixture {
    root: PathBuf,
    fs: Arc<MemoryFilesystem>,
}

impl Fixture {
    fn new(tag: &str) -> Self {
        let root = std::env::temp_dir().join(format!("nv_std_path_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let fs = Arc::new(MemoryFilesystem::new());
        for (name, kind) in [
            ("data", StandardPathKind::Data),
            ("cache", StandardPathKind::Cache),
            ("documents", StandardPathKind::Documents),
            ("config", StandardPathKind::Config),
        ] {
            let dir = root.join(name);
            std::fs::create_dir_all(&dir).expect("create category dir");
            fs.set_standard_path(kind, dir.to_string_lossy().into_owned());
        }
        Self { root, fs }
    }

    /// Writes `<category>/<rest>` under the category's app directory (`outside.txt`-style paths
    /// without a category land in the fixture root, outside every category).
    fn write(&self, rel: &str, bytes: &[u8]) -> PathBuf {
        let path = match rel.split_once('/') {
            Some((category, rest)) => self.root.join(category).join(APP).join(rest),
            None => self.root.join(rel),
        };
        std::fs::create_dir_all(path.parent().expect("parent")).expect("create parent");
        std::fs::write(&path, bytes).expect("write fixture");
        path
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn resolves_default_categories_with_percent_decoding_and_byte_cap() {
    let fx = Fixture::new("defaults");
    fx.write("data/sub dir/hello.txt", b"from-data");
    fx.write("cache/big.bin", &[1u8; 64]);
    let src = StandardPathAssetSource::with_kinds(Arc::clone(&fx.fs), APP, nativeview_filesystem::DEFAULT_ASSET_PATH_KINDS, 32)
        .expect("valid app dir");

    assert!(src.can_load("NV-PATH://data/x") && !src.can_load("file:///etc/passwd"));
    assert!(src.load("file:///etc/passwd").is_none());
    let loaded = src.load("nv-path://DATA/sub%20dir/hello.txt").unwrap().unwrap();
    assert_eq!(&*loaded.bytes, b"from-data");
    assert_eq!(src.load("nv-path://cache/big.bin"), Some(Err(AssetError::TooLarge { size: 64, limit: 32 })));
    assert_eq!(src.load("nv-path://data/missing.txt"), Some(Err(AssetError::NotFound)));
    assert_eq!(src.load("nv-path://unknown/foo.txt"), Some(Err(AssetError::Unsupported)));
    assert!(matches!(src.load("nv-path://data"), Some(Err(AssetError::InvalidUri(_)))));
    assert_eq!(src.load("nv-path://data/sub%20dir"), Some(Err(AssetError::NotRegularFile)));
}

#[test]
fn user_and_config_directories_are_opt_in() {
    let fx = Fixture::new("optin");
    fx.write("documents/private.txt", b"secret");
    fx.write("config/token.json", b"{}");
    let default = StandardPathAssetSource::new(Arc::clone(&fx.fs), APP).unwrap();
    assert_eq!(default.load("nv-path://documents/private.txt"), Some(Err(AssetError::Unsupported)));
    assert_eq!(default.load("nv-path://config/token.json"), Some(Err(AssetError::Unsupported)));

    let allowed = StandardPathAssetSource::with_kinds(Arc::clone(&fx.fs), APP, &[StandardPathKind::Documents], 1024).unwrap();
    assert_eq!(&*allowed.load("nv-path://documents/private.txt").unwrap().unwrap().bytes, b"secret");
    assert_eq!(allowed.load("nv-path://data/x"), Some(Err(AssetError::Unsupported)));
}

#[test]
fn rejects_traversal_encoded_escapes_and_malformed_paths() {
    let fx = Fixture::new("traversal");
    fx.write("secret.txt", b"outside");
    let src = StandardPathAssetSource::new(Arc::clone(&fx.fs), APP).unwrap();
    for bad in [
        "nv-path://data/../secret.txt",
        "nv-path://data/%2e%2e/secret.txt",
        "nv-path://data/%2E%2E%2Fsecret.txt",
        "nv-path://data//etc/passwd",
        "nv-path://data/%2fetc/passwd",
        "nv-path://data/a\\b.txt",
        "nv-path://data/a%5cb.txt",
        "nv-path://data/a%00b.txt",
        "nv-path://data/C:/secret.txt",
    ] {
        assert_eq!(src.load(bad), Some(Err(AssetError::PathTraversal)), "{bad}");
    }
    for malformed in ["nv-path://data/a%2", "nv-path://data/a%zz", "nv-path://data/", "nv-path://data/a//b"] {
        assert!(matches!(src.load(malformed), Some(Err(AssetError::InvalidUri(_)))), "{malformed}");
    }
    assert_eq!(src.load("nv-path://data/%ff.txt"), Some(Err(AssetError::InvalidEncoding)));
}

#[cfg(unix)]
#[test]
fn symlinks_escaping_the_category_root_are_rejected() {
    let fx = Fixture::new("symlink");
    let outside = fx.write("outside.txt", b"outside");
    fx.write("data/inside.txt", b"inside");
    let data = fx.root.join("data").join(APP);
    std::os::unix::fs::symlink(&outside, data.join("escape.txt")).unwrap();
    std::os::unix::fs::symlink(Path::new("inside.txt"), data.join("alias.txt")).unwrap();
    std::os::unix::fs::symlink(&fx.root, data.join("up")).unwrap();
    let src = StandardPathAssetSource::new(Arc::clone(&fx.fs), APP).unwrap();
    assert_eq!(src.load("nv-path://data/escape.txt"), Some(Err(AssetError::PathTraversal)));
    assert_eq!(src.load("nv-path://data/up/outside.txt"), Some(Err(AssetError::PathTraversal)));
    assert_eq!(&*src.load("nv-path://data/alias.txt").unwrap().unwrap().bytes, b"inside");
}

#[test]
fn registration_serves_the_global_chain() {
    let fx = Fixture::new("global");
    fx.write("data/g.txt", b"global");
    register_standard_path_assets(Arc::clone(&fx.fs), APP).unwrap();
    let loaded = AssetSourceChain::global().load("nv-path://data/g.txt").unwrap().unwrap();
    assert_eq!(&*loaded.bytes, b"global");
    assert!(AssetSourceChain::global().unregister("standard-path"));
}

#[test]
fn categories_resolve_to_the_app_directory_never_the_shared_one() {
    let fx = Fixture::new("appdir");
    std::fs::write(fx.root.join("data").join("other-app.db"), b"shared").expect("write");
    fx.write("data/own.txt", b"own");
    let src = StandardPathAssetSource::new(Arc::clone(&fx.fs), APP).unwrap();
    assert_eq!(&*src.load("nv-path://data/own.txt").unwrap().unwrap().bytes, b"own");
    assert_eq!(src.load("nv-path://data/other-app.db"), Some(Err(AssetError::NotFound)));
    assert_eq!(src.load("nv-path://data/%2e%2e/other-app.db"), Some(Err(AssetError::PathTraversal)));
    for bad in ["", "..", "a/b", "a\\b", "/abs"] {
        assert!(StandardPathAssetSource::new(Arc::clone(&fx.fs), bad).is_err(), "{bad}");
    }
}
