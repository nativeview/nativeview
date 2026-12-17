//! Rendering a statement, an expression or a whole program to text, in either style.

use super::*;

/// Renders a list of top level statements as a JavaScript program in the requested [`Style`].
///
/// Function declarations are spaced out from their neighbours, and a comment that introduces one
/// travels with it: the blank line goes *before* the comment, never between the comment and the
/// declaration it describes. Anything else would read as a comment about the code above it.
pub fn program_to_string_styled(items: &[Stmt], style: Style) -> String {
    let mut printer = Printer::new(style);
    print_program(&mut printer, items);
    printer.out
}

/// Renders a program and its source map entries in the requested [`Style`].
///
/// `names` maps an emitted JavaScript name to the Rust name it stands for; an entry is what turns
/// a declaration's mapping into a `Gen_Ori_Name` one, which is how a debugger shows `acc` where the
/// output says `acc$1`. `at` is the location in effect before the first [`Stmt::Loc`] marker — the
/// item's own span, so that its header line maps somewhere useful.
///
/// The generated positions come out resolved: the printer records byte offsets as it goes and this
/// converts them to line and UTF-16 column in one pass at the end, which is what keeps the sixty
/// odd `push_str` sites in the printer from having to count anything.
///
/// A [`Style::Compact`] program still tracks positions, so the pair of options is *representable*;
/// `opts.rs` refuses it anyway, because the names in the map would be the ones `minify/` has
/// already renamed away.
pub fn program_to_string_mapped_styled(
    items: &[Stmt],
    names: BTreeMap<String, String>,
    at: Option<Loc>,
    style: Style,
) -> (String, Vec<Mapping>) {
    let mut printer = Printer::new(style);
    printer.maps = Some(MapState { names, pending: at, current: None, named: false, raw: Vec::new() });
    print_program(&mut printer, items);
    let state = printer.maps.take().expect("just installed");
    let mappings = resolve_offsets(&printer.out, state.raw);
    (printer.out, mappings)
}

pub(super) fn print_program(printer: &mut Printer, items: &[Stmt]) {
    for (i, item) in items.iter().enumerate() {
        // Compact output has no blank lines to give, but it does keep one newline per top level
        // declaration. Not for looks: an object file's `//# rcgjs:` footer has to start a line, and
        // a finished program is a concatenation of item texts that must not fuse at the seams.
        if printer.compact() {
            printer.stmt(item);
            if !printer.out.is_empty() && !printer.out.ends_with('\n') {
                printer.out.push('\n');
            }
            continue;
        }
        let starts_group = is_decl(item) || introduces_decl(items, i);
        let ends_group = i > 0 && is_decl(&items[i - 1]);
        // ... and never inside one: a comment and the declaration it introduces are one unit.
        let inside_group = i > 0 && introduces_decl(items, i - 1);
        if i > 0 && (starts_group || ends_group) && !inside_group {
            printer.out.push('\n');
        }
        printer.stmt(item);
    }
}

/// Whether item `i` is a comment (or a run of them) introducing a declaration.
pub(super) fn introduces_decl(items: &[Stmt], i: usize) -> bool {
    if !matches!(items[i], Stmt::Comment(_)) {
        return false;
    }
    items[i + 1..]
        .iter()
        .find(|item| !matches!(item, Stmt::Comment(_)))
        .is_some_and(is_decl)
}

/// Renders a single statement, including its trailing newline.
pub fn stmt_to_string(stmt: &Stmt) -> String {
    stmt_to_string_styled(stmt, Style::Readable)
}

/// Renders a single statement in the requested [`Style`].
pub fn stmt_to_string_styled(stmt: &Stmt, style: Style) -> String {
    let mut printer = Printer::new(style);
    printer.stmt(stmt);
    printer.out
}

/// Renders a single expression.
pub fn expr_to_string(expr: &Expr) -> String {
    expr_to_string_styled(expr, Style::Readable)
}

/// Renders a single expression in the requested [`Style`].
pub fn expr_to_string_styled(expr: &Expr, style: Style) -> String {
    let mut printer = Printer::new(style);
    printer.expr(expr, 0);
    printer.out
}

/// Whether a statement is a top level declaration, which [`print_program`] spaces out.
pub(super) fn is_decl(stmt: &Stmt) -> bool {
    matches!(stmt, Stmt::FunctionDecl { .. } | Stmt::Import { .. })
}
