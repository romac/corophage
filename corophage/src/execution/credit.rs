//! The successful debit is the unit of accounting shared by a root and its invocations.
#[cfg(creusot)]
use creusot_std::prelude::*;

#[cfg_attr(creusot, ensures(match result {
    None => available == 0usize,
    Some(left) => left@ + 1 == available@,
}))]
#[inline(always)]
pub(crate) fn after_dispatch(available: usize) -> Option<usize> {
    available.checked_sub(1)
}
