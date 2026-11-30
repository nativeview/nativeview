//! Per-language keyword tables: identifiers a binding scan must never take for a declared name.
//! Each language has its own table (`str` is a Rust type, a C++ identifier).

use crate::source_lexer::Lang;

pub fn is_keyword(lang: Lang, s: &str) -> bool {
    match lang {
        Lang::Rust => rust(s),
        Lang::C | Lang::Cpp => c_family(s),
        Lang::Swift => swift(s),
        Lang::Kotlin => kotlin(s),
        Lang::Java => java(s),
        Lang::Dart => dart(s),
        Lang::CSharp => csharp(s),
        Lang::Script => script(s),
    }
}

fn rust(s: &str) -> bool {
    matches!(
        s,
        "_" | "as" | "async" | "await" | "box" | "break" | "const" | "continue" | "crate" | "dyn" | "else" | "enum" | "extern"
            | "false" | "fn" | "for" | "if" | "impl" | "in" | "let" | "loop" | "match" | "mod" | "move" | "mut" | "pub" | "ref"
            | "return" | "self" | "Self" | "static" | "struct" | "super" | "trait" | "true" | "type" | "union" | "unsafe" | "use"
            | "where" | "while" | "yield" | "bool" | "char" | "str" | "u8" | "u16" | "u32" | "u64" | "u128" | "usize" | "i8"
            | "i16" | "i32" | "i64" | "i128" | "isize" | "f32" | "f64"
    )
}

fn c_family(s: &str) -> bool {
    matches!(
        s,
        "auto" | "break" | "case" | "char" | "const" | "continue" | "default" | "do" | "double" | "else" | "enum" | "extern"
            | "float" | "for" | "goto" | "if" | "inline" | "int" | "long" | "register" | "restrict" | "return" | "short"
            | "signed" | "sizeof" | "static" | "struct" | "switch" | "typedef" | "union" | "unsigned" | "void" | "volatile"
            | "while" | "bool" | "true" | "false" | "nullptr" | "NULL" | "class" | "namespace" | "template" | "typename"
            | "this" | "new" | "delete" | "public" | "private" | "protected" | "virtual" | "override" | "final" | "operator"
            | "constexpr" | "decltype" | "noexcept" | "static_cast" | "const_cast" | "reinterpret_cast" | "dynamic_cast"
            | "throw" | "try" | "catch" | "using" | "explicit" | "mutable" | "friend" | "self" | "super" | "nil" | "Nil"
            | "YES" | "NO" | "id" | "instancetype" | "SEL" | "BOOL" | "in" | "size_t" | "ssize_t" | "ptrdiff_t" | "int8_t"
            | "int16_t" | "int32_t" | "int64_t" | "uint8_t" | "uint16_t" | "uint32_t" | "uint64_t" | "uintptr_t" | "intptr_t"
            | "char8_t" | "char16_t" | "char32_t" | "wchar_t" | "__block" | "__weak" | "__strong"
    )
}

fn swift(s: &str) -> bool {
    matches!(
        s,
        "_" | "let" | "var" | "func" | "init" | "deinit" | "self" | "Self" | "super" | "nil" | "true" | "false" | "in"
            | "inout" | "return" | "if" | "else" | "guard" | "for" | "while" | "repeat" | "switch" | "case" | "default"
            | "break" | "continue" | "throw" | "throws" | "try" | "catch" | "do" | "as" | "is" | "where" | "async" | "await"
            | "some" | "any" | "static" | "class" | "struct" | "enum" | "protocol" | "extension" | "weak" | "unowned"
            | "lazy" | "defer" | "fallthrough" | "import" | "typealias" | "subscript" | "rethrows" | "override" | "mutating"
    )
}

fn kotlin(s: &str) -> bool {
    matches!(
        s,
        "_" | "val" | "var" | "fun" | "this" | "super" | "null" | "true" | "false" | "in" | "is" | "as" | "return" | "if"
            | "else" | "when" | "for" | "while" | "do" | "break" | "continue" | "throw" | "try" | "catch" | "finally" | "it"
            | "object" | "class" | "interface" | "typealias" | "vararg" | "noinline" | "crossinline" | "out" | "reified"
            | "suspend" | "override" | "private" | "public" | "internal" | "protected" | "open" | "data" | "inline"
            | "lateinit" | "const" | "companion" | "init" | "constructor" | "by" | "where" | "field"
    )
}

fn java(s: &str) -> bool {
    matches!(
        s,
        "abstract" | "assert" | "boolean" | "break" | "byte" | "case" | "catch" | "char" | "class" | "const" | "continue"
            | "default" | "do" | "double" | "else" | "enum" | "extends" | "final" | "finally" | "float" | "for" | "goto" | "if"
            | "implements" | "import" | "instanceof" | "int" | "interface" | "long" | "native" | "new" | "package"
            | "private" | "protected" | "public" | "return" | "short" | "static" | "strictfp" | "super" | "switch"
            | "synchronized" | "this" | "throw" | "throws" | "transient" | "try" | "void" | "volatile" | "while" | "var"
            | "true" | "false" | "null" | "record" | "yield"
    )
}

fn dart(s: &str) -> bool {
    matches!(
        s,
        "_" | "abstract" | "as" | "assert" | "async" | "await" | "break" | "case" | "catch" | "class" | "const" | "continue"
            | "covariant" | "default" | "do" | "dynamic" | "else" | "enum" | "extends" | "extension" | "external" | "factory"
            | "false" | "final" | "finally" | "for" | "get" | "if" | "implements" | "import" | "in" | "is" | "late" | "library"
            | "mixin" | "new" | "null" | "on" | "operator" | "required" | "rethrow" | "return" | "set" | "static" | "super"
            | "switch" | "sync" | "this" | "throw" | "true" | "try" | "var" | "void" | "while" | "with" | "yield" | "int"
            | "double" | "bool" | "num"
    )
}

fn csharp(s: &str) -> bool {
    matches!(
        s,
        "_" | "abstract" | "as" | "base" | "bool" | "break" | "byte" | "case" | "catch" | "char" | "checked" | "class"
            | "const" | "continue" | "decimal" | "default" | "delegate" | "do" | "double" | "else" | "enum" | "event"
            | "explicit" | "extern" | "false" | "finally" | "fixed" | "float" | "for" | "foreach" | "goto" | "if" | "implicit"
            | "in" | "int" | "interface" | "internal" | "is" | "lock" | "long" | "namespace" | "new" | "null" | "object"
            | "operator" | "out" | "override" | "params" | "private" | "protected" | "public" | "readonly" | "ref" | "return"
            | "sbyte" | "sealed" | "short" | "sizeof" | "static" | "string" | "struct" | "switch" | "this" | "throw" | "true"
            | "try" | "typeof" | "uint" | "ulong" | "unchecked" | "unsafe" | "ushort" | "using" | "var" | "virtual" | "void"
            | "volatile" | "while" | "async" | "await" | "record"
    )
}

fn script(s: &str) -> bool {
    matches!(
        s,
        "break" | "case" | "catch" | "class" | "const" | "continue" | "debugger" | "default" | "delete" | "do" | "else"
            | "export" | "extends" | "false" | "finally" | "for" | "function" | "if" | "import" | "in" | "instanceof" | "let"
            | "new" | "null" | "return" | "super" | "switch" | "this" | "throw" | "true" | "try" | "typeof" | "var" | "void"
            | "while" | "with" | "yield" | "async" | "await" | "of" | "undefined" | "public" | "private" | "protected"
            | "readonly" | "static" | "override" | "declare" | "abstract" | "as" | "is" | "keyof" | "infer" | "never"
            | "unknown" | "any" | "number" | "string" | "boolean" | "symbol" | "bigint" | "object"
    )
}
