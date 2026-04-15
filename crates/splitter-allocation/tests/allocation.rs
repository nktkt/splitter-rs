//! 100% faithful Rust port of `pkg/allocation/allocation_test.go`.
//!
//! Each Go sub-test (`synctestx.Run(t, "name", …)`) is translated to an `#[test]` function
//! named `test_<name>`. Time values are captured once per test to mimic the synctestx
//! synthetic clock; `time.Sleep` becomes explicit date arithmetic.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Duration, TimeZone, Utc};

use splitter_allocation::location::Location;
use splitter_allocation::{
    new_constraint, new_preference, AdjustedLoad, Allocation, Assignments, Colocation, Grant,
    GrantId, GrantModifier, GrantState, Load, Move, Placement, Work, Worker, WorkerState,
    NO_CAPACITY_LIMIT,
};

type AllocS = Allocation<String, Location, String, Location>;

fn us() -> Location {
    Location::with_region("us")
}
fn eu() -> Location {
    Location::with_region("eu")
}
fn jp() -> Location {
    Location::with_region("jp")
}

fn epoch() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2024, 1, 1, 0, 0, 0).unwrap()
}

fn work_str(unit: &str, load: i64, data: Location) -> Work<String, Location> {
    Work::new(unit.to_string(), data, Load(load))
}

fn worker_str(id: &str, data: Location) -> Worker<String, Location> {
    Worker::new(id.to_string(), data)
}

fn region_predicate() -> splitter_allocation::PredicateFn<String, Location, String, Location> {
    Box::new(|w: &Worker<String, Location>, k: &Work<String, Location>| {
        k.data.region.as_str() == "" || w.data.region == k.data.region
    })
}

/// Port of the test-local `regionBan` Placement.
struct RegionBan {
    region: String,
}

impl Placement<String, Location, String, Location> for RegionBan {
    fn id(&self) -> splitter_allocation::Rule {
        "region-ban".into()
    }
    fn try_place(
        &self,
        worker: &Worker<String, Location>,
        _work: &Work<String, Location>,
    ) -> Option<Load> {
        if worker.data.region.as_str() == self.region {
            None
        } else {
            Some(Load::ZERO)
        }
    }
}
fn new_region_ban(region: &str) -> Box<dyn Placement<String, Location, String, Location>> {
    Box::new(RegionBan {
        region: region.to_string(),
    })
}

fn default_work() -> Vec<Work<String, Location>> {
    vec![
        work_str("a", 20, us()),
        work_str("b", 10, us()),
        work_str("c", 10, eu()),
    ]
}

fn grant_map<T, K>(grants: &[Grant<T, K>]) -> HashMap<T, Grant<T, K>>
where
    T: Clone + Eq + std::hash::Hash,
    K: Clone + Eq + std::hash::Hash,
{
    grants
        .iter()
        .map(|g| (g.unit.clone(), g.clone()))
        .collect()
}

/// Port of the test's `loadBalanceIterations` helper.
fn load_balance_iterations(
    alloc: &mut AllocS,
    ignore: &HashSet<String>,
    num_itr: usize,
    now: DateTime<Utc>,
) -> Option<HashMap<String, AdjustedLoad>> {
    for _ in 0..num_itr {
        let (mv, _diff) = match alloc.load_balance(now, ignore) {
            Some(v) => v,
            None => return None,
        };
        // release to update grant state to active
        let (_released, promo) = alloc.release(mv.from.clone(), now);
        match promo {
            Some(p) => assert_eq!(p.state, GrantState::Active),
            None => panic!("failed to release {:?}", mv.from),
        }
    }
    if alloc.load_balance(now, ignore).is_some() {
        return None;
    }
    let mut ret = HashMap::new();
    for w in alloc.workers() {
        let load = alloc.load_by_worker(&w.instance.id).unwrap();
        ret.insert(w.instance.id.clone(), load);
    }
    Some(ret)
}

fn intrinsic_loads(loads: &HashMap<String, AdjustedLoad>, keys: &[&str]) -> Vec<Load> {
    keys.iter()
        .filter_map(|k| loads.get(*k).map(|v| v.load))
        .collect()
}

fn same_multiset(a: &[Load], b: &[Load]) -> bool {
    let mut va: Vec<i64> = a.iter().map(|x| x.0).collect();
    let mut vb: Vec<i64> = b.iter().map(|x| x.0).collect();
    va.sort();
    vb.sort();
    va == vb
}

// ---- Tests ----

#[test]
fn test_empty() {
    let now = epoch();
    let mut alloc: AllocS = Allocation::new("id", Vec::new(), Vec::new(), Vec::new(), now);
    assert_eq!(alloc.work().len(), 0);
    assert_eq!(alloc.workers().len(), 0);
    alloc.check().unwrap();

    let grants = alloc.allocate(now);
    assert_eq!(grants.len(), 0);
    alloc.check().unwrap();

    let assignments = alloc
        .attach(
            worker_str("foo", us()),
            NO_CAPACITY_LIMIT,
            now + Duration::minutes(1),
            Vec::new(),
        )
        .expect("attach");
    assert_eq!(assignments.active.len(), 0);
    assert_eq!(assignments.allocated.len(), 0);
    assert_eq!(assignments.revoked.len(), 0);
    alloc.check().unwrap();

    let grants = alloc.allocate(now);
    assert_eq!(grants.len(), 0);
}

#[test]
fn test_attach() {
    let now = epoch();
    let mut alloc: AllocS =
        Allocation::new("id", Vec::new(), Vec::new(), default_work(), now);
    assert_eq!(alloc.work().len(), 3);

    // (1) Attach with external existing grant. Bad grants are ignored.
    let foo = worker_str("foo", us());
    let lease = now + Duration::minutes(1);

    let old = Grant::new(
        GrantId::new("old:42"),
        GrantState::Active,
        GrantModifier::None,
        "c".to_string(),
        foo.id.clone(),
        now - Duration::hours(1),
        now - Duration::seconds(1),
    );
    let bad = Grant::new(
        GrantId::new("old:1"),
        GrantState::Active,
        GrantModifier::None,
        "bad".to_string(),
        foo.id.clone(),
        now - Duration::hours(1),
        now - Duration::seconds(1),
    );

    let initial = alloc
        .attach(foo.clone(), NO_CAPACITY_LIMIT, lease, vec![old.clone(), bad.clone()])
        .expect("attach");
    assert_eq!(initial.active.len(), 1);
    assert_eq!(initial.active[0].id, old.id);
    assert_eq!(initial.active[0].state, GrantState::Active);
    assert_eq!(initial.active[0].unit, old.unit);
    assert_eq!(initial.active[0].assigned, old.assigned);
    assert_eq!(initial.active[0].expiration, lease);
    alloc.check().unwrap();

    let re = alloc.attach(foo.clone(), NO_CAPACITY_LIMIT, lease, Vec::new());
    assert!(re.is_none()); // already attached
    alloc.check().unwrap();

    // (2) Allocate with attached worker
    let grants = alloc.allocate(now);
    assert_eq!(grants.len(), 2);
    alloc.check().unwrap();
    for g in &grants {
        assert_eq!(g.state, GrantState::Active);
        assert_eq!(g.worker, foo.id);
        assert_eq!(g.assigned, now);
        assert_eq!(g.expiration, lease);
    }
    let m = grant_map(&grants);
    assert_eq!(m.len(), 2);

    let assignments = alloc.assigned(&foo.id);
    assert_eq!(assignments.active.len(), 3);

    // (3) Detach
    assert!(alloc.detach(&foo.id));
    alloc.check().unwrap();
    assert!(!alloc.detach(&foo.id));
    alloc.check().unwrap();

    let assignments = alloc.assigned(&foo.id);
    assert_eq!(assignments.active.len(), 3);

    // (4) Re-attach 10s later restores old state, regardless of grants passed
    let now2 = now + Duration::seconds(10);
    let lease2min = now2 + Duration::minutes(2);
    let regrants = alloc
        .attach(
            foo,
            NO_CAPACITY_LIMIT,
            lease2min,
            vec![m.get("a").unwrap().clone(), bad],
        )
        .expect("re-attach");
    assert_eq!(regrants.active.len(), 3);
    assert_eq!(regrants.revoked.len(), 0);
    alloc.check().unwrap();
}

#[test]
fn test_suspend() {
    let now = epoch();
    let mut alloc: AllocS =
        Allocation::new("id", Vec::new(), Vec::new(), default_work(), now);
    assert_eq!(alloc.work().len(), 3);

    let us1 = worker_str("us1", us());
    alloc
        .attach(us1.clone(), NO_CAPACITY_LIMIT, now + Duration::minutes(1), Vec::new())
        .expect("attach");
    alloc.check().unwrap();

    let info = alloc.suspend(&us1.id).unwrap();
    assert_eq!(info.state, WorkerState::Suspended);
    alloc.check().unwrap();

    let grants = alloc.allocate(now);
    assert_eq!(grants.len(), 0);
    alloc.check().unwrap();
}

#[test]
fn test_allocate_capacity() {
    let now = epoch();
    let mut alloc: AllocS =
        Allocation::new("id", Vec::new(), Vec::new(), default_work(), now);
    assert_eq!(alloc.work().len(), 3);
    let lease = now + Duration::minutes(1);

    let w1 = worker_str("w1", us());
    let w2 = worker_str("w2", us());
    let w3 = worker_str("w3", us());
    let w4 = worker_str("w4", us());

    alloc.attach(w1, Load(10), lease, Vec::new()).expect("w1");
    let grants = alloc.allocate(now);
    assert_eq!(grants.len(), 1);

    alloc.attach(w2, Load(10), lease, Vec::new()).expect("w2");
    let grants = alloc.allocate(now);
    assert_eq!(grants.len(), 1);

    alloc.attach(w3, Load(10), lease, Vec::new()).expect("w3");
    let grants = alloc.allocate(now);
    assert_eq!(grants.len(), 0);

    alloc
        .attach(w4, NO_CAPACITY_LIMIT, lease, Vec::new())
        .expect("w4");
    let grants = alloc.allocate(now);
    assert_eq!(grants.len(), 1);
}

#[test]
fn test_allocate_constraints() {
    let now = epoch();
    let region = new_constraint("region-affinity", region_predicate());
    let mut alloc: AllocS =
        Allocation::new("id", vec![region], Vec::new(), default_work(), now);
    assert_eq!(alloc.work().len(), 3);
    let lease = now + Duration::minutes(1);

    let us1 = worker_str("us1", us());
    let eu1 = worker_str("eu1", eu());

    alloc.attach(us1.clone(), NO_CAPACITY_LIMIT, lease, Vec::new()).expect("us1");
    let grants = alloc.allocate(now);
    assert_eq!(grants.len(), 2);
    let m = grant_map(&grants);
    assert_eq!(m.get("a").unwrap().worker, us1.id);
    assert_eq!(m.get("b").unwrap().worker, us1.id);

    alloc.attach(eu1.clone(), NO_CAPACITY_LIMIT, lease, Vec::new()).expect("eu1");
    let grants = alloc.allocate(now);
    assert_eq!(grants.len(), 1);
    let m = grant_map(&grants);
    assert_eq!(m.get("c").unwrap().worker, eu1.id);
}

#[test]
fn test_allocate_region_affinity() {
    let now = epoch();
    let region = new_preference("region-affinity", Load(5), region_predicate());
    let mut alloc: AllocS =
        Allocation::new("id", vec![region], Vec::new(), default_work(), now);
    assert_eq!(alloc.work().len(), 3);
    let lease = now + Duration::minutes(1);

    let us1 = worker_str("us1", us());
    let eu1 = worker_str("eu1", eu());
    let jp1 = worker_str("jp1", jp());

    // NOTE: Go passes `time.Now()` (the then-current time) as the lease for us1 in step (1).
    // We mirror with `now`.
    alloc.attach(us1.clone(), NO_CAPACITY_LIMIT, now, Vec::new()).expect("us1");
    alloc.attach(eu1.clone(), NO_CAPACITY_LIMIT, lease, Vec::new()).expect("eu1");
    alloc.attach(jp1.clone(), NO_CAPACITY_LIMIT, lease, Vec::new()).expect("jp1");

    let grants = alloc.allocate(now);
    assert_eq!(grants.len(), 3);
    let m = grant_map(&grants);
    assert_eq!(m.get("a").unwrap().worker, us1.id);
    assert_eq!(m.get("b").unwrap().worker, us1.id);
    assert_eq!(m.get("c").unwrap().worker, eu1.id);

    // (2) Detach us1; grants expire; re-allocate.
    assert!(alloc.detach(&us1.id));
    alloc.check().unwrap();

    let now2 = now + Duration::seconds(1);
    let (promo, expired) = alloc.expire(now2);
    assert_eq!(promo.len(), 0);
    assert_eq!(expired.len(), 2);
    alloc.check().unwrap();

    let grants = alloc.allocate(now2);
    assert_eq!(grants.len(), 2);
    alloc.check().unwrap();
    let m = grant_map(&grants);
    assert_eq!(m.get("a").unwrap().worker, jp1.id);
    assert_eq!(m.get("b").unwrap().worker, eu1.id);
}

#[test]
fn test_revoke() {
    let now = epoch();
    let mut alloc: AllocS =
        Allocation::new("id", Vec::new(), Vec::new(), default_work(), now);
    assert_eq!(alloc.work().len(), 3);
    let lease = now + Duration::minutes(1);

    let us1 = worker_str("us1", us());
    let us2 = worker_str("us2", us());

    alloc.attach(us1.clone(), NO_CAPACITY_LIMIT, lease, Vec::new()).expect("us1");
    let grants = alloc.allocate(now);
    assert_eq!(grants.len(), 3);
    alloc.check().unwrap();

    let revoked = alloc
        .revoke(&us1.id, now, vec![grants[0].clone()])
        .expect("revoke");
    assert_eq!(revoked.len(), 1);
    assert_eq!(revoked[0].worker, us1.id);
    assert_eq!(revoked[0].unit, grants[0].unit);
    assert_eq!(revoked[0].state, GrantState::Revoked);
    alloc.check().unwrap();

    let grants2 = alloc.allocate(now);
    assert_eq!(grants2.len(), 0);
    alloc.check().unwrap();

    alloc.attach(us2.clone(), NO_CAPACITY_LIMIT, lease, Vec::new()).expect("us2");
    let grants3 = alloc.allocate(now);
    assert_eq!(grants3.len(), 1);
    assert_eq!(grants3[0].worker, us2.id);
    assert_eq!(grants3[0].state, GrantState::Allocated);
    alloc.check().unwrap();

    let (released, promo) = alloc.release(revoked[0].clone(), now);
    assert!(released.is_some());
    let released = released.unwrap();
    assert_eq!(released.id, revoked[0].id);
    let promo = promo.expect("promo");
    assert_eq!(promo.id, grants3[0].id);
    assert_eq!(promo.worker, us2.id);
    assert_eq!(promo.unit, grants3[0].unit);
    assert_eq!(promo.state, GrantState::Active);
    alloc.check().unwrap();
}

#[test]
fn test_attach_with_revoked() {
    let now = epoch();
    let mut alloc: AllocS =
        Allocation::new("id", Vec::new(), Vec::new(), default_work(), now);
    assert_eq!(alloc.work().len(), 3);

    let lease = now + Duration::minutes(1);
    let us1 = worker_str("us1", us());

    let allocated = Grant::new(
        GrantId::new("allocated"),
        GrantState::Allocated,
        GrantModifier::None,
        "a".to_string(),
        us1.id.clone(),
        now - Duration::hours(1),
        now - Duration::seconds(1),
    );

    let attached = alloc
        .attach(us1, NO_CAPACITY_LIMIT, lease, vec![allocated.clone()])
        .expect("attach");
    assert_eq!(attached.allocated.len(), 1);
    assert_eq!(attached.allocated[0].id, allocated.id);
    assert_eq!(attached.active.len(), 0);
    assert_eq!(attached.revoked.len(), 0);

    let mut grants = alloc.allocate(now);
    assert_eq!(grants.len(), 2);
    alloc.check().unwrap();
    grants.sort_by(|a, b| a.unit.cmp(&b.unit));
    assert_eq!(grants[0].unit, "b");
    assert_eq!(grants[1].unit, "c");
    alloc.check().unwrap();

    let (promoted, expired) = alloc.expire(lease - Duration::seconds(1));
    assert_eq!(promoted.len(), 1);
    assert_eq!(expired.len(), 0);
    assert_eq!(promoted[0].id, allocated.id);
    assert_eq!(promoted[0].state, GrantState::Active);
    alloc.check().unwrap();
}

#[test]
fn test_update_change_work() {
    let now = epoch();
    let mut alloc: AllocS =
        Allocation::new("id", Vec::new(), Vec::new(), default_work(), now);
    assert_eq!(alloc.work().len(), 3);
    let lease = now + Duration::minutes(1);

    let us1 = worker_str("us1", us());
    let us2 = worker_str("us2", us());
    alloc.attach(us1, NO_CAPACITY_LIMIT, lease, Vec::new()).expect("us1");
    alloc.attach(us2, NO_CAPACITY_LIMIT, lease, Vec::new()).expect("us2");

    let grants = alloc.allocate(now);
    assert_eq!(grants.len(), 3);
    alloc.check().unwrap();

    let m = grant_map(&grants);
    let worker_of_a = m.get("a").unwrap().worker.clone();
    alloc
        .revoke(&worker_of_a, now, vec![m.get("a").unwrap().clone()])
        .expect("revoke");

    let assignments_a = alloc.assigned(&worker_of_a);
    assert_eq!(assignments_a.active.len(), 0);
    assert_eq!(assignments_a.allocated.len(), 0);
    assert_eq!(assignments_a.revoked.len(), 1);

    let worker_of_b = m.get("b").unwrap().worker.clone();
    let assignments_b = alloc.assigned(&worker_of_b);
    assert_eq!(assignments_b.active.len(), 2);
    assert_eq!(assignments_b.allocated.len(), 0);
    assert_eq!(assignments_b.revoked.len(), 0);

    // (2) Update work to remove b and add d. Revoke status of a is preserved.
    let upd = vec![
        work_str("a", 20, us()),
        work_str("c", 10, eu()),
        work_str("d", 10, eu()),
    ];
    let now2 = now + Duration::seconds(1);
    let (mut alloc2, rejects) =
        Allocation::update(alloc, Vec::new(), Vec::new(), upd, now2);
    assert_eq!(rejects.len(), 1);
    assert_eq!(rejects[0].unit, "b");
    alloc2.check().unwrap();

    let assignments_a = alloc2.assigned(&worker_of_a);
    assert_eq!(assignments_a.active.len(), 0);
    assert_eq!(assignments_a.allocated.len(), 0);
    assert_eq!(assignments_a.revoked.len(), 1);

    let assignments_b = alloc2.assigned(&worker_of_b);
    assert_eq!(assignments_b.active.len(), 1);
    assert_eq!(assignments_b.allocated.len(), 0);
    assert_eq!(assignments_b.revoked.len(), 0);

    let grants = alloc2.allocate(now2);
    assert_eq!(grants.len(), 2);
    alloc2.check().unwrap();
    let m = grant_map(&grants);
    assert_eq!(m.get("d").unwrap().unit, "d");
    assert_eq!(m.get("d").unwrap().state, GrantState::Active);
    assert_eq!(m.get("a").unwrap().unit, "a");
    assert_eq!(m.get("a").unwrap().state, GrantState::Allocated);
}

#[test]
fn test_update_add_rules() {
    let now = epoch();
    let region = new_preference("region-affinity", Load(5), region_predicate());
    let mut alloc: AllocS =
        Allocation::new("id", vec![region], Vec::new(), default_work(), now);
    assert_eq!(alloc.work().len(), 3);
    let lease = now + Duration::minutes(1);

    let us_w = worker_str("us", us());
    let eu_w = worker_str("eu", eu());
    alloc.attach(us_w.clone(), NO_CAPACITY_LIMIT, lease, Vec::new()).expect("us");
    alloc.attach(eu_w.clone(), NO_CAPACITY_LIMIT, lease, Vec::new()).expect("eu");

    let grants = alloc.allocate(now);
    assert_eq!(grants.len(), 3);
    alloc.check().unwrap();
    assert_eq!(alloc.assigned(&us_w.id).active.len(), 2);
    assert_eq!(alloc.assigned(&eu_w.id).active.len(), 1);

    // (2) Update allocation to ban the eu region for workers.
    let now2 = now + Duration::seconds(1);
    let new_rules: Vec<Box<dyn Placement<String, Location, String, Location>>> = vec![
        new_preference("region-affinity", Load(5), region_predicate()),
        new_region_ban("eu"),
    ];
    let (mut alloc2, rejects) = Allocation::update(
        alloc,
        new_rules,
        Vec::new(),
        default_work(),
        now2 + Duration::seconds(10),
    );
    assert_eq!(rejects.len(), 1);
    assert_eq!(rejects[0].unit, "c");
    alloc2.check().unwrap();

    // Release rejected grant: should return (None, None).
    let (released, promo) = alloc2.release(rejects[0].clone(), now2);
    assert!(released.is_none());
    assert!(promo.is_none());

    let grants = alloc2.allocate(now2);
    assert_eq!(grants.len(), 1);
    alloc2.check().unwrap();
    assert_eq!(alloc2.assigned(&us_w.id).active.len(), 3);
    assert_eq!(alloc2.assigned(&eu_w.id).active.len(), 0);
}

#[test]
fn test_update_preserves_grant_modifier() {
    let now = epoch();
    let work = vec![work_str("a", 10, us()), work_str("b", 10, us())];
    let mut alloc: AllocS =
        Allocation::new("id", Vec::new(), Vec::new(), work.clone(), now);
    let lease = now + Duration::minutes(1);

    let w1 = worker_str("w1", us());
    let w2 = worker_str("w2", us());

    let active_grant = Grant::new(
        GrantId::new("test:1"),
        GrantState::Active,
        GrantModifier::Loaded,
        "a".to_string(),
        "w1".to_string(),
        now,
        lease,
    );
    alloc.attach(w1, NO_CAPACITY_LIMIT, lease, vec![active_grant]).expect("w1");

    let allocated_grant = Grant::new(
        GrantId::new("test:2"),
        GrantState::Allocated,
        GrantModifier::Loaded,
        "b".to_string(),
        "w2".to_string(),
        now,
        lease,
    );
    let revoked_grant = Grant::new(
        GrantId::new("test:3"),
        GrantState::Revoked,
        GrantModifier::None,
        "b".to_string(),
        "w1".to_string(),
        now,
        lease,
    );
    alloc.attach(w2, NO_CAPACITY_LIMIT, lease, vec![allocated_grant, revoked_grant]).expect("w2");

    let a1 = alloc.assigned(&"w1".to_string());
    assert_eq!(a1.active.len(), 1);
    assert_eq!(a1.active[0].modifier, GrantModifier::Loaded);

    let a2 = alloc.assigned(&"w2".to_string());
    assert_eq!(a2.allocated.len(), 1);
    assert_eq!(a2.allocated[0].modifier, GrantModifier::Loaded);

    let (alloc2, rejects) = Allocation::update(alloc, Vec::new(), Vec::new(), work, now);
    assert_eq!(rejects.len(), 0);

    let a1_after = alloc2.assigned(&"w1".to_string());
    assert_eq!(a1_after.active.len(), 1);
    assert_eq!(a1_after.active[0].modifier, GrantModifier::Loaded);

    let a2_after = alloc2.assigned(&"w2".to_string());
    assert_eq!(a2_after.allocated.len(), 1);
    assert_eq!(a2_after.allocated[0].modifier, GrantModifier::Loaded);
}

#[test]
fn test_load_balance_base_case_two_workers() {
    let now = epoch();
    let work = vec![work_str("1", 10, us()), work_str("2", 10, us())];
    let mut alloc: AllocS = Allocation::new("id", Vec::new(), Vec::new(), work, now);
    let lease = now + Duration::minutes(1);

    let w1 = worker_str("w1", us());
    let w2 = worker_str("w2", us());

    alloc.attach(w1.clone(), NO_CAPACITY_LIMIT, lease, Vec::new()).expect("w1");
    let grants = alloc.allocate(now);
    assert_eq!(grants.len(), 2);
    let m = grant_map(&grants);
    assert_eq!(m.get("1").unwrap().worker, w1.id);
    assert_eq!(m.get("2").unwrap().worker, w1.id);

    alloc.attach(w2.clone(), NO_CAPACITY_LIMIT, lease, Vec::new()).expect("w2");
    let grants = alloc.allocate(now);
    assert_eq!(grants.len(), 0);

    let (mv, _diff) = alloc.load_balance(now, &HashSet::new()).expect("lb");
    assert_eq!(mv.from.worker, w1.id);
    assert_eq!(mv.from.state, GrantState::Revoked);
    assert_eq!(mv.to.worker, w2.id);
    assert_eq!(mv.to.state, GrantState::Allocated);
    alloc.check().unwrap();

    assert!(alloc.load_balance(now, &HashSet::new()).is_none());
}

#[test]
fn test_load_balance_canary_capacity_limit() {
    let now = epoch();
    let mut work: Vec<Work<String, Location>> = (1..=16)
        .map(|i| work_str(&i.to_string(), 10, us()))
        .collect();
    work.push(work_str("leader", 50, us()));
    let mut alloc: AllocS = Allocation::new("id", Vec::new(), Vec::new(), work, now);
    let lease = now + Duration::minutes(1);

    for name in ["w1", "w2", "w3", "w4", "w5"] {
        alloc
            .attach(worker_str(name, us()), NO_CAPACITY_LIMIT, lease, Vec::new())
            .expect(name);
    }
    let grants = alloc.allocate(now);
    assert_eq!(grants.len(), 17);
    let w_loads: Vec<Load> = ["w1", "w2", "w3", "w4", "w5"]
        .iter()
        .map(|id| alloc.load_by_worker(&id.to_string()).unwrap().load)
        .collect();
    assert!(same_multiset(
        &w_loads,
        &[Load(50), Load(40), Load(40), Load(40), Load(40)]
    ));

    alloc.attach(worker_str("c", us()), Load(10), lease, Vec::new()).expect("c");
    alloc.attach(worker_str("b", us()), Load(10), lease, Vec::new()).expect("b");

    let loads = load_balance_iterations(&mut alloc, &HashSet::new(), 2, now).expect("lb");
    assert!(same_multiset(
        &intrinsic_loads(&loads, &["w1", "w2", "w3", "w4", "w5"]),
        &[Load(50), Load(40), Load(40), Load(30), Load(30)]
    ));
    assert!(same_multiset(
        &intrinsic_loads(&loads, &["c", "b"]),
        &[Load(10), Load(10)]
    ));
}

#[test]
fn test_load_balance_skew_two_workers() {
    let now = epoch();
    let work = vec![
        work_str("a", 20, us()),
        work_str("b", 10, us()),
        work_str("c", 10, us()),
    ];
    let mut alloc: AllocS = Allocation::new("id", Vec::new(), Vec::new(), work, now);
    assert_eq!(alloc.work().len(), 3);
    let lease = now + Duration::minutes(1);

    let us1 = worker_str("us1", us());
    alloc.attach(us1.clone(), NO_CAPACITY_LIMIT, lease, Vec::new()).expect("us1");
    let grants = alloc.allocate(now);
    assert_eq!(grants.len(), 3);

    let us2 = worker_str("us2", us());
    alloc.attach(us2.clone(), NO_CAPACITY_LIMIT, lease, Vec::new()).expect("us2");

    let (mv, diff) = alloc.load_balance(now, &HashSet::new()).expect("lb");
    assert_eq!(mv.from.worker, us1.id);
    assert_eq!(mv.from.unit, "a");
    assert_eq!(mv.from.state, GrantState::Revoked);
    assert_eq!(mv.to.worker, us2.id);
    assert_eq!(mv.to.unit, "a");
    assert_eq!(mv.to.state, GrantState::Allocated);
    assert_eq!(
        diff,
        AdjustedLoad {
            load: Load(-3),
            place: Load(0),
            colo: Load(0),
        }
    );
    alloc.check().unwrap();

    assert!(alloc.load_balance(now, &HashSet::new()).is_none());
    alloc.check().unwrap();
}

#[test]
fn test_load_balance_skew_three_workers() {
    let now = epoch();
    let work = vec![
        work_str("1", 10, us()),
        work_str("2", 10, us()),
        work_str("3", 50, us()),
    ];
    let mut alloc: AllocS = Allocation::new("id", Vec::new(), Vec::new(), work, now);
    let lease = now + Duration::minutes(1);

    let w1 = worker_str("w1", us());
    let w2 = worker_str("w2", us());
    alloc.attach(w1.clone(), NO_CAPACITY_LIMIT, lease, Vec::new()).expect("w1");
    alloc.attach(w2.clone(), NO_CAPACITY_LIMIT, lease, Vec::new()).expect("w2");

    let grants = alloc.allocate(now);
    assert_eq!(grants.len(), 3);
    let w1_load = alloc.load_by_worker(&w1.id).unwrap().load;
    let w2_load = alloc.load_by_worker(&w2.id).unwrap().load;
    assert!(same_multiset(&[w1_load, w2_load], &[Load(50), Load(20)]));

    let w3 = worker_str("w3", us());
    alloc.attach(w3, NO_CAPACITY_LIMIT, lease, Vec::new()).expect("w3");

    let loads = load_balance_iterations(&mut alloc, &HashSet::new(), 1, now).expect("lb");
    assert!(same_multiset(
        &intrinsic_loads(&loads, &["w1", "w2", "w3"]),
        &[Load(50), Load(10), Load(10)]
    ));
    alloc.check().unwrap();
}

#[test]
fn test_load_balance_skew_six_workers() {
    let now = epoch();
    let work = vec![
        work_str("1", 10, us()),
        work_str("2", 10, us()),
        work_str("3", 10, us()),
        work_str("4", 10, us()),
        work_str("5", 50, us()),
    ];
    let mut alloc: AllocS = Allocation::new("id", Vec::new(), Vec::new(), work, now);
    let lease = now + Duration::minutes(1);

    for name in ["w1", "w2"] {
        alloc
            .attach(worker_str(name, us()), NO_CAPACITY_LIMIT, lease, Vec::new())
            .expect(name);
    }
    let grants = alloc.allocate(now);
    assert_eq!(grants.len(), 5);
    let w1_load = alloc.load_by_worker(&"w1".to_string()).unwrap().load;
    let w2_load = alloc.load_by_worker(&"w2".to_string()).unwrap().load;
    assert!(same_multiset(&[w1_load, w2_load], &[Load(40), Load(50)]));

    alloc
        .attach(worker_str("w3", us()), NO_CAPACITY_LIMIT, lease, Vec::new())
        .expect("w3");
    let loads = load_balance_iterations(&mut alloc, &HashSet::new(), 2, now).expect("lb");
    assert!(same_multiset(
        &intrinsic_loads(&loads, &["w1", "w2", "w3"]),
        &[Load(20), Load(20), Load(50)]
    ));

    alloc
        .attach(worker_str("w4", us()), NO_CAPACITY_LIMIT, lease, Vec::new())
        .expect("w4");
    let loads = load_balance_iterations(&mut alloc, &HashSet::new(), 1, now).expect("lb");
    assert!(same_multiset(
        &intrinsic_loads(&loads, &["w1", "w2", "w3", "w4"]),
        &[Load(10), Load(10), Load(20), Load(50)]
    ));

    alloc
        .attach(worker_str("w5", us()), NO_CAPACITY_LIMIT, lease, Vec::new())
        .expect("w5");
    alloc
        .attach(worker_str("w6", us()), NO_CAPACITY_LIMIT, lease, Vec::new())
        .expect("w6");
    let loads = load_balance_iterations(&mut alloc, &HashSet::new(), 1, now).expect("lb");
    assert!(same_multiset(
        &intrinsic_loads(&loads, &["w1", "w2", "w3", "w4", "w5", "w6"]),
        &[Load(0), Load(10), Load(10), Load(10), Load(10), Load(50)]
    ));
    alloc.check().unwrap();
}

#[test]
fn test_load_balance_region_affinity() {
    let now = epoch();
    let region = new_preference("region-affinity", Load(20), region_predicate());
    let mut alloc: AllocS =
        Allocation::new("id", vec![region], Vec::new(), default_work(), now);
    assert_eq!(alloc.work().len(), 3);
    let lease = now + Duration::minutes(1);

    let us1 = worker_str("us1", us());
    alloc.attach(us1.clone(), NO_CAPACITY_LIMIT, lease, Vec::new()).expect("us1");
    let grants = alloc.allocate(now);
    assert_eq!(grants.len(), 3);

    let us1_load = alloc.load_by_worker(&us1.id).unwrap();
    assert_eq!(
        us1_load,
        AdjustedLoad {
            load: Load(40),
            place: Load(20),
            colo: Load(0),
        }
    );

    let eu1 = worker_str("eu1", eu());
    alloc.attach(eu1.clone(), NO_CAPACITY_LIMIT, lease, Vec::new()).expect("eu1");
    let (mv, diff) = alloc.load_balance(now, &HashSet::new()).expect("lb");
    assert_eq!(mv.from.worker, us1.id);
    assert_eq!(mv.from.unit, "c");
    assert_eq!(mv.from.state, GrantState::Revoked);
    assert_eq!(mv.to.worker, eu1.id);
    assert_eq!(mv.to.unit, "c");
    assert_eq!(mv.to.state, GrantState::Allocated);
    assert_eq!(
        diff,
        AdjustedLoad {
            load: Load(-1),
            place: Load(-20),
            colo: Load(0),
        }
    );
    alloc.check().unwrap();

    let us1_load = alloc.load_by_worker(&us1.id).unwrap();
    let eu1_load = alloc.load_by_worker(&eu1.id).unwrap();
    assert_eq!(
        us1_load,
        AdjustedLoad {
            load: Load(30),
            place: Load(0),
            colo: Load(0),
        }
    );
    assert_eq!(
        eu1_load,
        AdjustedLoad {
            load: Load(10),
            place: Load(0),
            colo: Load(0),
        }
    );

    assert!(alloc.load_balance(now, &HashSet::new()).is_none());

    // (3) Release
    let (released, promo) = alloc.release(mv.from.clone(), now);
    assert_eq!(released.as_ref().map(|r| r.id.clone()), Some(mv.from.id.clone()));
    let promo = promo.expect("promo");
    assert_eq!(promo.id, mv.to.id);
    assert_eq!(promo.worker, eu1.id);
    assert_eq!(promo.unit, "c");
    assert_eq!(promo.state, GrantState::Active);
    assert_eq!(promo.assigned, now);
    alloc.check().unwrap();
}

#[test]
fn test_load_balance_region_misplaced_correction() {
    let now = epoch();
    let work: Vec<Work<String, Location>> = (1..=8)
        .map(|i| work_str(&i.to_string(), 10, us()))
        .collect();
    let region = new_preference("region-affinity", Load(20), region_predicate());
    let mut alloc: AllocS =
        Allocation::new("id", vec![region], Vec::new(), work, now);
    assert_eq!(alloc.work().len(), 8);

    let lease = now + Duration::minutes(1);
    let eu1 = worker_str("eu1", eu());
    alloc.attach(eu1.clone(), NO_CAPACITY_LIMIT, lease, Vec::new()).expect("eu1");
    let grants = alloc.allocate(now);
    assert_eq!(grants.len(), 8);
    let eu1_load = alloc.load_by_worker(&eu1.id).unwrap();
    assert_eq!(
        eu1_load,
        AdjustedLoad {
            load: Load(80),
            place: Load(20 * 8),
            colo: Load(0),
        }
    );

    let us1 = worker_str("us1", us());
    alloc.attach(us1.clone(), NO_CAPACITY_LIMIT, lease, Vec::new()).expect("us1");

    let loads = load_balance_iterations(&mut alloc, &HashSet::new(), 8, now).expect("lb");
    assert_eq!(loads.get("us1").unwrap().load, Load(80));
    assert_eq!(loads.get("eu1").unwrap().total(), Load(0));

    let us2 = worker_str("us2", us());
    alloc.attach(us2, NO_CAPACITY_LIMIT, lease, Vec::new()).expect("us2");

    let loads = load_balance_iterations(&mut alloc, &HashSet::new(), 4, now).expect("lb");
    assert_eq!(loads.get("us1").unwrap().load, Load(40));
    assert_eq!(loads.get("us2").unwrap().load, Load(40));
    assert_eq!(loads.get("eu1").unwrap().total(), Load(0));
    alloc.check().unwrap();
}

#[test]
fn test_load_balance_skew_regional_balance() {
    let now = epoch();
    let mut work: Vec<Work<String, Location>> = (1..=8)
        .map(|i| work_str(&i.to_string(), 10, us()))
        .collect();
    work.extend((9..=12).map(|i| work_str(&i.to_string(), 10, eu())));
    work.push(work_str("leader", 50, us()));
    let region = new_preference("region-affinity", Load(20), region_predicate());
    let mut alloc: AllocS = Allocation::new("id", vec![region], Vec::new(), work, now);
    assert_eq!(alloc.work().len(), 13);
    let lease = now + Duration::minutes(1);

    for (name, region) in [
        ("us1", us()),
        ("us2", us()),
        ("eu1", eu()),
        ("eu2", eu()),
    ] {
        alloc
            .attach(worker_str(name, region), NO_CAPACITY_LIMIT, lease, Vec::new())
            .expect(name);
    }
    let grants = alloc.allocate(now);
    assert_eq!(grants.len(), 13);

    let us1_load = alloc.load_by_worker(&"us1".to_string()).unwrap().load;
    let us2_load = alloc.load_by_worker(&"us2".to_string()).unwrap().load;
    assert!(same_multiset(&[us1_load, us2_load], &[Load(70), Load(60)]));
    let eu1_load = alloc.load_by_worker(&"eu1".to_string()).unwrap().load;
    let eu2_load = alloc.load_by_worker(&"eu2".to_string()).unwrap().load;
    assert!(same_multiset(&[eu1_load, eu2_load], &[Load(20), Load(20)]));

    alloc
        .attach(worker_str("us3", us()), NO_CAPACITY_LIMIT, lease, Vec::new())
        .expect("us3");
    alloc
        .attach(worker_str("eu3", eu()), NO_CAPACITY_LIMIT, lease, Vec::new())
        .expect("eu3");

    let loads = load_balance_iterations(&mut alloc, &HashSet::new(), 4, now).expect("lb");
    assert!(same_multiset(
        &intrinsic_loads(&loads, &["us1", "us2", "us3"]),
        &[Load(50), Load(40), Load(40)]
    ));
    assert!(same_multiset(
        &intrinsic_loads(&loads, &["eu1", "eu2", "eu3"]),
        &[Load(20), Load(10), Load(10)]
    ));
    let (_, adj) = alloc.load();
    assert_eq!(adj.place, Load(0));

    alloc
        .attach(worker_str("us4", us()), NO_CAPACITY_LIMIT, lease, Vec::new())
        .expect("us4");
    alloc
        .attach(worker_str("us5", us()), NO_CAPACITY_LIMIT, lease, Vec::new())
        .expect("us5");

    let loads = load_balance_iterations(&mut alloc, &HashSet::new(), 4, now).expect("lb");
    assert!(same_multiset(
        &intrinsic_loads(&loads, &["us1", "us2", "us3", "us4", "us5"]),
        &[Load(50), Load(20), Load(20), Load(20), Load(20)]
    ));
    assert!(same_multiset(
        &intrinsic_loads(&loads, &["eu1", "eu2", "eu3"]),
        &[Load(20), Load(10), Load(10)]
    ));
    let (_, adj) = alloc.load();
    assert_eq!(adj.place, Load(0));
    alloc.check().unwrap();
}

#[test]
fn test_load_balance_wrong_region_placement() {
    let now = epoch();
    let mut work: Vec<Work<String, Location>> = (1..=16)
        .map(|i| work_str(&i.to_string(), 10, us()))
        .collect();
    work.push(work_str("leader", 50, us()));
    let region = new_preference("region-affinity", Load(20), region_predicate());
    let mut alloc: AllocS = Allocation::new("id", vec![region], Vec::new(), work, now);
    assert_eq!(alloc.work().len(), 17);
    let lease = now + Duration::minutes(1);

    let us1 = worker_str("us1", us());
    alloc.attach(us1.clone(), NO_CAPACITY_LIMIT, lease, Vec::new()).expect("us1");
    let grants = alloc.allocate(now);
    assert_eq!(grants.len(), 17);
    let us1_load = alloc.load_by_worker(&us1.id).unwrap();
    assert_eq!(us1_load.load, Load(210));

    let eu1 = worker_str("eu1", eu());
    alloc.attach(eu1, NO_CAPACITY_LIMIT, lease, Vec::new()).expect("eu1");

    let ignore: HashSet<String> = ["leader".to_string()].into_iter().collect();
    let loads = load_balance_iterations(&mut alloc, &ignore, 0, now).expect("lb");
    assert_eq!(loads.get("us1").unwrap().load, Load(210));
    assert_eq!(loads.get("eu1").unwrap().total(), Load(0));
    alloc.check().unwrap();
}

#[test]
fn test_load_balance_too_many_workers() {
    let now = epoch();
    let work = vec![work_str("1", 10, us()), work_str("2", 10, us())];
    let mut alloc: AllocS = Allocation::new("id", Vec::new(), Vec::new(), work, now);
    assert_eq!(alloc.work().len(), 2);
    let lease = now + Duration::minutes(1);

    let us1 = worker_str("us1", us());
    alloc.attach(us1.clone(), NO_CAPACITY_LIMIT, lease, Vec::new()).expect("us1");
    let grants = alloc.allocate(now);
    assert_eq!(grants.len(), 2);
    assert_eq!(alloc.load_by_worker(&us1.id).unwrap().load, Load(20));

    for name in ["us2", "us3", "us4"] {
        alloc
            .attach(worker_str(name, us()), NO_CAPACITY_LIMIT, lease, Vec::new())
            .expect(name);
    }

    let loads = load_balance_iterations(&mut alloc, &HashSet::new(), 1, now).expect("lb");
    assert!(same_multiset(&intrinsic_loads(&loads, &["us1"]), &[Load(10)]));
    assert!(same_multiset(
        &intrinsic_loads(&loads, &["us2", "us3", "us4"]),
        &[Load(10), Load(0), Load(0)]
    ));
    alloc.check().unwrap();
}

// Silence warnings in the tests that don't use every helper.
#[allow(dead_code)]
fn _unused() -> Assignments<String, String> {
    Assignments::default()
}

#[allow(dead_code)]
fn _unused_colo<T, W, K, V>(_: &dyn Colocation<T, W, K, V>)
where
    T: Clone + Eq + std::hash::Hash,
    W: Clone,
    K: Clone + Eq + std::hash::Hash,
    V: Clone,
{
}

#[allow(dead_code)]
fn _unused_move() -> Option<Move<String, String>> {
    None
}
