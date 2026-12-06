use super::{Cursor, FrameId};

#[cfg(corophage_verus)]
use {super::resolve, vstd::prelude::*};

// Shared with verification/verus/registry.rs, which supplies the contract of link().
#[inline]
#[cfg_attr(corophage_verus, verus_spec(result =>
    ensures (match result { Some(hit) => Some(hit.ptr), None => None }) == resolve(head.path@, id)
))]
pub(super) fn find<'poll>(head: Cursor<'poll>, id: FrameId) -> Option<Cursor<'poll>> {
    let mut cursor = head;
    #[cfg_attr(corophage_verus, verus_spec(
        invariant resolve(cursor.path@, id) == resolve(head.path@, id),
        decreases cursor.path@.len(),
    ))]
    loop {
        let (stored, previous) = cursor.link()?;
        if stored == Some(id) {
            return Some(cursor);
        }
        cursor = previous;
    }
}
