//! The shared source lexer stays in sync on every literal form that used to flip code / string
//! state, and keeps every byte offset and newline.

use nativeview_arch_invariants::placement::host_policy::{check_policy_families, POLICY_FAMILIES};
use nativeview_arch_invariants::source_lexer::{strip, strip_path, Lang, Strip};

use super::{reasons, stripped};

fn code(lang: Lang, text: &str) -> String {
    let out = strip(lang, text, Strip::CommentsAndStrings);
    assert_eq!(out.len(), text.len(), "byte length kept: {out:?}");
    assert_eq!(out.matches('\n').count(), text.matches('\n').count(), "newlines kept: {out:?}");
    out
}

/// Words left as code.
fn words(lang: Lang, text: &str) -> Vec<String> {
    code(lang, text).split(|c: char| !c.is_alphanumeric() && c != '_').filter(|w| !w.is_empty()).map(String::from).collect()
}

/// [INV:host-policy-single-source] mutation: `b'"'` (and every other quote-bearing literal) is
/// followed by a fingerprint the family scan must still see.
#[test]
fn quote_literals_cannot_hide_a_family_copy() {
    let cases = [
        ("packages/backends/web/src/a.rs", "let q = b'\"';\nstruct PendingUrlQueue;\n"),
        ("packages/backends/web/src/a.rs", "let q = '\"';\nstruct PendingUrlQueue;\n"),
        ("packages/backends/web/src/a.rs", "let q = r#\"he said \"hi\"\"#;\nstruct PendingUrlQueue;\n"),
        ("packages/backends/web/src/a.rs", "fn f<'a>(x: &'a str) -> &'a str { x }\nstruct PendingUrlQueue;\n"),
        ("hosts/qt-shell/a.cpp", "auto q = '\"';\nauto r = R\"x(\")\" )x\";\nclass PendingUrlQueue {};\n"),
        ("hosts/qt-shell/a.cpp", "int n = 1'000'000;\nclass PendingUrlQueue {};\n"),
        ("hosts/swiftui-kit/a.swift", "let s = \"\"\"\n \" \\(x[\"k\"]) \"\n\"\"\"\nclass PendingUrlQueue {}\n"),
        ("hosts/swiftui-kit/a.swift", "let s = #\"a \" b\"#\nclass PendingUrlQueue {}\n"),
        ("hosts/compose-kit/a.kt", "val s = \"${m[\"k\"]}\"\nval t = \"\"\"\"x\"\"\"\nclass PendingUrlQueue\n"),
        ("hosts/compose-kit/a.kt", "val t = \"\"\"x\"\"\"\"\nclass PendingUrlQueue\n"),
        ("hosts/compose-kit/a.kt", "fun `it's a test`() {}\nclass PendingUrlQueue\n"),
        ("hosts/swiftui-kit/a.swift", "let r = /[\"']+/\nclass PendingUrlQueue {}\n"),
        ("hosts/swiftui-kit/a.swift", "let r = #/\n  \" /\n/#\nclass PendingUrlQueue {}\n"),
        ("hosts/swiftui-kit/a.swift", "func `it's`() {}\nclass PendingUrlQueue {}\n"),
        ("hosts/qt-shell/a.h", "auto r = R\"x(\")\" )x\";\nint n = 1'000;\nclass PendingUrlQueue {};\n"),
        ("hosts/flutter-plugin/a.dart", "final s = r'\\';\nfinal t = '''it's''';\nclass PendingUrlQueue {}\n"),
        ("hosts/web-shell/a.ts", "const s = `a ${f(\"`\")} b`;\nconst r = /[\"'`]/g;\nclass PendingUrlQueue {}\n"),
        ("hosts/x/a.cs", "var s = @\"a \"\" b\";\nvar t = $\"{d[\"k\"]}\";\nclass PendingUrlQueue {}\n"),
        ("hosts/x/A.java", "String s = \"\"\"\n  \" \n  \"\"\";\nchar c = '\"';\nclass PendingUrlQueue {}\n"),
    ];
    for (rel, text) in cases {
        let v = check_policy_families(POLICY_FAMILIES, &[], &[], &stripped(rel, text));
        assert!(v.iter().any(|v| v.reason.contains("`deep-link-queue`")), "{rel}: {text:?} lost sync: {:?}", reasons(&v));
    }
}

#[test]
fn rust_comments_strings_and_docs_are_blanked() {
    let text = "/// FooImageCache doc\n//! inner\nfn a() { /* x /* nested */ y */ let s = \"ImageCache\"; let c = 'x'; }\n#[doc = \"kept attr\"] fn b() {}\n";
    let w = words(Lang::Rust, text);
    assert!(!w.iter().any(|w| w.contains("ImageCache") || w == "inner" || w == "nested" || w == "x" || w == "y"), "{w:?}");
    assert!(w.contains(&"doc".to_string()), "a written #[doc] attribute is code: {w:?}");
    let kept = strip(Lang::Rust, "let s = \"a // b\";\n", Strip::Comments);
    assert_eq!(kept, "let s = \"a // b\";\n", "comment-only mode keeps strings");
}

#[test]
fn non_rust_comments_strings_and_interpolations() {
    assert_eq!(words(Lang::Swift, "/* a /* b */ c */ d"), ["d"], "Swift block comments nest");
    assert_eq!(words(Lang::C, "/* a /* b */ c */ d"), ["c", "d"], "C block comments do not");
    assert_eq!(words(Lang::Swift, "let s = \"x \\(call(\"y\")) z\"; w"), ["let", "s", "call", "w"]);
    assert_eq!(words(Lang::Kotlin, "val s = \"x ${f(\"y\")} z\"; w"), ["val", "s", "f", "w"]);
    assert_eq!(words(Lang::Script, "let a = b / c; let r = /x\\/y/; d"), ["let", "a", "b", "c", "let", "r", "d"]);
    assert_eq!(words(Lang::Script, "return /\"/.test(s); e"), ["return", "test", "s", "e"]);
    assert_eq!(words(Lang::Swift, "let q = a / b / c; d"), ["let", "q", "a", "b", "c", "d"], "Swift division is not a regex");
    assert_eq!(words(Lang::Swift, "let q = x(/ab/); d"), ["let", "q", "x", "d"]);
    assert_eq!(words(Lang::Kotlin, "val s = \"\"\"a\"\"\"\"\"; d"), ["val", "s", "d"], "a quote run ends the raw string at its end");
    assert_eq!(words(Lang::Cpp, "auto s = u8R\"d(a \" b)d\"; e"), ["auto", "s", "e"]);
    assert_eq!(words(Lang::C, "char *s = \"unterminated\nint e;"), ["char", "s", "int", "e"], "an unclosed string ends at its line");
    assert_eq!(words(Lang::C, "a = \"x\\\ny\"; b"), ["a", "b"], "an escaped newline continues the string");
    assert_eq!(strip_path("a.java", "x // \"\n", Strip::Comments).as_deref(), Some("x     \n"));
    assert_eq!(strip_path("a.zig", "x", Strip::Comments), None);
}
