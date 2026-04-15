//! Port of `pkg/allocation/work.go`.

use std::fmt;
use std::ops::{Add, AddAssign, Sub, SubAssign, Mul, Div, Neg};

/// `Load` is a non-negative scoring unit for work load and assignment penalties. A zero penalty
/// indicates an optimal but not necessarily unique assignment for the underlying work.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Hash)]
pub struct Load(pub i64);

impl Load {
    pub const ZERO: Load = Load(0);

    pub fn as_i64(self) -> i64 {
        self.0
    }
}

impl From<i64> for Load {
    fn from(v: i64) -> Self {
        Load(v)
    }
}

impl From<Load> for i64 {
    fn from(l: Load) -> Self {
        l.0
    }
}

impl fmt::Display for Load {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl Add for Load {
    type Output = Load;
    fn add(self, rhs: Load) -> Load {
        Load(self.0 + rhs.0)
    }
}

impl AddAssign for Load {
    fn add_assign(&mut self, rhs: Load) {
        self.0 += rhs.0;
    }
}

impl Sub for Load {
    type Output = Load;
    fn sub(self, rhs: Load) -> Load {
        Load(self.0 - rhs.0)
    }
}

impl SubAssign for Load {
    fn sub_assign(&mut self, rhs: Load) {
        self.0 -= rhs.0;
    }
}

impl Mul for Load {
    type Output = Load;
    fn mul(self, rhs: Load) -> Load {
        Load(self.0 * rhs.0)
    }
}

impl Div for Load {
    type Output = Load;
    fn div(self, rhs: Load) -> Load {
        Load(self.0 / rhs.0)
    }
}

impl Neg for Load {
    type Output = Load;
    fn neg(self) -> Load {
        Load(-self.0)
    }
}

/// `Work` is a unit of assignable work with an intrinsic load or cost.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Work<T, W>
where
    T: Clone + Eq + std::hash::Hash,
    W: Clone,
{
    pub unit: T,
    pub data: W,
    pub load: Load,
}

impl<T, W> Work<T, W>
where
    T: Clone + Eq + std::hash::Hash,
    W: Clone,
{
    pub fn new(unit: T, data: W, load: Load) -> Self {
        Self { unit, data, load }
    }
}

impl<T, W> fmt::Display for Work<T, W>
where
    T: Clone + Eq + std::hash::Hash + fmt::Display,
    W: Clone + fmt::Display,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}@{}[load={}]", self.unit, self.data, self.load)
    }
}

/// `AdjustedLoad` holds intrinsic load with placement and colocation penalties.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct AdjustedLoad {
    pub load: Load,
    pub place: Load,
    pub colo: Load,
}

impl AdjustedLoad {
    pub fn new(load: Load, place: Load, colo: Load) -> Self {
        Self { load, place, colo }
    }

    /// Total returns the sum of intrinsic + placement + colocation load.
    pub fn total(&self) -> Load {
        self.load + self.place + self.colo
    }
}

impl fmt::Display for AdjustedLoad {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}[load={}, place={}, colo={}]",
            self.total(),
            self.load,
            self.place,
            self.colo
        )
    }
}

/// Integer ceiling division: `ceil(a / b)`.
/// Port of `mathx.CeilDivInt`.
pub(crate) fn ceil_div(a: i64, b: i64) -> i64 {
    // Assumes b > 0 as in the Go caller contexts.
    if a <= 0 {
        a / b
    } else {
        (a + b - 1) / b
    }
}
