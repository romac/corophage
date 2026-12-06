#![feature(proc_macro_hygiene)]
use vstd::prelude::*;
use vstd::raw_ptr::{PointsTo, ptr_ref};

#[path = "../../corophage/src/frame/id_block.rs"]
mod id_block;
use id_block::ID_BLOCK;

type FrameId = u64;

verus! {

struct Registration {
    id: FrameId,
    ptr: *const (),
    kind: nat,
    thread: nat,
    waker: *const (),
}

spec fn resolve(path: Seq<Registration>, id: FrameId) -> Option<*const ()>
    decreases path.len(),
{
    if path.len() == 0 { None }
    else if path[0].id == id { Some(path[0].ptr) }
    else { resolve(path.skip(1), id) }
}

// This adapter represents the TLS snapshot during one call to find. Its only
// trusted operation corresponds to reading a live repr(C) header and its prev.
#[derive(Copy, Clone)]
struct Cursor<'a> {
    ptr: *const (),
    path: Ghost<Seq<Registration>>,
    marker: core::marker::PhantomData<&'a ()>,
}

impl Cursor<'_> {
    #[verifier::external_body]
    fn link(self) -> (r: Option<(Option<FrameId>, Self)>)
        ensures match r {
            None => self.path@.len() == 0,
            Some((id, prev)) => self.path@.len() > 0 && id == Some(self.path@[0].id)
                && self.ptr == self.path@[0].ptr && prev.path@ == self.path@.skip(1),
        },
    { unimplemented!() }
}

type Bindings = Map<FrameId, (*const (), nat)>;

// The append-only bindings retain retired IDs, even after address reuse.
spec fn valid(path: Seq<Registration>, history: Bindings, thread: nat) -> bool {
    forall|i: int| 0 <= i < path.len() ==> {
        let r = #[trigger] path[i];
        history.dom().contains(r.id) && history[r.id] == (r.ptr, r.kind) && r.thread == thread
    }
}

proof fn bind_fresh(path: Seq<Registration>, history: Bindings, thread: nat, frame: Registration)
    requires valid(path, history, thread), !history.dom().contains(frame.id),
    ensures valid(path, history.insert(frame.id, (frame.ptr, frame.kind)), thread),
{
}

tracked struct Guard<'poll, F, W> {
    tracked frame: &'poll PointsTo<F>,
    tracked waker: &'poll PointsTo<W>,
    ghost before: Seq<Registration>,
    ghost current: Registration,
}

proof fn push<'p, F, W>(path: Seq<Registration>, history: Bindings, thread: nat, r: Registration,
    tracked frame: &'p PointsTo<F>, tracked waker: &'p PointsTo<W>)
    -> (tracked g: Guard<'p, F, W>)
    requires valid(path, history, thread), r.thread == thread,
        frame.is_init(), waker.is_init(),
        r.ptr == frame.ptr() as *const (), r.waker == waker.ptr() as *const (),
        history.dom().contains(r.id), history[r.id] == (r.ptr, r.kind),
    ensures g.before == path, g.current == r, g.frame == frame, g.waker == waker, valid(seq![r] + path, history, thread),
        (seq![r] + path)[0].waker == r.waker,
{
    assert forall|i: int| 0 <= i < (seq![r] + path).len() implies {
        let x = #[trigger] (seq![r] + path)[i];
        history.dom().contains(x.id) && history[x.id] == (x.ptr, x.kind) && x.thread == thread
    } by {
        if i > 0 { assert((seq![r] + path)[i] == path[i-1]); }
    }
    Guard { before: path, current: r, frame, waker }
}

proof fn pop<F, W>(path: Seq<Registration>, tracked g: Guard<'_, F, W>)
    requires path == seq![g.current] + g.before,
    ensures path.skip(1) == g.before,
{
    assert(path.skip(1) =~= g.before);
}

proof fn lookup_binding(path: Seq<Registration>, history: Bindings, thread: nat, id: FrameId)
    requires valid(path, history, thread),
    ensures match resolve(path, id) {
        Some(p) => history.dom().contains(id) && history[id].0 == p
            && exists|i: int| 0 <= i < path.len() && path[i].id == id
               && path[i].kind == history[id].1 && path[i].thread == thread && path[i].ptr == p,
        None => forall|i: int| 0 <= i < path.len() ==> path[i].id != id,
    },
    decreases path.len(),
{
    if path.len() > 0 && path[0].id == id {
        assert(history[id] == (path[0].ptr, path[0].kind));
    } else if path.len() > 0 {
        let tail = path.skip(1);
        assert forall|j: int| 0 <= j < tail.len() implies tail[j] == path[j+1] by {};
        lookup_binding(tail, history, thread, id);
        if let Some(p) = resolve(tail, id) {
            let j = choose|j: int| 0 <= j < tail.len() && tail[j].id == id
                && tail[j].kind == history[id].1 && tail[j].thread == thread && tail[j].ptr == p;
            assert(path[j+1] == tail[j]);
        } else {
            assert forall|i: int| 0 <= i < path.len() implies (#[trigger] path[i]).id != id by {
                if i > 0 { assert(tail[i-1] == path[i]); }
            }
        }
    }
}

// Reconstituting a reference needs the original allocation's permission,
// including provenance. Address equality alone cannot satisfy this contract.
fn typed_hit<T>(erased: *const (), Tracked(perm): Tracked<&PointsTo<T>>) -> (r: &T)
    requires erased == perm.ptr() as *const (), perm.is_init(),
    ensures r == perm.value(),
{
    ptr_ref(erased as *const T, Tracked(perm))
}

// The same lookup loop as the runtime feeds the typed dereference. The
// caller lends its permission for this poll only. The historical ID binding
// records the original erased pointer, including its provenance.
fn find_typed<'p, T>(head: Cursor<'p>, id: FrameId, Tracked(perm): Tracked<&'p PointsTo<T>>,
                      Ghost(history): Ghost<Bindings>, Ghost(thread): Ghost<nat>)
    -> (r: Option<&'p T>)
    requires valid(head.path@, history, thread), history.dom().contains(id),
        history[id].0 == perm.ptr() as *const (), perm.is_init(),
    ensures match r {
        Some(value) => resolve(head.path@, id).is_some() && value == perm.value(),
        None => resolve(head.path@, id).is_none(),
    },
{
    proof { lookup_binding(head.path@, history, thread, id); }
    match search::find(head, id) {
        Some(hit) => Some(typed_hit(hit.ptr, Tracked(perm))),
        None => None,
    }
}

// Reusing the address with a fresh ID cannot make a retired handle resolve.
proof fn stale_after_reuse(path: Seq<Registration>, retired: FrameId, replacement: Registration)
    requires resolve(path, retired).is_none(), replacement.id != retired,
    ensures resolve(seq![replacement] + path, retired).is_none(),
{
    assert((seq![replacement] + path).skip(1) =~= path);
}

// Recover the poll owner's waker only while borrowing its registration token.
// The borrow prevents pop from consuming the guard during this access.
fn owner_waker<'b, 'p: 'b, F, W>(raw: *const (), Tracked(g): Tracked<&'b Guard<'p, F, W>>)
    -> (w: &'b W)
    requires raw == g.current.waker, g.current.waker == g.waker.ptr() as *const (),
        g.waker.is_init(),
    ensures w == g.waker.value(),
{
    typed_hit(raw, Tracked(g.waker))
}

// Successful reservations are linearized by the CAS or the fallback mutex.
// Each thread holds an unused suffix of its reservation.
struct Interval { next: u64, end: u64 }

struct Allocator {
    high: u64,
    unused: Map<nat, Interval>,
    issued: Set<u64>,
}

spec fn contains(r: Interval, id: u64) -> bool { r.next <= id < r.end }

impl Allocator {
    spec fn valid(self) -> bool {
        &&& self.high > 0
        &&& forall|id: u64| self.issued.contains(id) ==> 0 < id < self.high
        &&& forall|t: nat| self.unused.dom().contains(t) ==> {
            let r = self.unused[t];
            0 < r.next <= r.end <= self.high
        }
        &&& forall|t: nat, id: u64| self.unused.dom().contains(t)
            && contains(self.unused[t], id) ==> !self.issued.contains(id)
        &&& forall|t: nat, u: nat, id: u64| self.unused.dom().contains(t)
            && self.unused.dom().contains(u) && contains(self.unused[t], id)
            && contains(self.unused[u], id) ==> t == u
    }
}

proof fn reserve(a: Allocator, t: nat, end: u64)
    requires a.valid(), end == a.high as int + ID_BLOCK,
    ensures (Allocator {
        high: end, unused: a.unused.insert(t, Interval { next: a.high, end }),
        issued: a.issued,
    }).valid(),
{}

proof fn issue(a: Allocator, t: nat)
    requires a.valid(), a.unused.dom().contains(t), a.unused[t].next < a.unused[t].end,
    ensures ({
        let r = a.unused[t];
        let id = r.next;
        !a.issued.contains(id) && id > 0 && id as int + 1 <= u64::MAX &&
        (Allocator {
            high: a.high,
            unused: a.unused.insert(t, Interval { next: (id + 1) as u64, end: r.end }),
            issued: a.issued.insert(id),
        }).valid()
    }),
{
    let r = a.unused[t];
    let id = r.next;
    let remaining = Interval { next: (id + 1) as u64, end: r.end };
    let updated = a.unused.insert(t, remaining);
    assert(contains(r, id));
    assert forall|s: nat, x: u64| updated.dom().contains(s)
        && #[trigger] contains(updated[s], x) implies !a.issued.insert(id).contains(x) by {
        assert(contains(a.unused[s], x));
        if x == id { assert(s == t); }
    }
    assert forall|s: nat, u: nat, x: u64|
        updated.dom().contains(s) && updated.dom().contains(u)
        && #[trigger] contains(updated[s], x) && #[trigger] contains(updated[u], x)
        implies s == u by {
        assert(contains(a.unused[s], x));
        assert(contains(a.unused[u], x));
    }
}

} // verus!

#[path = "../../corophage/src/frame/search.rs"]
mod search;
