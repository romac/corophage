# Verification

Run the Kani harnesses with `cargo kani -p corophage --lib`. Run the
corresponding native checks with `cargo test -p corophage --lib verification`.

The routing harness uses real coproduct embedding, dispatch and projection. It
covers every byte and both branches for one reordered subset. Handwritten
`Effect::shorten_resume` implementations can transform payloads; this property
covers the identity shortening implementations used by the fixture.
