## ADDED Requirements

### Requirement: A Member That Tracks Its Caller Takes Its Location Last
A member function or a property accessor that tracks its caller (standard-library, "Library Annotations") MUST take its call's location as its last argument, as a function annotated `@TrackCaller` does, and every call of it MUST pass it: a direct call, a call through a class table and a call through an interface table. An override of such a member MUST take it too, a default accessor included, so that the code a table holds and every call through it agree on the member's form.

#### Scenario: A tracked member is passed its call's location
- **WHEN** a library test module `/prism/test` declares `interface Meter { @TrackCaller fun read(n: Int): Int }`, `class Strict : Meter` overriding `read` without the mark and raising through a `@TrackCaller` function for a negative `n`, and `class Gauge` with `@TrackCaller var level: Int` and a written setter, and `prism dump-mir` runs on it
- **THEN** `Strict.read` takes `(_1: Rc<Strict>, _2: Int, _3: Long)` and `Gauge.level#set` takes `(_1: Rc<Gauge>, _2: Int, _3: Long)`, each passing `const caller_location`, its own, to the function that raises

### Requirement: A Loop Over a State List Walks Its ArrayList
A `for` loop whose iterable's static type is a class with an `@IterationList` member (standard-library, "Library Annotations") MUST evaluate the iterable once, call the built-in `iterationList` once through a borrow of the iterable's local, drop that local's share and move the list the call gives into it, read the list's count of changes and its length once (`arrayListModifications`, `arrayListLength`), and test at its head the cursor against that length, switching to the exit first; each step MUST be `arrayListNext` over the iterable's local with the cursor and the count, writing the one word the variable is read from, and in a loop of several forms it MUST be the `ArrayList` form's step block itself; the iterable's local, holding the list, MUST be dropped when the loop ends. A loop whose iterable's type is an interface MUST take this form as its second, when `iterationForm` gives `1`; a loop over the class `ArrayList` MUST NOT build it.

#### Scenario: A loop over a state list in MIR
- **WHEN** `prism dump-mir` runs on `fun sum(s: SnapshotStateList<Int>): Int { var total = 0; for (x in s) total += x; return total }`
- **THEN** after the iterable's local, the body calls the built-in `iterationList` through a borrow of it, drops it and moves the result into it, then calls `arrayListModifications` and `arrayListLength` through it; the loop's head compares the cursor with that length (`>=`) and switches to the exit first; the step calls `arrayListNext` through the iterable's local; and nothing in the body calls `iterationForm`, `iterator`, `hasNext` or `next`
