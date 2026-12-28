//! Accept a progressive ISO BMFF movie with local data references. In particular, never
//! pass a reference movie or a disguised HLS/DASH manifest to a native parser.
//!
//! The movie is read from its snapshot file: only the `moov` box (at most 4 MiB) is held in
//! memory, and only while it is checked. Fragmented MP4 (`moof`) and 64-bit box sizes are
//! rejected.
use std::fs::File;
use std::io;

const MAX_MOVIE_BYTES: u64 = 4 * 1024 * 1024;
const TRACK_PATH: &[&[u8; 4]] = &[b"trak", b"mdia", b"minf", b"dinf", b"dref"];

pub(super) fn self_contained(file: &File, len: u64) -> bool {
    let (mut offset, mut movie, mut data) = (0u64, false, false);
    while offset < len {
        let mut header = [0u8; 8];
        if read_exact_at(file, &mut header, offset).is_err() {
            return false;
        }
        let size = u64::from(u32::from_be_bytes([header[0], header[1], header[2], header[3]]));
        let kind = &header[4..8];
        if offset == 0 && kind != b"ftyp" {
            return false;
        }
        let end = if size == 0 { len } else { offset + size };
        if (size != 0 && size < 8) || end > len {
            return false;
        }
        match kind {
            b"moov" if !movie => {
                let body = end - offset - 8;
                if body > MAX_MOVIE_BYTES {
                    return false;
                }
                let mut bytes = vec![0; body as usize];
                if read_exact_at(file, &mut bytes, offset + 8).is_err()
                    || !local_tracks(&bytes, TRACK_PATH)
                {
                    return false;
                }
                movie = true;
            }
            b"mdat" => data = true,
            b"ftyp" | b"wide" | b"free" | b"skip" => (),
            _ => return false,
        }
        offset = end;
    }
    movie && data
}

fn next_box<'a>(input: &mut &'a [u8]) -> Option<(&'a [u8], &'a [u8])> {
    let size = u32::from_be_bytes(input.get(..4)?.try_into().ok()?) as usize;
    let kind = input.get(4..8)?;
    let len = if size == 0 { input.len() } else { size };
    let body = input.get(8..len)?;
    *input = &input[len..];
    Some((kind, body))
}

fn local_tracks(mut input: &[u8], path: &[&[u8; 4]]) -> bool {
    let Some((expected, children)) = path.split_first() else {
        // dref version/flags, one entry, a self-contained url box with no URL.
        return input == b"\0\0\0\0\0\0\0\x01\0\0\0\x0curl \0\0\0\x01";
    };
    let mut found = false;
    while !input.is_empty() {
        let Some((kind, body)) = next_box(&mut input) else {
            return false;
        };
        // Only descend into known containers. Opaque extension and reference
        // boxes cannot introduce a second data source below a valid local track.
        if kind == *expected {
            if !local_tracks(body, children) {
                return false;
            }
            found = true;
        } else {
            let leaf = match *expected {
                // Movie-level `udta` carries the encoder tag ffmpeg writes by default. Players
                // read no media data through it.
                b"trak" => matches!(kind, b"mvhd" | b"udta"),
                b"mdia" => kind == b"tkhd" || (kind == b"edts" && leaves(body, &[b"elst"])),
                b"minf" => matches!(kind, b"mdhd" | b"hdlr" | b"elng"),
                b"dinf" => {
                    matches!(kind, b"vmhd" | b"smhd" | b"nmhd" | b"hmhd" | b"hdlr")
                        || (kind == b"stbl"
                            && leaves(
                                body,
                                &[
                                    b"stsd", b"stts", b"ctts", b"stss", b"stsc", b"stsz", b"stz2",
                                    b"stco", b"co64", b"sdtp", b"sgpd", b"sbgp",
                                ],
                            ))
                }
                _ => false,
            };
            if !leaf && !matches!(kind, b"free" | b"skip") {
                return false;
            }
        }
    }
    found
}

fn leaves(mut input: &[u8], allowed: &[&[u8; 4]]) -> bool {
    while !input.is_empty() {
        let Some((kind, _)) = next_box(&mut input) else {
            return false;
        };
        if !allowed.iter().any(|entry| kind == *entry) {
            return false;
        }
    }
    true
}

/// Fills `buf` from `offset` without moving a shared file cursor.
pub(super) fn read_exact_at(file: &File, mut buf: &mut [u8], mut offset: u64) -> io::Result<()> {
    while !buf.is_empty() {
        #[cfg(unix)]
        let read = std::os::unix::fs::FileExt::read_at(file, buf, offset);
        #[cfg(windows)]
        let read = std::os::windows::fs::FileExt::seek_read(file, buf, offset);
        match read {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => {
                buf = &mut buf[n..];
                offset += n as u64;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn mp4_box(kind: &[u8; 4], bytes: &[u8]) -> Vec<u8> {
        let len = (8 + bytes.len()) as u32;
        [&len.to_be_bytes()[..], kind, bytes].concat()
    }

    fn movie(extra: &[u8], track_extra: &[u8]) -> Vec<u8> {
        let mut body = b"\0\0\0\0\0\0\0\x01\0\0\0\x0curl \0\0\0\x01".to_vec();
        for kind in [b"dref", b"dinf", b"minf", b"mdia"] {
            body = mp4_box(kind, &body);
        }
        let track = mp4_box(b"trak", &[&body[..], track_extra].concat());
        let moov = mp4_box(b"moov", &[&mp4_box(b"mvhd", b""), &track[..], extra].concat());
        [mp4_box(b"ftyp", b"isom\0\0\0\0"), moov, mp4_box(b"mdat", b"sample")].concat()
    }

    fn check(bytes: &[u8]) -> bool {
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(bytes).unwrap();
        self_contained(&file, bytes.len() as u64)
    }

    #[test]
    fn unknown_boxes_cannot_hide_external_references() {
        for kind in [
            b"meta", b"meco", b"rmda", b"rref", b"rdrf", b"alis", b"udta", b"href", b"moof",
            b"mvex", b"rmra", b"cmov", b"dref", b"????",
        ] {
            let box_bytes = [&8u32.to_be_bytes()[..], kind].concat();
            assert!(!leaves(&box_bytes, &[b"stsd", b"stts"]));
            assert!(!check(&movie(&[], &box_bytes)), "{kind:?} inside a track");
            if kind != b"udta" {
                assert!(!check(&movie(&box_bytes, &[])), "{kind:?} inside the movie");
            }
        }
    }

    #[test]
    fn ffmpeg_movie_metadata_is_accepted() {
        let tag = mp4_box(b"udta", &mp4_box(b"meta", b"\0\0\0\0Lavf61"));
        assert!(check(&movie(&[], &[])));
        assert!(check(&movie(&tag, &[])));
    }

    #[test]
    fn manifests_truncation_and_wide_sizes_are_rejected() {
        let valid = movie(&[], &[]);
        assert!(!check(b"#EXTM3U\nhttp://127.0.0.1/a\n"));
        assert!(!check(&valid[..valid.len() - 1]));
        let mut wide = valid.clone();
        wide[..4].copy_from_slice(&1u32.to_be_bytes());
        assert!(!check(&wide));
        let mut tiny = valid;
        tiny[..4].copy_from_slice(&4u32.to_be_bytes());
        assert!(!check(&tiny));
    }
}
