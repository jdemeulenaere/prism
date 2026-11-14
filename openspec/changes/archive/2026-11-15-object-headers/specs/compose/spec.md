## ADDED Requirements

### Requirement: Kept Shares Are Counted Through the Runtime
The compose runtime MUST take the shares it keeps, and give them up, only through the runtime's retain and release entry points and the drop entries of slot types (`code-generation`, "Retain and Release Are Runtime Entry Points"). It MUST NOT read or write an object's header, so that the layout of objects is known to generated code and to `prism-runtime` alone.

#### Scenario: A kept share is released through its descriptor
- **WHEN** a Rust test of `prism-compose` allocates an object with a recording drop entry through `prism_rt_object_allocate`, keeps a share of it for a group in a pass, with a slot type whose drop entry is `prism_rt_object_release_at`, releases its own reference and disposes the composition
- **THEN** the drop entry has not run before the disposal and has run exactly once after it

## MODIFIED Requirements

### Requirement: Slots Record Their Value's Type
A slot MUST hold one value together with its slot type, a type descriptor (`code-generation`): the value's size, alignment, drop entry, equality entry and type fingerprint. A read with a slot type whose fingerprint differs from the slot's MUST find no slot, and a write there MUST forget the old slot and put the new value in its place. A word slot MUST hold a 64-bit value and a type tag, and MUST match only a read with the same tag.

#### Scenario: A slot of another type is recreated
- **WHEN** `fun Value(k: Int, tag: Int) { startGroup(k, 1); val v = rememberInt(k, tag) { println("tag $tag"); tag }; endGroup(k) }` is declared, and a composition of `{ k -> Value(k, 1) }` gets the content `{ k -> Value(k, 2) }`
- **THEN** stdout is `tag 1` and `tag 2`, and a dump taken afterwards shows the group holding only `word 2 = 2`
