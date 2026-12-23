//! Standard-library knowledge for code references across all SDK languages: indexed official
//! docs URLs of common primitives/types, stdlib methods never linked on an unknown receiver, and
//! passthrough methods that preserve an inner API type.

use crate::api::ApiLanguage;

/// Indexed official standard-library documentation entries: `(language, identifier, url)`.
///
/// Storing a flat static table lets [`super::precomputed::PrecomputedCodeRefs`] serialize stdlib
/// targets as a compact `u16` index instead of repeating URL strings.
const STD_DOC_TABLE: &[(ApiLanguage, &str, &str)] = &[
    // Rust (`doc.rust-lang.org/std`)
    (ApiLanguage::Rust, "bool", "https://doc.rust-lang.org/std/primitive.bool.html"),
    (ApiLanguage::Rust, "char", "https://doc.rust-lang.org/std/primitive.char.html"),
    (ApiLanguage::Rust, "str", "https://doc.rust-lang.org/std/primitive.str.html"),
    (ApiLanguage::Rust, "u8", "https://doc.rust-lang.org/std/primitive.u8.html"),
    (ApiLanguage::Rust, "u16", "https://doc.rust-lang.org/std/primitive.u16.html"),
    (ApiLanguage::Rust, "u32", "https://doc.rust-lang.org/std/primitive.u32.html"),
    (ApiLanguage::Rust, "u64", "https://doc.rust-lang.org/std/primitive.u64.html"),
    (ApiLanguage::Rust, "u128", "https://doc.rust-lang.org/std/primitive.u128.html"),
    (ApiLanguage::Rust, "usize", "https://doc.rust-lang.org/std/primitive.usize.html"),
    (ApiLanguage::Rust, "i8", "https://doc.rust-lang.org/std/primitive.i8.html"),
    (ApiLanguage::Rust, "i16", "https://doc.rust-lang.org/std/primitive.i16.html"),
    (ApiLanguage::Rust, "i32", "https://doc.rust-lang.org/std/primitive.i32.html"),
    (ApiLanguage::Rust, "i64", "https://doc.rust-lang.org/std/primitive.i64.html"),
    (ApiLanguage::Rust, "i128", "https://doc.rust-lang.org/std/primitive.i128.html"),
    (ApiLanguage::Rust, "isize", "https://doc.rust-lang.org/std/primitive.isize.html"),
    (ApiLanguage::Rust, "f32", "https://doc.rust-lang.org/std/primitive.f32.html"),
    (ApiLanguage::Rust, "f64", "https://doc.rust-lang.org/std/primitive.f64.html"),
    (ApiLanguage::Rust, "Option", "https://doc.rust-lang.org/std/option/enum.Option.html"),
    (ApiLanguage::Rust, "Result", "https://doc.rust-lang.org/std/result/enum.Result.html"),
    (ApiLanguage::Rust, "Vec", "https://doc.rust-lang.org/std/vec/struct.Vec.html"),
    (ApiLanguage::Rust, "String", "https://doc.rust-lang.org/std/string/struct.String.html"),
    (ApiLanguage::Rust, "Arc", "https://doc.rust-lang.org/std/sync/struct.Arc.html"),
    (ApiLanguage::Rust, "Rc", "https://doc.rust-lang.org/std/rc/struct.Rc.html"),
    (ApiLanguage::Rust, "Box", "https://doc.rust-lang.org/std/boxed/struct.Box.html"),
    (ApiLanguage::Rust, "Cow", "https://doc.rust-lang.org/std/borrow/enum.Cow.html"),
    (ApiLanguage::Rust, "Path", "https://doc.rust-lang.org/std/path/struct.Path.html"),
    (ApiLanguage::Rust, "PathBuf", "https://doc.rust-lang.org/std/path/struct.PathBuf.html"),
    (ApiLanguage::Rust, "Duration", "https://doc.rust-lang.org/std/time/struct.Duration.html"),
    (ApiLanguage::Rust, "BTreeMap", "https://doc.rust-lang.org/std/collections/struct.BTreeMap.html"),
    (ApiLanguage::Rust, "BTreeSet", "https://doc.rust-lang.org/std/collections/struct.BTreeSet.html"),
    (ApiLanguage::Rust, "HashMap", "https://doc.rust-lang.org/std/collections/struct.HashMap.html"),
    (ApiLanguage::Rust, "HashSet", "https://doc.rust-lang.org/std/collections/struct.HashSet.html"),
    (ApiLanguage::Rust, "Pin", "https://doc.rust-lang.org/std/pin/struct.Pin.html"),
    (ApiLanguage::Rust, "Future", "https://doc.rust-lang.org/std/future/trait.Future.html"),
    (ApiLanguage::Rust, "Send", "https://doc.rust-lang.org/std/marker/trait.Send.html"),
    (ApiLanguage::Rust, "Sync", "https://doc.rust-lang.org/std/marker/trait.Sync.html"),
    (ApiLanguage::Rust, "Clone", "https://doc.rust-lang.org/std/clone/trait.Clone.html"),
    (ApiLanguage::Rust, "Copy", "https://doc.rust-lang.org/std/marker/trait.Copy.html"),
    (ApiLanguage::Rust, "Debug", "https://doc.rust-lang.org/std/fmt/trait.Debug.html"),
    (ApiLanguage::Rust, "Display", "https://doc.rust-lang.org/std/fmt/trait.Display.html"),
    (ApiLanguage::Rust, "Default", "https://doc.rust-lang.org/std/default/trait.Default.html"),
    (ApiLanguage::Rust, "Error", "https://doc.rust-lang.org/std/error/trait.Error.html"),
    (ApiLanguage::Rust, "FnOnce", "https://doc.rust-lang.org/std/ops/trait.FnOnce.html"),
    (ApiLanguage::Rust, "FnMut", "https://doc.rust-lang.org/std/ops/trait.FnMut.html"),
    (ApiLanguage::Rust, "Fn", "https://doc.rust-lang.org/std/ops/trait.Fn.html"),
    // Swift (`developer.apple.com/documentation/swift` & `foundation`)
    (ApiLanguage::Swift, "Bool", "https://developer.apple.com/documentation/swift/bool"),
    (ApiLanguage::Swift, "String", "https://developer.apple.com/documentation/swift/string"),
    (ApiLanguage::Swift, "Int", "https://developer.apple.com/documentation/swift/int"),
    (ApiLanguage::Swift, "Int8", "https://developer.apple.com/documentation/swift/int8"),
    (ApiLanguage::Swift, "Int16", "https://developer.apple.com/documentation/swift/int16"),
    (ApiLanguage::Swift, "Int32", "https://developer.apple.com/documentation/swift/int32"),
    (ApiLanguage::Swift, "Int64", "https://developer.apple.com/documentation/swift/int64"),
    (ApiLanguage::Swift, "UInt", "https://developer.apple.com/documentation/swift/uint"),
    (ApiLanguage::Swift, "UInt8", "https://developer.apple.com/documentation/swift/uint8"),
    (ApiLanguage::Swift, "UInt16", "https://developer.apple.com/documentation/swift/uint16"),
    (ApiLanguage::Swift, "UInt32", "https://developer.apple.com/documentation/swift/uint32"),
    (ApiLanguage::Swift, "UInt64", "https://developer.apple.com/documentation/swift/uint64"),
    (ApiLanguage::Swift, "Float", "https://developer.apple.com/documentation/swift/float"),
    (ApiLanguage::Swift, "Double", "https://developer.apple.com/documentation/swift/double"),
    (ApiLanguage::Swift, "Array", "https://developer.apple.com/documentation/swift/array"),
    (ApiLanguage::Swift, "Dictionary", "https://developer.apple.com/documentation/swift/dictionary"),
    (ApiLanguage::Swift, "Set", "https://developer.apple.com/documentation/swift/set"),
    (ApiLanguage::Swift, "Optional", "https://developer.apple.com/documentation/swift/optional"),
    (ApiLanguage::Swift, "Result", "https://developer.apple.com/documentation/swift/result"),
    (ApiLanguage::Swift, "Error", "https://developer.apple.com/documentation/swift/error"),
    (ApiLanguage::Swift, "Sendable", "https://developer.apple.com/documentation/swift/sendable"),
    (ApiLanguage::Swift, "Equatable", "https://developer.apple.com/documentation/swift/equatable"),
    (ApiLanguage::Swift, "Hashable", "https://developer.apple.com/documentation/swift/hashable"),
    (ApiLanguage::Swift, "Codable", "https://developer.apple.com/documentation/swift/codable"),
    (ApiLanguage::Swift, "Task", "https://developer.apple.com/documentation/swift/task"),
    (ApiLanguage::Swift, "AsyncStream", "https://developer.apple.com/documentation/swift/asyncstream"),
    (ApiLanguage::Swift, "Void", "https://developer.apple.com/documentation/swift/void"),
    (ApiLanguage::Swift, "Data", "https://developer.apple.com/documentation/foundation/data"),
    (ApiLanguage::Swift, "URL", "https://developer.apple.com/documentation/foundation/url"),
    // Kotlin (`kotlinlang.org/api/core/kotlin-stdlib`)
    (ApiLanguage::Kotlin, "Boolean", "https://kotlinlang.org/api/core/kotlin-stdlib/kotlin/-boolean/"),
    (ApiLanguage::Kotlin, "String", "https://kotlinlang.org/api/core/kotlin-stdlib/kotlin/-string/"),
    (ApiLanguage::Kotlin, "Byte", "https://kotlinlang.org/api/core/kotlin-stdlib/kotlin/-byte/"),
    (ApiLanguage::Kotlin, "Short", "https://kotlinlang.org/api/core/kotlin-stdlib/kotlin/-short/"),
    (ApiLanguage::Kotlin, "Int", "https://kotlinlang.org/api/core/kotlin-stdlib/kotlin/-int/"),
    (ApiLanguage::Kotlin, "Long", "https://kotlinlang.org/api/core/kotlin-stdlib/kotlin/-long/"),
    (ApiLanguage::Kotlin, "UByte", "https://kotlinlang.org/api/core/kotlin-stdlib/kotlin/-u-byte/"),
    (ApiLanguage::Kotlin, "UShort", "https://kotlinlang.org/api/core/kotlin-stdlib/kotlin/-u-short/"),
    (ApiLanguage::Kotlin, "UInt", "https://kotlinlang.org/api/core/kotlin-stdlib/kotlin/-u-int/"),
    (ApiLanguage::Kotlin, "ULong", "https://kotlinlang.org/api/core/kotlin-stdlib/kotlin/-u-long/"),
    (ApiLanguage::Kotlin, "Float", "https://kotlinlang.org/api/core/kotlin-stdlib/kotlin/-float/"),
    (ApiLanguage::Kotlin, "Double", "https://kotlinlang.org/api/core/kotlin-stdlib/kotlin/-double/"),
    (ApiLanguage::Kotlin, "Char", "https://kotlinlang.org/api/core/kotlin-stdlib/kotlin/-char/"),
    (ApiLanguage::Kotlin, "Unit", "https://kotlinlang.org/api/core/kotlin-stdlib/kotlin/-unit/"),
    (ApiLanguage::Kotlin, "Any", "https://kotlinlang.org/api/core/kotlin-stdlib/kotlin/-any/"),
    (ApiLanguage::Kotlin, "Nothing", "https://kotlinlang.org/api/core/kotlin-stdlib/kotlin/-nothing/"),
    (ApiLanguage::Kotlin, "ByteArray", "https://kotlinlang.org/api/core/kotlin-stdlib/kotlin/-byte-array/"),
    (ApiLanguage::Kotlin, "List", "https://kotlinlang.org/api/core/kotlin-stdlib/kotlin.collections/-list/"),
    (ApiLanguage::Kotlin, "MutableList", "https://kotlinlang.org/api/core/kotlin-stdlib/kotlin.collections/-mutable-list/"),
    (ApiLanguage::Kotlin, "Map", "https://kotlinlang.org/api/core/kotlin-stdlib/kotlin.collections/-map/"),
    (ApiLanguage::Kotlin, "MutableMap", "https://kotlinlang.org/api/core/kotlin-stdlib/kotlin.collections/-mutable-map/"),
    (ApiLanguage::Kotlin, "Set", "https://kotlinlang.org/api/core/kotlin-stdlib/kotlin.collections/-set/"),
    (ApiLanguage::Kotlin, "Result", "https://kotlinlang.org/api/core/kotlin-stdlib/kotlin/-result/"),
    (ApiLanguage::Kotlin, "Throwable", "https://kotlinlang.org/api/core/kotlin-stdlib/kotlin/-throwable/"),
    (ApiLanguage::Kotlin, "AutoCloseable", "https://kotlinlang.org/api/core/kotlin-stdlib/kotlin/-auto-closeable/"),
    // Dart (`api.dart.dev`)
    (ApiLanguage::Dart, "bool", "https://api.dart.dev/dart-core/bool-class.html"),
    (ApiLanguage::Dart, "int", "https://api.dart.dev/dart-core/int-class.html"),
    (ApiLanguage::Dart, "double", "https://api.dart.dev/dart-core/double-class.html"),
    (ApiLanguage::Dart, "num", "https://api.dart.dev/dart-core/num-class.html"),
    (ApiLanguage::Dart, "String", "https://api.dart.dev/dart-core/String-class.html"),
    (ApiLanguage::Dart, "Object", "https://api.dart.dev/dart-core/Object-class.html"),
    (ApiLanguage::Dart, "List", "https://api.dart.dev/dart-core/List-class.html"),
    (ApiLanguage::Dart, "Map", "https://api.dart.dev/dart-core/Map-class.html"),
    (ApiLanguage::Dart, "Set", "https://api.dart.dev/dart-core/Set-class.html"),
    (ApiLanguage::Dart, "Iterable", "https://api.dart.dev/dart-core/Iterable-class.html"),
    (ApiLanguage::Dart, "Duration", "https://api.dart.dev/dart-core/Duration-class.html"),
    (ApiLanguage::Dart, "DateTime", "https://api.dart.dev/dart-core/DateTime-class.html"),
    (ApiLanguage::Dart, "Uri", "https://api.dart.dev/dart-core/Uri-class.html"),
    (ApiLanguage::Dart, "Exception", "https://api.dart.dev/dart-core/Exception-class.html"),
    (ApiLanguage::Dart, "Error", "https://api.dart.dev/dart-core/Error-class.html"),
    (ApiLanguage::Dart, "Future", "https://api.dart.dev/dart-async/Future-class.html"),
    (ApiLanguage::Dart, "Stream", "https://api.dart.dev/dart-async/Stream-class.html"),
    (ApiLanguage::Dart, "Uint8List", "https://api.dart.dev/dart-typed_data/Uint8List-class.html"),
    (ApiLanguage::Dart, "ByteData", "https://api.dart.dev/dart-typed_data/ByteData-class.html"),
    // C++ (`en.cppreference.com/w/cpp`)
    (ApiLanguage::Cpp, "string", "https://en.cppreference.com/w/cpp/string/basic_string"),
    (ApiLanguage::Cpp, "string_view", "https://en.cppreference.com/w/cpp/string/basic_string_view"),
    (ApiLanguage::Cpp, "vector", "https://en.cppreference.com/w/cpp/container/vector"),
    (ApiLanguage::Cpp, "array", "https://en.cppreference.com/w/cpp/container/array"),
    (ApiLanguage::Cpp, "map", "https://en.cppreference.com/w/cpp/container/map"),
    (ApiLanguage::Cpp, "unordered_map", "https://en.cppreference.com/w/cpp/container/unordered_map"),
    (ApiLanguage::Cpp, "set", "https://en.cppreference.com/w/cpp/container/set"),
    (ApiLanguage::Cpp, "span", "https://en.cppreference.com/w/cpp/container/span"),
    (ApiLanguage::Cpp, "optional", "https://en.cppreference.com/w/cpp/utility/optional"),
    (ApiLanguage::Cpp, "expected", "https://en.cppreference.com/w/cpp/utility/expected"),
    (ApiLanguage::Cpp, "variant", "https://en.cppreference.com/w/cpp/utility/variant"),
    (ApiLanguage::Cpp, "pair", "https://en.cppreference.com/w/cpp/utility/pair"),
    (ApiLanguage::Cpp, "tuple", "https://en.cppreference.com/w/cpp/utility/tuple"),
    (ApiLanguage::Cpp, "shared_ptr", "https://en.cppreference.com/w/cpp/memory/shared_ptr"),
    (ApiLanguage::Cpp, "unique_ptr", "https://en.cppreference.com/w/cpp/memory/unique_ptr"),
    (ApiLanguage::Cpp, "function", "https://en.cppreference.com/w/cpp/utility/functional/function"),
    (ApiLanguage::Cpp, "uint8_t", "https://en.cppreference.com/w/cpp/types/integer"),
    (ApiLanguage::Cpp, "uint16_t", "https://en.cppreference.com/w/cpp/types/integer"),
    (ApiLanguage::Cpp, "uint32_t", "https://en.cppreference.com/w/cpp/types/integer"),
    (ApiLanguage::Cpp, "uint64_t", "https://en.cppreference.com/w/cpp/types/integer"),
    (ApiLanguage::Cpp, "int8_t", "https://en.cppreference.com/w/cpp/types/integer"),
    (ApiLanguage::Cpp, "int16_t", "https://en.cppreference.com/w/cpp/types/integer"),
    (ApiLanguage::Cpp, "int32_t", "https://en.cppreference.com/w/cpp/types/integer"),
    (ApiLanguage::Cpp, "int64_t", "https://en.cppreference.com/w/cpp/types/integer"),
    (ApiLanguage::Cpp, "size_t", "https://en.cppreference.com/w/cpp/types/size_t"),
    // TypeScript / JavaScript (MDN)
    (ApiLanguage::TypeScript, "Promise", "https://developer.mozilla.org/en-US/docs/Web/JavaScript/Reference/Global_Objects/Promise"),
    (ApiLanguage::TypeScript, "Uint8Array", "https://developer.mozilla.org/en-US/docs/Web/JavaScript/Reference/Global_Objects/Uint8Array"),
    (ApiLanguage::TypeScript, "ArrayBuffer", "https://developer.mozilla.org/en-US/docs/Web/JavaScript/Reference/Global_Objects/ArrayBuffer"),
    (ApiLanguage::TypeScript, "Array", "https://developer.mozilla.org/en-US/docs/Web/JavaScript/Reference/Global_Objects/Array"),
    (ApiLanguage::TypeScript, "Map", "https://developer.mozilla.org/en-US/docs/Web/JavaScript/Reference/Global_Objects/Map"),
    (ApiLanguage::TypeScript, "Set", "https://developer.mozilla.org/en-US/docs/Web/JavaScript/Reference/Global_Objects/Set"),
    (ApiLanguage::TypeScript, "Error", "https://developer.mozilla.org/en-US/docs/Web/JavaScript/Reference/Global_Objects/Error"),
    (ApiLanguage::TypeScript, "Date", "https://developer.mozilla.org/en-US/docs/Web/JavaScript/Reference/Global_Objects/Date"),
    (ApiLanguage::TypeScript, "URL", "https://developer.mozilla.org/en-US/docs/Web/API/URL"),
    (ApiLanguage::TypeScript, "RegExp", "https://developer.mozilla.org/en-US/docs/Web/JavaScript/Reference/Global_Objects/RegExp"),
    (ApiLanguage::TypeScript, "BigInt", "https://developer.mozilla.org/en-US/docs/Web/JavaScript/Reference/Global_Objects/BigInt"),
];

/// Official standard-library documentation URL for a common type or primitive in `lang`.
#[must_use]
pub fn std_doc_url(lang: ApiLanguage, ident: &str) -> Option<&'static str> {
    STD_DOC_TABLE
        .iter()
        .find(|&&(l, name, _)| l == lang && name == ident)
        .map(|&(_, _, url)| url)
}

/// `doc.rust-lang.org/std` URL of a common Rust primitive or standard-library type.
#[must_use]
pub fn rust_std_doc_url(ident: &str) -> Option<&'static str> {
    std_doc_url(ApiLanguage::Rust, ident)
}

/// Rust `std` method names never linked on an unknown receiver.
#[cfg(not(target_arch = "wasm32"))]
const RUST_STD_METHODS: &[&str] = &[
    "clone", "into", "from", "ok", "err", "unwrap", "expect", "unwrap_or", "unwrap_or_default",
    "unwrap_or_else", "map", "map_err", "and_then", "or_else", "iter", "iter_mut", "into_iter",
    "len", "is_empty", "to_owned", "to_string", "as_ref", "as_mut", "as_str", "default", "push",
    "pop", "insert", "remove", "get", "get_mut", "contains", "collect", "filter", "find", "first",
    "last", "is_some", "is_none", "is_ok", "is_err", "take", "copied", "cloned", "borrow", "lock",
    "send", "recv", "fmt", "eq", "cmp", "hash", "with", "set", "update", "call",
];

/// Common non-Rust standard-library method names never linked on an unknown receiver.
#[cfg(not(target_arch = "wasm32"))]
const FOREIGN_STD_METHODS: &[&str] = &[
    "map", "flatMap", "compactMap", "filter", "forEach", "reduce", "contains", "isEmpty",
    "isNotEmpty", "count", "size", "length", "first", "last", "firstOrNull", "lastOrNull",
    "append", "add", "push", "pop", "remove", "insert", "get", "set", "put", "keys", "values",
    "entries", "toString", "hashCode", "equals", "copy", "close", "dispose", "then", "catch",
    "finally", "join", "split", "trim", "startsWith", "endsWith", "slice", "find", "some",
    "every", "at", "value", "value_or", "has_value", "empty", "begin", "end", "data",
    "push_back", "emplace_back", "reset", "c_str", "log", "error", "warn",
];

/// Returns `true` when `name` is a common standard-library method in `lang` that should never be
/// linked on an unknown receiver.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn is_std_method(lang: ApiLanguage, name: &str) -> bool {
    match lang {
        ApiLanguage::Rust => RUST_STD_METHODS.contains(&name),
        _ => FOREIGN_STD_METHODS.contains(&name) || RUST_STD_METHODS.contains(&name),
    }
}

/// Methods whose return value preserves the receiver's inner API type
/// (e.g. `client.capabilities().ok()?`, `devices.first()`, `clipboard.read_rich().value()`).
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn is_passthrough_std_method(lang: ApiLanguage, name: &str) -> bool {
    match lang {
        ApiLanguage::Rust => matches!(
            name,
            "ok" | "unwrap" | "expect" | "unwrap_or_default" | "as_ref" | "as_mut"
                | "as_deref" | "as_deref_mut" | "clone" | "cloned" | "copied" | "deref"
                | "first" | "last" | "get" | "get_mut" | "next" | "iter" | "iter_mut"
                | "into_iter"
        ),
        ApiLanguage::Cpp => matches!(
            name,
            "value" | "value_or" | "get" | "front" | "back" | "at" | "begin" | "end"
        ),
        ApiLanguage::Swift => matches!(name, "first" | "last" | "get"),
        ApiLanguage::Kotlin => matches!(
            name,
            "first" | "last" | "firstOrNull" | "lastOrNull" | "getOrNull" | "getOrThrow"
        ),
        ApiLanguage::Dart => matches!(name, "first" | "last" | "single" | "elementAt"),
        ApiLanguage::TypeScript => matches!(name, "at" | "find"),
    }
}
