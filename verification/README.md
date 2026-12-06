# Verification

Run the Kani harnesses with `cargo kani -p corophage --lib`. Run the
corresponding native checks with `cargo test -p corophage --lib verification`.

The routing harness uses real coproduct embedding, dispatch and projection. It
covers every byte and both branches for one reordered subset. Handwritten
`Effect::shorten_resume` implementations can transform payloads; this property
covers the identity shortening implementations used by the fixture.

The transport harness manually schedules the owner of a pinned frame between body polls.
It polls a real yield future up to twice within one body poll,
chooses whether to withdraw before dispatch or discard its resume afterwards,
then performs another yield on the same frame. It checks the observed answers,
handler call count, and destruction of every effect and resume payload.

From `verification/creusot`, run `cargo creusot` with Creusot 0.16.0. The
proof crate imports the production debit function by path and checks the
composition of two debits. Its contracts cover arbitrary machine-word credit
counts. The Kani stepper harness starts at the budget boundary, permits another
invocation to spend the last credit, and checks the held effect, completion
without another suspension, and restoration of the outer thread-local budget.

With Quint 0.35.0 on PATH, run `cargo test --manifest-path verification/quint/Cargo.toml`.
Quint Connect compares the handler-call trace and outcome after each manual poll
of a handled child, an unhandled forwarding layer, and a root with its own
catch. A deterministic run visits all six endings, including same-poll
withdrawal of a forwarded throw and of a cancellation after the handler ran.

Run the registry proof from the repository root with Verus
0.2026.11.29.f823b28:

```sh
verus --crate-type lib --cfg corophage_verus verification/verus/registry.rs
cargo +nightly miri test -p corophage --lib verification
```

The proof imports the production lookup loop and checked block-end computation.
It verifies typed lookup given a live allocation permission, LIFO restoration
of a thread's abstract registration stack, use of the owner waker while its
registration token is borrowed, stale-ID rejection after address
reuse, and disjoint issuance from a shared block allocator. The allocator model
treats a successful CAS or locked reservation as one atomic step.

The trusted adapter `Cursor::link` specifies how reading an actual header
exposes the head and tail of that thread's stack. Constructing the snapshot and
supplying the frame permission depend on pinning, the first-poll type
correspondence, and TLS registration for the duration of the poll. Validity of
the borrowed owner waker also depends on the registration scope. The native
and Miri tests exercise migration, nested heterogeneous lookup during unwind,
same-address replacement, and body-before-frame drop order.
