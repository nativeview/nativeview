import Foundation

/// The rules of `nativeview_print::validate` for the Apple hosts, which are also called without the
/// Rust client. The tests replay `tests/fixtures/validation.tsv`, as every host does.
enum PrintRules {
    /// The sheet in points as it is printed, orientation applied.
    static func pageSize(_ options: PrintOptions) -> CGSize {
        let size: CGSize = switch options.paperSize {
        case .a4: CGSize(width: 595.28, height: 841.89)
        case .letter: CGSize(width: 612, height: 792)
        case .legal: CGSize(width: 612, height: 1008)
        case .a5: CGSize(width: 419.53, height: 595.28)
        case .custom: CGSize(width: options.customWidthPt, height: options.customHeightPt)
        }
        return options.orientation == .landscape ? CGSize(width: size.height, height: size.width) : size
    }

    static func accepts(_ options: PrintOptions) -> Bool {
        let m = options.margins
        let size = pageSize(options)
        // A range contains no NaN.
        return (1...999).contains(options.copies)
            && [m.topPt, m.rightPt, m.bottomPt, m.leftPt].allSatisfy((0...6480).contains)
            && [Double(size.width), Double(size.height)].allSatisfy((72...14400).contains)
            && m.leftPt + m.rightPt < size.width && m.topPt + m.bottomPt < size.height
            && accepts(pageRanges: options.pageRanges)
    }

    /// Pages and ascending ranges of pages, separated by commas. Nothing means every page.
    static func accepts(pageRanges: String) -> Bool {
        let ranges = pageRanges.utf8
        guard ranges.contains(where: { !isSpace($0) }) else { return true }
        return ranges.split(separator: UInt8(ascii: ","), omittingEmptySubsequences: false).allSatisfy { token in
            let ends = token.split(separator: UInt8(ascii: "-"), maxSplits: 1, omittingEmptySubsequences: false).map(page)
            guard let first = ends.first ?? nil, let last = ends.last ?? nil else { return false }
            return first <= last
        }
    }

    /// The size of the payload and its version, which a line end, a space or a comment ends.
    static func accepts(pdf: [UInt8]) -> Bool {
        pdf.count >= 9 && pdf.count <= 64 * 1024 * 1024 && pdf.starts(with: "%PDF-".utf8)
            && isDigit(pdf[5]) && pdf[6] == UInt8(ascii: ".") && isDigit(pdf[7]) && "\t\n\r %".utf8.contains(pdf[8])
    }

    static func accepts(html: String) -> Bool {
        html.utf8.count <= 16 * 1024 * 1024 && html.utf8.contains { !isSpace($0) }
    }

    /// The whitespace of HTML, which is what every host trims.
    private static func isSpace(_ byte: UInt8) -> Bool {
        " \t\n\u{C}\r".utf8.contains(byte)
    }

    private static func isDigit(_ byte: UInt8) -> Bool {
        (UInt8(ascii: "0")...UInt8(ascii: "9")).contains(byte)
    }

    private static func page(_ text: Substring.UTF8View) -> UInt32? {
        let digits = text.drop(while: isSpace).reversed().drop(while: isSpace)
        // `UInt32` would take a sign.
        guard digits.allSatisfy(isDigit), let page = UInt32(String(decoding: digits.reversed(), as: UTF8.self)) else { return nil }
        return page > 0 ? page : nil
    }
}
