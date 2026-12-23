//! Multi-language Tree-sitter code-reference analysis, signature linking, inline code resolution,
//! and precomputed `CodeRef` table tests across Swift, Kotlin, Dart, C++, and TypeScript.

use super::{krate, member, refs};
use crate::api::{ApiIndex, ApiItem, ApiItemKind, ApiLanguage, ApiMemberKind, ApiScope};

fn lang_item(
    lang: ApiLanguage,
    kind: ApiItemKind,
    name: &str,
    signature: &str,
    members: Vec<crate::api::ApiMember>,
) -> ApiItem {
    ApiItem {
        crate_idx: 0,
        language: lang,
        kind,
        name: name.into(),
        module_path: String::new(),
        signature: signature.into(),
        summary: format!("{name} summary."),
        docs: String::new(),
        source_file: "packages/modules/clipboard/src/spec.rs".into(),
        source_line: 1,
        members,
    }
}

fn clipboard_multilang_index() -> ApiIndex {
    use ApiItemKind::*;
    use ApiLanguage::*;
    use ApiMemberKind::*;
    ApiIndex::new(
        vec![krate("nativeview-clipboard")],
        vec![
            // Swift
            lang_item(
                Swift,
                Class,
                "ClipboardClient",
                "public final class ClipboardClient: Sendable",
                vec![
                    member(Method, "writeText", "public func writeText(_ text: String) throws"),
                    member(Method, "readText", "public func readText() throws -> String?"),
                    member(Method, "readTextAsync", "public func readTextAsync() async throws -> String?"),
                    member(Method, "writeRich", "public func writeRich(_ payload: RichClipboardPayload) throws"),
                    member(Method, "readRich", "public func readRich() throws -> RichClipboardPayload?"),
                    member(Method, "hasFormat", "public func hasFormat(_ format: ClipboardFormat) throws -> Bool"),
                ],
            ),
            lang_item(
                Swift,
                Struct,
                "RichClipboardPayload",
                "public struct RichClipboardPayload: Sendable",
                vec![
                    member(Field, "plainText", "public var plainText: String?"),
                    member(Field, "html", "public var html: String?"),
                    member(Field, "rtf", "public var rtf: String?"),
                ],
            ),
            lang_item(
                Swift,
                Enum,
                "ClipboardFormat",
                "public enum ClipboardFormat: UInt32",
                vec![
                    member(Variant, "plainText", "case plainText = 0"),
                    member(Variant, "html", "case html = 1"),
                ],
            ),
            // Kotlin
            lang_item(
                Kotlin,
                Class,
                "ClipboardClient",
                "class ClipboardClient : AutoCloseable",
                vec![
                    member(Method, "writeText", "fun writeText(text: String)"),
                    member(Method, "readText", "fun readText(): String?"),
                    member(Method, "writeRich", "fun writeRich(payload: RichClipboardPayload)"),
                    member(Method, "readRich", "fun readRich(): RichClipboardPayload?"),
                    member(Method, "hasFormat", "fun hasFormat(format: ClipboardFormat): Boolean"),
                ],
            ),
            lang_item(
                Kotlin,
                Struct,
                "RichClipboardPayload",
                "data class RichClipboardPayload",
                vec![
                    member(Field, "plainText", "val plainText: String?"),
                    member(Field, "html", "val html: String?"),
                    member(Field, "rtf", "val rtf: String?"),
                ],
            ),
            lang_item(
                Kotlin,
                Enum,
                "ClipboardFormat",
                "enum class ClipboardFormat",
                vec![
                    member(Variant, "PlainText", "PlainText(0)"),
                    member(Variant, "Html", "Html(1)"),
                ],
            ),
            // Dart
            lang_item(
                Dart,
                Class,
                "ClipboardClient",
                "class ClipboardClient",
                vec![
                    member(Method, "writeText", "void writeText(String text)"),
                    member(Method, "readText", "String? readText()"),
                    member(Method, "writeRich", "void writeRich(RichClipboardPayload payload)"),
                    member(Method, "readRich", "RichClipboardPayload? readRich()"),
                    member(Method, "readRichAsync", "Future<RichClipboardPayload?> readRichAsync()"),
                    member(Method, "hasFormat", "bool hasFormat(ClipboardFormat format)"),
                ],
            ),
            lang_item(
                Dart,
                Struct,
                "RichClipboardPayload",
                "class RichClipboardPayload",
                vec![
                    member(Field, "plainText", "final String? plainText"),
                    member(Field, "html", "final String? html"),
                ],
            ),
            lang_item(
                Dart,
                Enum,
                "ClipboardFormat",
                "enum ClipboardFormat",
                vec![
                    member(Variant, "plainText", "plainText"),
                    member(Variant, "html", "html"),
                ],
            ),
            // C++
            lang_item(
                Cpp,
                Class,
                "ClipboardClient",
                "class ClipboardClient",
                vec![
                    member(Method, "write_text", "nv::Result<void> write_text(std::string_view text)"),
                    member(Method, "read_text", "nv::Result<std::optional<std::string>> read_text()"),
                    member(Method, "write_rich", "nv::Result<void> write_rich(const RichClipboardPayload& payload)"),
                    member(Method, "read_rich", "nv::Result<std::optional<RichClipboardPayload>> read_rich()"),
                    member(Method, "has_format", "nv::Result<bool> has_format(ClipboardFormat format)"),
                ],
            ),
            lang_item(
                Cpp,
                Struct,
                "RichClipboardPayload",
                "struct RichClipboardPayload",
                vec![
                    member(Field, "plainText", "std::optional<std::string> plainText"),
                    member(Field, "html", "std::optional<std::string> html"),
                ],
            ),
            lang_item(
                Cpp,
                Enum,
                "ClipboardFormat",
                "enum class ClipboardFormat : uint32_t",
                vec![
                    member(Variant, "PlainText", "PlainText = 0"),
                    member(Variant, "Html", "Html = 1"),
                ],
            ),
            // TypeScript
            lang_item(
                TypeScript,
                Class,
                "ClipboardClient",
                "export class ClipboardClient",
                vec![
                    member(Method, "writeText", "writeText(text: string): void"),
                    member(Method, "readText", "readText(): string | null"),
                    member(Method, "writeRich", "writeRich(payload: RichClipboardPayload): void"),
                    member(Method, "readRich", "readRich(): RichClipboardPayload | null"),
                    member(Method, "readRichAsync", "readRichAsync(): Promise<RichClipboardPayload | null>"),
                    member(Method, "hasFormat", "hasFormat(format: ClipboardFormat): boolean"),
                ],
            ),
            lang_item(
                TypeScript,
                Struct,
                "RichClipboardPayload",
                "export interface RichClipboardPayload",
                vec![
                    member(Field, "plainText", "plainText: string | null"),
                    member(Field, "html", "html: string | null"),
                    member(Field, "rtf", "rtf: string | null"),
                ],
            ),
            lang_item(
                TypeScript,
                Enum,
                "ClipboardFormat",
                "export type ClipboardFormat",
                vec![
                    member(Variant, "PlainText", "PlainText: 0"),
                    member(Variant, "Html", "Html: 1"),
                ],
            ),
        ],
    )
}

fn has(got: &[(String, String)], token: &str, target: &str) -> bool {
    got.iter().any(|(t, r)| t == token && r == target)
}

#[test]
fn swift_snippet_links_constructors_methods_named_fields_and_shorthand_enum() {
    let idx = clipboard_multilang_index();
    let scope = ApiScope::for_crate_in(Some("nativeview-clipboard"), ApiLanguage::Swift);
    let src = r#"
let clipboard = ClipboardClient()
try clipboard.writeText("Hello from Swift")
let rich = RichClipboardPayload(
    plainText: "Native View",
    html: "<strong>Native View</strong>",
    rtf: nil
)
try clipboard.writeRich(rich)
let hasHtml = try clipboard.hasFormat(.html)
let readRich = try clipboard.readRich()
let plain = readRich?.plainText
"#;
    let got = refs(&idx, src, &scope);
    assert!(has(&got, "ClipboardClient", "/api/nativeview-clipboard/class.ClipboardClient"), "{got:#?}");
    assert!(has(&got, "writeText", "/api/nativeview-clipboard/class.ClipboardClient#method.writeText"), "{got:#?}");
    assert!(has(&got, "RichClipboardPayload", "/api/nativeview-clipboard/struct.RichClipboardPayload"), "{got:#?}");
    assert!(has(&got, "plainText", "/api/nativeview-clipboard/struct.RichClipboardPayload#field.plainText"), "{got:#?}");
    assert!(has(&got, "html", "/api/nativeview-clipboard/struct.RichClipboardPayload#field.html"), "{got:#?}");
    assert!(has(&got, "writeRich", "/api/nativeview-clipboard/class.ClipboardClient#method.writeRich"), "{got:#?}");
    assert!(has(&got, "hasFormat", "/api/nativeview-clipboard/class.ClipboardClient#method.hasFormat"), "{got:#?}");
    assert!(has(&got, "html", "/api/nativeview-clipboard/enum.ClipboardFormat#variant.html"), "{got:#?}");
    assert!(has(&got, "readRich", "/api/nativeview-clipboard/class.ClipboardClient#method.readRich"), "{got:#?}");
    // Chained field access on inferred `readRich` variable:
    let plain_count = got
        .iter()
        .filter(|(t, r)| t == "plainText" && r == "/api/nativeview-clipboard/struct.RichClipboardPayload#field.plainText")
        .count();
    assert_eq!(plain_count, 2, "expected plainText linked in constructor and readRich?.plainText: {got:#?}");

    // Swift signature links API types + Swift stdlib `Sendable` / `String`.
    let sig = refs(&idx, "public func readRich() async throws -> RichClipboardPayload?", &scope);
    assert!(has(&sig, "RichClipboardPayload", "/api/nativeview-clipboard/struct.RichClipboardPayload"), "{sig:#?}");
}

#[test]
fn kotlin_snippet_links_imports_constructors_named_args_enums_and_methods() {
    let idx = clipboard_multilang_index();
    let scope = ApiScope::for_crate_in(Some("nativeview-clipboard"), ApiLanguage::Kotlin);
    let src = r#"
import io.github.nativeview.hybrid.ClipboardClient

val clipboard = ClipboardClient()
clipboard.writeText("Hello from Kotlin")
val rich = RichClipboardPayload(
    plainText = "Native View",
    html = "<strong>Native View</strong>",
    rtf = null,
)
clipboard.writeRich(rich)
val hasHtml = clipboard.hasFormat(ClipboardFormat.Html)
val readRich = clipboard.readRich()
val p = readRich?.plainText
"#;
    let got = refs(&idx, src, &scope);
    assert!(has(&got, "ClipboardClient", "/api/nativeview-clipboard/class.ClipboardClient"), "{got:#?}");
    assert!(has(&got, "writeText", "/api/nativeview-clipboard/class.ClipboardClient#method.writeText"), "{got:#?}");
    assert!(has(&got, "RichClipboardPayload", "/api/nativeview-clipboard/struct.RichClipboardPayload"), "{got:#?}");
    assert!(has(&got, "plainText", "/api/nativeview-clipboard/struct.RichClipboardPayload#field.plainText"), "{got:#?}");
    assert!(has(&got, "ClipboardFormat", "/api/nativeview-clipboard/enum.ClipboardFormat"), "{got:#?}");
    assert!(has(&got, "Html", "/api/nativeview-clipboard/enum.ClipboardFormat#variant.Html"), "{got:#?}");
    assert!(has(&got, "readRich", "/api/nativeview-clipboard/class.ClipboardClient#method.readRich"), "{got:#?}");
    let plain_count = got
        .iter()
        .filter(|(t, r)| t == "plainText" && r == "/api/nativeview-clipboard/struct.RichClipboardPayload#field.plainText")
        .count();
    assert_eq!(plain_count, 2, "{got:#?}");
}

#[test]
fn dart_snippet_links_constructors_named_args_enums_methods_and_signatures() {
    let idx = clipboard_multilang_index();
    let scope = ApiScope::for_crate_in(Some("nativeview-clipboard"), ApiLanguage::Dart);
    let src = r#"
Future<void> main() async {
  final clipboard = ClipboardClient();
  clipboard.writeText('Hello from Dart');
  const rich = RichClipboardPayload(
    plainText: 'Native View',
    html: '<strong>Native View</strong>',
  );
  clipboard.writeRich(rich);
  final hasHtml = clipboard.hasFormat(ClipboardFormat.html);
  final readRich = await clipboard.readRichAsync();
  final h = readRich?.html;
}
"#;
    let got = refs(&idx, src, &scope);
    assert!(has(&got, "Future", "Future-class.html"), "{got:#?}");
    assert!(has(&got, "ClipboardClient", "/api/nativeview-clipboard/class.ClipboardClient"), "{got:#?}");
    assert!(has(&got, "writeText", "/api/nativeview-clipboard/class.ClipboardClient#method.writeText"), "{got:#?}");
    assert!(has(&got, "RichClipboardPayload", "/api/nativeview-clipboard/struct.RichClipboardPayload"), "{got:#?}");
    assert!(has(&got, "plainText", "/api/nativeview-clipboard/struct.RichClipboardPayload#field.plainText"), "{got:#?}");
    assert!(has(&got, "ClipboardFormat", "/api/nativeview-clipboard/enum.ClipboardFormat"), "{got:#?}");
    assert!(has(&got, "html", "/api/nativeview-clipboard/enum.ClipboardFormat#variant.html"), "{got:#?}");
    assert!(has(&got, "readRichAsync", "/api/nativeview-clipboard/class.ClipboardClient#method.readRichAsync"), "{got:#?}");
    let html_field_count = got
        .iter()
        .filter(|(t, r)| t == "html" && r == "/api/nativeview-clipboard/struct.RichClipboardPayload#field.html")
        .count();
    assert_eq!(html_field_count, 2, "{got:#?}");
}

#[test]
fn cpp_snippet_links_namespaced_types_vars_fields_enums_and_stdlib() {
    let idx = clipboard_multilang_index();
    let scope = ApiScope::for_crate_in(Some("nativeview-clipboard"), ApiLanguage::Cpp);
    let src = r#"
#include <nv/clipboard/ClipboardHybridSpec.generated.hpp>

int main() {
  nv::hybrid::ClipboardClient clipboard;
  auto wrote = clipboard.write_text("Hello from C++");
  nv::hybrid::RichClipboardPayload rich{};
  rich.plainText = "Native View";
  auto has_html = clipboard.has_format(nv::hybrid::ClipboardFormat::Html);
  auto read = clipboard.read_rich();
  auto h = read.value().html;
  std::optional<std::string> opt;
}
"#;
    let got = refs(&idx, src, &scope);
    assert!(has(&got, "ClipboardClient", "/api/nativeview-clipboard/class.ClipboardClient"), "{got:#?}");
    assert!(has(&got, "write_text", "/api/nativeview-clipboard/class.ClipboardClient#method.write_text"), "{got:#?}");
    assert!(has(&got, "RichClipboardPayload", "/api/nativeview-clipboard/struct.RichClipboardPayload"), "{got:#?}");
    assert!(has(&got, "plainText", "/api/nativeview-clipboard/struct.RichClipboardPayload#field.plainText"), "{got:#?}");
    assert!(has(&got, "has_format", "/api/nativeview-clipboard/class.ClipboardClient#method.has_format"), "{got:#?}");
    assert!(has(&got, "ClipboardFormat", "/api/nativeview-clipboard/enum.ClipboardFormat"), "{got:#?}");
    assert!(has(&got, "Html", "/api/nativeview-clipboard/enum.ClipboardFormat#variant.Html"), "{got:#?}");
    assert!(has(&got, "read_rich", "/api/nativeview-clipboard/class.ClipboardClient#method.read_rich"), "{got:#?}");
    assert!(has(&got, "html", "/api/nativeview-clipboard/struct.RichClipboardPayload#field.html"), "{got:#?}");
    assert!(has(&got, "optional", "optional"), "{got:#?}");
    assert!(has(&got, "string", "basic_string"), "{got:#?}");
}

#[test]
fn typescript_snippet_links_imports_new_object_literals_enums_and_promises() {
    let idx = clipboard_multilang_index();
    let scope = ApiScope::for_crate_in(Some("nativeview-clipboard"), ApiLanguage::TypeScript);
    let src = r#"
import { ClipboardClient, ClipboardFormat } from '@nativeview/clipboard';

async function main(): Promise<void> {
  const clipboard = new ClipboardClient();
  clipboard.writeText('Hello from TypeScript');
  clipboard.writeRich({
    plainText: 'Native View',
    html: '<strong>Native View</strong>',
    rtf: null,
  });
  const hasHtml = clipboard.hasFormat(ClipboardFormat.Html);
  const readRich = await clipboard.readRichAsync();
  const p = readRich?.plainText;
}
"#;
    let got = refs(&idx, src, &scope);
    assert!(has(&got, "Promise", "Promise"), "{got:#?}");
    assert!(has(&got, "ClipboardClient", "/api/nativeview-clipboard/class.ClipboardClient"), "{got:#?}");
    assert!(has(&got, "writeText", "/api/nativeview-clipboard/class.ClipboardClient#method.writeText"), "{got:#?}");
    assert!(has(&got, "writeRich", "/api/nativeview-clipboard/class.ClipboardClient#method.writeRich"), "{got:#?}");
    assert!(has(&got, "plainText", "/api/nativeview-clipboard/struct.RichClipboardPayload#field.plainText"), "{got:#?}");
    assert!(has(&got, "html", "/api/nativeview-clipboard/struct.RichClipboardPayload#field.html"), "{got:#?}");
    assert!(has(&got, "ClipboardFormat", "/api/nativeview-clipboard/enum.ClipboardFormat"), "{got:#?}");
    assert!(has(&got, "Html", "/api/nativeview-clipboard/enum.ClipboardFormat#variant.Html"), "{got:#?}");
    assert!(has(&got, "readRichAsync", "/api/nativeview-clipboard/class.ClipboardClient#method.readRichAsync"), "{got:#?}");
    let plain_count = got
        .iter()
        .filter(|(t, r)| t == "plainText" && r == "/api/nativeview-clipboard/struct.RichClipboardPayload#field.plainText")
        .count();
    assert_eq!(plain_count, 2, "{got:#?}");
}

#[test]
fn inline_code_resolves_dot_and_cpp_namespaced_paths_per_language() {
    let idx = clipboard_multilang_index();
    let swift_scope = ApiScope::for_crate_in(Some("nativeview-clipboard"), ApiLanguage::Swift);
    let link = idx
        .resolve_inline_code("ClipboardClient.readText()", &swift_scope)
        .expect("Swift dot inline code");
    assert_eq!(link.display_path, "ClipboardClient.readText");
    assert_eq!(link.anchor.as_deref(), Some("method.readText"));

    let cpp_scope = ApiScope::for_crate_in(Some("nativeview-clipboard"), ApiLanguage::Cpp);
    let cpp_link = idx
        .resolve_inline_code("nv::hybrid::ClipboardFormat::Html", &cpp_scope)
        .expect("C++ namespaced inline code");
    assert_eq!(cpp_link.display_path, "ClipboardFormat::Html");
    assert_eq!(cpp_link.anchor.as_deref(), Some("variant.Html"));
}
