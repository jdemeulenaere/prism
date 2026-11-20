## ADDED Requirements

### Requirement: A Member That Tracks Its Caller Takes Its Location Last
A member function or a property accessor that tracks its caller (standard-library, "Library Annotations") MUST take its call's location as its last argument, as a function annotated `@TrackCaller` does, and every call of it MUST pass it: a direct call, a call through a class table and a call through an interface table. An override of such a member MUST take it too, a default accessor included, so that the code a table holds and every call through it agree on the member's form.

#### Scenario: A tracked member is passed its call's location
- **WHEN** a library test module `/prism/test` declares `interface Meter { @TrackCaller fun read(n: Int): Int }`, `class Strict : Meter` overriding `read` without the mark and raising through a `@TrackCaller` function for a negative `n`, and `class Gauge` with `@TrackCaller var level: Int` and a written setter, and `prism dump-mir` runs on it
- **THEN** `Strict.read` takes `(_1: Rc<Strict>, _2: Int, _3: Long)` and `Gauge.level#set` takes `(_1: Rc<Gauge>, _2: Int, _3: Long)`, each passing `const caller_location`, its own, to the function that raises

### Requirement: A Loop Over a State List Walks Its ArrayList
A `for` over a class with an `@IterationList` member MUST call `iterationList` once, through a borrow of the iterable's local, into the iterator's local, whose drop releases the list; read its count and length once; test the cursor against that length at its head, the exit first; and step with `arrayListNext` over it in a block of its own, never writing the iterable's local. A loop over an interface MUST take this form for a state list; one over `ArrayList` MUST NOT build it.

#### Scenario: A loop over a state list in MIR
- **WHEN** `prism dump-mir` runs on `fun sum(s: SnapshotStateList<Int>): Int { var total = 0; for (x in s) total += x; return total }`
- **THEN** after the iterable's local, the body calls the built-in `iterationList` through a borrow of it into the iterator's local, then calls `arrayListModifications` and `arrayListLength` through that local; the loop's head compares the cursor with that length (`>=`) and switches to the exit first; the step calls `arrayListNext` through the iterator's local; the loop's end drops the iterator's local; the iterable's local is never assigned; and nothing in the body calls `iterationForm`, `iterator`, `hasNext` or `next`
