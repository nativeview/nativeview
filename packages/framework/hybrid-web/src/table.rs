//! The platform-independent request token table behind `settle` / `cancel`.

use std::collections::HashMap;

/// `(service id, surface token)` a request belongs to (`surface` `0` for module-wide requests).
pub type Owner = (u32, u64);

/// A pending request's completion, run at most once.
pub type Completion<V, E> = Box<dyn FnOnce(Result<V, E>)>;

/// Request id -> completion. Ids are JS-safe integers (`1..2^53`), never `0`.
pub struct TokenTable<V, E> {
    next: u64,
    pending: HashMap<u64, (Owner, Completion<V, E>)>,
}

impl<V, E> Default for TokenTable<V, E> {
    fn default() -> Self {
        Self { next: 1, pending: HashMap::new() }
    }
}

impl<V, E> TokenTable<V, E> {
    /// A fresh request id.
    pub fn next_id(&mut self) -> u64 {
        let id = self.next;
        self.next = if id >= (1 << 53) - 1 { 1 } else { id + 1 };
        id
    }

    /// Registers `id`'s completion under `owner`.
    pub fn insert(&mut self, id: u64, owner: Owner, done: Completion<V, E>) {
        self.pending.insert(id, (owner, done));
    }

    /// Removes `id`'s completion; the caller runs it after releasing the table, so a completion
    /// that starts or cancels another request never re-enters a borrowed table.
    pub fn take(&mut self, id: u64) -> Option<Completion<V, E>> {
        self.pending.remove(&id).map(|(_, done)| done)
    }

    /// Removes `id`'s completion when it belongs to `service` (a module never cancels another's).
    pub fn take_for(&mut self, service: u32, id: u64) -> Option<Completion<V, E>> {
        match self.pending.get(&id) {
            Some(((s, _), _)) if *s == service => self.take(id),
            _ => None,
        }
    }

    /// Removes every completion registered under `owner` (surface teardown).
    pub fn take_owner(&mut self, owner: Owner) -> Vec<Completion<V, E>> {
        let ids: Vec<u64> = self.pending.iter().filter(|(_, (o, _))| *o == owner).map(|(id, _)| *id).collect();
        ids.into_iter().filter_map(|id| self.take(id)).collect()
    }

    pub fn len(&self) -> usize {
        self.pending.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::TokenTable;

    #[test]
    fn completes_once_and_wraps_ids_before_2_pow_53() {
        let mut t: TokenTable<u32, ()> = TokenTable::default();
        let got = Rc::new(RefCell::new(Vec::new()));
        let a = t.next_id();
        let g = Rc::clone(&got);
        t.insert(a, (1, 0), Box::new(move |r| g.borrow_mut().push(r)));
        assert_eq!(t.len(), 1);
        t.take(a).expect("pending")(Ok(7));
        assert!(t.take(a).is_none(), "a completion runs at most once");
        assert!(t.is_empty());
        assert_eq!(*got.borrow(), vec![Ok(7)]);
        let (b, c) = (t.next_id(), t.next_id());
        let g = Rc::clone(&got);
        t.insert(b, (1, 42), Box::new(move |r| g.borrow_mut().push(r)));
        t.insert(c, (1, 7), Box::new(|_| {}));
        let owned = t.take_owner((1, 42));
        assert_eq!(owned.len(), 1, "only the owner's requests");
        owned.into_iter().for_each(|done| done(Err(())));
        assert_eq!(t.len(), 1);
        assert_eq!(got.borrow().last(), Some(&Err(())));
        assert!(t.take_for(2, c).is_none(), "another module's cancel is ignored");
        assert!(t.take_for(1, c).is_some());
        t.next = (1 << 53) - 1;
        assert_eq!(t.next_id(), (1 << 53) - 1);
        assert_eq!(t.next_id(), 1, "ids stay JS-safe integers and skip 0");
    }
}
