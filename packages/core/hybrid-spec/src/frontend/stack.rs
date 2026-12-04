//! Runs a spec's `syn` parse on a worker thread whose fixed stack provably covers `syn`'s
//! recursion for every input the *path bound* accepts, so no input (valid or adversarial) can
//! overflow a stack.
//!
//! `syn` parses, spans, and drops its AST recursively, and each recursive cycle consumes at least
//! one token (otherwise it would never terminate). At any token, the active recursion can only
//! hold tokens consumed earlier in the current bracket group, plus each enclosing group's tokens up
//! to that group. Their sum, maximized over every token, bounds the recursion depth. A count may
//! restart at a token after which `syn` provably holds no earlier token of the group on its stack:
//!
//! - `;` in any group: it ends a statement, an item, or an array type / repeat's element, all
//!   parsed in loops.
//! - `,` in a group with no open generic `<` (`->` / `=>` do not close one) and no `|` since the
//!   last restart (closure parameter lists also contain commas): list elements are parsed in loops.
//! - At file level or inside an inline `mod <ident> { ... }` item list, after an item's `{...}`
//!   body or an attribute `#[...]`, when the item has no `=`, `|`, or open `<` so far. Without `=`
//!   there is no expression at item level, so nothing recursive spans that group (`syn` parses
//!   both `syn::File::items` and `syn::ItemMod::content` in flat loops).
//!
//! The thread's stack is [`STACK_PER_TOKEN`] bytes per token of [`MAX_PATH_TOKENS`]: twice the worst
//! cost measured over every recursive expression, type, pattern, statement, item, and attribute
//! form with an unoptimized `syn` (`&&...&u8` and `((u8))`: 32 KB per token), the largest any
//! build of a dependent crate can use. (This workspace builds dependencies at `opt-level = 2`:
//! 5.2 KB per token at worst, `{{...}}`.) Lexing, the bound, the parse, and the drop all run on that
//! thread, so the caller's `proc_macro2` span table is never touched.

use std::thread::Builder;

use proc_macro2::{Delimiter, Spacing, TokenStream, TokenTree};

use super::types::error_at;
use crate::error::SpecError;

/// Largest path bound accepted from a spec. A realistic spec stays far below it
/// (`tests/fixtures/realistic_hybrid.rs`: 21).
pub(super) const MAX_PATH_TOKENS: usize = 2 * 1024;

/// Parse-thread stack per bounded token (twice the measured worst case, see the module docs).
const STACK_PER_TOKEN: usize = 64 * 1024;

/// Stack for everything besides `syn`'s token-driven recursion: lexing, lowering, type conversion
/// (bounded by its own depth limit), validation, and error formatting.
const BASE_STACK: usize = 4 * 1024 * 1024;

/// The parse thread's stack: 132 MiB of address space, of which a realistic spec touches a few.
const PARSE_STACK: usize = BASE_STACK + MAX_PATH_TOKENS * STACK_PER_TOKEN;

/// `Send`-safe detached form of [`SpecError`] so worker-thread `proc_macro2::Span`s never cross
/// thread boundaries.
enum DetachedError {
    Parse {
        line: usize,
        col: usize,
        message: String,
    },
    Validation(String),
    Io {
        path: String,
        message: String,
    },
}

impl From<SpecError> for DetachedError {
    fn from(err: SpecError) -> Self {
        match err {
            SpecError::Parse {
                line, col, message, ..
            } => Self::Parse { line, col, message },
            SpecError::Validation { message, .. } => Self::Validation(message),
            SpecError::Io { path, message } => Self::Io { path, message },
        }
    }
}

impl From<DetachedError> for SpecError {
    fn from(err: DetachedError) -> Self {
        match err {
            DetachedError::Parse { line, col, message } => Self::parse(line, col, message),
            DetachedError::Validation(message) => Self::validation(message),
            DetachedError::Io { path, message } => Self::Io { path, message },
        }
    }
}

/// Lexes `body` on a parse thread, rejects it when its path bound exceeds [`MAX_PATH_TOKENS`],
/// and runs `parse` on the tokens there.
pub(super) fn parse_on_stack<T: Send>(
    body: &str,
    parse: impl FnOnce(TokenStream) -> Result<T, SpecError> + Send,
) -> Result<T, SpecError> {
    std::thread::scope(|scope| {
        let thread = Builder::new()
            .name("nativeview-hybrid-spec".into())
            .stack_size(PARSE_STACK)
            .spawn_scoped(scope, || -> Result<T, DetachedError> {
                let tokens = lex(body).map_err(DetachedError::from)?;
                path_bound(tokens.clone()).map_err(DetachedError::from)?;
                parse(tokens).map_err(DetachedError::from)
            })
            .map_err(|e| {
                SpecError::validation(format!(
                    "cannot start the spec parser thread with a {} MiB stack: {e}",
                    PARSE_STACK >> 20
                ))
            })?;
        // A panic in the parser is a bug: re-raise it on the caller's thread unchanged.
        thread
            .join()
            .unwrap_or_else(|payload| std::panic::resume_unwind(payload))
            .map_err(SpecError::from)
    })
}

fn lex(body: &str) -> Result<TokenStream, SpecError> {
    body.parse().map_err(|e: proc_macro2::LexError| {
        error_at(
            e.span(),
            format!("{e}: unbalanced delimiter or unterminated string / comment"),
        )
    })
}

/// Tracks `mod <ident>` in an item-list frame so the immediately following `{ ... }` is recognized
/// as an inline module body (parsed by `syn::ItemMod` in the same flat item loop as `syn::File`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum ModState {
    None,
    SawMod,
    SawModIdent,
}

/// Walk state of one bracket group.
struct Frame {
    tokens: proc_macro2::token_stream::IntoIter,
    /// Path count at the group's own token (what a restart returns to).
    base: usize,
    /// Path count at the latest token of this group.
    consumed: usize,
    /// File root or inline `mod <ident> { ... }` body (item boundaries restart the count).
    item_list: bool,
    /// Generic `<` not yet closed by a `>` since the last restart.
    angles: usize,
    /// A `|` or `=` since the last restart.
    pipe: bool,
    assign: bool,
    /// The previous token was a joint `-` / `=` (so a `>` is `->` / `=>`) or a `#` / `#!`.
    arrow_lead: bool,
    attribute_lead: bool,
    /// Whether the current item header has just matched `mod` or `mod <ident>`.
    mod_state: ModState,
    /// Restart the parent's count when this group ends (an item-list body or attribute).
    restarts_parent: bool,
}

impl Frame {
    fn new(tokens: TokenStream, base: usize, item_list: bool, restarts_parent: bool) -> Self {
        Self {
            tokens: tokens.into_iter(),
            base,
            consumed: base,
            item_list,
            angles: 0,
            pipe: false,
            assign: false,
            arrow_lead: false,
            attribute_lead: false,
            mod_state: ModState::None,
            restarts_parent,
        }
    }

    fn restart(&mut self) {
        self.consumed = self.base;
        self.angles = 0;
        self.pipe = false;
        self.assign = false;
        self.mod_state = ModState::None;
    }
}

/// The path bound of `tokens` (see the module docs), or a located error at the first token past
/// [`MAX_PATH_TOKENS`].
pub(super) fn path_bound(tokens: TokenStream) -> Result<usize, SpecError> {
    let mut stack = vec![Frame::new(tokens, 0, true, false)];
    let mut max = 0;
    while let Some(frame) = stack.last_mut() {
        let Some(tree) = frame.tokens.next() else {
            if let Some(done) = stack.pop()
                && done.restarts_parent
                && let Some(parent) = stack.last_mut()
            {
                parent.restart();
            }
            continue;
        };
        frame.consumed += 1;
        let path = frame.consumed;
        if path > MAX_PATH_TOKENS {
            return Err(error_at(
                tree.span(),
                format!(
                    "nesting too deep: the parser could recurse through more than {MAX_PATH_TOKENS} tokens here; split this item or expression"
                ),
            ));
        }
        max = max.max(path);
        let (arrow_lead, attribute_lead, mod_state) =
            (frame.arrow_lead, frame.attribute_lead, frame.mod_state);
        frame.arrow_lead = false;
        frame.attribute_lead = false;
        frame.mod_state = ModState::None;
        match tree {
            TokenTree::Group(g) => {
                let in_clean_item_header =
                    frame.item_list && frame.angles == 0 && !frame.pipe && !frame.assign;
                let item_boundary = in_clean_item_header
                    && match g.delimiter() {
                        Delimiter::Brace => true,
                        Delimiter::Bracket => attribute_lead,
                        Delimiter::Parenthesis | Delimiter::None => false,
                    };
                let child_item_list = in_clean_item_header
                    && matches!(g.delimiter(), Delimiter::Brace)
                    && mod_state == ModState::SawModIdent;
                // Release `g` before pushing so the outer `TokenTree` is not retained while
                // walking `inner`.
                let inner = g.stream();
                drop(g);
                stack.push(Frame::new(inner, path, child_item_list, item_boundary));
            }
            TokenTree::Punct(p) => match p.as_char() {
                ';' => frame.restart(),
                ',' if frame.angles == 0 && !frame.pipe => frame.consumed = frame.base,
                '<' => frame.angles += 1,
                '>' if !arrow_lead => frame.angles = frame.angles.saturating_sub(1),
                '|' => frame.pipe = true,
                '#' => frame.attribute_lead = true,
                '!' if attribute_lead => frame.attribute_lead = true,
                c => {
                    frame.assign |= c == '=' && frame.angles == 0;
                    frame.arrow_lead = p.spacing() == Spacing::Joint && matches!(c, '-' | '=');
                }
            },
            TokenTree::Ident(id) => {
                if frame.item_list && frame.angles == 0 && !frame.pipe && !frame.assign {
                    frame.mod_state = if id == "mod" {
                        ModState::SawMod
                    } else if mod_state == ModState::SawMod {
                        ModState::SawModIdent
                    } else {
                        ModState::None
                    };
                }
            }
            TokenTree::Literal(_) => {}
        }
    }
    Ok(max)
}

#[cfg(test)]
mod tests {
    use super::{MAX_PATH_TOKENS, path_bound};

    fn bound(s: &str) -> Result<usize, String> {
        let tokens = s
            .parse()
            .map_err(|e: proc_macro2::LexError| e.to_string())?;
        path_bound(tokens).map_err(|e| e.to_string())
    }

    #[test]
    fn the_path_bound_counts_tokens_along_the_deepest_group_path() -> Result<(), String> {
        assert_eq!(bound("")?, 0);
        assert_eq!(bound("a b c")?, 3);
        // `a (b c) d`: at `c`, `a` and the group were consumed outside, `b c` inside.
        assert_eq!(bound("a (b c) d")?, 4);
        assert_eq!(bound("((((x))))")?, 5);
        // The cap is exact: `MAX_PATH_TOKENS` tokens are accepted, one more is a located error.
        let at_cap = "x ".repeat(MAX_PATH_TOKENS);
        assert_eq!(bound(&at_cap)?, MAX_PATH_TOKENS);
        let message = bound(&format!("{at_cap}\ny")).err().unwrap_or_default();
        assert!(
            message.contains("at 2:1") && message.contains("nesting too deep"),
            "{message}"
        );
        Ok(())
    }

    #[test]
    fn a_realistic_spec_stays_far_below_the_cap() -> Result<(), String> {
        let fixture = include_str!("../../../codegen/tests/fixtures/realistic_hybrid.rs");
        let b = bound(fixture)?;
        eprintln!("realistic fixture path bound: {b}");
        assert!(b < MAX_PATH_TOKENS / 16, "{b}");
        Ok(())
    }

    #[test]
    fn counts_restart_only_where_syn_holds_no_earlier_token() -> Result<(), String> {
        // `;` everywhere; `,` outside generics and closures.
        assert_eq!(bound("a b; c")?, 3);
        assert_eq!(bound("(a b c, d)")?, 5);
        assert_eq!(bound("{ - - - x; y }")?, 6);
        assert_eq!(bound("[& & & u8; 4]")?, 6);
        // Inside `<...>` and after `|`, a comma is not a list boundary.
        assert_eq!(bound("(f::<a, b> = c)")?, 11);
        assert_eq!(bound("(|x, y| a, b)")?, 9);
        assert_eq!(bound("(Fn() -> a, b)")?, 7);
        // `->` does not close a generic `<`, so the comma after it is still inside it.
        assert_eq!(bound("(F<fn() -> u8, b>)")?, 11);
        // File-level items restart after their body / attributes, unless an expression is open.
        assert_eq!(bound("struct A { x: u8 } struct B { y: u8 }")?, 6);
        assert_eq!(bound("#[doc = \"a\"] #[doc = \"b\"] struct A;")?, 5);
        assert_eq!(bound("const X: u8 = A {} + A {} + A {};")?, 14);
        assert_eq!(bound("impl F<{ 1 }> for A {} x")?, 8);
        // `=` inside generic arguments (`T = u8`, `Item = u8`) is not an expression assignment:
        // item bodies still restart the file-level count.
        assert!(bound(&"struct S<T = u8> {} ".repeat(500))? < 16);
        assert!(bound(&"trait T where Self: Iterator<Item = u8> {} ".repeat(500))? < 24);
        // Inline `mod <ident> { ... }` bodies also restart per item, while expressions inside
        // them and deeply nested `mod` chains remain strictly bounded.
        let many_in_mod = format!(
            "#[nativeview_hybrid_spec] pub mod ffi {{ {} }}",
            "/// Doc.\n#[nv_hybrid_struct]\npub struct S { pub x: u32 }\n".repeat(400)
        );
        assert!(bound(&many_in_mod)? < 24);
        assert_eq!(bound("pub mod ffi { const X: u8 = A {} + A {} + A {}; }")?, 18);
        let deep_mods = format!(
            "{}{}",
            "mod a { ".repeat(MAX_PATH_TOKENS / 2),
            "}".repeat(MAX_PATH_TOKENS / 2)
        );
        assert!(bound(&deep_mods).is_err());
        Ok(())
    }
}
