//! Identifier, path, member-access, and pattern resolution for [`super::Resolver`].

use crate::api::code_refs::infer::{
    PASSTHROUGH_STD_METHODS, closure_param_types, field_type, returned_type,
};
use crate::api::code_refs::lex::Tok;
use crate::api::code_refs::std_urls::{STD_METHODS, rust_std_doc_url};
use crate::api::code_refs::{
    CodeRefTarget, DEFINITION_KEYWORDS, PendingLet, PendingMatch, Resolver, StagedCall, UseTree,
};
use crate::api::resolve::{IGNORED_IDENTIFIERS, Want};
use crate::api::{ApiItemKind, ApiMemberKind};

impl<'a, 's> Resolver<'a, 's> {
    /// `let [mut] name (= | : | ;)`, `if/while let Ok(name) = ...`, `let Some(name) = ...`.
    pub(super) fn let_statement(&mut self, i: usize) -> usize {
        let is_cond =
            i > 0 && self.is_ident(i - 1) && matches!(self.text(i - 1), "if" | "while");
        let mut j = i + 1;
        if self.is_ident(j) && self.text(j) == "mut" {
            j += 1;
        }
        if !self.is_ident(j) {
            return j;
        }
        // Wrapper pattern: `let Ok(photo) = ...` / `if let Some(dev) = ...`
        if matches!(self.text(j), "Ok" | "Some")
            && self.is_punct(j + 1, b'(')
            && let Some((name, after_paren)) = self.single_binding_in_parens(j + 2)
            && self.is_punct(after_paren, b'=')
            && !self.is_fat_arrow(after_paren)
        {
            self.lets.push(PendingLet {
                name,
                depth: self.depth,
                parens: self.parens,
                ty: None,
                annotated: false,
                is_cond,
                in_init: true,
            });
            return after_paren + 1;
        }
        let annotated = self.is_punct(j + 1, b':') && !self.is_path_sep(j + 1);
        if annotated || self.is_punct(j + 1, b'=') || self.is_punct(j + 1, b';') {
            let ty = if annotated {
                self.annotated_type(j + 2)
            } else {
                None
            };
            self.lets.push(PendingLet {
                name: self.text(j),
                depth: self.depth,
                parens: self.parens,
                ty,
                annotated,
                is_cond,
                in_init: false,
            });
            return j + 1;
        }
        j
    }

    /// `for [mut] name in expr {` loop binding.
    pub(super) fn for_statement(&mut self, i: usize) -> usize {
        let mut j = i + 1;
        if self.is_ident(j) && self.text(j) == "mut" {
            j += 1;
        }
        if self.is_ident(j) && self.is_ident(j + 1) && self.text(j + 1) == "in" {
            self.lets.push(PendingLet {
                name: self.text(j),
                depth: self.depth,
                parens: self.parens,
                ty: None,
                annotated: false,
                is_cond: true,
                in_init: true,
            });
            return j + 2;
        }
        i + 1
    }

    /// Extracts `[mut] ident )` starting right after `(`; returns `(ident, index_after_rparen)`.
    fn single_binding_in_parens(&self, mut j: usize) -> Option<(&'s str, usize)> {
        if self.is_ident(j) && self.text(j) == "mut" {
            j += 1;
        }
        if self.is_ident(j) && self.is_punct(j + 1, b')') {
            Some((self.text(j), j + 2))
        } else {
            None
        }
    }

    /// Handles `Ok(photo) =>` / `Some(dev) =>` on the pattern side of an active `match` block.
    fn try_match_arm_pattern(&mut self, i: usize) -> Option<usize> {
        /// Bounded lookahead for match guards (`Ok(p) if cond =>`) so malformed
        /// `match { Ok(a) Ok(a) ... }` remains strictly O(n).
        const MAX_MATCH_ARM_LOOKAHEAD: usize = 32;

        let scrutinee_ty = self
            .active_matches
            .last()
            .filter(|m| m.depth == self.depth && m.parens == self.parens && m.in_pattern)
            .and_then(|m| m.ty)?;
        if !matches!(self.text(i), "Ok" | "Some") || !self.is_punct(i + 1, b'(') {
            return None;
        }
        let (name, after) = self.single_binding_in_parens(i + 2)?;
        let limit = (after + MAX_MATCH_ARM_LOOKAHEAD).min(self.toks.len());
        let mut k = after;
        let mut local_parens = 0usize;
        let mut arrow = None;
        while k < limit {
            if local_parens == 0 && self.is_fat_arrow(k) {
                arrow = Some(k);
                break;
            }
            match self.toks[k].tok {
                Tok::Punct(b'(' | b'[') => local_parens += 1,
                Tok::Punct(b')' | b']') => local_parens = local_parens.saturating_sub(1),
                Tok::Punct(b',') if local_parens == 0 => break,
                Tok::Punct(b'{' | b'}' | b';') => break,
                _ => {}
            }
            k += 1;
        }
        let arrow_idx = arrow?;
        if self.is_punct(arrow_idx + 2, b'{') {
            self.bindings.bind_param(name, Some(scrutinee_ty));
        } else {
            self.bindings.open();
            self.bindings.bind(name, Some(scrutinee_ty));
            self.expr_scopes.push((self.depth, self.parens));
        }
        Some(after)
    }

    /// Handles the path starting at identifier token `i`; returns the next token index.
    pub(super) fn ident(&mut self, i: usize) -> usize {
        match self.text(i) {
            "use" => {
                self.use_tree = Some(UseTree::Start);
                return i + 1;
            }
            "let" => return self.let_statement(i),
            "for" => return self.for_statement(i),
            "match" => {
                self.pending_matches.push(PendingMatch {
                    depth: self.depth,
                    parens: self.parens,
                    ty: None,
                });
                return i + 1;
            }
            "else" => {
                if let Some(l) = self.lets.last_mut()
                    && !l.is_cond
                    && l.depth == self.depth
                    && l.parens == self.parens
                {
                    l.in_init = false;
                }
                return i + 1;
            }
            _ => {}
        }
        if let Some(next) = self.try_match_arm_pattern(i) {
            return next;
        }
        let prev_is_dot =
            i > 0 && self.is_punct(i - 1, b'.') && !(i > 1 && self.is_punct(i - 2, b'.'));
        if i > 0 && self.is_ident(i - 1) && DEFINITION_KEYWORDS.contains(&self.text(i - 1)) {
            return i + 1;
        }

        let mut segs = vec![i];
        let mut j = i + 1;
        while self.is_path_sep(j) && self.is_ident(j + 2) {
            segs.push(j + 2);
            j += 3;
        }
        let turbofish = self.is_path_sep(j) && self.is_punct(j + 2, b'<');
        let next_is = |c: u8| self.is_punct(j, c) && !self.is_path_sep(j);
        let is_call = next_is(b'(') || turbofish;
        let is_macro = next_is(b'!');
        let is_annotation = next_is(b':');

        if let Some(tree) = self.use_tree {
            self.use_path(&segs, tree);
            return j;
        }
        if prev_is_dot {
            self.member_access(i, is_call);
            return j;
        }
        if segs.len() == 1 {
            self.single(i, is_call, is_macro, is_annotation, j);
        } else {
            self.path(&segs, is_call, is_macro);
        }
        j
    }

    fn use_path(&mut self, segs: &[usize], tree: UseTree) {
        let (krate, rest) = match tree {
            UseTree::Foreign => return,
            UseTree::Crate(c) => (Some(c), segs),
            UseTree::Start => {
                let name = self.text(segs[0]);
                let krate = if let Some((cidx, c)) = self.index.crate_by_name(name) {
                    self.push(segs[0], CodeRefTarget::Crate(c));
                    Some(cidx)
                } else if matches!(name, "crate" | "self" | "super") {
                    self.preferred_crate()
                } else {
                    None
                };
                self.use_tree = Some(krate.map_or(UseTree::Foreign, UseTree::Crate));
                (krate, &segs[1..])
            }
        };
        let Some(cidx) = krate else {
            return;
        };
        for &seg in rest {
            let link = self
                .index
                .resolve_in_crate(cidx, self.text(seg), Want::Any, None);
            self.link(seg, link);
        }
    }

    fn receiver_type_before_dot(&self, ident_tok: usize) -> Option<usize> {
        if ident_tok < 2 {
            return None;
        }
        let mut prev = ident_tok - 2;
        while prev > 0 && self.is_punct(prev, b'?') {
            prev -= 1;
        }
        if let Some((end, ty)) = self.last_expr
            && end == prev
        {
            return ty;
        }
        self.is_ident(prev)
            .then(|| self.bindings.get(self.text(prev)))
            .flatten()
    }

    fn member_access(&mut self, i: usize, is_call: bool) {
        let name = self.text(i);
        let owner = self.receiver_type_before_dot(i);
        let link = match owner {
            Some(owner) => self.index.resolve_member(owner, name, Some(is_call)),
            None if is_call && !STD_METHODS.contains(&name) => {
                self.index.resolve_scoped_member(name, true, self.scope)
            }
            None => None,
        };
        if let Some(link) = link {
            let ty = if is_call {
                returned_type(self.index, self.scope, &link)
            } else {
                field_type(self.index, self.scope, &link)
            };
            let closures = if is_call {
                closure_param_types(self.index, self.scope, link.signature)
            } else {
                Vec::new()
            };
            self.push(i, CodeRefTarget::Api(link));
            if is_call {
                self.staged_call = Some(StagedCall {
                    ret_ty: ty,
                    closure_params: closures,
                });
            } else {
                self.set_expr_ty(i, ty);
            }
        } else if is_call {
            let passthrough = PASSTHROUGH_STD_METHODS
                .contains(&name)
                .then_some(owner)
                .flatten();
            self.staged_call = Some(StagedCall {
                ret_ty: passthrough,
                closure_params: Vec::new(),
            });
        } else {
            self.set_expr_ty(i, None);
        }
    }

    fn single(
        &mut self,
        i: usize,
        is_call: bool,
        is_macro: bool,
        is_annotation: bool,
        next: usize,
    ) {
        let name = self.text(i);
        if let Some(c) = self.closure.as_mut()
            && !c.in_type
            && c.angles == 0
            && !is_annotation
            && name != "mut"
            && name != "_"
            && !name.as_bytes()[0].is_ascii_uppercase()
        {
            let ty = c.param_types.get(c.param_idx).copied().flatten();
            if c.is_block {
                self.bindings.bind_param(name, ty);
            } else {
                self.bindings.bind(name, ty);
            }
            return;
        }
        let upper = name.as_bytes()[0].is_ascii_uppercase();
        // Typed struct-literal fields (named `width: 1920` or shorthand `id, name`) link against
        // the enclosing struct even when the field name is in `IGNORED_IDENTIFIERS`.
        if !upper
            && self.closure.is_none()
            && let Some(&(depth, parens, owner)) = self.struct_lits.last()
            && depth == self.depth
            && parens == self.parens
        {
            let is_shorthand = !is_call
                && !is_annotation
                && i > 0
                && (self.is_punct(i - 1, b'{') || self.is_punct(i - 1, b','))
                && (self.is_punct(next, b',') || self.is_punct(next, b'}'));
            if is_annotation || is_shorthand {
                let link = self.index.resolve_member(owner, name, Some(false));
                self.link(i, link);
                return;
            }
        }
        if IGNORED_IDENTIFIERS.contains(&name) && rust_std_doc_url(name).is_none() {
            if is_call && name == "Some" {
                self.staged_wrapper = true;
            }
            return;
        }
        if is_macro {
            let link = self
                .index
                .resolve_item(name, Want::Macro, self.scope, false);
            self.link(i, link);
            return;
        }
        if is_annotation && !upper {
            let ty = self.annotated_type(next + 1);
            if let Some(c) = self.closure.as_mut() {
                c.in_type = true;
                if c.is_block {
                    self.bindings.bind_param(name, ty);
                } else {
                    self.bindings.bind(name, ty);
                }
            } else if self.parens > 0 {
                self.bindings.bind_param(name, ty);
            } else {
                self.bindings.bind(name, ty);
            }
            return;
        }
        if is_call && !upper {
            if let Some(link) = self
                .index
                .resolve_item(name, Want::Function, self.scope, true)
            {
                let ty = returned_type(self.index, self.scope, &link);
                let closures = closure_param_types(self.index, self.scope, link.signature);
                self.push(i, CodeRefTarget::Api(link));
                self.staged_call = Some(StagedCall {
                    ret_ty: ty,
                    closure_params: closures,
                });
            } else {
                self.staged_call = Some(StagedCall {
                    ret_ty: None,
                    closure_params: Vec::new(),
                });
            }
            return;
        }
        if upper || rust_std_doc_url(name).is_some() {
            let item = self
                .index
                .resolve_type_reference(name, self.scope)
                .and_then(|link| self.link(i, Some(link)));
            match item {
                Some(idx) => self.after_type(idx, i, next),
                None => {
                    if let Some(url) = rust_std_doc_url(name) {
                        self.push(i, CodeRefTarget::Std(url));
                    }
                }
            }
            return;
        }
        if let Some(ty) = self.bindings.get(name) {
            self.set_expr_ty(i, Some(ty));
        }
    }

    /// A type was named by the path starting at token `start`: a following `{` opens a struct
    /// literal unless the type sits in a type position (`-> T {`, `impl T {`, `for T {`).
    fn after_type(&mut self, item_idx: usize, start: usize, next: usize) {
        let is_return_type = start >= 2 && self.is_thin_arrow(start - 2);
        let type_position = is_return_type
            || (start > 0
                && self.is_ident(start - 1)
                && matches!(self.text(start - 1), "impl" | "for" | "dyn" | "where"));
        if !type_position
            && self.is_punct(next, b'{')
            && self.index.items[item_idx].kind == ApiItemKind::Struct
        {
            self.struct_lits
                .push((self.depth + 1, self.parens, item_idx));
        }
    }

    fn path(&mut self, segs: &[usize], is_call: bool, is_macro: bool) {
        let first = self.text(segs[0]);
        let next = segs[segs.len() - 1] + 1;
        let is_closure_wrapper = is_call
            && segs.len() == 2
            && matches!(first, "Box" | "Arc" | "Rc")
            && self.text(segs[1]) == "new";
        let (crate_idx, rest) = if let Some((cidx, c)) = self.index.crate_by_name(first) {
            self.push(segs[0], CodeRefTarget::Crate(c));
            (Some(cidx), &segs[1..])
        } else if first == "crate" {
            (self.preferred_crate(), &segs[1..])
        } else if matches!(first, "std" | "core" | "alloc" | "self" | "super" | "Self") {
            if is_call {
                self.staged_call = Some(StagedCall {
                    ret_ty: None,
                    closure_params: Vec::new(),
                });
            }
            return;
        } else {
            (None, segs)
        };
        if rest.is_empty() {
            return;
        }
        let k = rest
            .iter()
            .position(|&s| self.text(s).as_bytes()[0].is_ascii_uppercase())
            .unwrap_or(rest.len() - 1);
        let (item_tok, members) = (rest[k], &rest[k + 1..]);
        let name = self.text(item_tok);
        let want = match (members.is_empty(), is_macro, is_call) {
            (false, _, _) => Want::Type,
            (true, true, _) => Want::Macro,
            (true, false, true) => Want::Function,
            (true, false, false) => Want::Any,
        };
        let link = if k > 0 {
            let module = rest[..k]
                .iter()
                .map(|&s| self.text(s))
                .collect::<Vec<_>>()
                .join("::");
            crate_idx.or_else(|| self.preferred_crate()).and_then(|c| {
                self.index
                    .resolve_in_crate(c, name, want, Some(&module))
                    .or_else(|| self.index.resolve_in_crate(c, name, want, None))
            })
        } else {
            match crate_idx {
                Some(c) => self.index.resolve_in_crate(c, name, want, None),
                None => self.index.resolve_item(name, want, self.scope, is_call),
            }
        };
        let Some(owner) = self.link(item_tok, link) else {
            if is_closure_wrapper {
                self.staged_wrapper = true;
            } else if is_call {
                self.staged_call = Some(StagedCall {
                    ret_ty: None,
                    closure_params: Vec::new(),
                });
            }
            return;
        };
        let Some(&member_tok) = members.first() else {
            if is_call {
                let l = self.index.build_link(owner, None);
                self.staged_call = Some(StagedCall {
                    ret_ty: returned_type(self.index, self.scope, &l),
                    closure_params: closure_param_types(self.index, self.scope, l.signature),
                });
            } else {
                self.after_type(owner, segs[0], next);
            }
            return;
        };
        let Some(link) =
            self.index
                .resolve_member(owner, self.text(member_tok), is_call.then_some(true))
        else {
            if is_call {
                self.staged_call = Some(StagedCall {
                    ret_ty: None,
                    closure_params: Vec::new(),
                });
            }
            return;
        };
        let ty = if is_call {
            returned_type(self.index, self.scope, &link)
        } else if link
            .member
            .is_some_and(|m| m.kind == ApiMemberKind::Variant)
        {
            Some(owner)
        } else {
            None
        };
        let closures = if is_call {
            closure_param_types(self.index, self.scope, link.signature)
        } else {
            Vec::new()
        };
        self.push(member_tok, CodeRefTarget::Api(link));
        if is_call {
            self.staged_call = Some(StagedCall {
                ret_ty: ty,
                closure_params: closures,
            });
        } else {
            self.set_expr_ty(member_tok, ty);
        }
    }
}
