// region: print
use nativeview_print::{DirectPrintClient, Orientation, PaperSize, PrintOptions, PrintResult};

fn print_invoice(
    client: &DirectPrintClient,
    pdf_bytes: &[u8],
    on_complete: impl FnOnce(PrintResult) + Send + 'static,
) {
    let Ok(caps) = client.capabilities() else {
        return;
    };
    if !caps.can_print || !caps.supports_pdf {
        return;
    }
    let options = PrintOptions::new("Invoice #1042")
        .paper_size(PaperSize::A4)
        .orientation(Orientation::Portrait);
    client.print_pdf(
        pdf_bytes,
        options,
        Box::new(move |result| {
            if let Ok(outcome) = result {
                on_complete(outcome);
            }
        }),
    );
}
// endregion: print

fn main() {
    if let Some(client) = DirectPrintClient::new() {
        print_invoice(&client, b"%PDF-1.4\n%%EOF\n", |res| {
            println!("Print finished: {:?}", res.outcome);
        });
    }
}
