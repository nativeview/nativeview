//! `[INV:no-duplicate-functions]` detector: Type-2 catches across languages and the false
//! positives it must never report.

use nativeview_arch_invariants::dup_functions::{
    evaluate, evaluate_near_duplicates, find_duplicates, find_near_duplicates, function_records,
    DuplicateGroup, Rule,
};
use nativeview_arch_invariants::source_lexer::Lang;

fn names(g: &DuplicateGroup) -> Vec<&str> {
    g.members.iter().map(|m| m.name.as_str()).collect()
}

#[track_caller]
fn assert_groups(sources: &[(&str, &str)], expected: &[(Rule, &[&str])]) {
    let groups = find_duplicates(sources);
    let got: Vec<(Rule, Vec<&str>)> = groups.iter().map(|g| (g.rule, names(g))).collect();
    let want: Vec<(Rule, Vec<&str>)> = expected.iter().map(|(r, n)| (*r, n.to_vec())).collect();
    assert_eq!(got, want, "{groups:#?}");
}

#[track_caller]
fn assert_none(sources: &[(&str, &str)]) {
    assert_groups(sources, &[]);
}

/// Extracted `(name, is_free)` of one file.
fn defs(rel: &str, text: &str) -> Vec<(String, bool)> {
    let lang = Lang::of_path(rel).expect("known extension");
    function_records(rel, lang, text, &mut Vec::new()).into_iter().map(|r| (r.name, r.is_free)).collect()
}

const APPLE_BRIDGE: &str = r#"
NSString *nsstring_from_sv(std::string_view s) {
  if (s.empty()) return @"";
  NSString *str = [[NSString alloc] initWithBytes:s.data() length:s.size() encoding:NSUTF8StringEncoding];
  return str ?: @"";
}

std::string utf8_from_nsstring(NSString *str) {
  if (str == nil || str.length == 0u) return {};
  NSData *data = [str dataUsingEncoding:NSUTF8StringEncoding];
  if (data == nil || data.length == 0u) return {};
  return std::string(static_cast<const char *>(data.bytes), data.length);
}
"#;

const FILESYSTEM_BRIDGE: &str = r#"
#if TARGET_OS_IPHONE
namespace {
NSString *nsstring_from_sv(std::string_view sv) {
  if (sv.empty()) return @"";  // empty input
  NSString *s = [[NSString alloc] initWithBytes:sv.data() length:sv.size() encoding:NSUTF8StringEncoding];
  return s ?: @"";
}

std::string utf8_from_nsstring(NSString *s) {
  /* nil-safe */ if (s == nil || s.length == 0u) return {};
  NSData *data = [s dataUsingEncoding:NSUTF8StringEncoding];
  if (data == nil || data.length == 0u) return {};
  return std::string(static_cast<const char *>(data.bytes), data.length);
}
}  // namespace
#endif
"#;

#[test]
fn objcxx_string_bridges_with_renamed_params_are_one_body() {
    // `str` is a parameter (not a C++ keyword), `s` is a parameter in one file and a local in the
    // other: alpha-renaming by first use still matches, comments never count.
    assert_groups(
        &[("hosts/apple-common/Bridge.mm", APPLE_BRIDGE), ("packages/modules/filesystem/apple/Fs.mm", FILESYSTEM_BRIDGE)],
        &[(Rule::SameBody, &["nsstring_from_sv", "nsstring_from_sv"]), (Rule::SameBody, &["utf8_from_nsstring", "utf8_from_nsstring"])],
    );
    let groups = find_duplicates(&[("a/Bridge.mm", APPLE_BRIDGE), ("b/Fs.mm", FILESYSTEM_BRIDGE)]);
    assert_eq!(groups[0].members.iter().map(|m| m.line).collect::<Vec<_>>(), [2, 4], "1-based name lines");
    assert_eq!(groups[0].tokens, 48);
}

#[test]
fn rust_swift_kotlin_renamed_locals_are_one_body() {
    let rust_a = "pub fn checksum(data: &[u8]) -> u32 {\n    let mut acc = 0u32;\n    for byte in data {\n        acc = acc.wrapping_mul(31).wrapping_add(u32::from(*byte));\n    }\n    data.iter().map(|x| u32::from(*x)).fold(acc, |a, b| a ^ b)\n}\n";
    let rust_b = "impl Hasher {\n    fn hash_bytes(bytes: &[u8]) -> u32 {\n        let mut sum = 0u32;\n        for b in bytes {\n            sum = sum.wrapping_mul(31).wrapping_add(u32::from(*b));\n        }\n        bytes.iter().map(|y| u32::from(*y)).fold(sum, |p, q| p ^ q)\n    }\n}\n";
    assert_groups(&[("a/src/lib.rs", rust_a), ("b/src/lib.rs", rust_b)], &[(Rule::SameBody, &["checksum", "Hasher::hash_bytes"])]);

    let swift_a = "func clampUnit(_ value: Double) -> Double {\n  let lo = 0.0\n  let hi = 1.0\n  let doubled = [value].map { v in v * 2 }\n  if value < lo { return lo }\n  if value > hi { return hi }\n  return doubled[0]\n}\n";
    let swift_b = "extension Math {\n  static func clamp(to x: Double) -> Double {\n    let low = 0.0\n    let high = 1.0\n    let twice = [x].map { w in w * 2 }\n    if x < low { return low }\n    if x > high { return high }\n    return twice[0]\n  }\n}\n";
    assert_groups(&[("a/A.swift", swift_a), ("b/B.swift", swift_b)], &[(Rule::SameBody, &["clampUnit", "Math::clamp"])]);

    let kotlin_a = "fun totalLength(items: List<String>): Int {\n    val sizes = items.map { item -> item.length }\n    var total = 0\n    for (s in sizes) { total += s }\n    return total + items.count()\n}\n";
    let kotlin_b = "fun List<String>.lengthSum(words: List<String>): Int {\n    val lens = words.map { w -> w.length }\n    var acc = 0\n    for (n in lens) { acc += n }\n    return acc + words.count()\n}\n";
    assert_groups(&[("a/A.kt", kotlin_a), ("b/B.kt", kotlin_b)], &[(Rule::SameBody, &["totalLength", "lengthSum"])]);
}

#[test]
fn same_name_free_functions_across_files_are_r2() {
    let camera_apple = "inline bool valid_zoom(float z) noexcept { return std::isfinite(z) && z > 0.0f; }\n";
    let camera_codec = "namespace nv {\ninline bool valid_zoom(float zoom) noexcept { return std::isfinite(zoom) && zoom > 0.0f; }\n}\n";
    assert_groups(&[("cam/Core.mm", camera_apple), ("cam/nv_camera_codec.hpp", camera_codec)], &[(Rule::SameNameFree, &["valid_zoom", "valid_zoom"])]);

    let gcallback = "template <typename Fn>\ninline GCallback to_gcallback(Fn fn) noexcept {\n#if defined(__GNUC__) || defined(__clang__)\n#pragma GCC diagnostic push\n#pragma GCC diagnostic ignored \"-Wcast-function-type\"\n#endif\n  const GCallback cb = G_CALLBACK(fn);\n#if defined(__GNUC__) || defined(__clang__)\n#pragma GCC diagnostic pop  // restore\n#endif\n  return cb;\n}\n";
    assert_groups(&[("gtk/NvGtkHost.hpp", gcallback), ("env/Core.cpp", gcallback)], &[(Rule::SameNameFree, &["to_gcallback", "to_gcallback"])]);

    let finite = "fn finite(v: f32, fallback: f32) -> f32 { if v.is_finite() { v } else { fallback } }\n";
    assert_groups(&[("a/src/css.rs", finite), ("b/src/easing.rs", finite)], &[(Rule::SameNameFree, &["finite", "finite"])]);
    // Members are not free; different names are not R2.
    let member = format!("impl Css {{ {finite} }}");
    assert_none(&[("a/src/css.rs", &member), ("b/src/easing.rs", &member)]);
    assert_none(&[("a/src/css.rs", finite), ("b/src/easing.rs", &finite.replace("fn finite", "fn finite_or"))]);
    // One file is never R2.
    assert_none(&[("a/src/css.rs", &format!("{finite}mod inner {{ {finite} }}"))]);
}

#[test]
fn same_file_same_name_overloads_are_exempt() {
    let body = "{ if (i >= size_) { abort_out_of_range(i, size_, \"Box::at\"); } ++reads_; return data_[offset_ + i * stride_]; }";
    let overloads = format!("struct Box {{\n  int &at(size_t i) {body}\n  const int &at(size_t i) const {body}\n}};\n");
    assert_none(&[("a/box.hpp", &overloads)]);
    // The same bodies under different names in one file are duplicates.
    let renamed = overloads.replace("const int &at", "const int &get");
    assert_groups(&[("a/box.hpp", &renamed)], &[(Rule::SameBody, &["Box::at", "Box::get"])]);
}

#[test]
fn different_literals_callees_and_members_are_distinct() {
    let base = "fn describe(code: u32, out: &mut String) {\n    let label = lookup_label(code).unwrap_or(\"unknown\");\n    out.push_str(label);\n    out.push_str(\": \");\n    out.push_str(&code.to_string());\n}\n";
    for variant in [
        base.replace("\"unknown\"", "\"missing\""),
        base.replace("lookup_label", "lookup_title"),
        base.replace("out.push_str(label)", "out.insert_str(0, label)"),
        base.replace("code.to_string()", "code.to_owned()"),
    ] {
        assert_none(&[("a/src/a.rs", base), ("b/src/b.rs", &variant)]);
    }
    let renamed = base.replace("let label", "let text").replace("push_str(label)", "push_str(text)").replace("out", "sink");
    assert_groups(&[("a/src/a.rs", base), ("b/src/b.rs", &renamed)], &[(Rule::SameBody, &["describe", "describe"])]);
}

#[test]
fn rust_fn_pointer_types_macro_rules_and_test_items_are_not_definitions() {
    let src = "type Cb = fn(u8) -> u8;\nstruct S { cb: fn(&mut u32) -> bool }\nfn apply(f: fn(u32) -> u32, x: u32) -> u32 { f(x) }\nmacro_rules! make {\n    ($n:ident) => { fn $n() -> u32 { let a = 1; let b = 2; let c = 3; a + b + c + a * b * c } };\n}\n#[cfg(test)]\nmod tests {\n    fn helper() -> u32 { 1 }\n}\n#[cfg(all(test, feature = \"x\"))]\nfn gated() {}\n";
    assert_eq!(defs("a/src/lib.rs", src), [("apply".to_string(), true)]);
    let rules = "macro_rules! make {\n    ($n:ident) => { fn $n(v: u32) -> u32 { let a = v; let b = 2; let c = 3; a + b + c + a * b * c - v * v } };\n}\n";
    assert_none(&[("a/src/a.rs", rules), ("b/src/b.rs", rules)]);
    let test_only = "#[cfg(test)]\nmod tests {\n    fn long(v: u32) -> u32 { let a = v; let b = 2; let c = 3; a + b + c + a * b * c - v * v }\n}\n";
    assert_none(&[("a/src/a.rs", test_only), ("b/src/b.rs", test_only)]);
    let array_impl = "impl<T, const N: usize> Trait for [T; N] { fn encode(&self) {} }\n";
    assert_eq!(defs("a/src/arr.rs", array_impl), [("impl::encode".to_string(), false)]);
}

#[test]
fn cxx_ternaries_are_not_initializer_lists() {
    let src = "Foo::Foo(int a, int b) : a_(a ? 1 : 2), b_{b} {\n  auto v = flag ? make(a) : make(b);\n  return_value(cond(a) ? x : y);\n}\nint Foo::get() const { return check(a_) ? a_ : b_; }\nFoo::~Foo() { release(a_); }\n";
    assert_eq!(
        defs("a/foo.cpp", src),
        [("Foo::Foo".to_string(), false), ("Foo::get".to_string(), false), ("Foo::~Foo".to_string(), false)]
    );
    let free = "static int helper(int x) { if constexpr (kFast) { return x; } return x + 1; }\n";
    assert_eq!(defs("a/foo.cpp", free), [("helper".to_string(), true)]);
}

#[test]
fn java_annotations_kotlin_interfaces_and_ts_templates() {
    let java = "class Foo {\n  @SuppressWarnings(\"unchecked\")\n  public List<String> items(int n) throws IOException, IllegalStateException {\n    return cache.get(n);\n  }\n  @Override public void run() { work(); }\n}\n";
    assert_eq!(defs("a/Foo.java", java), [("Foo::items".to_string(), false), ("Foo::run".to_string(), false)]);
    let kotlin = "interface Source {\n    fun read(): Int\n    fun size(): Int\n    fun close() { println(\"closed\") }\n}\nfun top(): Int = 1\nfun Source.drain() { while (read() >= 0) {} }\n";
    assert_eq!(defs("a/Source.kt", kotlin), [("Source::close".to_string(), false), ("drain".to_string(), true)]);
    let ts = "function render(x: number): string {\n  const s = `a ${x} }} b ${f({ y: 1 })}`;\n  return s;\n}\nclass View {\n  update(a: string): void { this.text = `${a}`; }\n}\nfunction after() { return 1; }\n";
    assert_eq!(
        defs("a/view.ts", ts),
        [("render".to_string(), true), ("View::update".to_string(), false), ("after".to_string(), true)]
    );
}

#[test]
fn objc_selectors_are_kept_and_selector_params_renamed() {
    let method = |sel: &str, param: &str| {
        format!(
            "@implementation NvView\n- (void)apply:(NSString *){param} animated:(BOOL)flag {{\n  [self.label {sel}:{param}];\n  [self.label setNeedsDisplay];\n  if (flag) {{ [self.layer removeAllAnimations]; }}\n  [self.delegate viewDidChange:self];\n}}\n@end\n"
        )
    };
    assert_groups(
        &[("a/A.mm", &method("setText", "title")), ("b/B.mm", &method("setText", "name"))],
        &[(Rule::SameBody, &["NvView::apply:animated:", "NvView::apply:animated:"])],
    );
    assert_none(&[("a/A.mm", &method("setText", "title")), ("b/B.mm", &method("setTitle", "title"))]);
}

#[test]
fn preprocessor_branches_are_part_of_the_body() {
    let c = |cond: &str| {
        format!("static int page_size(void) {{\n#if {cond}\n  long n = sysconf(_SC_PAGESIZE);\n  return n > 0 ? (int)n : 4096;\n#else\n  return 4096;\n#endif\n}}\n")
    };
    assert_none(&[("a/a.c", &c("defined(__APPLE__)")), ("b/b.c", &c("defined(_WIN32)"))]);
    // Short free functions of one name: R2, across the C / Objective-C++ family.
    assert_groups(&[("a/a.c", &c("defined(__APPLE__)")), ("b/b.mm", &c("defined(__APPLE__)"))], &[(Rule::SameNameFree, &["page_size", "page_size"])]);
}

#[test]
fn trivial_helpers_and_other_families_stay_below_the_bar() {
    let default_true = "fn default_true() -> bool {\n    true\n}\n";
    assert_none(&[("a/src/export.rs", default_true), ("b/src/hybrid.rs", default_true)]);
    let java = "class A { static int sum(int[] xs) { int t = 0; for (int x : xs) { t += x; } return t * 31 + xs.length; } }\n";
    let dart = "class A { static int sum(List<int> xs) { int t = 0; for (int x in xs) { t += x; } return t * 31 + xs.length; } }\n";
    assert_none(&[("a/A.java", java), ("b/a.dart", dart)]);
}

#[test]
fn duplicate_groups_fail_immediately_at_zero_tolerance() {
    let finite = "fn finite(v: f32, fallback: f32) -> f32 { if v.is_finite() { v } else { fallback } }\n";
    let groups = find_duplicates(&[("a/src/a.rs", finite), ("b/src/b.rs", finite)]);

    let report = evaluate(2, groups);
    assert_eq!(report.violations.len(), 1);
    assert!(report.violations[0].reason.contains("Same-name free functions"), "{:?}", report.violations);
    assert!(evaluate(2, Vec::new()).violations.is_empty());
}

#[test]
fn named_args_struct_fields_selectors_and_macros_are_not_alpha_renamed() {
    // Swift named argument labels must stay distinct even when colliding with the parameter name,
    // while ternary expressions (`cond ? a : b`) still alpha-rename normally.
    let swift = |label: &str, param: &str| {
        format!(
            "func layout(_ {param}: Double, flag: Bool) -> Double {{\n  let clamped = flag ? {param} : 0.0\n  let res = apply({label}: {param}, fallback: clamped)\n  return res + clamped * 2.0 + 1.0\n}}\n"
        )
    };
    assert_none(&[("a/A.swift", &swift("width", "width")), ("b/B.swift", &swift("height", "height"))]);
    assert_groups(
        &[("a/A.swift", &swift("width", "width")), ("b/B.swift", &swift("width", "size"))],
        &[(Rule::SameBody, &["layout", "layout"])],
    );

    // Kotlin named arguments (`apply(width = width)` vs `apply(height = height)`).
    let kotlin = |label: &str, param: &str| {
        format!(
            "fun layout({param}: Int, extra: Int): Int {{\n  val scaled = {param} * 2 + extra\n  val res = apply({label} = {param}, fallback = scaled)\n  return res + scaled * 3 + extra + 1\n}}\n"
        )
    };
    assert_none(&[("a/A.kt", &kotlin("width", "width")), ("b/B.kt", &kotlin("height", "height"))]);
    assert_groups(
        &[("a/A.kt", &kotlin("width", "width")), ("b/B.kt", &kotlin("width", "size"))],
        &[(Rule::SameBody, &["layout", "layout"])],
    );

    // Rust struct literals (`Rect { left: left }` vs `Rect { right: right }`) and shorthand
    // (`let Rect { width } = r` vs `let Rect { height } = r`).
    let rust_lit = |field: &str, param: &str| {
        format!(
            "fn make_rect({param}: u32, extra: u32) -> Rect {{\n    let adjusted = {param}.saturating_add(extra) + 1;\n    let out = Rect {{ {field}: {param}, top: adjusted }};\n    out.normalize(adjusted)\n}}\n"
        )
    };
    assert_none(&[("a/src/a.rs", &rust_lit("left", "left")), ("b/src/b.rs", &rust_lit("right", "right"))]);
    assert_groups(
        &[("a/src/a.rs", &rust_lit("left", "left")), ("b/src/b.rs", &rust_lit("left", "edge"))],
        &[(Rule::SameBody, &["make_rect", "make_rect"])],
    );

    let rust_short = |field: &str, rect: &str, pad: &str| {
        format!(
            "fn measure({rect}: Rect, {pad}: u32) -> u32 {{\n    let Rect {{ {field} }} = {rect};\n    let total = {field}.saturating_add({pad}) * 2;\n    if total > 10 {{ total }} else {{ {field} }}\n}}\n"
        )
    };
    assert_none(&[("a/src/a.rs", &rust_short("width", "r", "pad")), ("b/src/b.rs", &rust_short("height", "r", "pad"))]);
    assert_groups(
        &[("a/src/a.rs", &rust_short("width", "r", "pad")), ("b/src/b.rs", &rust_short("width", "rect", "margin"))],
        &[(Rule::SameBody, &["measure", "measure"])],
    );
    // A plain block `{ ident }` (not a struct literal/pattern) still alpha-renames.
    let rust_block_a = "fn pick(flag: bool, width: u32, extra: u32) -> u32 {\n    let doubled = width.saturating_add(extra) * 2 + extra + width * 3 + 1;\n    if flag { width } else { doubled }\n}\n";
    let rust_block_b = "fn choose(cond: bool, height: u32, pad: u32) -> u32 {\n    let twice = height.saturating_add(pad) * 2 + pad + height * 3 + 1;\n    if cond { height } else { twice }\n}\n";
    assert_groups(&[("a/src/a.rs", rust_block_a), ("b/src/b.rs", rust_block_b)], &[(Rule::SameBody, &["pick", "choose"])]);

    // JS/TS object literal and destructuring shorthand.
    let ts_short = |prop: &str, src: &str, extra: &str| {
        format!(
            "function readBox({src}: Box, {extra}: number): number {{\n  const {{ {prop} }} = {src};\n  const out = {{ {prop}, value: {extra} * 2 }};\n  return out.{prop} + out.value + {extra};\n}}\n"
        )
    };
    assert_none(&[("a/a.ts", &ts_short("width", "box", "pad")), ("b/b.ts", &ts_short("height", "box", "pad"))]);
    assert_groups(
        &[("a/a.ts", &ts_short("width", "box", "pad")), ("b/b.ts", &ts_short("width", "rect", "margin"))],
        &[(Rule::SameBody, &["readBox", "readBox"])],
    );

    // Objective-C selector colliding with parameter name (`[self.label title:title]` vs `[self.label name:name]`).
    let objc = |sel: &str, param: &str| {
        format!(
            "@implementation NvLabel\n- (void)apply:(NSString *){param} animated:(BOOL)flag {{\n  [self.label {sel}:{param}];\n  [self.label setNeedsDisplay];\n  if (flag) {{ [self.layer removeAllAnimations]; }}\n  [self.delegate viewDidChange:self];\n}}\n@end\n"
        )
    };
    assert_none(&[("a/A.mm", &objc("title", "title")), ("b/B.mm", &objc("name", "name"))]);
    assert_groups(
        &[("a/A.mm", &objc("title", "title")), ("b/B.mm", &objc("title", "text"))],
        &[(Rule::SameBody, &["NvLabel::apply:animated:", "NvLabel::apply:animated:"])],
    );

    // Rust macro invocation colliding with local variable name (`let vec = ...; vec![1]`).
    let rust_macro = |name: &str, mac: &str| {
        format!(
            "fn build({name}: usize, limit: usize) -> Vec<usize> {{\n    let {name} = {name}.min(limit);\n    let mut out = {mac}![1, 2, 3, {name}];\n    out.push(limit);\n    out\n}}\n"
        )
    };
    assert_none(&[("a/src/a.rs", &rust_macro("vec", "vec")), ("b/src/b.rs", &rust_macro("list", "list"))]);
    assert_groups(
        &[("a/src/a.rs", &rust_macro("vec", "vec")), ("b/src/b.rs", &rust_macro("items", "vec"))],
        &[(Rule::SameBody, &["build", "build"])],
    );
}

#[test]
fn semicolon_free_kotlin_data_class_and_objc_interface_do_not_leak_scope() {
    let kotlin = "data class Point(val x: Int, val y: Int)\ninterface Source {\n    fun close() { println(\"closed\") }\n}\nclass Impl {\n    fun run() { println(\"run\") }\n}\nenum class Kind {\n    A;\n    fun label(): String { return \"a\" }\n}\n";
    assert_eq!(
        defs("a/Point.kt", kotlin),
        [
            ("Source::close".to_string(), false),
            ("Impl::run".to_string(), false),
            ("Kind::label".to_string(), false),
        ]
    );

    let objc = "@interface NvCameraDeviceInfo : NSObject\n@end\nnamespace {\nstatic int helper(int x) { return x + 1; }\n}\n";
    assert_eq!(defs("a/Cam.mm", objc), [("helper".to_string(), true)]);
}

#[test]
fn script_default_values_and_kotlin_generic_destructuring_do_not_leak_bindings() {
    // `DEFAULT_A` / `DEFAULT_B` in destructuring defaults are values, not declared locals.
    let ts = |default_const: &str, obj: &str, extra: &str| {
        format!(
            "function parseConfig({obj}: any, {extra}: number): number {{\n  const {{ a = {default_const} }} = {obj};\n  const v = a + {default_const} + {extra} * 2;\n  return v > 0 ? v : {default_const};\n}}\n"
        )
    };
    assert_none(&[("a/a.ts", &ts("DEFAULT_A", "obj", "extra")), ("b/b.ts", &ts("DEFAULT_B", "obj", "extra"))]);
    assert_groups(
        &[("a/a.ts", &ts("DEFAULT_A", "obj", "extra")), ("b/b.ts", &ts("DEFAULT_A", "cfg", "pad"))],
        &[(Rule::SameBody, &["parseConfig", "parseConfig"])],
    );

    // `String` / `Long` inside `val (a: Map<String, Int>, b: Int)` are type arguments, not locals.
    let kotlin = |ty: &str, a: &str, b: &str| {
        format!(
            "fun inspect(pair: Pair<Map<{ty}, Int>, Int>, fallback: Int): Int {{\n  val ({a}: Map<{ty}, Int>, {b}: Int) = pair\n  val tag = {ty}::class.java.simpleName.length\n  return {a}.size + {b} + tag + fallback\n}}\n"
        )
    };
    assert_none(&[("a/A.kt", &kotlin("String", "a", "b")), ("b/B.kt", &kotlin("Long", "a", "b"))]);
    assert_groups(
        &[("a/A.kt", &kotlin("String", "a", "b")), ("b/B.kt", &kotlin("String", "map", "count"))],
        &[(Rule::SameBody, &["inspect", "inspect"])],
    );
}

#[test]
fn near_duplicate_detector_catches_type3_clones_and_rejects_dissimilar_or_exact() {
    let base = r#"
fn compute_layout_metrics(items: &[f32], scale: f32, pad: f32) -> (f32, f32, f32) {
    let mut sum = 0.0_f32;
    let mut sq_sum = 0.0_f32;
    let mut min_val = f32::MAX;
    let mut max_val = f32::MIN;
    let mut finite_count = 0usize;
    for &raw in items {
        if !raw.is_finite() {
            continue;
        }
        let adjusted = (raw * scale) + pad;
        sum += adjusted;
        sq_sum += adjusted * adjusted;
        finite_count += 1;
        if adjusted < min_val {
            min_val = adjusted;
        }
        if adjusted > max_val {
            max_val = adjusted;
        }
    }
    let count = finite_count.max(1) as f32;
    let mean = sum / count;
    let spread = (sq_sum / count) - (mean * mean);
    (min_val, mean + spread * 0.0, max_val)
}
"#;
    // Type-3 clone: renamed variables + tiny 1-token difference (`max(1)` -> `max(2)`) -> Jaccard >= 0.80, size ratio >= 0.70, >= 60 tokens.
    let near = r#"
fn measure_track_bounds(values: &[f32], factor: f32, margin: f32) -> (f32, f32, f32) {
    let mut total = 0.0_f32;
    let mut sq_total = 0.0_f32;
    let mut lo = f32::MAX;
    let mut hi = f32::MIN;
    let mut valid = 0usize;
    for &v in values {
        if !v.is_finite() {
            continue;
        }
        let scaled = (v * factor) + margin;
        total += scaled;
        sq_total += scaled * scaled;
        valid += 1;
        if scaled < lo {
            lo = scaled;
        }
        if scaled > hi {
            hi = scaled;
        }
    }
    let denom = valid.max(2) as f32;
    let avg = total / denom;
    let variance = (sq_total / denom) - (avg * avg);
    (lo, avg + variance * 0.0, hi)
}
"#;
    // Partial clone below 0.80 Jaccard threshold (must NOT be flagged).
    let partial = r#"
fn compute_clamped_metrics(items: &[f32], scale: f32, pad: f32) -> (f32, f32, f32) {
    let mut sum = 1.0_f32;
    let mut min_val = 0.0_f32;
    let mut max_val = 100.0_f32;
    for &raw in items {
        let adjusted = ((raw * scale) + pad).clamp(min_val, max_val);
        sum += adjusted * 2.0;
        if adjusted < min_val {
            min_val = adjusted + 1.0;
        }
        if adjusted > max_val {
            max_val = adjusted - 1.0;
        }
    }
    let count = items.len().max(1) as f32;
    (min_val, sum / count, max_val)
}
"#;
    // Different logic of similar length (must NOT be flagged).
    let different = r#"
fn parse_header_tokens(input: &str, limit: usize) -> Vec<String> {
    let mut out = Vec::new();
    for line in input.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            out.push(format!("{}={}", k.trim(), v.trim()));
            if out.len() >= limit {
                break;
            }
        }
    }
    out
}
"#;

    let pairs = find_near_duplicates(&[
        ("a/src/metrics.rs", base),
        ("b/src/tracks.rs", near),
        ("c/src/partial.rs", partial),
        ("d/src/headers.rs", different),
    ]);
    assert_eq!(pairs.len(), 1, "expected exactly 1 Type-3 near-duplicate pair: {pairs:#?}");
    assert_eq!(pairs[0].a.name, "compute_layout_metrics");
    assert_eq!(pairs[0].b.name, "measure_track_bounds");
    assert!(pairs[0].jaccard_bp >= 8_000, "Jaccard should be >= 80%: {}", pairs[0].jaccard_bp);

    // Exact Type-2 duplicate is skipped (already handled by `check_duplicate_functions`).
    let exact_pairs = find_near_duplicates(&[("a/src/a.rs", base), ("b/src/b.rs", base)]);
    assert!(exact_pairs.is_empty(), "exact Type-2 duplicates must be skipped: {exact_pairs:#?}");

    // Short functions (< 60 tokens) are out of scope.
    let short_a = "fn s1(x: i32) -> i32 { let a = x + 1; let b = a * 2; b + 3 }\n";
    let short_b = "fn s2(y: i32) -> i32 { let a = y + 1; let b = a * 2; b + 4 }\n";
    assert!(find_near_duplicates(&[("a/a.rs", short_a), ("b/b.rs", short_b)]).is_empty());

    // Evaluation enforces allowlist + stale removal.
    let key = pairs[0].allowlist_key();
    let allow = [(key.0.as_str(), key.1.as_str())];
    assert!(evaluate_near_duplicates(3, pairs.clone(), &allow).violations.is_empty());
    let unlisted = evaluate_near_duplicates(3, pairs, &[]);
    assert_eq!(unlisted.violations.len(), 1);
    let stale = evaluate_near_duplicates(3, Vec::new(), &allow);
    assert_eq!(stale.len_violations(), 1);
}

trait ReportExt {
    fn len_violations(&self) -> usize;
}
impl ReportExt for nativeview_arch_invariants::dup_functions::NearDuplicateReport {
    fn len_violations(&self) -> usize {
        self.violations.len()
    }
}
