//! `AssetSource` seam: path validation and percent decoding, `file://` authority rules, regular-file
//! and size enforcement, symlink containment, registration semantics, re-entrant and concurrent
//! registration, and zero-allocation chain dispatch.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use nativeview_resources::{
    decode_relative_asset_path, is_windows_device_name, percent_decode_path, read_bounded_file,
    read_contained_file, strip_uri_scheme, trim_uri_ascii, validate_relative_asset_path,
    AssetError, AssetPayload, AssetSource, AssetSourceChain,
    FileAssetSource,
};
use nativeview_test_support::{assert_counts_only_this_thread, count_allocs};

#[path = "../support/named_source.rs"]
mod named_source;
use named_source::Named;

const NAMES: [&str; 10] = ["s0", "s1", "s2", "s3", "s4", "s5", "s6", "s7", "s8", "s9"];

fn scratch_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("nv_asset_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create scratch dir");
    dir
}

#[test]
fn relative_paths_and_percent_decoding_are_strict() {
    for ok in [
        "a.png", "icons/logo.png", "a/b/c.d", "with space.bin", "CONFIG", "console.log", "nullable.png", "com10",
        "lpt", "auxiliary/x.png", "COM¹0", "COMx",
    ] {
        assert_eq!(validate_relative_asset_path(ok), Ok(ok));
    }
    for bad in [
        "../a", "a/../b", "a/..", ".", "./a", "a\\b", "a\0b", "/abs", "C:/data/x.png", "c:x", "sub/D:x",
        "logo.png:stream", "a:b", "a//b:c", "CON", "con.txt", "icons/Nul.png", "aux.tar.gz", "COM1", "lpt9.log",
        "com0", "COM¹", "lpt³.x", "con .txt", "nul  ", "PRN.",
    ] {
        assert_eq!(validate_relative_asset_path(bad), Err(AssetError::PathTraversal), "{bad}");
    }
    assert!(matches!(validate_relative_asset_path(""), Err(AssetError::InvalidUri(_))));
    assert!(matches!(validate_relative_asset_path("a//b"), Err(AssetError::InvalidUri(_))));
    assert!(!is_windows_device_name("co€") && !is_windows_device_name("") && is_windows_device_name("AUX"));

    // URI trimming is exactly ASCII space, \t, \n, \v, \f, \r: never Unicode spaces.
    assert_eq!(trim_uri_ascii(" \t\n\u{b}\u{c}\rx \u{b}"), "x");
    for kept in ["\u{a0}x", "x\u{2003}", "\u{85}x", "\u{1c}x"] {
        assert_eq!(trim_uri_ascii(kept), kept);
    }
    assert_eq!(strip_uri_scheme("\u{b} FILE:///a ", "file://"), Some("/a"));
    assert_eq!(strip_uri_scheme("\u{a0}file:///a", "file://"), None);

    assert_eq!(percent_decode_path("plain+name/a.png").as_deref(), Ok("plain+name/a.png"));
    assert_eq!(percent_decode_path("a%20b%2Fc").as_deref(), Ok("a b/c"));
    assert_eq!(percent_decode_path("caf%C3%A9").as_deref(), Ok("café"));
    assert_eq!(percent_decode_path("bad%FF"), Err(AssetError::InvalidEncoding));
    assert_eq!(percent_decode_path("nul%00"), Err(AssetError::PathTraversal));
    assert_eq!(percent_decode_path("nul\0raw"), Err(AssetError::PathTraversal));
    assert_eq!(percent_decode_path("%00%zz"), Err(AssetError::PathTraversal));
    assert_eq!(percent_decode_path("%FF%00"), Err(AssetError::PathTraversal));
    assert!(matches!(percent_decode_path("%zz%00"), Err(AssetError::InvalidUri(_))));
    for malformed in ["%", "%2", "%zz", "%+F"] {
        assert!(matches!(percent_decode_path(malformed), Err(AssetError::InvalidUri(_))), "{malformed}");
    }
    // Escapes cannot smuggle traversal past the validator.
    assert_eq!(decode_relative_asset_path("%2e%2e/secret"), Err(AssetError::PathTraversal));
    assert_eq!(decode_relative_asset_path("a%2f..%2fb"), Err(AssetError::PathTraversal));
    assert_eq!(decode_relative_asset_path("icons/a%20b.png").as_deref(), Ok("icons/a b.png"));
}

#[test]
fn file_source_authority_regular_files_and_size_caps() {
    let dir = scratch_dir("file");
    let spaced = dir.join("hello world.bin");
    std::fs::write(&spaced, b"file-bytes").unwrap();
    std::fs::write(dir.join("big.bin"), vec![9u8; 64]).unwrap();
    let path = |name: &str| dir.join(name).to_string_lossy().replace(' ', "%20");
    let src = FileAssetSource::with_max_bytes(32);

    for uri in [format!("file://{}", path("hello world.bin")), format!("FILE://LOCALHOST{}", path("hello world.bin"))] {
        assert_eq!(&*src.load(&uri).unwrap().unwrap().bytes, b"file-bytes", "{uri}");
    }
    for bad_authority in ["file://etc/passwd", "file://server/share/x", "file://localhostfoo/x", "file://localhost", "file://"] {
        assert!(matches!(src.load(bad_authority), Some(Err(AssetError::InvalidUri(_)))), "{bad_authority}");
    }
    assert_eq!(src.load(&format!("file://{}", path("big.bin"))), Some(Err(AssetError::TooLarge { size: 64, limit: 32 })));
    assert_eq!(src.load(&format!("file://{}", path("missing.bin"))), Some(Err(AssetError::NotFound)));
    assert_eq!(src.load("file:///tmp/bad%00file"), Some(Err(AssetError::PathTraversal)));
    assert_eq!(src.load("file:///tmp/bad%FFfile"), Some(Err(AssetError::InvalidEncoding)));
    assert_eq!(src.load(&format!("file://{}", dir.to_string_lossy())), Some(Err(AssetError::NotRegularFile)));
    assert!(src.load("https://example.com/a.png").is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn fifo_is_rejected_instead_of_blocking_the_reader() {
    let dir = scratch_dir("fifo");
    let fifo = dir.join("pipe");
    let status = std::process::Command::new("mkfifo").arg(&fifo).status().unwrap();
    assert!(status.success());
    assert_eq!(read_bounded_file(&fifo, 1024), Err(AssetError::NotRegularFile));
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn contained_reads_resolve_symlinks_and_stay_under_the_root() {
    let dir = scratch_dir("contain");
    let root = dir.join("root");
    std::fs::create_dir_all(root.join("sub")).unwrap();
    std::fs::write(root.join("sub/ok.bin"), b"inside").unwrap();
    std::fs::write(dir.join("secret.bin"), b"outside").unwrap();
    std::os::unix::fs::symlink(dir.join("secret.bin"), root.join("escape.bin")).unwrap();
    std::os::unix::fs::symlink(root.join("sub/ok.bin"), root.join("alias.bin")).unwrap();

    assert_eq!(&*read_contained_file(&root, "sub/ok.bin", 64).unwrap().bytes, b"inside");
    assert_eq!(&*read_contained_file(&root, "alias.bin", 64).unwrap().bytes, b"inside");
    assert_eq!(read_contained_file(&root, "escape.bin", 64), Err(AssetError::PathTraversal));
    assert_eq!(read_contained_file(&root, "%2e%2e/secret.bin", 64), Err(AssetError::PathTraversal));
    assert_eq!(read_contained_file(&root, "missing.bin", 64), Err(AssetError::NotFound));
    assert_eq!(read_contained_file(&root, "sub", 64), Err(AssetError::NotRegularFile));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn registration_priority_replacement_and_errors() {
    let chain = AssetSourceChain::new();
    assert!(chain.load("mem://a").is_none(), "empty chain declines");
    assert!(!chain.can_load("mem://a"));

    let low = Named::new("low");
    low.insert("mem://a", b"low", None);
    let high = Named::new("high");
    high.insert("mem://a", b"high", Some("text/plain"));
    chain.push(low.clone());
    chain.register(high.clone());
    let hit = chain.load("mem://a").unwrap().unwrap();
    assert_eq!((&*hit.bytes, hit.media_type.as_deref()), (b"high".as_slice(), Some("text/plain")));

    // Registering under an existing name replaces it.
    let high2 = Named::new("high");
    chain.register(high2);
    assert_eq!(chain.len(), 2);
    assert_eq!(&*chain.load("mem://a").unwrap().unwrap().bytes, b"low");
    assert!(chain.unregister("low"));
    assert!(!chain.unregister("low"));
    assert!(chain.load("mem://a").is_none());

    // First error is reported when no source succeeds; a later success still wins.
    let failing = FileAssetSource::with_max_bytes(1);
    chain.register(Arc::new(failing));
    assert!(matches!(chain.load("file://bad-authority/x"), Some(Err(AssetError::InvalidUri(_)))));
}

/// Registers another source from inside `load` (re-entrancy) and counts calls.
struct Reentrant {
    chain: Arc<AssetSourceChain>,
    calls: AtomicUsize,
}

impl AssetSource for Reentrant {
    fn name(&self) -> &'static str {
        "reentrant"
    }
    fn can_load(&self, _uri: &str) -> bool {
        true
    }
    fn load(&self, _uri: &str) -> Option<Result<AssetPayload, AssetError>> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        self.chain.register(Named::new(NAMES[self.calls.load(Ordering::Relaxed) % NAMES.len()]));
        None
    }
}

#[test]
fn reentrant_and_concurrent_registration_never_deadlock_or_double_visit() {
    let chain = Arc::new(AssetSourceChain::new());
    for name in NAMES {
        chain.push(Named::new(name));
    }
    let reentrant = Arc::new(Reentrant { chain: Arc::clone(&chain), calls: AtomicUsize::new(0) });
    chain.push(reentrant.clone());
    assert!(chain.load("mem://x").is_none());
    assert_eq!(reentrant.calls.load(Ordering::Relaxed), 1, "visited exactly once despite re-entrant registration");

    std::thread::scope(|scope| {
        for t in 0..4 {
            let chain = &chain;
            scope.spawn(move || {
                for i in 0..200 {
                    if t % 2 == 0 {
                        chain.register(Named::new(NAMES[i % NAMES.len()]));
                    } else {
                        let _ = chain.load("mem://x");
                    }
                }
            });
        }
    });
    assert!(chain.len() <= NAMES.len() + 1);
}

#[test]
fn chain_dispatch_allocates_nothing_in_steady_state() {
    assert_counts_only_this_thread();
    let chain = AssetSourceChain::new();
    for name in NAMES {
        chain.push(Named::new(name));
    }
    let target = Named::new("target");
    target.insert("mem://hit", b"abc", None);
    chain.push(target);
    let _ = (chain.load("mem://hit"), chain.load("mem://miss"));

    let (hit, hit_allocs) = count_allocs(|| chain.load("mem://hit").map(|r| r.is_ok()));
    assert_eq!((hit, hit_allocs), (Some(true), 0));
    let (miss, miss_allocs) = count_allocs(|| chain.load("mem://miss").is_none());
    assert_eq!((miss, miss_allocs), (true, 0));
}
