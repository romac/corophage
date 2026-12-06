#[path = "../../../corophage/src/execution/credit.rs"]
mod credit;

use creusot_std::prelude::*;

#[ensures(match result {
    None => available@ < 2,
    Some(left) => left@ + 2 == available@,
})]
pub fn two_dispatches(available: usize) -> Option<usize> {
    let remaining = credit::after_dispatch(available)?;
    credit::after_dispatch(remaining)
}
