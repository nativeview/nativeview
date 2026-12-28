#include <nv/print/PrintHybridSpec.generated.hpp>

void print_invoice(nv::host::ByteView pdf_bytes) {
  // #region print
  nv::hybrid::PrintClient print;
  if (auto caps = print.capabilities(); caps.has_value() && caps->canPrint && caps->supportsPdf) {
    nv::hybrid::PrintOptions opts{};
    opts.jobName = "Invoice #1042";
    opts.paperSize = nv::hybrid::PaperSize::A4;
    opts.orientation = nv::hybrid::Orientation::Portrait;
    opts.colorMode = nv::hybrid::ColorMode::Color;
    opts.duplex = nv::hybrid::DuplexMode::None;
    opts.margins = {54.0, 54.0, 54.0, 54.0};
    opts.copies = 1;
    opts.printBackgrounds = true;
    (void)print.print_pdf(pdf_bytes, opts, [](auto) {});
  }
  // #endregion print
}
