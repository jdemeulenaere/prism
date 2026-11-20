## ADDED Requirements

### Requirement: A Member That Tracks Its Caller Takes Its Location Last
A member function or a property accessor that tracks its caller (standard-library, "Library Annotations") MUST take its call's location as its last argument, as a function annotated `@TrackCaller` does, and every call of it MUST pass it: a direct call, a call through a class table and a call through an interface table. An override of such a member MUST take it too, a default accessor included, so that the code a table holds and every call through it agree on the member's form.

#### Scenario: A tracked member is passed its call's location
- **WHEN** a library test module `/prism/test` declares `interface Meter { @TrackCaller fun read(n: Int): Int }`, `class Strict : Meter` overriding `read` without the mark and raising through a `@TrackCaller` function for a negative `n`, and `class Gauge` with `@TrackCaller var level: Int` and a written setter, and `prism dump-mir` runs on it
- **THEN** `Strict.read` takes `(_1: Rc<Strict>, _2: Int, _3: Long)` and `Gauge.level#set` takes `(_1: Rc<Gauge>, _2: Int, _3: Long)`, each passing `const caller_location`, its own, to the function that raises
