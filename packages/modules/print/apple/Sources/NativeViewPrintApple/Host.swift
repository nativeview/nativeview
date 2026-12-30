import CNvAbi
import Foundation
import NativeViewHost
import NativeViewHostAbi
#if os(iOS)
import UIKit
public typealias NvPrintWindow = UIWindow
#else
import AppKit
import PDFKit
public typealias NvPrintWindow = NSWindow
#endif

@MainActor
public final class ApplePrintHost: NSObject, PrintProvider {
    public typealias Done<T> = @Sendable (Result<T, DirectError>) -> Void
    private let resolveWindow: () -> NvPrintWindow?
    private nonisolated let canPrintCached: Bool
    private var activeId: UInt64?
    private var activeCancel: (@MainActor () -> Void)?
    #if !os(iOS)
    private var activeMacOp: NSPrintOperation?
    private var activeMacFinish: (@MainActor (Result<PrintResult, DirectError>) -> Void)?
    #endif
    private var cancelled = NvCancelTombstones()

    public init(resolveWindow: @escaping () -> NvPrintWindow?) {
        self.resolveWindow = resolveWindow
        #if os(iOS)
        self.canPrintCached = UIPrintInteractionController.isPrintingAvailable
        #else
        self.canPrintCached = true
        #endif
        super.init()
    }

    public static func install(window: NvPrintWindow) {
        NvServiceRegistry.shared.registerProvider(
            ApplePrintHost { window },
            for: PrintDirectConstants.serviceId
        )
    }

    public nonisolated func capabilities(surface: NvSurfaceToken) throws -> PrintCapabilities {
        let ok = canPrintCached
        return PrintCapabilities(canPrint: ok, supportsPdf: ok, supportsHtml: ok,
                                 supportsCurrentPage: ok, supportsDuplex: ok, supportsColorMode: ok)
    }

    private func begin(_ id: UInt64, _ options: PrintOptions, _ done: @escaping Done<PrintResult>,
                       run: @MainActor @escaping (@escaping @MainActor (Result<PrintResult, DirectError>) -> Void) -> (@MainActor () -> Void)?) {
        guard !cancelled.consume(id) else { return }
        guard activeId == nil, PrintRules.accepts(options) else {
            done(.failure(.status(ModStatus.invalidArg.rawValue)))
            return
        }
        activeId = id
        var settled = false
        let finish: @MainActor (Result<PrintResult, DirectError>) -> Void = { [weak self] result in
            guard !settled else { return }
            settled = true
            if self?.activeId == id {
                self?.activeId = nil
                self?.activeCancel = nil
                #if !os(iOS)
                self?.activeMacOp = nil
                self?.activeMacFinish = nil
                #endif
            }
            done(result)
        }
        activeCancel = run(finish)
    }

    public nonisolated func printCurrent(surface: NvSurfaceToken, requestId: UInt64, options: PrintOptions, completion: @escaping Done<PrintResult>) {
        Task { @MainActor in
            begin(requestId, options, completion) { finish in
                #if os(iOS)
                guard let window = self.resolveWindow() else { finish(.failure(.status(ModStatus.notFound.rawValue))); return nil }
                return self.presentIos(options: options, configure: { $0.printFormatter = window.viewPrintFormatter() }, finish: finish)
                #else
                guard let window = self.resolveWindow(), let view = window.contentView else {
                    finish(.failure(.status(ModStatus.notFound.rawValue))); return nil
                }
                return self.presentMac(operation: NSPrintOperation(view: view, printInfo: self.macPrintInfo(options)), window: window, finish: finish)
                #endif
            }
        }
    }

    public nonisolated func printPdf(surface: NvSurfaceToken, requestId: UInt64, pdfBytes: [UInt8], options: PrintOptions, completion: @escaping Done<PrintResult>) {
        Task { @MainActor in
            guard PrintRules.accepts(pdf: pdfBytes) else {
                completion(.failure(.status(ModStatus.invalidArg.rawValue)))
                return
            }
            let pdfData = Data(pdfBytes)
            begin(requestId, options, completion) { finish in
                #if os(iOS)
                guard UIPrintInteractionController.canPrint(pdfData) else { finish(.failure(.status(ModStatus.unsupported.rawValue))); return nil }
                return self.presentIos(options: options, configure: { $0.printingItem = pdfData }, finish: finish)
                #else
                guard let pdf = PDFDocument(data: pdfData),
                      let op = pdf.printOperation(for: self.macPrintInfo(options), scalingMode: .pageScaleDownToFit, autoRotate: true) else {
                    finish(.failure(.status(ModStatus.invalidArg.rawValue))); return nil
                }
                return self.presentMac(operation: op, window: self.resolveWindow(), finish: finish)
                #endif
            }
        }
    }

    public nonisolated func printHtml(surface: NvSurfaceToken, requestId: UInt64, html: String, options: PrintOptions, completion: @escaping Done<PrintResult>) {
        Task { @MainActor in
            guard PrintRules.accepts(html: html) else {
                completion(.failure(.status(ModStatus.invalidArg.rawValue)))
                return
            }
            begin(requestId, options, completion) { finish in
                #if os(iOS)
                let formatter = UIMarkupTextPrintFormatter(markupText: html)
                return self.presentIos(options: options, configure: { $0.printFormatter = formatter }, finish: finish)
                #else
                guard let data = html.data(using: .utf8),
                      let attr = try? NSAttributedString(data: data, options: [.documentType: NSAttributedString.DocumentType.html, .characterEncoding: String.Encoding.utf8.rawValue], documentAttributes: nil) else {
                    finish(.failure(.status(ModStatus.invalidArg.rawValue))); return nil
                }
                let info = self.macPrintInfo(options)
                let tv = NSTextView(frame: NSRect(origin: .zero, size: info.paperSize))
                tv.textStorage?.setAttributedString(attr)
                return self.presentMac(operation: NSPrintOperation(view: tv, printInfo: info), window: self.resolveWindow(), finish: finish)
                #endif
            }
        }
    }

    #if os(iOS)
    private func presentIos(options: PrintOptions, configure: (UIPrintInteractionController) -> Void,
                            finish: @escaping @MainActor (Result<PrintResult, DirectError>) -> Void) -> (@MainActor () -> Void)? {
        guard UIPrintInteractionController.isPrintingAvailable else {
            finish(.failure(.status(ModStatus.unsupported.rawValue))); return nil
        }
        let info = UIPrintInfo(dictionary: nil)
        info.jobName = options.jobName.isEmpty ? "Document" : options.jobName
        info.orientation = options.orientation == .landscape ? .landscape : .portrait
        info.outputType = options.colorMode == .monochrome ? .grayscale : .general
        info.duplex = switch options.duplex { case .none: .none; case .longEdge: .longEdge; case .shortEdge: .shortEdge }
        let controller = UIPrintInteractionController.shared
        controller.printInfo = info
        configure(controller)
        controller.present(animated: true) { _, completed, error in
            Task { @MainActor in
                if error != nil { finish(.failure(.status(ModStatus.ioError.rawValue))) }
                else { finish(.success(PrintResult(outcome: completed ? .completed : .cancelled, jobId: completed ? info.jobName : nil))) }
            }
        }
        return { controller.dismiss(animated: true); finish(.failure(.status(ModStatus.cancelled.rawValue))) }
    }
    #else
    private func macPrintInfo(_ options: PrintOptions) -> NSPrintInfo {
        let info = (NSPrintInfo.shared.copy() as? NSPrintInfo) ?? NSPrintInfo()
        info.paperSize = PrintRules.pageSize(options)
        info.orientation = options.orientation == .landscape ? .landscape : .portrait
        info.topMargin = options.margins.topPt
        info.rightMargin = options.margins.rightPt
        info.bottomMargin = options.margins.bottomPt
        info.leftMargin = options.margins.leftPt
        info.dictionary()[NSPrintInfo.AttributeKey.copies] = Int(options.copies)
        return info
    }

    @objc private func macPrintDidRun(_ op: NSPrintOperation, success: Bool, contextInfo: UnsafeMutableRawPointer?) {
        let done = activeMacFinish
        activeMacFinish = nil
        activeMacOp = nil
        done?(.success(PrintResult(outcome: success ? .completed : .cancelled, jobId: success ? op.printInfo.printer.name : nil)))
    }

    private func presentMac(operation: NSPrintOperation, window: NSWindow?,
                            finish: @escaping @MainActor (Result<PrintResult, DirectError>) -> Void) -> (@MainActor () -> Void)? {
        operation.showsPrintPanel = true
        operation.showsProgressPanel = true
        if let win = window {
            activeMacOp = operation
            activeMacFinish = finish
            operation.runModal(for: win, delegate: self, didRun: #selector(macPrintDidRun(_:success:contextInfo:)), contextInfo: nil)
            return { [weak self, weak win] in
                if let sheet = win?.attachedSheet { win?.endSheet(sheet, returnCode: .cancel) }
                self?.activeMacOp?.cleanUp()
                self?.activeMacOp = nil
                self?.activeMacFinish = nil
                finish(.failure(.status(ModStatus.cancelled.rawValue)))
            }
        }
        let ok = operation.run()
        finish(.success(PrintResult(outcome: ok ? .completed : .cancelled, jobId: ok ? operation.printInfo.printer.name : nil)))
        return nil
    }
    #endif

    public nonisolated func cancelActive(surface: NvSurfaceToken) throws {
        Task { @MainActor in
            let cancel = self.activeCancel
            self.activeCancel = nil
            self.activeId = nil
            cancel?()
        }
    }

    public nonisolated func cancel(surface: NvSurfaceToken, requestId: UInt64) {
        Task { @MainActor in
            if self.activeId != requestId { self.cancelled.insert(requestId); return }
            let cancel = self.activeCancel
            self.activeCancel = nil
            self.activeId = nil
            cancel?()
        }
    }
}
