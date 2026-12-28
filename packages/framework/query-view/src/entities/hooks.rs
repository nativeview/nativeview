//! Fine-grained reactive entity hooks ([`use_entity`] / [`UseEntity`] and
//! [`use_entities`] / [`UseEntities`]) with zero-allocation warm reads, automatic reactive ID
//! rebinding, and seamless in-place `tmp:` -> server ID promotion tracking.

use core::marker::PhantomData;

use nativeview_query::{Entity, EntityId, EntityRecord, EntityRecordStatus, Shared};
use nativeview_reactive::{create_effect, on_cleanup, untrack, StoredValue, Trigger};
use nativeview_view::IntoOptProp;

use crate::bridge::{consume_bridge, QueryBridge};

use super::bridge::EntityRecordToken;

struct EntityHookState {
    bridge: QueryBridge,
    bound_id: Option<EntityId>,
    token: Option<EntityRecordToken>,
    trigger: Trigger,
    rebind_trigger: Trigger,
}

/// `Copy` fine-grained reactive handle for a single entity record returned by [`use_entity`].
///
/// Updates ONLY when this record changes (mutations to sibling records never re-run effects
/// tracking this handle), follows reactive `id` prop changes cleanly without leaking triggers,
/// and follows atomic `tmp:` -> server ID promotions in place with 1 notification and 0 unmounts.
pub struct UseEntity<E: Entity> {
    state: StoredValue<EntityHookState>,
    _marker: PhantomData<fn() -> E>,
}

impl<E: Entity> Clone for UseEntity<E> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<E: Entity> Copy for UseEntity<E> {}

impl<E: Entity> UseEntity<E> {
    /// Reads the current typed entity snapshot (zero heap allocations on warm reads, automatically
    /// resolving promoted `tmp:` IDs).
    #[inline]
    pub fn get(&self) -> Option<Shared<E>> {
        self.state.with(|st| {
            st.rebind_trigger.track();
            st.bridge.clear_trigger().track();
            let id = st.bound_id.as_ref()?;
            st.trigger.track();
            st.bridge.entity_store().get::<E>(id.as_str())
        })
    }

    /// Reads a relational [`EntityRecord`] as a cached [`Shared<E>`] (zero heap allocations on
    /// warm reads, automatically resolving promoted `tmp:` IDs).
    #[inline]
    pub fn get_record(&self) -> Option<Shared<E>>
    where
        E: EntityRecord,
    {
        self.state.with(|st| {
            st.rebind_trigger.track();
            st.bridge.clear_trigger().track();
            let id = st.bound_id.as_ref()?;
            st.trigger.track();
            st.bridge.entity_store().get_record::<E>(id.as_str())
        })
    }

    /// Returns the zero-allocation optimistic and outbox status of this entity record.
    #[inline]
    pub fn status(&self) -> EntityRecordStatus {
        self.state.with(|st| {
            st.rebind_trigger.track();
            st.bridge.clear_trigger().track();
            let Some(id) = st.bound_id.as_ref() else {
                return EntityRecordStatus::default();
            };
            st.trigger.track();
            st.bridge.entity_store().record_status::<E>(id.as_str())
        })
    }

    /// Returns `true` while any optimistic overlay or queued outbox mutation affects this record
    /// (zero heap allocations).
    #[inline]
    pub fn is_optimistic(&self) -> bool {
        self.status().is_optimistic
    }

    /// Returns `true` while one or more outbox mutations for this record are `Pending` or
    /// `InFlight` (zero heap allocations).
    #[inline]
    pub fn is_pending(&self) -> bool {
        self.status().pending_mutations > 0
    }

    /// Returns `true` when this record has any failed or conflicted outbox mutations (zero heap
    /// allocations).
    #[inline]
    pub fn has_error(&self) -> bool {
        self.status().has_error()
    }

    /// Returns the most recent outbox failure reason recorded for this record, if any.
    pub fn error(&self) -> Option<String> {
        self.state.with(|st| {
            st.rebind_trigger.track();
            st.bridge.clear_trigger().track();
            let id = st.bound_id.as_ref()?;
            st.trigger.track();
            st.bridge.entity_store().record_error(E::TABLE, id.as_str())
        })
    }

    /// Returns this record's current [`EntityId`], resolving any promoted `tmp:` ID to its
    /// server-assigned identifier (or `None` when bound to `None`).
    pub fn resolved_id(&self) -> Option<EntityId> {
        self.state.with(|st| {
            st.rebind_trigger.track();
            st.bridge.clear_trigger().track();
            let id = st.bound_id.as_ref()?;
            st.trigger.track();
            Some(st.bridge.entity_store().resolve_id(id))
        })
    }
}

/// Subscribes the current reactive scope to entity record `(E::TABLE, id)` driven by any static
/// or reactive [`IntoOptProp<EntityId, M>`] (`EntityId`, `Option<EntityId>`, `Signal`, `Memo`, or
/// closure).
pub fn use_entity<E: Entity, M>(id: impl IntoOptProp<EntityId, M>) -> UseEntity<E> {
    let bridge = consume_bridge();
    let id_prop = id.into_opt_prop();
    let initial_id = untrack(|| id_prop.with(|opt| opt.cloned()));

    let (token, trigger) = match initial_id.as_ref() {
        Some(eid) => match bridge.acquire_entity_record_trigger(E::TABLE, eid) {
            Some((tok, trig)) => (Some(tok), trig),
            None => (None, bridge.dead_trigger()),
        },
        None => (None, bridge.dead_trigger()),
    };
    let rebind_trigger = Trigger::new();

    let state = StoredValue::new(EntityHookState {
        bridge: bridge.clone(),
        bound_id: initial_id,
        token,
        trigger,
        rebind_trigger,
    });

    on_cleanup(move || {
        if let Ok((bridge, old_token)) = state.try_write(|st| (st.bridge.clone(), st.token.take()))
            && let Some(tok) = old_token
        {
            bridge.release_entity_record_trigger(tok);
        }
    });

    if id_prop.is_reactive() {
        create_effect(move || {
            let next_id = id_prop.with(|opt| opt.cloned());
            untrack(|| {
                let unchanged = state
                    .try_with(|st| st.bound_id == next_id)
                    .unwrap_or(true);
                if unchanged {
                    return;
                }
                let Ok(bridge) = state.try_with(|st| st.bridge.clone()) else {
                    return;
                };
                // Acquire new trigger BEFORE releasing old so shared buckets stay warm.
                let (new_token, new_trigger) = match next_id.as_ref() {
                    Some(eid) => match bridge.acquire_entity_record_trigger(E::TABLE, eid) {
                        Some((tok, trig)) => (Some(tok), trig),
                        None => (None, bridge.dead_trigger()),
                    },
                    None => (None, bridge.dead_trigger()),
                };
                let old_token = state
                    .try_write(|st| {
                        let prev = st.token.take();
                        st.bound_id = next_id;
                        st.token = new_token;
                        st.trigger = new_trigger;
                        prev
                    })
                    .ok()
                    .flatten();
                if let Some(tok) = old_token {
                    bridge.release_entity_record_trigger(tok);
                }
                rebind_trigger.notify();
            });
        });
    }

    UseEntity {
        state,
        _marker: PhantomData,
    }
}

struct EntitiesHookState {
    bridge: QueryBridge,
    trigger: Trigger,
}

/// `Copy` reactive table-list handle returned by [`use_entities`].
pub struct UseEntities<E: Entity> {
    state: StoredValue<EntitiesHookState>,
    _marker: PhantomData<fn() -> E>,
}

impl<E: Entity> Clone for UseEntities<E> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<E: Entity> Copy for UseEntities<E> {}

impl<E: Entity> UseEntities<E> {
    /// Returns all live typed [`Entity`] items in `E::TABLE` in deterministic [`EntityId`] order
    /// (zero heap allocations on warm reads).
    #[inline]
    pub fn items(&self) -> Shared<Vec<Shared<E>>> {
        self.state.with(|st| {
            st.bridge.clear_trigger().track();
            st.trigger.track();
            st.bridge.entity_store().list::<E>()
        })
    }

    /// Returns all live relational [`EntityRecord`] items in `E::TABLE` in deterministic
    /// [`EntityId`] order (zero heap allocations on warm reads).
    #[inline]
    pub fn records(&self) -> Shared<Vec<Shared<E>>>
    where
        E: EntityRecord,
    {
        self.state.with(|st| {
            st.bridge.clear_trigger().track();
            st.trigger.track();
            st.bridge.entity_store().list_records::<E>()
        })
    }

    /// Returns the number of live typed items in `E::TABLE` (zero heap allocations on warm reads).
    #[inline]
    pub fn len(&self) -> usize {
        self.items().len()
    }

    /// Returns `true` when `E::TABLE` currently holds zero live typed items.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Returns `true` when any record in `E::TABLE` has an active optimistic overlay or queued
    /// outbox mutation (zero heap allocations).
    #[inline]
    pub fn is_any_optimistic(&self) -> bool {
        self.state.with(|st| {
            st.bridge.clear_trigger().track();
            st.trigger.track();
            st.bridge.entity_store().is_table_optimistic(E::TABLE)
        })
    }
}

/// Subscribes the current reactive scope to all typed records in `E::TABLE`, releasing its
/// detached table [`Trigger`] cleanly on unmount.
pub fn use_entities<E: Entity>() -> UseEntities<E> {
    let bridge = consume_bridge();
    let trigger = bridge.acquire_entity_table_trigger(E::TABLE);
    let state = StoredValue::new(EntitiesHookState {
        bridge: bridge.clone(),
        trigger,
    });
    on_cleanup(move || {
        bridge.release_entity_table_trigger(E::TABLE);
    });
    UseEntities {
        state,
        _marker: PhantomData,
    }
}
