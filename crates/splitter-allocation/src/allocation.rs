//! Port of `pkg/allocation/allocation.go` — the core allocation engine.
//!
//! This is a 100% faithful port of the Go implementation. Identifiers preserve the original
//! names where Rust conventions permit; otherwise they are translated to snake_case and
//! documented.

use std::collections::HashMap;
use std::fmt;

use chrono::{DateTime, Utc};

use crate::action::Move;
use crate::grant::{Assignments, Grant, GrantId, GrantModifier, GrantState};
use crate::heap::Heap;
use crate::location::InstanceId;
use crate::rule::{Colocation, Colocations, Placement, Placements};
use crate::work::{AdjustedLoad, Load, Work, ceil_div};
use crate::worker::{Live, Worker, WorkerEntry, WorkerInfo, WorkerState};

/// `NO_CAPACITY_LIMIT` indicates no bound to the amount of work that can be assigned to a
/// worker. In particular it means that a lone active worker receives all the work regardless
/// of penalty.
pub const NO_CAPACITY_LIMIT: Load = Load(0);

/// Internal tag for unassigned work. For revoked grants, the `activation` time is the promotion
/// time for the corresponding Allocated grant. If both legs of a transition end up unassigned,
/// they combine to Active with the expiration time of the revoke.
#[derive(Debug, Clone)]
struct Unassigned {
    state: GrantState,
    activation: DateTime<Utc>,
}

impl Unassigned {
    fn new(state: GrantState, activation: DateTime<Utc>) -> Self {
        Self { state, activation }
    }
}

/// `Allocation` assigns work of type `T` to changeable workers under various constraint and
/// preference rules. See module docs for details.
pub struct Allocation<T, W, K, V>
where
    T: Clone + Eq + std::hash::Hash,
    W: Clone,
    K: Clone + Eq + std::hash::Hash,
    V: Clone,
{
    id: InstanceId,

    place: Placements<T, W, K, V>,
    colo: Colocations<T, W, K, V>,

    /// Work data, keyed by unit.
    work: HashMap<T, Work<T, W>>,
    /// Total intrinsic load across all known work.
    load: Load,

    /// Workers with assigned grants.
    workers: HashMap<K, WorkerEntry<T, W, K, V>>,
    /// Unassigned work with future activation time.
    unassigned: HashMap<T, Unassigned>,
    /// Worker index for live (active + allocated) grants.
    live: HashMap<T, K>,
    /// Grant id seqno (for debuggability).
    seqno: i64,
}

impl<T, W, K, V> Allocation<T, W, K, V>
where
    T: Clone + Eq + std::hash::Hash,
    W: Clone,
    K: Clone + Eq + std::hash::Hash,
    V: Clone,
{
    /// Create a new allocation. Mirrors Go's `New` constructor.
    pub fn new(
        id: impl Into<InstanceId>,
        place: Vec<Box<dyn Placement<T, W, K, V>>>,
        colo: Vec<Box<dyn Colocation<T, W, K, V>>>,
        work: Vec<Work<T, W>>,
        activation: DateTime<Utc>,
    ) -> Self {
        let mut ret = Self {
            id: id.into(),
            place: Placements::new(place),
            colo: Colocations::new(colo),
            work: HashMap::new(),
            load: Load::ZERO,
            workers: HashMap::new(),
            live: HashMap::new(),
            unassigned: HashMap::new(),
            seqno: 0,
        };
        for mut w in work {
            // Go: w.Load = max(w.Load, 1)
            if w.load.0 < 1 {
                w.load = Load(1);
            }
            ret.load += w.load;
            ret.unassigned
                .insert(w.unit.clone(), Unassigned::new(GrantState::Active, activation));
            ret.work.insert(w.unit.clone(), w);
        }
        ret
    }

    /// `Update` updates the work and allows re-evaluation of all rules, preserving existing
    /// assignments, expirations and state of workers as best possible. Returns the updated
    /// allocation and any prior unassignable or now invalid grants.
    pub fn update(
        old: Allocation<T, W, K, V>,
        place: Vec<Box<dyn Placement<T, W, K, V>>>,
        colo: Vec<Box<dyn Colocation<T, W, K, V>>>,
        work: Vec<Work<T, W>>,
        activation: DateTime<Utc>,
    ) -> (Self, Vec<Grant<T, K>>) {
        let Allocation {
            id,
            workers: old_workers,
            unassigned: old_unassigned,
            seqno: old_seqno,
            ..
        } = old;

        let mut ret = Self::new(id, place, colo, work, activation);
        ret.seqno = old_seqno;

        // (1) Attach all workers and try to assign all old grants, preserving what can be preserved.
        let mut bad: Vec<Grant<T, K>> = Vec::new();

        for (id, old) in old_workers {
            let lease = old.info.lease;
            let limit = old.info.limit;
            let state = old.info.state;
            let instance = old.info.instance.clone();

            let w = WorkerEntry::new(instance, state, limit, lease);
            ret.workers.insert(id.clone(), w);

            // live grants (active + allocated)
            for (_unit, l) in old.live.iter() {
                let g = old.to_grant(l);
                let unit = g.unit.clone();
                let is_allocated = g.is_allocated();
                if ret.try_assign(&id, g.clone()) {
                    if is_allocated {
                        if let Some(u) = ret.unassigned.get(&unit).cloned() {
                            if u.state == GrantState::Active {
                                ret.unassigned.insert(
                                    unit,
                                    Unassigned::new(GrantState::Revoked, u.activation),
                                );
                            } else {
                                ret.unassigned.remove(&unit);
                            }
                        } else {
                            ret.unassigned.remove(&unit);
                        }
                    } else {
                        ret.unassigned.remove(&unit);
                    }
                } else {
                    bad.push(g);
                }
            }

            // revoked grants
            for (_unit, g) in old.revoked.iter() {
                let unit = g.unit.clone();
                if ret.try_assign(&id, g.clone()) {
                    if let Some(u) = ret.unassigned.get(&unit).cloned() {
                        if u.state == GrantState::Active {
                            ret.unassigned.insert(
                                unit,
                                Unassigned::new(GrantState::Allocated, u.activation),
                            );
                        } else {
                            ret.unassigned.remove(&unit);
                        }
                    } else {
                        ret.unassigned.remove(&unit);
                    }
                } else {
                    bad.push(g.clone());
                }
            }

            // Recompute colocation for the (now populated) worker.
            ret.recompute_worker_colo(&id);
        }

        // (2) Preserve expiration of unassigned work
        for (t, old_u) in old_unassigned {
            if let Some(u) = ret.unassigned.get(&t).cloned() {
                if old_u.state == u.state {
                    ret.unassigned
                        .insert(t, Unassigned::new(u.state, old_u.activation));
                }
            }
        }

        (ret, bad)
    }

    /// `Reset` clears all work. Returns an updated allocation with no work and all current
    /// grants rejected.
    pub fn reset(old: Allocation<T, W, K, V>) -> (Self, Vec<Grant<T, K>>) {
        // Go: Update(a, a.place.List, a.colo.List, nil, time.Now())
        // We move the rule lists out to avoid cloning trait objects.
        let Allocation {
            id,
            place,
            colo,
            workers,
            unassigned,
            seqno,
            ..
        } = old;

        let prev = Allocation {
            id,
            place: Placements::new(Vec::new()),
            colo: Colocations::new(Vec::new()),
            work: HashMap::new(),
            load: Load::ZERO,
            workers,
            unassigned,
            live: HashMap::new(),
            seqno,
        };
        Self::update(prev, place.list, colo.list, Vec::new(), Utc::now())
    }

    pub fn id(&self) -> &InstanceId {
        &self.id
    }

    /// Return all work units currently tracked. Order is unspecified (HashMap iteration).
    pub fn work(&self) -> Vec<Work<T, W>> {
        self.work.values().cloned().collect()
    }

    pub fn units(&self) -> Vec<T> {
        self.work.keys().cloned().collect()
    }

    pub fn unit(&self, t: &T) -> Option<Work<T, W>> {
        self.work.get(t).cloned()
    }

    pub fn workers(&self) -> Vec<WorkerInfo<K, V>> {
        self.workers.values().map(|w| w.info.clone()).collect()
    }

    pub fn worker(&self, id: &K) -> Option<WorkerInfo<K, V>> {
        self.workers.get(id).map(|w| w.info.clone())
    }

    /// `Attach` connects or re-connects a worker. On re-attach, any claimed existing grants are
    /// ignored and the prior known state is restored with an updated lease. On fresh attach,
    /// claimed grants are revived if unassigned.
    ///
    /// Returns assigned grants, and `None` if the worker is already attached.
    pub fn attach(
        &mut self,
        inst: Worker<K, V>,
        limit: Load,
        lease: DateTime<Utc>,
        grants: Vec<Grant<T, K>>,
    ) -> Option<Assignments<T, K>> {
        if let Some(w) = self.workers.get_mut(&inst.id) {
            if w.info.state != WorkerState::Detached {
                return None;
            }
            // Case 1: Re-attach. Ignore claimed grants and restore prior known state with
            // an updated lease. We don't re-compute placements or loads as they are assumed
            // to not change.
            w.info.state = WorkerState::Attached;
            w.info.lease = lease;
            return Some(w.assignments());
        }

        // Case 2: Fresh attach. Revive claimed grants, if unassigned.
        let id = inst.id.clone();
        let w = WorkerEntry::new(inst, WorkerState::Attached, limit, lease);
        self.workers.insert(id.clone(), w);

        for mut g in grants {
            if let Some(u) = self.unassigned.get(&g.unit).cloned() {
                // active || g.state == u.state
                if u.state == GrantState::Active || g.state == u.state {
                    if !g.is_revoked() {
                        g.expiration = lease;
                    }
                    let unit = g.unit.clone();
                    let g_state = g.state;
                    if !self.try_assign(&id, g) {
                        continue;
                    }
                    if u.state == GrantState::Active && g_state != GrantState::Active {
                        self.unassigned.insert(
                            unit,
                            Unassigned::new(g_state.invert_if_transitional(), u.activation),
                        );
                    } else {
                        self.unassigned.remove(&unit);
                    }
                }
            }
            // else ignore: stale grant
        }
        self.recompute_worker_colo(&id);
        Some(self.workers.get(&id).unwrap().assignments())
    }

    fn try_assign(&mut self, worker_id: &K, g: Grant<T, K>) -> bool {
        // Validation block does not mutate.
        {
            let w = match self.workers.get(worker_id) {
                Some(w) => w,
                None => return false,
            };
            if g.worker != w.info.instance.id {
                return false;
            }
            if w.live.contains_key(&g.unit) {
                return false;
            }
            if w.revoked.contains_key(&g.unit) {
                return false;
            }
        }

        let work = match self.work.get(&g.unit).cloned() {
            Some(w) => w,
            None => return false,
        };

        match g.state {
            GrantState::Active | GrantState::Allocated => {
                if self.live.contains_key(&g.unit) {
                    return false;
                }
                // Capacity + placement check against snapshot of worker.
                let place_result = {
                    let w = self.workers.get(worker_id).unwrap();
                    if !w.has_capacity(work.load) {
                        return false;
                    }
                    self.place.try_place(&w.info.instance, &work)
                };
                let place_load = match place_result {
                    Some(l) => l,
                    None => return false,
                };

                let w = self.workers.get_mut(worker_id).unwrap();
                w.live.insert(
                    g.unit.clone(),
                    Live {
                        work: work.clone(),
                        grant: g.id.clone(),
                        state: g.state,
                        modifier: g.modifier,
                        assigned: g.assigned,
                    },
                );
                w.load.load += work.load;
                if place_load.0 > 0 {
                    w.load.place += place_load;
                    w.place.insert(g.unit.clone(), place_load);
                    // colo is computed by the caller, once all assignments are made
                }
                self.live.insert(work.unit.clone(), worker_id.clone());
                true
            }
            GrantState::Revoked => {
                // Do not check placement; no load impact.
                let w = self.workers.get_mut(worker_id).unwrap();
                w.revoked.insert(g.unit.clone(), g);
                true
            }
        }
    }

    /// Recompute colocation penalties for a given worker based on current live work. Updates
    /// `w.load.Colo` and `w.colo`.
    fn recompute_worker_colo(&mut self, worker_id: &K) {
        // Snapshot `live_map` + `instance` to avoid double-borrow.
        let (instance, live_map) = {
            let w = match self.workers.get(worker_id) {
                Some(w) => w,
                None => return,
            };
            (w.info.instance.clone(), w.live_map())
        };
        let (total, per_unit) = self.colo.colocate(&instance, &live_map);
        let w = self.workers.get_mut(worker_id).unwrap();
        w.load.colo = total;
        w.colo = per_unit;
    }

    /// `Suspend` marks the worker as suspended. Returns the updated worker. Returns `None` if
    /// not found or detached.
    pub fn suspend(&mut self, id: &K) -> Option<WorkerInfo<K, V>> {
        if let Some(w) = self.workers.get_mut(id) {
            if w.info.state != WorkerState::Detached {
                w.info.state = WorkerState::Suspended;
                return Some(w.info.clone());
            }
        }
        None
    }

    /// `Resume` removes the suspended marker on a worker.
    pub fn resume(&mut self, id: &K) -> Option<WorkerInfo<K, V>> {
        if let Some(w) = self.workers.get_mut(id) {
            if w.info.state != WorkerState::Detached {
                w.info.state = WorkerState::Attached;
                return Some(w.info.clone());
            }
        }
        None
    }

    /// `Detach` removes the worker from consideration. Returns `false` if not found or already
    /// detached.
    pub fn detach(&mut self, id: &K) -> bool {
        if let Some(w) = self.workers.get_mut(id) {
            if w.info.state == WorkerState::Detached {
                return false;
            }
            w.info.state = WorkerState::Detached;
            return true;
        }
        false
    }

    /// `Remove` removes a worker from the allocation if it has no grants. Returns `false` if
    /// not found or not removable.
    pub fn remove(&mut self, id: &K) -> bool {
        if let Some(w) = self.workers.get(id) {
            if w.live.is_empty() && w.revoked.is_empty() {
                self.workers.remove(id);
                return true;
            }
            return false;
        }
        false
    }

    /// `Assigned` returns the currently assigned grants — incl. revoked grants — for a worker.
    pub fn assigned(&self, id: &K) -> Assignments<T, K> {
        match self.workers.get(id) {
            Some(w) => w.assignments(),
            None => Assignments::default(),
        }
    }

    /// `Revoke` revokes the given Active grants from the worker. The counterparts become
    /// immediately assignable. Returns successfully revoked grants. Returns `None` if the
    /// worker is not present.
    pub fn revoke(
        &mut self,
        id: &K,
        now: DateTime<Utc>,
        grants: Vec<Grant<T, K>>,
    ) -> Option<Vec<Grant<T, K>>> {
        if !self.workers.contains_key(id) {
            return None;
        }
        let mut ret = Vec::new();
        for grant in grants {
            let t = grant.unit.clone();
            // Locate the matching live grant.
            let live = {
                let w = self.workers.get(id).unwrap();
                match w.live.get(&t) {
                    Some(g) if g.grant == grant.id && g.state == GrantState::Active => g.clone(),
                    _ => continue,
                }
            };
            let revoked = self.revoke_internal(id, now, live);
            ret.push(revoked);
        }
        Some(ret)
    }

    fn revoke_internal(
        &mut self,
        worker_id: &K,
        now: DateTime<Utc>,
        g: Live<T, W>,
    ) -> Grant<T, K> {
        let t = g.work.unit.clone();

        // (1) Update worker and re-compute load.
        let revoked = {
            let w = self.workers.get(worker_id).unwrap();
            w.to_grant(&g).with_state(GrantState::Revoked)
        };

        {
            let w = self.workers.get_mut(worker_id).unwrap();
            w.revoked.insert(t.clone(), revoked.clone());
            w.live.remove(&t);
            w.load.load -= g.work.load;
            if let Some(pp) = w.place.remove(&t) {
                w.load.place -= pp;
            }
        }
        self.live.remove(&t);
        self.recompute_worker_colo(worker_id);

        // (2) Add counterpart to unassigned
        self.unassigned
            .insert(t, Unassigned::new(GrantState::Allocated, now));
        revoked
    }

    /// `Release` releases a grant in any state. If Revoked, it may complete a move with the
    /// returned grant promoting the Allocated destination grant to Active.
    ///
    /// Returns `(released, promoted)`. `released` is `None` if no matching grant found.
    /// `promoted` is `Some` only if a promotion occurred.
    pub fn release(
        &mut self,
        grant: Grant<T, K>,
        now: DateTime<Utc>,
    ) -> (Option<Grant<T, K>>, Option<Grant<T, K>>) {
        let t = grant.unit.clone();

        if self.workers.contains_key(&grant.worker) {
            // Case: revoked release — expected case.
            let has_revoked = {
                let w = self.workers.get(&grant.worker).unwrap();
                matches!(w.revoked.get(&t), Some(g) if g.id == grant.id)
            };
            if has_revoked {
                let released = {
                    let w = self.workers.get_mut(&grant.worker).unwrap();
                    w.revoked.remove(&t).unwrap()
                };
                let promoted = self.try_promote(&t, now);
                return (Some(released), promoted);
            }
            // Case: unexpected release of a live grant.
            let live_match = {
                let w = self.workers.get(&grant.worker).unwrap();
                w.live.get(&t).cloned().filter(|l| l.grant == grant.id)
            };
            if let Some(l) = live_match {
                let released = {
                    let w = self.workers.get(&grant.worker).unwrap();
                    w.to_grant(&l)
                };
                {
                    let w = self.workers.get_mut(&grant.worker).unwrap();
                    w.live.remove(&t);
                    w.load.load -= l.work.load;
                    if let Some(pp) = w.place.remove(&t) {
                        w.load.place -= pp;
                    }
                }
                self.live.remove(&t);
                self.recompute_worker_colo(&grant.worker);

                let lease = self.workers.get(&grant.worker).unwrap().info.lease;
                if let Some(u) = self.unassigned.get(&t).cloned() {
                    self.unassigned
                        .insert(t, Unassigned::new(GrantState::Active, u.activation));
                } else {
                    self.unassigned.insert(t, Unassigned::new(l.state, lease));
                }
                return (Some(released), None);
            }
        }
        // Release of unassigned Grant, make eligible for activation immediately.
        if let Some(u) = self.unassigned.get(&t).cloned() {
            if u.state == GrantState::Active {
                self.unassigned
                    .insert(t, Unassigned::new(GrantState::Active, now));
            }
        }
        (None, None)
    }

    /// `Extend` extends the worker lease and thereby the expiration of any Active or Allocated
    /// grants.
    pub fn extend(&mut self, id: &K, expiration: DateTime<Utc>) -> Option<WorkerInfo<K, V>> {
        if let Some(w) = self.workers.get_mut(id) {
            if w.info.state != WorkerState::Detached {
                w.info.lease = expiration;
                return Some(w.info.clone());
            }
        }
        None
    }

    /// `Modify` changes a Grant's Modifier value. Returns `false` if invalid change or Grant
    /// does not exist.
    pub fn modify(&mut self, id: &K, grant: Grant<T, K>) -> bool {
        let w = match self.workers.get_mut(id) {
            Some(w) => w,
            None => return false,
        };
        match grant.modifier {
            GrantModifier::Loaded => {
                let ok = matches!(
                    w.live.get(&grant.unit),
                    Some(g) if g.grant == grant.id && g.state == GrantState::Allocated
                );
                if !ok {
                    return false;
                }
                if let Some(g) = w.live.get_mut(&grant.unit) {
                    g.modifier = grant.modifier;
                }
                true
            }
            GrantModifier::Unloaded => {
                let ok = matches!(
                    w.revoked.get(&grant.unit),
                    Some(g) if g.id == grant.id && g.state == GrantState::Revoked
                );
                if !ok {
                    return false;
                }
                if let Some(g) = w.revoked.get_mut(&grant.unit) {
                    g.modifier = grant.modifier;
                }
                true
            }
            GrantModifier::None => false,
        }
    }

    /// `Transition` returns, for a given Grant, the corresponding Allocated or Revoked Grant
    /// associated with it. Returns `(worker_id, counterpart)`.
    pub fn transition(&self, grant: &Grant<T, K>) -> Option<(K, Grant<T, K>)> {
        match grant.state {
            GrantState::Allocated => {
                for (id, w) in &self.workers {
                    if let Some(g) = w.revoked.get(&grant.unit) {
                        return Some((id.clone(), g.clone()));
                    }
                }
                None
            }
            GrantState::Revoked => {
                for (id, w) in &self.workers {
                    if let Some(g) = w.live.get(&grant.unit) {
                        return Some((id.clone(), w.to_grant(g)));
                    }
                }
                None
            }
            GrantState::Active => None,
        }
    }

    /// `Expire` expires any revoked and inactive grants and workers. If a Revoked grant or
    /// unassigned work expires, it promotes the Allocated counterpart to Active. Returns
    /// `(promoted, expired)`.
    pub fn expire(
        &mut self,
        now: DateTime<Utc>,
    ) -> (Vec<Grant<T, K>>, Vec<Grant<T, K>>) {
        let mut promoted: Vec<Grant<T, K>> = Vec::new();
        let mut expired: Vec<Grant<T, K>> = Vec::new();

        // (1) Expire revoked grants that have reached their expiration.
        let worker_ids: Vec<K> = self.workers.keys().cloned().collect();
        for wid in &worker_ids {
            let to_expire: Vec<(T, Grant<T, K>)> = {
                let w = self.workers.get(wid).unwrap();
                w.revoked
                    .iter()
                    .filter(|(_, g)| now >= g.expiration)
                    .map(|(t, g)| (t.clone(), g.clone()))
                    .collect()
            };
            for (t, g) in to_expire {
                expired.push(g);
                if let Some(p) = self.try_promote(&t, now) {
                    promoted.push(p);
                }
                self.workers.get_mut(wid).unwrap().revoked.remove(&t);
            }
        }

        // (2) Unassigned revoked work yields a promotion.
        let unassigned_expire: Vec<T> = self
            .unassigned
            .iter()
            .filter(|(_, u)| now >= u.activation && u.state == GrantState::Revoked)
            .map(|(t, _)| t.clone())
            .collect();
        for t in unassigned_expire {
            if let Some(g) = self.try_promote(&t, now) {
                promoted.push(g);
            }
            self.unassigned.remove(&t);
        }

        // (3) Detached workers with expired leases: expire their Active grants and prune.
        let detached_ids: Vec<K> = self
            .workers
            .iter()
            .filter(|(_, w)| w.info.state == WorkerState::Detached && now >= w.info.lease)
            .map(|(k, _)| k.clone())
            .collect();
        for wid in detached_ids {
            let has_live = {
                let w = self.workers.get(&wid).unwrap();
                !w.live.is_empty()
            };
            if has_live {
                let active_to_expire: Vec<(T, Live<T, W>)> = {
                    let w = self.workers.get(&wid).unwrap();
                    w.live
                        .iter()
                        .filter(|(_, l)| l.state == GrantState::Active)
                        .map(|(t, l)| (t.clone(), l.clone()))
                        .collect()
                    // CAVEAT: counterpart of a Revoked grant must not expire earlier than the
                    // revoked grant itself. If the lease is short, we delay the expiration here.
                };
                for (t, l) in active_to_expire {
                    let g = {
                        let w = self.workers.get(&wid).unwrap();
                        w.to_grant(&l)
                    };
                    expired.push(g);
                    let lease = {
                        let w = self.workers.get_mut(&wid).unwrap();
                        w.live.remove(&t);
                        w.load.load -= l.work.load;
                        if let Some(pp) = w.place.remove(&l.work.unit) {
                            w.load.place -= pp;
                        }
                        w.info.lease
                    };
                    self.live.remove(&t);
                    self.unassigned
                        .insert(t, Unassigned::new(GrantState::Active, lease));
                }
                self.recompute_worker_colo(&wid);
            }

            let should_remove = {
                let w = self.workers.get(&wid).unwrap();
                w.live.is_empty() && w.revoked.is_empty()
            };
            if should_remove {
                self.workers.remove(&wid);
            }
            // else: waiting for some revoked grants to expire
        }

        (promoted, expired)
    }

    fn try_promote(&mut self, t: &T, now: DateTime<Utc>) -> Option<Grant<T, K>> {
        if let Some(wid) = self.live.get(t).cloned() {
            let promoted = {
                let w = self.workers.get_mut(&wid)?;
                match w.live.get_mut(t) {
                    Some(l) if l.state == GrantState::Allocated => {
                        l.state = GrantState::Active;
                        let l_clone = l.clone();
                        Some(w.to_grant(&l_clone))
                    }
                    _ => None,
                }
            };
            return promoted;
        }
        if let Some(u) = self.unassigned.get(t).cloned() {
            if u.state == GrantState::Allocated {
                self.unassigned
                    .insert(t.clone(), Unassigned::new(GrantState::Active, now));
            }
        }
        None
    }

    /// `Allocate` assigns all ready, unassigned work. It does not move or expire any assigned
    /// work. Returns new grants with worker lease expiration times.
    pub fn allocate(&mut self, now: DateTime<Utc>) -> Vec<Grant<T, K>> {
        if self.workers.is_empty() || self.unassigned.is_empty() {
            return Vec::new();
        }

        let mut ret: Vec<Grant<T, K>> = Vec::new();

        // (1) Build assignable heap (ordered by highest load first). Mirrors Go's `pending.Less`.
        let mut assignable: Heap<(Load, Work<T, W>, GrantState)> =
            Heap::new(|a: &(Load, Work<T, W>, GrantState), b: &(Load, Work<T, W>, GrantState)| {
                // `pending.Less` returns true when p.work.Load > o.work.Load (highest first).
                a.0 > b.0
            });

        for (t, u) in self.unassigned.iter() {
            if now < u.activation || u.state == GrantState::Revoked {
                continue;
            }
            let work = match self.work.get(t) {
                Some(w) => w.clone(),
                None => continue,
            };
            assignable.push((work.load, work, u.state));
        }

        if assignable.is_empty() {
            return ret;
        }

        // (2) Workers heap ordered by ascending total load (tie-break: ascending live count).
        // We snapshot (k, total, live_count) at push time.
        let mut workers: Heap<(i64, usize, K)> =
            Heap::new(|a: &(i64, usize, K), b: &(i64, usize, K)| {
                if a.0 != b.0 {
                    return a.0 < b.0;
                }
                a.1 < b.1
            });
        for (k, w) in self.workers.iter() {
            if w.info.state == WorkerState::Attached {
                workers.push((w.load.total().0, w.live.len(), k.clone()));
            }
        }
        if workers.is_empty() {
            return ret;
        }

        while !assignable.is_empty() {
            let (_, work, state) = assignable.pop().unwrap();
            if let Some(g) = self.try_allocate(&work, state, &mut workers, now) {
                self.unassigned.remove(&work.unit);
                ret.push(g);
            }
        }

        ret
    }

    fn try_allocate(
        &mut self,
        work: &Work<T, W>,
        state: GrantState,
        workers: &mut Heap<(i64, usize, K)>,
        now: DateTime<Utc>,
    ) -> Option<Grant<T, K>> {
        // Best candidate: (worker_id, diff) where diff.Total() is minimized.
        let mut best: Option<(K, AdjustedLoad)> = None;
        let mut buffer: Vec<K> = Vec::new();

        // (a) Find best place for work; assign early if possible.
        while !workers.is_empty() {
            let (_, _, wid) = workers.pop().unwrap();
            buffer.push(wid.clone());

            let w = match self.workers.get(&wid) {
                Some(w) => w,
                None => continue,
            };
            if w.grant(&work.unit).is_some() {
                continue;
            }
            if !w.has_capacity(work.load) {
                continue;
            }
            let instance = w.info.instance.clone();
            let place_load = match self.place.try_place(&instance, work) {
                Some(l) => l,
                None => continue,
            };
            // Colocation with `work` added.
            let live_with = {
                let w = self.workers.get(&wid).unwrap();
                w.live_with(&[work.clone()])
            };
            let (colo_total, colo_per_unit) = self.colo.colocate(&instance, &live_with);
            let w_colo_load = self.workers.get(&wid).unwrap().load.colo;

            let diff = AdjustedLoad {
                load: work.load,
                place: place_load,
                colo: colo_total - w_colo_load,
            };
            let is_better = match &best {
                None => true,
                Some((best_k, best_diff)) => {
                    let a = diff.total();
                    let b = best_diff.total();
                    if a != b {
                        a < b
                    } else {
                        // Tie-breaker: mirror worker.Less.
                        let aw = self.workers.get(&wid).unwrap();
                        let bw = self.workers.get(best_k).unwrap();
                        aw.less(bw)
                    }
                }
            };
            if is_better {
                best = Some((wid.clone(), diff));
            }

            let m_unit_zero = colo_per_unit.get(&work.unit).copied().unwrap_or(Load::ZERO);
            let zero_penalty =
                diff.place.0 == 0 && diff.colo.0 <= 0 && m_unit_zero.0 == 0;
            if zero_penalty {
                break;
            }
        }

        // (b) Assign work to the best candidate.
        let ret = if let Some((wid, _diff)) = &best {
            let lease = self.workers.get(wid).unwrap().info.lease;
            let fresh_id = self.new_grant_id();
            let fresh = Grant::new(
                fresh_id,
                state,
                GrantModifier::None,
                work.unit.clone(),
                wid.clone(),
                now,
                lease,
            );
            let fresh_clone = fresh.clone();
            if self.try_assign(wid, fresh) {
                self.recompute_worker_colo(wid);
                Some(fresh_clone)
            } else {
                None
            }
        } else {
            None
        };

        // (c) Restore worker heap. The best candidate worker will sort with updated values.
        for wid in buffer {
            if let Some(w) = self.workers.get(&wid) {
                workers.push((w.load.total().0, w.live.len(), wid));
            }
        }

        ret
    }

    /// `LoadBalance` attempts to make a move that improves total adjusted load, or worker load
    /// balance as a secondary concern. Returns `(move, diff)` if successful.
    pub fn load_balance(
        &mut self,
        now: DateTime<Utc>,
        ignore: &std::collections::HashSet<T>,
    ) -> Option<(Move<T, K>, AdjustedLoad)> {
        // (1) Attached workers.
        let worker_ids: Vec<K> = self
            .workers
            .iter()
            .filter(|(_, w)| w.info.state == WorkerState::Attached)
            .map(|(k, _)| k.clone())
            .collect();

        if worker_ids.len() < 2 || self.work.is_empty() {
            return None;
        }

        let slack = Load(ceil_div(self.load.0, self.work.len() as i64));
        let expected = Load(ceil_div(self.load.0, worker_ids.len() as i64));
        let cutoff = expected + slack;

        // (2) Build movable heap ordered by penalized.Less.
        let mut movable: Heap<Penalized<T, W, K>> = Heap::new(|a: &Penalized<T, W, K>, b: &Penalized<T, W, K>| {
            // place DESC, colo DESC, load DESC, worker_total_load DESC, live_count DESC
            if a.load.place != b.load.place {
                return a.load.place > b.load.place;
            }
            if a.load.colo != b.load.colo {
                return a.load.colo > b.load.colo;
            }
            if a.load.load != b.load.load {
                return a.load.load > b.load.load;
            }
            if a.worker_load != b.worker_load {
                return a.worker_load > b.worker_load;
            }
            a.worker_live_count > b.worker_live_count
        });

        // overload[wid] = max(worker.load.load - cutoff, 0)
        let mut overload: HashMap<K, Load> = HashMap::new();
        for wid in &worker_ids {
            let w = self.workers.get(wid).unwrap();
            let ol = if w.load.load > cutoff {
                w.load.load - cutoff
            } else {
                Load::ZERO
            };
            overload.insert(wid.clone(), ol);
        }

        for wid in &worker_ids {
            let w = self.workers.get(wid).unwrap();
            let wol = overload.get(wid).copied().unwrap_or(Load::ZERO);
            for (t, l) in w.live.iter() {
                if l.state != GrantState::Active {
                    continue;
                }
                if ignore.contains(t) {
                    continue;
                }
                let denom = if w.load.load.0 == 0 { 1 } else { w.load.load.0 };
                let load = AdjustedLoad {
                    load: Load((wol.0 * l.work.load.0) / denom),
                    place: w.place.get(t).copied().unwrap_or(Load::ZERO),
                    colo: w.colo.get(t).copied().unwrap_or(Load::ZERO),
                };
                if load.total().0 > 0 {
                    movable.push(Penalized {
                        worker_id: wid.clone(),
                        worker_load: w.load.total(),
                        worker_live_count: w.live.len(),
                        unit: t.clone(),
                        grant: l.clone(),
                        load,
                    });
                }
            }
        }

        // (3) Evaluate a move for each penalized unit.
        while !movable.is_empty() {
            let next = movable.pop().unwrap();
            let src_id = next.worker_id.clone();
            let work = next.grant.work.clone();

            let bonus = if !self.colo.is_empty() {
                let src = self.workers.get(&src_id).unwrap();
                let lw = src.live_without(&[work.unit.clone()]);
                let (new_src_colo, _) = self.colo.colocate(&src.info.instance, &lw);
                src.load.colo - new_src_colo
            } else {
                Load::ZERO
            };

            // (a) Find penalty-improving move.
            let mut best: Option<(K, AdjustedLoad)> = None;
            for cand_id in &worker_ids {
                if cand_id == &src_id {
                    continue;
                }
                let (diff, instance_clone, live_with) = {
                    let cand = self.workers.get(cand_id).unwrap();
                    if !cand.has_capacity(work.load) {
                        continue;
                    }
                    let intrin = cand.load.load + work.load;
                    let place = match self.place.try_place(&cand.info.instance, &work) {
                        Some(p) => p,
                        None => continue,
                    };
                    let load_diff_num = if intrin > cutoff {
                        (intrin - cutoff).0 * work.load.0
                    } else {
                        0
                    };
                    let load_diff = Load(load_diff_num / intrin.0) - next.load.load;
                    let diff = AdjustedLoad {
                        load: load_diff,
                        place: place - next.load.place,
                        colo: Load::ZERO,
                    };
                    (diff, cand.info.instance.clone(), cand.live_with(&[work.clone()]))
                };
                let mut diff = diff;
                if !self.colo.is_empty() {
                    let (colo_cand, _) = self.colo.colocate(&instance_clone, &live_with);
                    let cand_colo_load = self.workers.get(cand_id).unwrap().load.colo;
                    diff.colo = colo_cand - cand_colo_load - bonus;
                }
                if diff.total().0 >= 0 {
                    continue;
                }
                let is_better = match &best {
                    None => true,
                    Some((best_k, best_diff)) => {
                        let a = diff.total();
                        let b = best_diff.total();
                        if a != b {
                            a < b
                        } else {
                            let aw = self.workers.get(cand_id).unwrap();
                            let bw = self.workers.get(best_k).unwrap();
                            aw.less(bw)
                        }
                    }
                };
                if is_better {
                    best = Some((cand_id.clone(), diff));
                }
            }

            if let Some((dest_id, diff)) = best {
                let mv = self.do_move(&src_id, next.grant, &dest_id, now);
                return Some((mv, diff));
            }
        }

        // (4) Find underloaded workers whose intrinsic load is below average.
        let mut underloaded: Heap<(i64, usize, K)> =
            Heap::new(|a: &(i64, usize, K), b: &(i64, usize, K)| {
                if a.0 != b.0 {
                    return a.0 < b.0;
                }
                a.1 < b.1
            });
        for wid in &worker_ids {
            let w = self.workers.get(wid).unwrap();
            if w.full_capacity() {
                continue;
            }
            if w.load.load < expected {
                underloaded.push((w.load.total().0, w.live.len(), wid.clone()));
            }
        }
        if underloaded.is_empty() {
            return None;
        }

        // (5) Sort workers by total load descending for source selection.
        let mut src_sorted: Vec<K> = worker_ids.clone();
        src_sorted.sort_by(|a, b| {
            let aw = self.workers.get(a).unwrap().load.total().0;
            let bw = self.workers.get(b).unwrap().load.total().0;
            bw.cmp(&aw)
        });

        while !underloaded.is_empty() {
            let (_, _, des_id) = underloaded.pop().unwrap();
            for src_id in &src_sorted {
                if src_id == &des_id {
                    continue;
                }
                let live_list: Vec<(T, Live<T, W>)> = {
                    let src = self.workers.get(src_id).unwrap();
                    src.live
                        .iter()
                        .map(|(t, l)| (t.clone(), l.clone()))
                        .collect()
                };
                for (t, l) in live_list {
                    if l.state != GrantState::Active {
                        continue;
                    }
                    if ignore.contains(&t) {
                        continue;
                    }
                    let (ok, placement, diff_base) = {
                        let des = self.workers.get(&des_id).unwrap();
                        let src = self.workers.get(src_id).unwrap();
                        if !des.has_capacity(l.work.load) {
                            (false, Load::ZERO, Load::ZERO)
                        } else if des.load.load + l.work.load > cutoff {
                            (false, Load::ZERO, Load::ZERO)
                        } else if src.load.load - des.load.load < Load(2) * l.work.load {
                            (false, Load::ZERO, Load::ZERO)
                        } else {
                            match self.place.try_place(&des.info.instance, &l.work) {
                                Some(p) => {
                                    let src_place = src.place.get(&t).copied().unwrap_or(Load::ZERO);
                                    (true, p, p - src_place)
                                }
                                None => (false, Load::ZERO, Load::ZERO),
                            }
                        }
                    };
                    if !ok {
                        continue;
                    }
                    let _ = placement;
                    let mut diff = AdjustedLoad {
                        load: Load::ZERO,
                        place: diff_base,
                        colo: Load::ZERO,
                    };
                    if !self.colo.is_empty() {
                        let src = self.workers.get(src_id).unwrap();
                        let des = self.workers.get(&des_id).unwrap();
                        let src_lw = src.live_without(&[t.clone()]);
                        let des_lw = des.live_with(&[l.work.clone()]);
                        let (new_src, _) = self.colo.colocate(&src.info.instance, &src_lw);
                        let (new_des, _) = self.colo.colocate(&des.info.instance, &des_lw);
                        let old = src.load.colo + des.load.colo;
                        diff.colo = new_src + new_des - old;
                    }
                    if diff.total().0 <= 0 {
                        let mv = self.do_move(src_id, l, &des_id, now);
                        return Some((mv, diff));
                    }
                }
            }
        }

        None
    }

    fn do_move(
        &mut self,
        from: &K,
        grant: Live<T, W>,
        to: &K,
        now: DateTime<Utc>,
    ) -> Move<T, K> {
        let work = grant.work.clone();
        let revoked = self.revoke_internal(from, now, grant);

        let to_lease = self.workers.get(to).unwrap().info.lease;
        let fresh_id = self.new_grant_id();
        let allocated = Grant::new(
            fresh_id,
            GrantState::Allocated,
            GrantModifier::None,
            work.unit.clone(),
            to.clone(),
            now,
            to_lease,
        );
        let allocated_clone = allocated.clone();
        if self.try_assign(to, allocated) {
            self.unassigned.remove(&work.unit);
        }
        Move {
            from: revoked,
            to: allocated_clone,
        }
    }

    /// `Load` returns the total intrinsic load and current assignments/penalties.
    pub fn load(&self) -> (Load, AdjustedLoad) {
        let mut ret = AdjustedLoad::default();
        for w in self.workers.values() {
            ret.load += w.load.load;
            ret.place += w.load.place;
            ret.colo += w.load.colo;
        }
        (self.load, ret)
    }

    pub fn load_by_worker(&self, id: &K) -> Option<AdjustedLoad> {
        self.workers.get(id).map(|w| w.load)
    }

    pub fn size(&self) -> usize {
        self.work.len()
    }

    fn new_grant_id(&mut self) -> GrantId {
        self.seqno += 1;
        GrantId(format!("{}:{}", self.id, self.seqno))
    }

    /// `Check` performs an internal consistency check. Debug only.
    pub fn check(&self) -> Result<(), String> {
        use std::collections::HashMap as HM;

        let mut grants_active: HM<T, Grant<T, K>> = HM::new();
        let mut grants_allocated: HM<T, Grant<T, K>> = HM::new();
        let mut grants_revoked: HM<T, Grant<T, K>> = HM::new();

        // (1) Grant integrity
        for (wid, w) in &self.workers {
            for l in w.live.values() {
                let g = w.to_grant(l);
                match l.state {
                    GrantState::Active => {
                        grants_active.insert(l.work.unit.clone(), g.clone());
                    }
                    GrantState::Allocated => {
                        grants_allocated.insert(l.work.unit.clone(), g.clone());
                    }
                    GrantState::Revoked => {
                        grants_revoked.insert(l.work.unit.clone(), g.clone());
                    }
                }
                match self.live.get(&l.work.unit) {
                    Some(k) if k == wid => {}
                    _ => return Err("missing grant index".into()),
                }
                if !self.work.contains_key(&l.work.unit) {
                    return Err("invalid work".into());
                }
            }
            for g in w.revoked.values() {
                grants_revoked.insert(g.unit.clone(), g.clone());
                if self.live.get(&g.unit) == Some(wid) {
                    return Err("invalid revoked grant index".into());
                }
                if !self.work.contains_key(&g.unit) {
                    return Err("invalid work".into());
                }
            }
        }
        for t in grants_active.keys() {
            if grants_allocated.contains_key(t) {
                return Err("conflicting grants (active/allocated)".into());
            }
            if grants_revoked.contains_key(t) {
                return Err("conflicting grants (active/revoked)".into());
            }
            if self.unassigned.contains_key(t) {
                return Err("bad unassigned for active grant".into());
            }
        }
        for t in grants_allocated.keys() {
            if !grants_revoked.contains_key(t) {
                match self.unassigned.get(t) {
                    None => return Err("missing counterpart grant for allocated".into()),
                    Some(u) if u.state != GrantState::Revoked => {
                        return Err("bad unassigned counterpart for allocated".into());
                    }
                    _ => {}
                }
            }
        }
        for t in grants_revoked.keys() {
            if !grants_allocated.contains_key(t) {
                match self.unassigned.get(t) {
                    None => return Err("missing counterpart grant for revoked".into()),
                    Some(u) if u.state != GrantState::Allocated => {
                        return Err("bad unassigned counterpart for revoked".into());
                    }
                    _ => {}
                }
            }
        }
        for t in self.unassigned.keys() {
            if grants_allocated.contains_key(t) && grants_revoked.contains_key(t) {
                return Err("bad unassigned: found both allocated and revoked".into());
            }
        }

        // (2) Incremental load
        for w in self.workers.values() {
            let mut load = AdjustedLoad::default();
            for l in w.live.values() {
                load.load += l.work.load;
            }
            for p in w.place.values() {
                load.place += *p;
            }
            for c in w.colo.values() {
                load.colo += *c;
            }
            if load != w.load {
                return Err(format!(
                    "inconsistent load: {} <> {}",
                    w.load, load
                ));
            }
        }

        // (3) All work accounted for
        for t in self.work.keys() {
            let live = self.live.contains_key(t);
            let unassigned = self.unassigned.contains_key(t);
            if !live && !unassigned {
                return Err("work neither live nor unassigned".into());
            }
        }
        Ok(())
    }
}

/// Internal helper: penalized entry used by `load_balance`'s primary heap.
#[derive(Clone)]
struct Penalized<T, W, K>
where
    T: Clone + Eq + std::hash::Hash,
    W: Clone,
    K: Clone + Eq + std::hash::Hash,
{
    worker_id: K,
    worker_load: Load,
    worker_live_count: usize,
    unit: T,
    grant: Live<T, W>,
    load: AdjustedLoad,
}

impl<T, W, K> fmt::Debug for Penalized<T, W, K>
where
    T: Clone + Eq + std::hash::Hash + fmt::Debug,
    W: Clone,
    K: Clone + Eq + std::hash::Hash + fmt::Debug,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Penalized")
            .field("unit", &self.unit)
            .field("load", &self.load)
            .finish()
    }
}
