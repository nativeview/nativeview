//! Token-level qualified path rewriting and identifier scanning helpers for `import_rewrite`.

use proc_macro2::{TokenStream, TokenTree};

use crate::add::rewrite::LineIndex;

pub(in super::super) fn token_ident_occurs(src: &str, ident: &str) -> bool {
    let Ok(stream) = src.parse::<TokenStream>() else {
        return false;
    };
    fn scan(stream: TokenStream, ident: &str) -> bool {
        for tt in stream {
            match tt {
                TokenTree::Ident(id) if id == ident => return true,
                TokenTree::Group(g) if scan(g.stream(), ident) => return true,
                _ => {}
            }
        }
        false
    }
    scan(stream, ident)
}

pub(in super::super) fn is_colons(trees: &[TokenTree], idx: usize) -> bool {
    matches!(
        (trees.get(idx), trees.get(idx + 1)),
        (Some(TokenTree::Punct(p1)), Some(TokenTree::Punct(p2)))
            if p1.as_char() == ':' && p2.as_char() == ':'
    )
}

fn push_qualified_edit(
    edits: &mut Vec<(usize, usize, String)>,
    excluded: &[(usize, usize)],
    local_mod_path: &str,
    s: usize,
    e: usize,
) {
    if !excluded.iter().any(|&(es, ee)| s >= es && e <= ee) {
        edits.push((s, e, local_mod_path.to_owned()));
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn collect_qualified_symbol_rewrites(
    slice: &str,
    base: usize,
    index: &LineIndex,
    stream: TokenStream,
    symbols: &[&str],
    aliases: &[String],
    displaced_root_alias: Option<&str>,
    local_mod_path: &str,
    excluded: &[(usize, usize)],
    edits: &mut Vec<(usize, usize, String)>,
) {
    let trees: Vec<TokenTree> = stream.into_iter().collect();
    let mut i = 0usize;
    while i < trees.len() {
        if let TokenTree::Group(g) = &trees[i] {
            collect_qualified_symbol_rewrites(
                slice,
                base,
                index,
                g.stream(),
                symbols,
                aliases,
                displaced_root_alias,
                local_mod_path,
                excluded,
                edits,
            );
            i += 1;
            continue;
        }
        if matches!(&trees[i], TokenTree::Ident(id) if id == "use") {
            while i < trees.len() && !matches!(&trees[i], TokenTree::Punct(p) if p.as_char() == ';')
            {
                i += 1;
            }
            i += 1;
            continue;
        }
        let preceded_by_sep = crate::add::rewrite::is_preceded_by_path_sep(&trees, i);
        if !preceded_by_sep
            && i + 3 < trees.len()
            && let TokenTree::Ident(id) = &trees[i]
            && (id == "nativeview_ui" || aliases.iter().any(|a| id == a))
            && is_colons(&trees, i + 1)
            && let TokenTree::Ident(sym) = &trees[i + 3]
            && symbols.iter().any(|s| sym == s)
        {
            let s = base + index.offset(slice, trees[i].span().start());
            let e = base + index.offset(slice, trees[i].span().end());
            push_qualified_edit(edits, excluded, local_mod_path, s, e);
            i += 4;
            continue;
        }
        if !preceded_by_sep
            && i + 6 < trees.len()
            && matches!(&trees[i], TokenTree::Ident(id) if id == "nativeview")
            && is_colons(&trees, i + 1)
            && matches!(&trees[i + 3], TokenTree::Ident(id) if id == "ui")
            && is_colons(&trees, i + 4)
            && let TokenTree::Ident(sym) = &trees[i + 6]
            && symbols.iter().any(|s| sym == s)
        {
            let s = base + index.offset(slice, trees[i].span().start());
            let e = base + index.offset(slice, trees[i + 3].span().end());
            push_qualified_edit(edits, excluded, local_mod_path, s, e);
            i += 7;
            continue;
        }
        if !preceded_by_sep
            && let Some(da) = displaced_root_alias
        {
            if i + 6 < trees.len()
                && matches!(&trees[i], TokenTree::Ident(id) if id == "crate")
                && is_colons(&trees, i + 1)
                && matches!(&trees[i + 3], TokenTree::Ident(id) if id == da)
                && is_colons(&trees, i + 4)
                && let TokenTree::Ident(sym) = &trees[i + 6]
                && symbols.iter().any(|s| sym == s)
            {
                let s = base + index.offset(slice, trees[i].span().start());
                let e = base + index.offset(slice, trees[i + 3].span().end());
                push_qualified_edit(edits, excluded, local_mod_path, s, e);
                i += 7;
                continue;
            }
            if matches!(&trees[i], TokenTree::Ident(id) if id == "super")
                && is_colons(&trees, i + 1)
            {
                let mut cur = i;
                while cur + 2 < trees.len()
                    && matches!(&trees[cur], TokenTree::Ident(id) if id == "super")
                    && is_colons(&trees, cur + 1)
                {
                    cur += 3;
                }
                if cur + 3 < trees.len()
                    && matches!(&trees[cur], TokenTree::Ident(id) if id == da)
                    && is_colons(&trees, cur + 1)
                    && let TokenTree::Ident(sym) = &trees[cur + 3]
                    && symbols.iter().any(|s| sym == s)
                {
                    let s = base + index.offset(slice, trees[i].span().start());
                    let e = base + index.offset(slice, trees[cur].span().end());
                    push_qualified_edit(edits, excluded, local_mod_path, s, e);
                    i = cur + 4;
                    continue;
                }
            }
        }
        i += 1;
    }
}
