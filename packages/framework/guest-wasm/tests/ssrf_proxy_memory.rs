//! A multi-megabyte video streams through its player route without the asset staying in
//! heap memory: the snapshot lives in an unlinked file and ranges are read back from it.
nativeview_test_support::install_counting_allocator!();

mod ssrf_support;

use std::io::{BufRead, Read, Write};
use std::net::TcpListener;

use nativeview_test_support::alloc::measure_process_allocs;
use ssrf_support::*;

const MEDIA: usize = 12 * 1024 * 1024;
const CHUNK: usize = 64 * 1024;

fn pattern(offset: usize, chunk: &mut [u8]) {
    for (i, byte) in chunk.iter_mut().enumerate() {
        *byte = ((offset + i) % 251) as u8;
    }
}

#[test]
fn twelve_mebibyte_video_is_streamed_from_disk_with_bounded_heap() {
    let origin = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", origin.local_addr().unwrap());
    let policy = policy(&base, true);
    let (addr, path) = video(&policy, format!("{base}/asset"));
    let prefix = movie_prefix(MEDIA);
    let total = prefix.len() + MEDIA;

    let ((), stats) = measure_process_allocs(|| {
        std::thread::scope(|scope| {
            let upstream = scope.spawn(|| {
                let (mut server, _) = accept(&origin);
                read_head(&server);
                write!(server, "HTTP/1.1 200 OK\r\nContent-Length: {total}\r\n\r\n").unwrap();
                server.write_all(&prefix).unwrap();
                let mut chunk = [0u8; CHUNK];
                for offset in (0..MEDIA).step_by(CHUNK) {
                    pattern(offset, &mut chunk);
                    server.write_all(&chunk[..CHUNK.min(MEDIA - offset)]).unwrap();
                }
            });
            let mut player = request(addr, &format!("GET {path} HTTP/1.1\r\nHost: {addr}"));
            let mut line = String::new();
            player.read_line(&mut line).unwrap();
            assert!(line.starts_with("HTTP/1.1 200"), "{line}");
            while player.read_line(&mut line).unwrap() > 2 {}
            assert!(line.contains(&format!("Content-Length: {total}\r\n")), "{line}");
            let mut head = vec![0u8; prefix.len()];
            player.read_exact(&mut head).unwrap();
            assert_eq!(head, prefix);
            let (mut got, mut want) = ([0u8; CHUNK], [0u8; CHUNK]);
            for offset in (0..MEDIA).step_by(CHUNK) {
                let n = CHUNK.min(MEDIA - offset);
                player.read_exact(&mut got[..n]).unwrap();
                pattern(offset, &mut want[..n]);
                assert!(got[..n] == want[..n], "byte mismatch at {offset}");
            }
            assert_eq!(player.read(&mut got).unwrap(), 0);
            upstream.join().unwrap();
        });
    });
    // The whole asset passed through, yet live heap never came close to its size.
    assert!(stats.peak_live_bytes < 2 * 1024 * 1024, "{stats:?}");
    assert!(stats.largest < 1024 * 1024, "{stats:?}");
    // A seek after the transfer is served from the snapshot file.
    let mut seek = request(addr, &format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\nRange: bytes=-4"));
    let mut reply = Vec::new();
    seek.read_to_end(&mut reply).unwrap();
    let mut tail = [0u8; 4];
    pattern(MEDIA - 4, &mut tail);
    assert!(reply.ends_with(&tail));
}
