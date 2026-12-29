#![cfg(not(target_arch = "wasm32"))]

use nativeview_abi::{DragFileEntry, DragFileHandle};
use nativeview_filesystem::{
    AsyncDroppedRead, DEFAULT_DROPPED_CHUNK_SIZE, DroppedFile, DroppedFileCancelToken,
    DroppedFileStream,
};
use nativeview_resources::AssetError;
use std::future::Future;
use std::io::Read;
use std::task::{Context, Poll, Waker};

fn poll_ready<T>(fut: impl Future<Output = T>) -> T {
    let mut cx = Context::from_waker(Waker::noop());
    match std::pin::pin!(fut).poll(&mut cx) {
        Poll::Ready(value) => Some(value),
        Poll::Pending => None,
    }
    .expect("native dropped-file future unexpectedly pending")
}

#[test]
fn actual_open_file_controls_bounds_even_when_metadata_lies_or_file_grows() {
    let temp = nativeview_test_support::loader_common::TempDirGuard::new("drop");
    let dir = temp.path();
    let path = dir.join("a%2fb.bin");
    let mut entry = DragFileEntry {
        path: Some(path.to_string_lossy().into_owned()),
        ..Default::default()
    };
    assert!(matches!(
        DroppedFile::open(&entry, 0),
        Err(AssetError::NotFound)
    ));
    std::fs::write(&path, []).unwrap();
    let empty = DroppedFile::open(&entry, 0).unwrap();
    assert!(empty.is_empty());
    assert_eq!(empty.remaining(), 0);
    assert!(empty.bytes().unwrap().is_empty());

    std::fs::write(&path, [0, 255, 7]).unwrap();
    assert!(matches!(
        DroppedFile::open(&entry, 2),
        Err(AssetError::TooLarge { size: 3, limit: 2 })
    ));
    entry.size_bytes = u64::MAX;
    {
        let mut file = DroppedFile::open(&entry, 3).unwrap();
        let mut buf = [0; 2];
        for (expected, contents, left) in [(2, [0, 255], 1), (1, [7, 255], 0), (0, [7, 255], 0)] {
            assert_eq!(poll_ready(file.read_chunk(&mut buf)), Ok(expected));
            assert_eq!(buf, contents);
            assert_eq!(file.remaining(), left);
        }
    }
    let mut file = DroppedFile::open(&entry, 3).unwrap();
    assert_eq!(file.len(), 3);
    std::fs::write(&path, [0, 255, 7, 42]).unwrap();
    let mut byte = [0];
    file.read_exact(&mut byte).unwrap();
    assert_eq!(byte, [0]);
    assert_eq!(file.remaining(), 2);
    assert_eq!(file.bytes().unwrap(), [255, 7]);

    let mut async_file = DroppedFile::open(&entry, 4).unwrap();
    assert_eq!(poll_ready(async_file.read_to_vec()), Ok(vec![0, 255, 7, 42]));
    assert_eq!(async_file.remaining(), 0);
    assert_eq!(poll_ready(async_file.read_to_vec()), Ok(Vec::new()));

    #[cfg(unix)]
    {
        let link = dir.join("link");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        entry.path = Some(link.to_string_lossy().into_owned());
        assert!(matches!(
            DroppedFile::open(&entry, 99),
            Err(AssetError::PathTraversal)
        ));
    }
    entry.path = Some(dir.to_string_lossy().into_owned());
    assert!(matches!(
        DroppedFile::open(&entry, 99),
        Err(AssetError::NotRegularFile)
    ));
    entry.path = Some("relative.bin".into());
    assert!(matches!(
        DroppedFile::open(&entry, 99),
        Err(AssetError::PathTraversal)
    ));
    entry.path = Some(path.to_string_lossy().into_owned());
    entry.handle_id = DragFileHandle(1);
    assert!(matches!(
        DroppedFile::open(&entry, 99),
        Err(AssetError::Unsupported)
    ));
}

#[test]
fn rejects_remote_and_device_names_before_io() {
    for name in [
        "//server/share/file",
        r"\\server\share\file",
        r"\\.\COM1",
        r"\\?\C:\file",
        r"\\?\UNC\server\share\file",
        "/../etc/passwd",
        "/a/../b",
        "/tmp/bad\0name.txt",
    ] {
        let entry = DragFileEntry {
            path: Some(name.into()),
            ..Default::default()
        };
        assert!(
            matches!(DroppedFile::open(&entry, 0), Err(AssetError::PathTraversal)),
            "{name}"
        );
    }
}

#[test]
fn headless_memory_dropped_file_enforces_bounds_streams_and_moves_zero_copy() {
    assert!(matches!(
        DroppedFile::from_bytes(vec![1, 2, 3, 4], 3),
        Err(AssetError::TooLarge { size: 4, limit: 3 })
    ));

    let empty = DroppedFile::from_bytes(Vec::new(), 0).unwrap();
    assert!(empty.is_empty());
    assert_eq!(empty.len(), 0);
    assert_eq!(empty.remaining(), 0);
    assert!(empty.bytes().unwrap().is_empty());

    // Zero-copy pointer identity via bytes() and read_to_vec() at cursor 0.
    let raw = vec![10, 20, 30];
    let ptr = raw.as_ptr();
    let moved = DroppedFile::from_bytes(raw, 3).unwrap().bytes().unwrap();
    assert_eq!(moved.as_ptr(), ptr);
    assert_eq!(moved, vec![10, 20, 30]);

    let raw2 = vec![40, 50, 60];
    let ptr2 = raw2.as_ptr();
    let mut mem = DroppedFile::from_bytes(raw2, 3).unwrap();
    let out = poll_ready(mem.read_to_vec()).unwrap();
    assert_eq!(out.as_ptr(), ptr2);
    assert_eq!(out, vec![40, 50, 60]);
    assert_eq!(mem.remaining(), 0);
    assert_eq!(poll_ready(mem.read_to_vec()), Ok(Vec::new()));

    // Partial chunk reads + std::io::Read + read_to_vec drain.
    let mut partial = DroppedFile::from_bytes(vec![1, 2, 3, 4, 5], 5).unwrap();
    let mut chunk = [0u8; 2];
    assert_eq!(poll_ready(partial.read_chunk(&mut chunk)), Ok(2));
    assert_eq!(chunk, [1, 2]);
    assert_eq!(partial.remaining(), 3);

    let mut one = [0u8; 1];
    partial.read_exact(&mut one).unwrap();
    assert_eq!(one, [3]);
    assert_eq!(partial.remaining(), 2);

    assert_eq!(poll_ready(partial.read_to_vec()), Ok(vec![4, 5]));
    assert_eq!(partial.remaining(), 0);
    assert_eq!(poll_ready(partial.read_chunk(&mut chunk)), Ok(0));
}

#[test]
fn dropped_file_stream_bounds_buffer_tracks_progress_and_supports_cancellation() {
    let temp = nativeview_test_support::loader_common::TempDirGuard::new("drop-stream");
    let path = temp.path().join("payload.bin");
    let payload: Vec<u8> = (0u8..25).collect();
    std::fs::write(&path, &payload).unwrap();

    let entry = DragFileEntry {
        path: Some(path.to_string_lossy().into_owned()),
        name: "payload.bin".into(),
        mime: "application/octet-stream".into(),
        size_bytes: u64::MAX, // untrusted metadata must not override actual open-time size
        ..Default::default()
    };

    // 1. Metadata preserved, small-file chunk buffer capped to file size (not 64 KiB).
    let file = DroppedFile::open(&entry, 1024).unwrap();
    assert_eq!(file.name(), Some("payload.bin"));
    assert_eq!(file.mime_type(), Some("application/octet-stream"));
    assert_eq!(file.len(), 25);
    assert_eq!(file.bytes_read(), 0);
    let mut stream = file.into_stream(DEFAULT_DROPPED_CHUNK_SIZE);
    assert_eq!(stream.chunk_size(), 25, "small file must cap buffer to file size");
    assert_eq!(stream.next_chunk_sync().unwrap(), Some(payload.as_slice()));
    assert_eq!(stream.bytes_read(), 25);
    assert_eq!(stream.remaining(), 0);
    assert_eq!(stream.next_chunk_sync().unwrap(), None);

    // 2. Multi-chunk async streaming via generic `AsyncDroppedRead` + exact/remainder chunks.
    async fn drain_generic<R: AsyncDroppedRead>(mut s: DroppedFileStream<R>) -> Result<Vec<u8>, AssetError> {
        let mut out = Vec::new();
        while let Some(chunk) = s.next_chunk().await? {
            out.extend_from_slice(chunk);
        }
        Ok(out)
    }
    let file2 = DroppedFile::open(&entry, 25).unwrap();
    let stream2 = file2.chunks(7); // 7 + 7 + 7 + 4 = 25
    assert_eq!(stream2.chunk_size(), 7);
    assert_eq!(poll_ready(drain_generic(stream2)).unwrap(), payload);

    // 3. Cooperative cancellation mid-stream via shared `DroppedFileCancelToken`.
    let token = DroppedFileCancelToken::new();
    let file3 = DroppedFile::open(&entry, 25).unwrap().with_cancel_token(token.clone());
    let mut stream3 = file3.into_stream(10);
    assert_eq!(poll_ready(stream3.next_chunk()).unwrap().map(<[u8]>::len), Some(10));
    assert_eq!(stream3.bytes_read(), 10);
    assert_eq!(stream3.remaining(), 15);
    token.cancel();
    assert!(stream3.is_cancelled());
    assert!(matches!(poll_ready(stream3.next_chunk()), Err(AssetError::Io(_))));
    assert!(matches!(stream3.next_chunk_sync(), Err(AssetError::Io(_))));

    // 4. Pre-cancelled file aborts `bytes()`, `read_to_vec()`, and `std::io::Read` before I/O.
    let mut pre = DroppedFile::from_bytes(vec![1, 2, 3], 3).unwrap();
    pre.cancel();
    assert!(pre.is_cancelled());
    let mut one = [0u8; 1];
    assert_eq!(pre.read(&mut one).unwrap_err().kind(), std::io::ErrorKind::Interrupted);
    assert!(matches!(poll_ready(pre.read_to_vec()), Err(AssetError::Io(_))));
    assert!(matches!(pre.bytes(), Err(AssetError::Io(_))));

    // 5. Concurrent truncation on disk returns only actual bytes and zeroes `remaining()` on EOF.
    let trunc_path = temp.path().join("trunc.bin");
    std::fs::write(&trunc_path, [1u8, 2, 3, 4, 5, 6]).unwrap();
    let trunc_entry = DragFileEntry {
        path: Some(trunc_path.to_string_lossy().into_owned()),
        ..Default::default()
    };
    let mut trunc_stream = DroppedFile::open(&trunc_entry, 6).unwrap().into_stream(2);
    assert_eq!(trunc_stream.next_chunk_sync().unwrap(), Some(&[1u8, 2][..]));
    std::fs::write(&trunc_path, [1u8, 2, 3]).unwrap();
    assert_eq!(trunc_stream.next_chunk_sync().unwrap(), Some(&[3u8][..]));
    assert_eq!(trunc_stream.next_chunk_sync().unwrap(), None);
    assert_eq!(trunc_stream.remaining(), 0, "early EOF must zero remaining()");

    // 6. Transient EINTR (`ErrorKind::Interrupted`) is retried while uncancelled, but never once cancelled.
    struct EintrReader {
        data: std::io::Cursor<Vec<u8>>,
        interrupts_left: usize,
        cancelled: bool,
    }
    impl std::io::Read for EintrReader {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.interrupts_left > 0 {
                self.interrupts_left -= 1;
                return Err(std::io::Error::new(std::io::ErrorKind::Interrupted, "EINTR"));
            }
            self.data.read(buf)
        }
    }
    impl AsyncDroppedRead for EintrReader {
        fn total_len(&self) -> usize { self.data.get_ref().len() }
        fn remaining(&self) -> usize {
            self.data.get_ref().len().saturating_sub(self.data.position() as usize)
        }
        fn is_cancelled(&self) -> bool { self.cancelled }
        fn cancel(&mut self) { self.cancelled = true; }
        async fn read_chunk_into(&mut self, out: &mut [u8]) -> Result<usize, AssetError> {
            self.read(out).map_err(|e| AssetError::Io(e.to_string()))
        }
    }
    let mut eintr_stream = DroppedFileStream::new(
        EintrReader {
            data: std::io::Cursor::new(vec![9, 8, 7]),
            interrupts_left: 2,
            cancelled: false,
        },
        2,
    );
    assert_eq!(eintr_stream.next_chunk_sync().unwrap(), Some(&[9, 8][..]));
    eintr_stream.cancel();
    assert!(matches!(eintr_stream.next_chunk_sync(), Err(AssetError::Io(_))));
}

#[cfg(windows)]
#[test]
fn windows_reparse_point_is_rejected_on_the_open_handle() {
    let dir = nativeview_test_support::loader_common::TempDirGuard::new("drop-link");
    let file = dir.path().join("regular");
    std::fs::write(&file, [1]).unwrap();
    let link = dir.path().join("link");
    if let Err(error) = std::os::windows::fs::symlink_file(&file, &link) {
        if error.raw_os_error() == Some(1314) {
            return;
        }
        assert!(error.raw_os_error() == Some(1314), "{error}");
    }
    assert!(matches!(
        nativeview_resources::open_bounded_file(&link, 1),
        Err(AssetError::PathTraversal)
    ));
}
