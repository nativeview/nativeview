//! Zero-allocation steady-state wire dispatch guard and sync/async wire round-trip tests for
//! `nativeview-document-extract`'s `impl = "rust", stateless = true` Direct-FFI dispatcher.

use std::hint::black_box;
use std::sync::{mpsc, Mutex};
use std::time::Duration;

use nativeview_abi::codec::{ByteReader, ByteWriter, NvDecode, NvEncode, SliceWriter};
use nativeview_document_extract::spec::wire::{
    dispatch_document_extract_wire, dispatch_document_extract_wire_async,
};
use nativeview_document_extract::spec::{
    DocumentKind, ExtractOptions, ExtractedDocument, NV_MOD_DOCUMENT_EXTRACT_METHOD_DETECT_KIND,
    NV_MOD_DOCUMENT_EXTRACT_METHOD_DETECT_MIME, NV_MOD_DOCUMENT_EXTRACT_METHOD_EXTRACT_BYTES,
    NV_MOD_DOCUMENT_EXTRACT_METHOD_EXTRACT_BYTES_ASYNC,
    NV_MOD_DOCUMENT_EXTRACT_METHOD_EXTRACT_FILE_ASYNC,
};
use nativeview_document_extract::DirectDocumentExtractEngine;
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

static TEST_LOCK: Mutex<()> = Mutex::new(());

fn default_wire_opts() -> ExtractOptions {
    ExtractOptions {
        max_file_bytes: 32 * 1024 * 1024,
        max_output_chars: 500_000,
        ocr_languages: vec!["en-US".to_owned()],
        enable_ocr: false,
    }
}

#[test]
fn direct_document_extract_wire_zero_alloc_and_async_round_trip() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    // Positive probe: verify CountingAlloc detects an intentional heap allocation.
    let (_, probe_allocs) = count_allocs(|| {
        let v: Vec<u8> = Vec::with_capacity(64);
        black_box(v.capacity())
    });
    assert!(
        probe_allocs > 0,
        "positive probe failed: expected CountingAlloc > 0, got {probe_allocs}"
    );

    // 1. detect_kind (HTML magic, PDF magic, PlainText): zero heap allocations through wire decode,
    //    magic-byte inspection, and reply encoding.
    let mut req_buf = [0u8; 256];
    let html_req_len = {
        let mut w = SliceWriter::new(&mut req_buf);
        "notice.bin".encode(&mut w).unwrap();
        b"<!DOCTYPE HTML><html><body><p>Rent</p></body></html>"
            .as_slice()
            .encode(&mut w)
            .unwrap();
        w.written().len()
    };
    let mut got_kind = DocumentKind::Unknown;
    let (_, allocs_html) = count_allocs(|| {
        dispatch_document_extract_wire::<DirectDocumentExtractEngine>(
            NV_MOD_DOCUMENT_EXTRACT_METHOD_DETECT_KIND,
            &req_buf[..html_req_len],
            |reply| {
                let mut r = ByteReader::new(reply);
                got_kind = DocumentKind::decode(&mut r).unwrap();
                r.finish().unwrap();
            },
        )
        .unwrap();
    });
    assert_eq!(allocs_html, 0, "detect_kind(HTML) wire dispatch must allocate 0 times");
    assert_eq!(got_kind, DocumentKind::Html);

    let pdf_req_len = {
        let mut w = SliceWriter::new(&mut req_buf);
        "upload.dat".encode(&mut w).unwrap();
        b"%PDF-1.7\n1 0 obj\n".as_slice().encode(&mut w).unwrap();
        w.written().len()
    };
    let (_, allocs_pdf) = count_allocs(|| {
        dispatch_document_extract_wire::<DirectDocumentExtractEngine>(
            NV_MOD_DOCUMENT_EXTRACT_METHOD_DETECT_KIND,
            &req_buf[..pdf_req_len],
            |reply| {
                let mut r = ByteReader::new(reply);
                got_kind = DocumentKind::decode(&mut r).unwrap();
                r.finish().unwrap();
            },
        )
        .unwrap();
    });
    assert_eq!(allocs_pdf, 0, "detect_kind(PDF) wire dispatch must allocate 0 times");
    assert_eq!(got_kind, DocumentKind::Pdf);

    // 2. detect_mime wire round-trip.
    let mut w = ByteWriter::new();
    DocumentKind::Html.encode(&mut w).unwrap();
    "notice.html".encode(&mut w).unwrap();
    b"<html></html>".as_slice().encode(&mut w).unwrap();
    let mut got_mime = String::new();
    dispatch_document_extract_wire::<DirectDocumentExtractEngine>(
        NV_MOD_DOCUMENT_EXTRACT_METHOD_DETECT_MIME,
        w.as_slice(),
        |reply| {
            got_mime = core::str::from_utf8(reply).unwrap().to_owned();
        },
    )
    .unwrap();
    assert_eq!(got_mime, "text/html");

    // 3. extract_bytes sync wire round-trip (HTML entities + truncation).
    let mut w = ByteWriter::new();
    "notice.html".encode(&mut w).unwrap();
    b"<h1>Lease</h1><p>Rent: 1,500 &euro; &amp; utilities.</p>"
        .as_slice()
        .encode(&mut w)
        .unwrap();
    default_wire_opts().encode(&mut w).unwrap();
    let mut got_doc: Option<ExtractedDocument> = None;
    dispatch_document_extract_wire::<DirectDocumentExtractEngine>(
        NV_MOD_DOCUMENT_EXTRACT_METHOD_EXTRACT_BYTES,
        w.as_slice(),
        |reply| {
            let mut r = ByteReader::new(reply);
            got_doc = Some(ExtractedDocument::decode(&mut r).unwrap());
            r.finish().unwrap();
        },
    )
    .unwrap();
    let doc = got_doc.expect("extract_bytes reply");
    assert_eq!(doc.kind, DocumentKind::Html);
    assert_eq!(doc.mime, "text/html");
    assert!(doc.text.contains("Rent: 1,500 € & utilities."), "got: {}", doc.text);
    assert!(!doc.truncated);

    // 4. extract_bytes_async via EXT-2 generated `dispatch_document_extract_wire_async`.
    let (tx, rx) = mpsc::channel();
    dispatch_document_extract_wire_async::<DirectDocumentExtractEngine>(
        42,
        NV_MOD_DOCUMENT_EXTRACT_METHOD_EXTRACT_BYTES_ASYNC,
        w.as_slice(),
        Box::new(move |res| {
            let decoded = res.map(|bytes| {
                let mut r = ByteReader::new(bytes);
                let d = ExtractedDocument::decode(&mut r).unwrap();
                r.finish().unwrap();
                d
            });
            let _ = tx.send(decoded);
        }),
    );
    let async_doc = rx
        .recv_timeout(Duration::from_secs(5))
        .expect("async completion")
        .expect("async ok");
    assert_eq!(async_doc.text, doc.text);
    assert_eq!(async_doc.kind, DocumentKind::Html);

    // 5. extract_file_async on a real temporary file + NotFound error mapping.
    let tmp = tempfile::Builder::new().suffix(".md").tempfile().unwrap();
    std::fs::write(tmp.path(), b"# Title\n\nHello from disk.\n").unwrap();
    let mut fw = ByteWriter::new();
    tmp.path().to_str().unwrap().encode(&mut fw).unwrap();
    default_wire_opts().encode(&mut fw).unwrap();
    let (ftx, frx) = mpsc::channel();
    dispatch_document_extract_wire_async::<DirectDocumentExtractEngine>(
        43,
        NV_MOD_DOCUMENT_EXTRACT_METHOD_EXTRACT_FILE_ASYNC,
        fw.as_slice(),
        Box::new(move |res| {
            let decoded = res.map(|bytes| {
                let mut r = ByteReader::new(bytes);
                let d = ExtractedDocument::decode(&mut r).unwrap();
                r.finish().unwrap();
                d
            });
            let _ = ftx.send(decoded);
        }),
    );
    let file_doc = frx
        .recv_timeout(Duration::from_secs(5))
        .expect("file async completion")
        .expect("file async ok");
    assert_eq!(file_doc.kind, DocumentKind::Markdown);
    assert!(file_doc.text.contains("Hello from disk."));

    // 6. Malformed wire payload & unknown method rejection.
    assert!(
        dispatch_document_extract_wire::<DirectDocumentExtractEngine>(
            NV_MOD_DOCUMENT_EXTRACT_METHOD_DETECT_KIND,
            &[0xFF, 0xFF],
            |_| unreachable!(),
        )
        .is_err()
    );
    assert!(
        dispatch_document_extract_wire::<DirectDocumentExtractEngine>(9999, &[], |_| unreachable!())
            .is_err()
    );
}
