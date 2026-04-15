//! Port of `pkg/allocation/rule.go`.
//!
//! Placement and colocation rules for the allocation engine.

use std::collections::HashMap;
use std::fmt;
use std::marker::PhantomData;

use crate::work::{Load, Work};
use crate::worker::Worker;

/// `Rule` is a unique allocation rule name. Informational only.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Rule(pub String);

impl Rule {
    pub fn new<S: Into<String>>(s: S) -> Self {
        Self(s.into())
    }
}

impl From<&str> for Rule {
    fn from(s: &str) -> Self {
        Rule(s.to_string())
    }
}

impl fmt::Display for Rule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// `LoadBalanceRule` is the built-in load balancing rule for even adjusted load on workers.
pub fn load_balance_rule() -> Rule {
    Rule::new("load-balance")
}

/// `Placement` is a rule that determines the additional load from assigning the given work to
/// the worker. Returns `None` if such an assignment is not valid. An optimal assignment has
/// zero extra load, excluding co-location factors.
pub trait Placement<T, W, K, V>: Send + Sync
where
    T: Clone + Eq + std::hash::Hash,
    W: Clone,
    K: Clone + Eq + std::hash::Hash,
    V: Clone,
{
    fn id(&self) -> Rule;
    fn try_place(&self, worker: &Worker<K, V>, work: &Work<T, W>) -> Option<Load>;
}

/// `Placements` is a list of placement rules.
pub struct Placements<T, W, K, V>
where
    T: Clone + Eq + std::hash::Hash,
    W: Clone,
    K: Clone + Eq + std::hash::Hash,
    V: Clone,
{
    pub list: Vec<Box<dyn Placement<T, W, K, V>>>,
}

impl<T, W, K, V> Placements<T, W, K, V>
where
    T: Clone + Eq + std::hash::Hash,
    W: Clone,
    K: Clone + Eq + std::hash::Hash,
    V: Clone,
{
    pub fn new(list: Vec<Box<dyn Placement<T, W, K, V>>>) -> Self {
        Self { list }
    }

    pub fn try_place(&self, worker: &Worker<K, V>, work: &Work<T, W>) -> Option<Load> {
        let mut ret = Load::ZERO;
        for rule in &self.list {
            match rule.try_place(worker, work) {
                None => return None,
                Some(load) => ret += load,
            }
        }
        Some(ret)
    }
}

/// `PredicateFn` is a (worker, work) predicate.
pub type PredicateFn<T, W, K, V> = Box<dyn Fn(&Worker<K, V>, &Work<T, W>) -> bool + Send + Sync>;

/// `fixed_predicate` returns a predicate that always returns the given value.
pub fn fixed_predicate<T, W, K, V>(v: bool) -> PredicateFn<T, W, K, V>
where
    T: Clone + Eq + std::hash::Hash + 'static,
    W: Clone + 'static,
    K: Clone + Eq + std::hash::Hash + 'static,
    V: Clone + 'static,
{
    Box::new(move |_w, _k| v)
}

pub struct Constraint<T, W, K, V>
where
    T: Clone + Eq + std::hash::Hash,
    W: Clone,
    K: Clone + Eq + std::hash::Hash,
    V: Clone,
{
    name: Rule,
    fn_: PredicateFn<T, W, K, V>,
    _phantom: PhantomData<(T, W, K, V)>,
}

impl<T, W, K, V> Placement<T, W, K, V> for Constraint<T, W, K, V>
where
    T: Clone + Eq + std::hash::Hash + Send + Sync,
    W: Clone + Send + Sync,
    K: Clone + Eq + std::hash::Hash + Send + Sync,
    V: Clone + Send + Sync,
{
    fn id(&self) -> Rule {
        self.name.clone()
    }

    fn try_place(&self, worker: &Worker<K, V>, work: &Work<T, W>) -> Option<Load> {
        if (self.fn_)(worker, work) {
            Some(Load::ZERO)
        } else {
            None
        }
    }
}

/// `new_constraint` returns a hard placement constraint based on a predicate. Predicate must
/// be deterministic.
pub fn new_constraint<T, W, K, V>(
    name: impl Into<Rule>,
    fn_: PredicateFn<T, W, K, V>,
) -> Box<dyn Placement<T, W, K, V>>
where
    T: Clone + Eq + std::hash::Hash + Send + Sync + 'static,
    W: Clone + Send + Sync + 'static,
    K: Clone + Eq + std::hash::Hash + Send + Sync + 'static,
    V: Clone + Send + Sync + 'static,
{
    Box::new(Constraint {
        name: name.into(),
        fn_,
        _phantom: PhantomData,
    })
}

pub struct Preference<T, W, K, V>
where
    T: Clone + Eq + std::hash::Hash,
    W: Clone,
    K: Clone + Eq + std::hash::Hash,
    V: Clone,
{
    name: Rule,
    penalty: Load,
    fn_: PredicateFn<T, W, K, V>,
    _phantom: PhantomData<(T, W, K, V)>,
}

impl<T, W, K, V> Placement<T, W, K, V> for Preference<T, W, K, V>
where
    T: Clone + Eq + std::hash::Hash + Send + Sync,
    W: Clone + Send + Sync,
    K: Clone + Eq + std::hash::Hash + Send + Sync,
    V: Clone + Send + Sync,
{
    fn id(&self) -> Rule {
        self.name.clone()
    }

    fn try_place(&self, worker: &Worker<K, V>, work: &Work<T, W>) -> Option<Load> {
        if (self.fn_)(worker, work) {
            Some(Load::ZERO)
        } else {
            Some(self.penalty)
        }
    }
}

/// `new_preference` returns a placement preference (soft constraint) based on a predicate.
/// Penalty is given if the predicate does not hold. Predicate must be deterministic.
pub fn new_preference<T, W, K, V>(
    name: impl Into<Rule>,
    penalty: Load,
    fn_: PredicateFn<T, W, K, V>,
) -> Box<dyn Placement<T, W, K, V>>
where
    T: Clone + Eq + std::hash::Hash + Send + Sync + 'static,
    W: Clone + Send + Sync + 'static,
    K: Clone + Eq + std::hash::Hash + Send + Sync + 'static,
    V: Clone + Send + Sync + 'static,
{
    Box::new(Preference {
        name: name.into(),
        penalty,
        fn_,
        _phantom: PhantomData,
    })
}

/// `Colocation` is a rule that determines the additional load from colocation of the given
/// work on a worker.
pub trait Colocation<T, W, K, V>: Send + Sync
where
    T: Clone + Eq + std::hash::Hash,
    W: Clone,
    K: Clone + Eq + std::hash::Hash,
    V: Clone,
{
    fn id(&self) -> Rule;
    fn colocate(&self, worker: &Worker<K, V>, work: &HashMap<T, Work<T, W>>) -> HashMap<T, Load>;
}

/// `Colocations` is a list of Colocation rules.
pub struct Colocations<T, W, K, V>
where
    T: Clone + Eq + std::hash::Hash,
    W: Clone,
    K: Clone + Eq + std::hash::Hash,
    V: Clone,
{
    pub list: Vec<Box<dyn Colocation<T, W, K, V>>>,
}

impl<T, W, K, V> Colocations<T, W, K, V>
where
    T: Clone + Eq + std::hash::Hash,
    W: Clone,
    K: Clone + Eq + std::hash::Hash,
    V: Clone,
{
    pub fn new(list: Vec<Box<dyn Colocation<T, W, K, V>>>) -> Self {
        Self { list }
    }

    /// Returns total colocation load, and per-unit breakdown.
    /// Note: Go returns `(0, nil)` when `work` is empty. We return `(0, empty map)` which is
    /// semantically equivalent for the callers that use the result map only.
    pub fn colocate(
        &self,
        worker: &Worker<K, V>,
        work: &HashMap<T, Work<T, W>>,
    ) -> (Load, HashMap<T, Load>) {
        if work.is_empty() {
            return (Load::ZERO, HashMap::new());
        }
        let mut sum = Load::ZERO;
        let mut ret: HashMap<T, Load> = HashMap::new();
        for rule in &self.list {
            for (k, v) in rule.colocate(worker, work) {
                sum += v;
                *ret.entry(k).or_insert(Load::ZERO) += v;
            }
        }
        (sum, ret)
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }
}
