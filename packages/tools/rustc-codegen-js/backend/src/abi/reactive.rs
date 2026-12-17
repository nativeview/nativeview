//! The reactive markers: signals, event accessors, content, conditionals, lists, scheduling and
//! owners.

use super::*;

impl<'tcx> FnCx<'_, 'tcx> {
    /// `signal(ordinal, init)`: the runtime's `createSignal`, whose pair is the handle's value.
    ///
    /// The ordinal is dropped. It exists so every emitter numbers a view's declarations the same
    /// way, which is what hydration keys will be built from; nothing on the client reads it yet.
    pub(super) fn codegen_signal(
        &self,
        args: &[Spanned<mir::Operand<'tcx>>],
        destination: mir::Place<'tcx>,
    ) -> Vec<Stmt> {
        let [_ordinal, init] = args else {
            return vec![jsast::expr_stmt(
                self.zombie("`view_abi::signal` takes two arguments".to_string()),
            )];
        };
        let init = self.at(init.span, || self.codegen_operand(&init.node));
        let call = jsast::call(crate::template::dom_import(self.cgu, "createSignal"), vec![init]);
        self.write_place(destination, call)
    }

    /// `sig_get(&sig)`: the read half of the pair, called.
    pub(super) fn codegen_signal_read(
        &self,
        args: &[Spanned<mir::Operand<'tcx>>],
        destination: mir::Place<'tcx>,
    ) -> Vec<Stmt> {
        let [sig] = args else {
            return vec![jsast::expr_stmt(
                self.zombie("`view_abi::sig_get` takes one argument".to_string()),
            )];
        };
        let sig = self.at(sig.span, || self.codegen_operand(&sig.node));
        let read = jsast::call(jsast::index(sig, jsast::num(0)), Vec::new());
        self.write_place(destination, read)
    }

    /// `event_target_value(event)`: `event.target.value`, the text of the element the event
    /// came from.
    ///
    /// The argument is read as an operand and nothing else: a handler closure's `&Event` parameter
    /// holds the DOM event the runtime passed it, so the local IS the event.
    ///
    /// `|| ""` is what makes the answer a string for an element with no `value`, which Rust's
    /// `&str` return promises and `undefined` would break the moment anything read its length. `||`
    /// rather than `??` because the two cannot differ here: the only values they disagree on are
    /// falsy ones that are neither `null` nor `undefined`, and `target.value` is always a string,
    /// whose one falsy value is the empty string this substitutes anyway.
    pub(super) fn codegen_event_target_value(
        &self,
        args: &[Spanned<mir::Operand<'tcx>>],
        destination: mir::Place<'tcx>,
    ) -> Vec<Stmt> {
        let [event] = args else {
            return vec![jsast::expr_stmt(
                self.zombie("`view_abi::event_target_value` takes one argument".to_string()),
            )];
        };
        let event = self.at(event.span, || self.codegen_operand(&event.node));
        let value = jsast::member(jsast::member(event, "target".to_owned()), "value".to_owned());
        let text = jsast::binary(jsast::BinOp::Or, value, jsast::string(""));
        self.write_place(destination, text)
    }

    /// `event_prevent_default(event)`: `event.preventDefault()`.
    pub(super) fn codegen_event_prevent_default(&self, args: &[Spanned<mir::Operand<'tcx>>]) -> Vec<Stmt> {
        let [event] = args else {
            return vec![jsast::expr_stmt(
                self.zombie("`view_abi::event_prevent_default` takes one argument".to_string()),
            )];
        };
        let event = self.at(event.span, || self.codegen_operand(&event.node));
        let call = jsast::call(jsast::member(event, "preventDefault".to_owned()), Vec::new());
        vec![jsast::expr_stmt(call)]
    }

    /// `sig_set(&sig, value)`: the write half of the pair, called with the new value.
    pub(super) fn codegen_signal_write(&self, args: &[Spanned<mir::Operand<'tcx>>]) -> Vec<Stmt> {
        let [sig, value] = args else {
            return vec![jsast::expr_stmt(
                self.zombie("`view_abi::sig_set` takes two arguments".to_string()),
            )];
        };
        let sig = self.at(sig.span, || self.codegen_operand(&sig.node));
        let value = self.at(value.span, || self.codegen_operand(&value.node));
        vec![jsast::expr_stmt(jsast::call(jsast::index(sig, jsast::num(1)), vec![value]))]
    }

    /// `content(value)`: the value a branch or a row contributes, erased to one type.
    ///
    /// `content(())` is the branch that renders nothing, and becomes `null`, which is what
    /// `_$insert` treats as no content. Anything else is its own value.
    pub(super) fn codegen_content(
        &self,
        args: &[Spanned<mir::Operand<'tcx>>],
        destination: mir::Place<'tcx>,
    ) -> Vec<Stmt> {
        let [value] = args else {
            return vec![jsast::expr_stmt(
                self.zombie("`view_abi::content` takes one argument".to_string()),
            )];
        };
        let ty = self.operand_ty(&value.node);
        let value = match ty.kind() {
            ty::Tuple(elements) if elements.is_empty() => jsast::null(),
            _ => self.at(value.span, || self.codegen_operand(&value.node)),
        };
        self.write_place(destination, value)
    }

    /// `text(v)`: the string a hole's value renders as.
    ///
    /// The backend sees the monomorphized `T`, so a type it can convert in place needs no
    /// formatting machinery at all: [`text_conversion`] answers for the primitives, and a `T` whose
    /// JavaScript representation is already a string is the identity. Anything else is `T`'s own
    /// `Display`, which is ordinary Rust: the call goes to `view_abi::display_to_str::<T>`, the
    /// function the marker's own body names for exactly this purpose, and that body streams into
    /// the host string builder.
    pub(super) fn codegen_text(
        &self,
        def_id: DefId,
        args: &[Spanned<mir::Operand<'tcx>>],
        destination: mir::Place<'tcx>,
    ) -> Vec<Stmt> {
        let [value] = args else {
            return vec![jsast::expr_stmt(
                self.zombie("`view_abi::text` takes one argument".to_string()),
            )];
        };
        match self.codegen_text_value(def_id, value) {
            Ok(text) => self.write_place(destination, text),
            Err(err) => vec![jsast::expr_stmt(self.zombie(err))],
        }
    }

    /// The JavaScript string a `Display` value renders as: the shared half of `text` and
    /// `push_keyed`.
    ///
    /// `marker` is the marker whose argument this is, and is used only to reach `display_to_str`
    /// beside it.
    pub(super) fn codegen_text_value(
        &self,
        marker: DefId,
        value: &Spanned<mir::Operand<'tcx>>,
    ) -> Result<Expr, String> {
        let ty = self.operand_ty(&value.node);
        let operand = self.at(value.span, || self.codegen_operand(&value.node));

        if let Some(converted) = text_conversion(self.tcx, ty, operand.clone()) {
            return Ok(converted);
        }

        // The general path. `display_to_str` is a sibling of the marker in `view-abi` and takes the
        // same one generic parameter, which is the value's own type.
        let helper = self.sibling_item(marker, "display_to_str").ok_or_else(|| {
            format!(
                "there is no conversion for `{ty}`, and `view_abi::display_to_str`, which formats \
                 one, is not in this program"
            )
        })?;
        let generic_args = self.tcx.mk_args(&[ty.into()]);
        let instance = Instance::try_resolve(self.tcx, typing_env(), helper, generic_args)
            .ok()
            .flatten()
            .ok_or_else(|| format!("`view_abi::display_to_str::<{ty}>` cannot be resolved"))?;
        let name = self.cgu.namer.fn_name(instance).into_string();
        Ok(jsast::call(jsast::id(name), vec![operand]))
    }

    /// `cond(test, then, els)`: a conditional whose test is hoisted into `_$memo`.
    ///
    /// The value is an accessor `_$insert` subscribes to, and the memo it dispatches on is created
    /// once, beside it:
    ///
    /// ```js
    /// $c0 = _$memo(() => test(env));
    /// _$insert(root, () => $c0() ? then(env) : els(env));
    /// ```
    ///
    /// which is the reference compiler's conditional (`__dom_fixtures__/conditionalExpressions`)
    /// with its immediately invoked wrapper flattened: what that wrapper exists for is to make the
    /// memo's declaration an expression, and a statement position needs no wrapper. The reference
    /// also coerces the test with `!!`; here the test is a `Fn() -> bool`, so its value is already
    /// a JavaScript boolean and the coercion has nothing to do.
    ///
    /// The memo is what makes this worth having: without it a branch is rebuilt whenever anything
    /// the conditional read changes, and with it only when the test's answer does.
    pub(super) fn codegen_cond(
        &self,
        args: &[Spanned<mir::Operand<'tcx>>],
        destination: mir::Place<'tcx>,
    ) -> Vec<Stmt> {
        use crate::template::dom_import;

        let [test, then, els] = args else {
            return vec![jsast::expr_stmt(
                self.zombie("`view_abi::cond` takes three closures".to_string()),
            )];
        };
        let mut calls = Vec::with_capacity(3);
        for closure in [test, then, els] {
            match self.at(closure.span, || self.closure_thunk(&closure.node)) {
                // The call, not the arrow: each closure is called from inside the one accessor
                // this builds, rather than being handed over as a function of its own.
                Ok((_, call)) => calls.push(call),
                Err(err) => return vec![jsast::expr_stmt(self.zombie(err))],
            }
        }
        let [test, then, els] = <[Expr; 3]>::try_from(calls).expect("three closures, three calls");

        let (bind, memo) = self.temp(jsast::call(
            dom_import(self.cgu, "memo"),
            vec![jsast::arrow(Vec::new(), test)],
        ));
        let dispatch = jsast::arrow(
            Vec::new(),
            jsast::cond(jsast::call(memo, Vec::new()), then, els),
        );
        let mut out = vec![bind];
        out.extend(self.write_place(destination, dispatch));
        out
    }

    /// `list()`: the empty list of rows a `for` in a view body fills.
    ///
    /// A list of DOM nodes is a value `_$insert` takes, so the rows need no wrapper of their own.
    pub(super) fn codegen_list(&self, destination: mir::Place<'tcx>) -> Vec<Stmt> {
        self.write_place(destination, jsast::array(Vec::new()))
    }

    /// `push(&list, row)`: one row appended to the list the loop is filling.
    pub(super) fn codegen_push(&self, args: &[Spanned<mir::Operand<'tcx>>]) -> Vec<Stmt> {
        let [list, row] = args else {
            return vec![jsast::expr_stmt(
                self.zombie("`view_abi::push` takes a list and a row".to_string()),
            )];
        };
        let Some(local) = self.node_local(&list.node) else {
            return vec![jsast::expr_stmt(self.zombie(
                "the `list` of `view_abi::push` does not name a local".to_string(),
            ))];
        };
        let row = self.at(row.span, || self.codegen_operand(&row.node));
        vec![jsast::expr_stmt(jsast::method_call(
            self.local_expr(local),
            "push",
            vec![row],
        ))]
    }

    /// `push_keyed(&list, key, row)`: one row appended, matched to the row of the same key from
    /// the previous render.
    ///
    /// The key becomes a string exactly the way a `text` hole value does, so a key is compared by
    /// the text it renders as, and `__rt.keyed_row` holds one cache per loop. The site number is
    /// what separates two loops' caches; it is per call site, and a `for` has exactly one
    /// `push_keyed` in it, so per call site IS per loop.
    pub(super) fn codegen_push_keyed(
        &self,
        def_id: DefId,
        args: &[Spanned<mir::Operand<'tcx>>],
    ) -> Vec<Stmt> {
        let [list, key, row] = args else {
            return vec![jsast::expr_stmt(
                self.zombie("`view_abi::push_keyed` takes a list, a key and a row".to_string()),
            )];
        };
        let Some(local) = self.node_local(&list.node) else {
            return vec![jsast::expr_stmt(self.zombie(
                "the `list` of `view_abi::push_keyed` does not name a local".to_string(),
            ))];
        };
        let key = match self.codegen_text_value(def_id, key) {
            Ok(key) => key,
            Err(err) => return vec![jsast::expr_stmt(self.zombie(err))],
        };
        let row = self.at(row.span, || self.codegen_operand(&row.node));
        let site = jsast::string(self.cgu.next_keyed_site());
        let cached = jsast::rt_call("keyed_row".to_owned(), vec![site, key, row]);
        vec![jsast::expr_stmt(jsast::method_call(
            self.local_expr(local),
            "push",
            vec![cached],
        ))]
    }

    // --------------------------------------------------------------------------------------
    // The executor
    // --------------------------------------------------------------------------------------

    /// `microtask(f)`: `__rt.microtask(() => f())`.
    ///
    /// The scheduler, and the only part of the executor that is JavaScript. The poll loop, the
    /// task table and the owner policy are all Rust in `view-async`, because a loop on this side
    /// would have to call a monomorphized `Future::poll` through a `&mut F` and the value model
    /// hands out neither.
    pub(super) fn codegen_microtask(&self, args: &[Spanned<mir::Operand<'tcx>>]) -> Vec<Stmt> {
        let [f] = args else {
            return vec![jsast::expr_stmt(
                self.zombie("`view_abi::microtask` takes one closure".to_string()),
            )];
        };
        match self.at(f.span, || self.closure_thunk(&f.node)) {
            Ok((arrow, _)) => {
                vec![jsast::expr_stmt(jsast::rt_call("microtask".to_owned(), vec![arrow]))]
            }
            Err(err) => vec![jsast::expr_stmt(self.zombie(err))],
        }
    }

    /// `on_settled(value, f)`: `__rt.settled(value, (x, ok) => f(x, ok))`.
    ///
    /// The closure takes two parameters, so the arrow forwards two, which is what
    /// [`FnCx::closure_thunk`] builds from the closure's own arity. The shim decides what
    /// settling means; see `runtime/shim.js`.
    pub(super) fn codegen_settled(&self, args: &[Spanned<mir::Operand<'tcx>>]) -> Vec<Stmt> {
        let [value, f] = args else {
            return vec![jsast::expr_stmt(
                self.zombie("`view_abi::on_settled` takes a value and a closure".to_string()),
            )];
        };
        let value = self.at(value.span, || self.codegen_operand(&value.node));
        match self.at(f.span, || self.closure_thunk(&f.node)) {
            Ok((arrow, _)) => {
                vec![jsast::expr_stmt(jsast::rt_call("settled".to_owned(), vec![value, arrow]))]
            }
            Err(err) => vec![jsast::expr_stmt(self.zombie(err))],
        }
    }

    /// `owner()`: `_$getOwner()`, the reactive owner the caller is running under.
    pub(super) fn codegen_owner(&self, destination: mir::Place<'tcx>) -> Vec<Stmt> {
        let call =
            jsast::call(crate::template::dom_import(self.cgu, "getOwner"), Vec::new());
        self.write_place(destination, call)
    }

    /// `with_owner(owner, f)`: `_$runWithOwner(owner, () => f())`.
    ///
    /// `runWithOwner` is the one name the client DOM module owes beyond the client ABI's 48 plus
    /// `createSignal`. It is exported by `solid-js` and not re-exported by `solid-js/web`, so a
    /// module that forwards only the web build has to add it.
    pub(super) fn codegen_with_owner(&self, args: &[Spanned<mir::Operand<'tcx>>]) -> Vec<Stmt> {
        let [owner, f] = args else {
            return vec![jsast::expr_stmt(
                self.zombie("`view_abi::with_owner` takes an owner and a closure".to_string()),
            )];
        };
        let owner = self.at(owner.span, || self.codegen_operand(&owner.node));
        match self.at(f.span, || self.closure_thunk(&f.node)) {
            Ok((arrow, _)) => vec![jsast::expr_stmt(jsast::call(
                crate::template::dom_import(self.cgu, "runWithOwner"),
                vec![owner, arrow],
            ))],
            Err(err) => vec![jsast::expr_stmt(self.zombie(err))],
        }
    }

    /// `host_value(value)`: the identity.
    ///
    /// A host value read as a `V`. In this model a JavaScript string IS a `&str` and a number IS
    /// an `f64`, so the only thing the marker adds is the caller's claim about which one this is.
    /// It is reachable only from `on_settled`'s body, which every call replaces, so this arm
    /// normally emits nothing at all; it is here so that a body which somehow survived is the
    /// identity rather than a zombie.
    pub(super) fn codegen_host_value(
        &self,
        args: &[Spanned<mir::Operand<'tcx>>],
        destination: mir::Place<'tcx>,
    ) -> Vec<Stmt> {
        let [value] = args else {
            return vec![jsast::expr_stmt(
                self.zombie("`view_abi::host_value` takes one value".to_string()),
            )];
        };
        let value = self.at(value.span, || self.codegen_operand(&value.node));
        self.write_place(destination, value)
    }

    // --------------------------------------------------------------------------------------
    // Reading a marker's arguments
    // --------------------------------------------------------------------------------------
}
