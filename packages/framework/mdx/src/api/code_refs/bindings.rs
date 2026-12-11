//! Block-scoped local bindings of a Rust snippet: `name → type` with shadowing, O(1) lookup, and
//! O(popped) unwinding when a `{ … }` block closes.

use std::collections::HashMap;

/// Local variables in scope, each name mapping to its shadowing stack (latest last). A `None`
/// type is a binding of unknown type: it shadows outer bindings of the same name.
pub(super) struct Bindings<'s> {
    types: HashMap<&'s str, Vec<Option<usize>>>,
    /// Names bound in each open block, outermost first (the snippet's top level is never popped).
    frames: Vec<Vec<&'s str>>,
    /// Parameters bound inside `( … )`: owned by the block that follows (`fn f(x: T) { … }`), or
    /// dropped at the end of the statement (`fn f(x: T);`).
    params: Vec<&'s str>,
}

impl<'s> Bindings<'s> {
    pub(super) fn new() -> Self {
        Self {
            types: HashMap::new(),
            frames: vec![Vec::new()],
            params: Vec::new(),
        }
    }

    /// Type of the innermost binding of `name` (`None` when unbound or of unknown type).
    pub(super) fn get(&self, name: &str) -> Option<usize> {
        self.types.get(name)?.last().copied().flatten()
    }

    /// Binds `name` in the current block.
    pub(super) fn bind(&mut self, name: &'s str, ty: Option<usize>) {
        self.types.entry(name).or_default().push(ty);
        if let Some(frame) = self.frames.last_mut() {
            frame.push(name);
        }
    }

    /// Binds parameter `name` for the block that follows.
    pub(super) fn bind_param(&mut self, name: &'s str, ty: Option<usize>) {
        self.types.entry(name).or_default().push(ty);
        self.params.push(name);
    }

    /// A `{` opened a block: it owns the pending parameters.
    pub(super) fn open(&mut self) {
        self.frames.push(std::mem::take(&mut self.params));
    }

    /// A `}` closed the innermost block: its bindings go out of scope.
    pub(super) fn close(&mut self) {
        if self.frames.len() > 1
            && let Some(frame) = self.frames.pop()
        {
            self.unbind(frame);
        }
    }

    /// A top-level `;` ended a statement: parameters without a body go out of scope.
    pub(super) fn end_statement(&mut self) {
        let params = std::mem::take(&mut self.params);
        self.unbind(params);
    }

    fn unbind(&mut self, names: Vec<&'s str>) {
        for name in names {
            if let Some(stack) = self.types.get_mut(name) {
                stack.pop();
            }
        }
    }
}
