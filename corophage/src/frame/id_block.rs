#[cfg(corophage_verus)]
use vstd::prelude::*;

#[cfg_attr(corophage_verus, verus_verify)]
pub(super) const ID_BLOCK: u64 = 1024;

// Exclusive upper bound for a reservation. Shared by CAS and mutex targets.
#[inline]
#[cfg_attr(corophage_verus, verus_spec(end =>
    ensures match end {
        Some(n) => n == start as int + ID_BLOCK,
        None => start as int + ID_BLOCK > u64::MAX,
    },
))]
pub(super) fn block_end(start: u64) -> Option<u64> {
    start.checked_add(ID_BLOCK)
}
