use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};

use nativeview_abi::NvModStatus;
use nativeview_print::*;

#[test]
fn validation_rejects_bad_pdf_html_margins_copies_and_ranges() {
    assert_eq!(validate_pdf_bytes(b""), Err(NvModStatus::InvalidArg));
    assert_eq!(validate_pdf_bytes(b"NOT_A_PDF"), Err(NvModStatus::InvalidArg));
    assert_eq!(validate_pdf_bytes(b"%PDF-1.4\n%%EOF\n"), Ok(()));

    assert_eq!(validate_html("   \n\t "), Err(NvModStatus::InvalidArg));
    assert_eq!(validate_html("<h1>Invoice</h1>"), Ok(()));

    assert_eq!(
        parse_page_ranges("1-3, 5, 7-9"),
        Ok(vec![
            PageRange { start: 1, end: 3 },
            PageRange { start: 5, end: 5 },
            PageRange { start: 7, end: 9 },
        ])
    );
    for bad in ["0", "3-2", "1,,2", "abc", "-1"] {
        assert_eq!(parse_page_ranges(bad), Err(NvModStatus::InvalidArg), "expected err for {bad}");
    }

    let bad_copies = PrintOptions::new("Zero").copies(0);
    assert_eq!(validate_options(&bad_copies), Err(NvModStatus::InvalidArg));

    let bad_margins = PrintOptions::new("Huge").margins(PageMargins::uniform(400.0));
    assert_eq!(validate_options(&bad_margins), Err(NvModStatus::InvalidArg));

    let bad_custom = PrintOptions::new("Tiny").custom_size_pt(10.0, 200.0);
    assert_eq!(validate_options(&bad_custom), Err(NvModStatus::InvalidArg));

    let landscape_letter = PrintOptions::new("Sheet")
        .paper_size(PaperSize::Letter)
        .orientation(Orientation::Landscape)
        .margins(PageMargins::uniform(36.0))
        .print_backgrounds(false);
    let css = format_css_page_rule(&landscape_letter).expect("valid css");
    assert!(css.contains("size: letter landscape;"));
    assert!(css.contains("margin: 36.00pt 36.00pt 36.00pt 36.00pt;"));
    assert!(css.contains("print-color-adjust: economy;"));
}

#[test]
fn memory_print_enforces_exclusivity_cancel_and_stale_completion_safety() {
    let host = MemoryPrint::default();
    let caps = host.capabilities().expect("caps");
    assert!(caps.can_print && caps.supports_pdf && caps.supports_html);

    let results = Arc::new(Mutex::new(Vec::new()));
    let r1 = results.clone();
    let first = host
        .print_pdf(
            b"%PDF-1.4\n%%EOF\n",
            PrintOptions::new("Invoice"),
            Box::new(move |r| r1.lock().expect("lock").push(r)),
        )
        .expect("active job");

    // Overlapping job rejected immediately while first is active.
    host.print_html(
        "<p>Overlap</p>",
        PrintOptions::new("Overlap"),
        Box::new(|r| assert_eq!(r, Err(NvModStatus::InvalidArg))),
    );

    // cancel_active completes active job with Cancelled exactly once.
    host.cancel_active().expect("cancel");
    host.cancel_active().expect("idempotent cancel");
    assert!(!host.complete(
        first,
        Ok(PrintResult {
            outcome: PrintOutcome::Completed,
            job_id: Some("stale".into()),
        }),
    ));

    // Second job succeeds after cancellation.
    let r2 = results.clone();
    let second = host
        .print_current(
            PrintOptions::new("Current"),
            Box::new(move |r| r2.lock().expect("lock").push(r)),
        )
        .expect("second job");
    assert!(host.complete(
        second,
        Ok(PrintResult {
            outcome: PrintOutcome::Completed,
            job_id: Some("printer-1".into()),
        }),
    ));

    let log = results.lock().expect("lock");
    assert_eq!(log.len(), 2);
    assert_eq!(log[0], Err(NvModStatus::Cancelled));
    assert_eq!(
        log[1],
        Ok(PrintResult {
            outcome: PrintOutcome::Completed,
            job_id: Some("printer-1".into()),
        })
    );
    assert_eq!(host.recorded_jobs().len(), 2);
}

#[test]
fn transport_cancel_suppresses_callback_and_auto_completing_works_via_direct_client() {
    let host = MemoryPrint::default();
    let called = Arc::new(AtomicBool::new(false));
    let flag = called.clone();
    let id = host
        .print_html(
            "<h1>Report</h1>",
            PrintOptions::new("Report"),
            Box::new(move |_| flag.store(true, Ordering::Relaxed)),
        )
        .expect("id");
    host.cancel(id);
    assert!(!host.complete(
        id,
        Ok(PrintResult {
            outcome: PrintOutcome::Completed,
            job_id: None,
        }),
    ));
    assert!(!called.load(Ordering::Relaxed));

    // Direct FFI round-trip via boxed host ops.
    let auto = Arc::new(MemoryPrint::auto_completing(PrintOutcome::Queued));
    let ops = box_print_host_ops(auto.clone());
    let client =
        DirectPrintClient::from_owned_ops(&ops, nativeview_abi::SurfaceToken::NULL).expect("client");
    assert!(client.capabilities().expect("caps").can_print);
    let settled = Arc::new(Mutex::new(None));
    let s = settled.clone();
    let _ = client.print_pdf(
        b"%PDF-1.4\n%%EOF\n",
        PrintOptions::new("Auto"),
        Box::new(move |r| *s.lock().expect("lock") = Some(r)),
    );
    assert_eq!(
        *settled.lock().expect("lock"),
        Some(Ok(PrintResult {
            outcome: PrintOutcome::Queued,
            job_id: Some("memory-job-1".into()),
        }))
    );
    assert_eq!(auto.recorded_jobs().len(), 1);
}
