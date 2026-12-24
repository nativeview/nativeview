//! `file://` path rules on both platforms (UNC never reachable on Windows) and non-blocking,
//! no-follow regular-file opens.

use nativeview_resources::{file_uri_for_path, AssetError, FileAssetSource};

fn windows(uri: &str) -> Result<String, AssetError> {
    FileAssetSource::resolve_path_for(uri, true).expect("file:// uri")
}

fn posix(uri: &str) -> Result<String, AssetError> {
    FileAssetSource::resolve_path_for(uri, false).expect("file:// uri")
}

#[test]
fn windows_accepts_only_drive_absolute_paths() {
    assert_eq!(windows("file:///C:/img/a.png"), Ok("C:/img/a.png".into()));
    assert_eq!(windows("FILE://localhost/d:/x%20y.png"), Ok("d:/x y.png".into()));
    assert_eq!(windows("file:///C:%5Cdir%5Ca.png"), Ok("C:\\dir\\a.png".into()));
    for unc in [
        "file:////server/share/a.png",
        "file://///server/share/a.png",
        "file:///%5C%5Cserver%5Cshare%5Ca.png",
        "file:///%2F%2Fserver/share/a.png",
        "file:///%5C%5C%3F%5CC:%5Ca.png",
        "file://localhost//server/share",
        "file:///relative/a.png",
        "file:///C:",
        "file:///C:a.png",
        "file:///1:/a.png",
    ] {
        assert_eq!(windows(unc), Err(AssetError::PathTraversal), "{unc}");
    }
    assert!(matches!(windows("file://server/share/a.png"), Err(AssetError::InvalidUri(_))));
}

#[test]
fn posix_rejects_double_slash_and_keeps_absolute_paths() {
    assert_eq!(posix("file:///tmp/a%20b.png"), Ok("/tmp/a b.png".into()));
    assert_eq!(posix(" file://localhost/tmp/a.png\n"), Ok("/tmp/a.png".into()));
    for bad in ["file:////server/share", "file:///%2Fserver", "file:///%5Cserver"] {
        assert_eq!(posix(bad), Err(AssetError::PathTraversal), "{bad}");
    }
    assert!(FileAssetSource::resolve_path_for("https://x/a.png", false).is_none());
}

#[test]
fn file_uris_for_paths_round_trip() {
    for path in ["/tmp/nv-photo-1.jpg", "/var/a b/#1?%.jpg", "/var/ünï/Ph👀to.jpg"] {
        let uri = file_uri_for_path(path, false);
        assert!(uri.starts_with("file:///") && !uri[8..].contains([' ', '#', '?']), "{uri}");
        assert_eq!(posix(&uri), Ok(path.to_owned()), "{uri}");
    }
    assert_eq!(file_uri_for_path("/tmp/a b.jpg", false), "file:///tmp/a%20b.jpg");
    let win = file_uri_for_path(r"C:\ProgramData\nv\Temp\nv photo.jpg", true);
    assert_eq!(win, "file:///C:/ProgramData/nv/Temp/nv%20photo.jpg");
    assert_eq!(windows(&win), Ok("C:/ProgramData/nv/Temp/nv photo.jpg".into()));
    // A UNC path stays unreachable after encoding.
    let unc = file_uri_for_path(r"\\server\share\a.jpg", true);
    assert_eq!(windows(&unc), Err(AssetError::PathTraversal));
}

#[test]
fn windows_extended_length_paths_and_stray_colons() {
    // `\\?\` is a Win32 prefix, not part of the path: the drive path behind it round-trips.
    let verbatim = file_uri_for_path(r"\\?\C:\dir\a.jpg", true);
    assert_eq!(verbatim, "file:///C:/dir/a.jpg");
    assert_eq!(windows(&verbatim), Ok("C:/dir/a.jpg".into()));
    assert_eq!(file_uri_for_path(r"\\?\d:\x y\b.png", true), "file:///d:/x%20y/b.png");
    // `\\?\UNC\server\share` is the UNC path `\\server\share`: encoded like one, still refused.
    let unc = file_uri_for_path(r"\\?\UNC\server\share\a.jpg", true);
    assert_eq!(unc, file_uri_for_path(r"\\server\share\a.jpg", true));
    assert_eq!(unc, "file:////server/share/a.jpg");
    assert_eq!(windows(&unc), Err(AssetError::PathTraversal));
    // Only a drive letter's colon stays literal; any other `:` is encoded on both path rules.
    assert_eq!(file_uri_for_path("/:/foo", true), "file:///%3A/foo");
    assert_eq!(file_uri_for_path("/:/foo", false), "file:///%3A/foo");
    assert_eq!(posix("file:///%3A/foo"), Ok("/:/foo".into()));
    assert_eq!(file_uri_for_path("1:/foo", true), "file:///1%3A/foo");
    assert_eq!(file_uri_for_path(r"C:\a:b.txt", true), "file:///C:/a%3Ab.txt");
    assert_eq!(file_uri_for_path("/tmp/a:b", false), "file:///tmp/a%3Ab");
}

#[cfg(unix)]
#[test]
fn fifos_and_final_symlinks_never_block_or_escape() {
    use nativeview_resources::{read_bounded_file, read_contained_file};

    let dir = std::env::temp_dir().join(format!("nv_file_source_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    let fifo = dir.join("pipe");
    assert!(std::process::Command::new("mkfifo").arg(&fifo).status().expect("mkfifo").success());
    // A FIFO opened directly (no pre-check) is refused, not waited on.
    assert_eq!(read_bounded_file(&fifo, 64), Err(AssetError::NotRegularFile));
    assert_eq!(read_contained_file(&dir, "pipe", 64), Err(AssetError::NotRegularFile));
    std::fs::write(dir.join("a.bin"), b"abc").expect("write");
    std::os::unix::fs::symlink(dir.join("a.bin"), dir.join("link.bin")).expect("symlink");
    // `file://` follows a final symlink; contained reads resolve it first, then refuse to follow.
    assert_eq!(&*read_bounded_file(&dir.join("link.bin"), 64).expect("follow").bytes, b"abc");
    assert_eq!(&*read_contained_file(&dir, "link.bin", 64).expect("resolved").bytes, b"abc");
    assert_eq!(read_bounded_file(&dir.join("a.bin"), 2), Err(AssetError::TooLarge { size: 3, limit: 2 }));
    let _ = std::fs::remove_dir_all(&dir);
}
