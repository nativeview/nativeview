//! `#[origins(..)]`: lets a function know where it was called.
//!
//! Works on `proc_macro` tokens directly, because the span of every token must survive.

use proc_macro::{Delimiter, Group, Ident, Punct, Spacing, Span, TokenStream, TokenTree};

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    /// Every function passes its caller on.
    Callers,
    /// Builders `fn(mut self, ..) -> Self` also record what they set.
    Writes,
}

pub(crate) fn expand(attr: TokenStream, item: TokenStream) -> Result<TokenStream, String> {
    let mode = match attr.to_string().as_str() {
        "callers" => Mode::Callers,
        "writes" => Mode::Writes,
        other => return Err(format!("expected `callers` or `writes`, found `{other}`")),
    };
    let mut tokens: Vec<TokenTree> = item.into_iter().collect();
    if fn_at(&tokens).is_some() {
        return Ok(function(tokens, mode)?.into_iter().collect());
    }
    let Some(TokenTree::Group(body)) = tokens.pop() else {
        return Err("expected a function or an `impl` block".into());
    };
    let mut out = Vec::new();
    for item in split_items(body.stream()) {
        out.extend(if fn_at(&item).is_some() { function(item, mode)? } else { item });
    }
    tokens.push(group_like(&body, out));
    Ok(tokens.into_iter().collect())
}

fn ident_at(tokens: &[TokenTree], i: usize, name: &str) -> bool {
    matches!(tokens.get(i), Some(TokenTree::Ident(id)) if id.to_string() == name)
}

fn punct_at(tokens: &[TokenTree], i: usize, c: char) -> bool {
    matches!(tokens.get(i), Some(TokenTree::Punct(p)) if p.as_char() == c)
}

/// `::` at `i`.
fn path_sep_at(tokens: &[TokenTree], i: usize) -> bool {
    punct_at(tokens, i, ':') && punct_at(tokens, i + 1, ':')
}

fn group_like(of: &Group, tokens: impl IntoIterator<Item = TokenTree>) -> TokenTree {
    let mut group = Group::new(of.delimiter(), tokens.into_iter().collect());
    group.set_span(of.span());
    TokenTree::Group(group)
}

fn parse(code: &str) -> Result<Vec<TokenTree>, String> {
    let tokens: TokenStream = code.parse().map_err(|e| format!("{e}"))?;
    Ok(tokens.into_iter().collect())
}

/// Counts the angle brackets that are open after each token. `->` closes none.
#[derive(Default)]
struct Angles {
    depth: usize,
    dash: bool,
}

impl Angles {
    fn step(&mut self, token: &TokenTree) -> usize {
        let c = match token {
            TokenTree::Punct(p) => p.as_char(),
            _ => ' ',
        };
        match c {
            '<' => self.depth += 1,
            '>' if !self.dash => self.depth = self.depth.saturating_sub(1),
            _ => {}
        }
        self.dash = c == '-';
        self.depth
    }
}

/// Splits `tokens` at every `separator` outside of angle brackets.
fn split_at(tokens: &[TokenTree], separator: char) -> Vec<&[TokenTree]> {
    let (mut out, mut start, mut angles) = (Vec::new(), 0, Angles::default());
    for (i, tt) in tokens.iter().enumerate() {
        if angles.step(tt) == 0 && punct_at(tokens, i, separator) {
            out.push(&tokens[start..i]);
            start = i + 1;
        }
    }
    out.push(&tokens[start..]);
    out.retain(|part| !part.is_empty());
    out
}

/// The items of an `impl` block. An item ends at `;` or at its body, which is not a `{ N }` among
/// the generic arguments of its signature.
fn split_items(body: TokenStream) -> Vec<Vec<TokenTree>> {
    let (mut items, mut item, mut angles) = (Vec::new(), Vec::new(), Angles::default());
    for tt in body {
        let depth = angles.step(&tt);
        let ends = match &tt {
            TokenTree::Group(g) => g.delimiter() == Delimiter::Brace && depth == 0,
            TokenTree::Punct(p) => p.as_char() == ';',
            _ => false,
        };
        item.push(tt);
        if ends {
            items.push(std::mem::take(&mut item));
            angles = Angles::default();
        }
    }
    items.push(item);
    items
}

/// First token behind the attributes at the start of `tokens`.
fn after_attrs(tokens: &[TokenTree]) -> usize {
    let mut i = 0;
    while punct_at(tokens, i, '#') {
        i += 2;
    }
    i
}

/// Where `fn` stands, when `tokens` is a function: behind attributes, visibility and qualifiers.
/// `type F = fn();` and `const F: fn() = ..;` are none.
fn fn_at(tokens: &[TokenTree]) -> Option<usize> {
    let mut i = after_attrs(tokens);
    let group_at = |i: usize, delimiter| matches!(tokens.get(i), Some(TokenTree::Group(g)) if g.delimiter() == delimiter);
    if ident_at(tokens, i, "pub") {
        i += 1;
        if group_at(i, Delimiter::Parenthesis) {
            i += 1;
        }
    } else if group_at(i, Delimiter::None) {
        // `$vis` of a `macro_rules!`.
        i += 1;
    }
    while ["default", "const", "async", "unsafe", "extern"].iter().any(|q| ident_at(tokens, i, q))
        || matches!(tokens.get(i), Some(TokenTree::Literal(_)))
    {
        i += 1;
    }
    ident_at(tokens, i, "fn").then_some(i)
}

fn function(mut tokens: Vec<TokenTree>, mode: Mode) -> Result<Vec<TokenTree>, String> {
    let at = fn_at(&tokens).ok_or("expected a function")?;
    let qualified = |name: &str| (0..at).any(|i| ident_at(&tokens, i, name));
    let (is_const, is_extern) = (qualified("const"), qualified("extern"));
    let tracked = (0..at).any(|i| {
        matches!(&tokens[i], TokenTree::Group(g) if ident_at(&g.stream().into_iter().collect::<Vec<_>>(), 0, "track_caller"))
    });
    // `fn name<F: Fn(u8)>(..)`: the parameters stand behind the generics.
    let mut angles = Angles::default();
    let params_at = (at + 2..tokens.len())
        .find(|&i| angles.step(&tokens[i]) == 0 && matches!(tokens[i], TokenTree::Group(_)))
        .ok_or("expected the parameters of a function")?;
    let TokenTree::Group(params) = &tokens[params_at] else {
        return Err("expected the parameters of a function".into());
    };
    let params: Vec<TokenTree> = params.stream().into_iter().collect();
    let returns_self = punct_at(&tokens, params_at + 1, '-') && ident_at(&tokens, params_at + 3, "Self");
    let takes_self = |at: usize| ident_at(&params, at, "self") && !punct_at(&params, at + 1, ':');
    let sets = ident_at(&params, 0, "mut") && takes_self(1);
    // A builder made of others is one call in the source, so it is one write. One that takes a
    // closure or a reference cannot run again: it passes its caller on to the builder that it calls.
    let calls_others = takes_self(0) && !is_const && params_at == at + 2 && can_be_kept(&params[1..]);

    if mode == Mode::Writes && returns_self && (sets || calls_others) {
        if is_const {
            return Err("a `const fn` cannot record what it sets".into());
        }
        record(&mut tokens, params_at, &params[usize::from(sets)..])?;
    }
    let passes_caller_on = mode == Mode::Callers || (returns_self && (sets || takes_self(0)));
    // A function with another ABI has no caller to pass on.
    if passes_caller_on && !tracked && !is_extern {
        // A converted argument is converted again by the body.
        let mut out = parse("#[track_caller] #[allow(clippy::useless_conversion)]")?;
        out.append(&mut tokens);
        return Ok(out);
    }
    Ok(tokens)
}

/// Whether the arguments can be kept for the next run: what [`record`] converts, and no other
/// `impl Trait` and no reference.
fn can_be_kept(params: &[TokenTree]) -> bool {
    split_at(params, ',').into_iter().all(|param| {
        let ty = (0..param.len()).find(|&i| punct_at(param, i, ':')).map_or(&[][..], |colon| &param[colon + 1..]);
        let is_converted = converted(ty, "Into").or_else(|| converted(ty, "IntoIterator")).is_some();
        let has = |found: &dyn Fn(usize) -> bool| (0..ty.len()).any(found);
        is_converted || !(has(&|i| punct_at(ty, i, '&')) || has(&|i| ident_at(ty, i, "impl") || ident_at(ty, i, "dyn")))
    })
}

/// Turns `fn gap(mut self, px: f32) -> Self { body }` into a call of `record_write` with the body
/// as a closure over the style and the arguments. The closure runs on the style as it is, and once
/// more on an empty one, which shows what the call sets. `params` starts with `self`.
fn record(tokens: &mut [TokenTree], params_at: usize, params: &[TokenTree]) -> Result<(), String> {
    let mut signature = vec![TokenTree::Ident(Ident::new("self", params[0].span()))];
    let (mut convert, mut names, mut patterns) = (Vec::new(), String::new(), Vec::new());
    // Lints that a parameter allows also count for the variable in the closure.
    let mut allowed = Vec::new();
    let comma = || TokenTree::Punct(Punct::new(',', Spacing::Alone));
    for (n, param) in split_at(&params[1..], ',').into_iter().enumerate() {
        let (attrs, param) = param.split_at(after_attrs(param));
        let colon = (0..param.len())
            .find(|&i| punct_at(param, i, ':') && !path_sep_at(param, i) && (i == 0 || !path_sep_at(param, i - 1)))
            .ok_or("a parameter has a type")?;
        let (pattern, ty) = (&param[..colon], &param[colon + 1..]);
        // `name` and `mut name` keep their name; any other pattern is taken apart in the closure.
        let name = match pattern {
            [TokenTree::Ident(name)] if name.to_string() != "_" => name.clone(),
            [mutable, TokenTree::Ident(name)] if mutable.to_string() == "mut" => name.clone(),
            _ => Ident::new(&format!("__nv_arg{n}"), Span::call_site()),
        };
        // `impl Trait` arguments cannot be cloned; what they turn into can.
        if let Some(into) = converted(ty, "Into") {
            convert.extend(parse(&format!("let {name}: {into} = ::core::convert::Into::into({name});"))?);
        } else if let Some(item) = converted(ty, "IntoIterator") {
            let item = item.split_once('=').map_or(item.as_str(), |(_, item)| item);
            convert.extend(parse(&format!("let {name}: ::std::vec::Vec<{item}> = ::core::iter::Iterator::collect(::core::iter::IntoIterator::into_iter({name}));"))?);
        }
        names.push_str(&format!("{name},"));
        match pattern {
            [TokenTree::Ident(id)] if id.to_string() != "_" => {
                patterns.push(TokenTree::Ident(Ident::new("mut", Span::call_site())));
                patterns.extend_from_slice(pattern);
            }
            _ => patterns.extend_from_slice(pattern),
        }
        patterns.push(comma());
        signature.push(comma());
        signature.extend_from_slice(attrs);
        allowed.extend_from_slice(attrs);
        signature.push(TokenTree::Ident(name));
        signature.extend_from_slice(&param[colon..]);
    }
    let TokenTree::Group(of) = &tokens[params_at] else {
        return Err("expected the parameters of a function".into());
    };
    tokens[params_at] = group_like(of, signature);

    let last = tokens.len() - 1;
    let TokenTree::Group(body) = &tokens[last] else {
        return Err("a recorded builder has a body".into());
    };
    let mut closure = parse("#[allow(unused_mut)] let mut __nv_self = __nv_self;")?;
    closure.extend(allowed);
    closure.extend(parse("#[allow(unused_mut, unused_parens)] let")?);
    closure.push(TokenTree::Group(Group::new(Delimiter::Parenthesis, patterns.into_iter().collect())));
    closure.extend(parse("= __nv_args;")?);
    closure.extend(rename_self(body.stream()));
    let mut args = parse(&format!("({names}), |__nv_self, __nv_args|"))?;
    args.push(TokenTree::Group(Group::new(Delimiter::Brace, closure.into_iter().collect())));
    let mut call = convert;
    call.extend(parse("self.record_write")?);
    call.push(TokenTree::Group(Group::new(Delimiter::Parenthesis, args.into_iter().collect())));
    tokens[last] = group_like(body, call);
    Ok(())
}

/// `T` of `impl Into<T>`, or `Item = T` of `impl IntoIterator<Item = T>`: the arguments of
/// `wanted` among the bounds of an `impl Trait` type.
fn converted(ty: &[TokenTree], wanted: &str) -> Option<String> {
    if !ident_at(ty, 0, "impl") {
        return None;
    }
    split_at(&ty[1..], '+').into_iter().find_map(|bound| {
        let open = bound.iter().position(|tt| matches!(tt, TokenTree::Punct(p) if p.as_char() == '<'))?;
        let named = open > 0 && ident_at(bound, open - 1, wanted) && punct_at(bound, bound.len() - 1, '>');
        let arguments = || bound[open + 1..bound.len() - 1].iter().cloned().collect::<TokenStream>();
        named.then(|| arguments().to_string())
    })
}

/// The body with `self` as the argument of the closure. `self::path` and the methods of items
/// inside the body have a `self` of their own.
fn rename_self(body: TokenStream) -> TokenStream {
    let tokens: Vec<TokenTree> = body.into_iter().collect();
    let mut item = false;
    let renamed = tokens.iter().enumerate().map(|(i, tt)| match tt {
        TokenTree::Ident(id) => {
            let name = id.to_string();
            let is_fn = name == "fn" && matches!(tokens.get(i + 1), Some(TokenTree::Ident(_)));
            item |= is_fn || matches!(name.as_str(), "impl" | "trait" | "mod");
            if name == "self" && !item && !path_sep_at(&tokens, i + 1) {
                TokenTree::Ident(Ident::new("__nv_self", Span::call_site().located_at(id.span())))
            } else {
                tt.clone()
            }
        }
        TokenTree::Group(g) if item => {
            item = g.delimiter() != Delimiter::Brace;
            tt.clone()
        }
        TokenTree::Group(g) => group_like(g, rename_self(g.stream())),
        TokenTree::Punct(p) => {
            item &= p.as_char() != ';';
            tt.clone()
        }
        TokenTree::Literal(_) => tt.clone(),
    });
    renamed.collect()
}
