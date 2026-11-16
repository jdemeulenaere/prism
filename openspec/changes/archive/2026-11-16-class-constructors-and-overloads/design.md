# Design: class-constructors-and-overloads

## Context

Group 9 of `classes` (archived 2026-11-15), written down in its design ("What group 9 needs") and in `ROADMAP.md`. What is settled elsewhere and not repeated here: how a call of an overloaded name chooses (`overloads` D1 to D16: shape, the three roads of an argument, levels, the most specific candidate, lambdas, `E4041`, symbols with parameter types only when a name is overloaded, D-015); how classes are constructed and initialized (`classes` D12, D13; `interfaces-and-inheritance` D14; `error-unwinding` D13); tables, positions and dispatch (D-019); forms and thunks (`generic-classes` D9). This design records only the decisions those leave open, each with its compile-time cost.

Baseline: `main` at `1947a08b`. Probes on it: two member functions of one name are `E4010`; a `constructor` member is `E4044`; `g { it }` with `g(F)` and `g((Int) -> Int)` is `E4041`; `x.area()` after `x is Named` on an `x: Shape` is `E4006`. Kotlin 2.1.10 (run offline from the local Maven cache) gave every answer the scenarios state.

## Goals / Non-Goals

Goals: what `kotlin-collections` declares (`MutableCollection.add(element)` and `MutableList.add(index, element)`, `addAll` likewise, `ArrayList()`, `ArrayList(initialCapacity)`, `ArrayList(elements)`), with Kotlin's answers; one pass per call; no existing symbol, slot, key or table changes.

Non-goals: a class joining two inherited members of one name with different parameter types under one key (D4); secondary constructors in object expressions (Kotlin has none); property overloads.

## Decisions

### D1. A class's member set of a name

Two member functions of one class or interface are one declaration (`E4010`) when they have equal parameter types, by `overloads` D1; otherwise they are overloads. A property and a function of one name still coexist, and a property with a written accessor still clashes with any function of its name.

The **member set** of a name on a type is what the type declares and what it inherits: the members of its superclass chain and of its interfaces, an inherited member dropping out when a nearer declaration has its key (D2), so an override replaces what it overrides and a subclass's new overload joins the inherited ones. It is computed once per type and name and kept beside `inherited_owner`'s cache.

- *Compile time:* registering a member compares its parameter types with the earlier members of its name, linear in a name's overloads. A member set costs one walk of the supertypes per type and name, cached; a name declared once in the hierarchy costs what it costs today.

### D2. Keys and symbols (D-019 and D-015 confirmed)

D-019 sorts positions "by name and parameter types". Today a key is `name()`, which is that order while names are unique. The rule:

> A member function's key is `name()` unless, where it is introduced, the type sees several member functions of its name that are not private (declared or inherited, an override counting as what it overrides). Then its key is `name(P1, P2)`, its parameter types written as `overloads` D13 writes a symbol's, in the introducing type's own terms. An override takes the key of the member it overrides.

So positions stay sorted by key, which is name then parameter types; a name declared once keeps every key, symbol, slot and table of today; adding a private overload changes nothing another file sees. `MutableCollection<E>.add` is `add()`; `MutableList<E>`'s own `add(index: Int, element: E)` is `add(prism/core/primitives::Int, E)`; `ArrayList<T>`'s two overrides take those two keys whatever it names its parameter.

A member's **symbol** is `m::m.C.` followed by its key without a trailing `()`: `m::m.C.area` as today, `m::m.C.add(prism/core/primitives::Int, E)` for an overloaded one. A private member's symbol carries its own parameter types when any other member function of its name exists in the class (D13 of `overloads` per visibility class). `tables.rs` builds implementation symbols from keys as today, so the unit of a class and the unit of a caller agree from ABI entries alone. Thunks (`generic-classes` D9) are keyed by key, so each overload has its own.

A constructor is a function named like its class (`classes` D12): its symbol, its initializer's (`C#init`) and its default generators carry parameter types when the class has several constructors that are not private (or, for a private one, several constructors), by D13 of `overloads`.

- *Compile time:* a key is computed once per member at registration of the hierarchy, from the names the supertypes' tables hold (a hash lookup per name), plus one substitution of parameter types per override of an overloaded name.
- *Rejected:* parameter types in every key (every symbol and slot of every program changes, and `IntOrder.compare(Int, Int)` and `Comparator<T>.compare(T, T)` would stop sharing a position, which the thunks of `generic-classes` rely on); an ordinal (declaration order would move positions, against D-019).

### D3. Member calls: members are the first level

A call `value.name(args)` on a class or interface type whose name has several members, or a member and an extension, is resolved by `resolve_overload` with the member set as a level before the extensions' levels (`overloads` D8): the first level with a candidate that accepts the call gives the call its candidates. This is Kotlin's rule: a member that accepts the call wins over every extension, and an extension is reached when no member does (Kotlin 2.1.10: `class A { fun f(x: Int) }` with `fun A.f(x: String)` calls the extension for `A().f("s")`). Operator calls and implicit-`this` calls go through the same set.

The receiver's type arguments are substituted into a generic class's members before the shape and type tests, so `remove(1)` on a hypothetical class with `remove(element: E)` and `remove(index: Int)` is `E4041` on a `Box<Int>`, as in Kotlin, and not a silent choice.

A name with one member and no extension of its name never enters `resolve_overload`: its call costs what it costs today.

- **Changed answer.** An extension declared in the class's file with a member's name is `E4010` today; it becomes `E4010` only with the member's parameter types too (the extension could never be called), and is accepted otherwise. Kotlin warns in the first case and accepts the second.
- *Compile time:* `O(k)` candidates per call of an overloaded member name, as for functions (`type-system`, "Overload Resolution Costs Its Candidates").

### D4. Overriding by signature

An `override` overrides the inherited member of its name whose parameter types, with the supertype's type arguments substituted, are its own; when none is, `E4046` says that it overrides nothing and lists the inherited overloads. A member with the parameter types of an inherited one and no `override` stays `E4046`; a member of the name with other parameter types is a new overload, no longer an error. A member may override a class's member and an interface's of one signature at once (unchanged).

**Not supported yet:** a type that would hold, under one key, two inherited members of different parameter types: two supertypes that each declare `f` once, as `f(Int)` and `f(String)`, both reaching a class (each introducer gave the key `f()`). It is `E4046` at the class, "joining two members 'f' of different parameter types from two supertypes is not supported yet", with help to declare both in one supertype. Kotlin's collections have no such class; the general case needs a key per signature in every introducer, which D2 rejected.

- *Compile time:* per override, one comparison per inherited member of its name.

### D5. Constructors as one set

A class's constructors (the primary, when written or implied, then the secondary ones in written order) are the candidates of a call `C(...)`, listed for `Source::Name` under the class's name as a struct's constructor is (`constructor_signature`), each a function symbol with its signature, visibility and defaults; a private one is a candidate only inside the class. The same set, without visibility filtering, resolves `this(...)`; the superclass's resolves a supertype call `: A(...)` and `super(...)`. A constructor's default generators and its forms take its symbol (D2). Explicit type arguments of a generic class (`ArrayList<Int>(4)`) are substituted before the choice; inferred ones are inferred for the chosen constructor only, by `infer_generic_construction`.

- *Compile time:* `O(k)` per construction of a class with `k` constructors; a class with one constructor takes today's path.

### D6. Bodies in Kotlin's order

A class with a secondary constructor compiles every constructor in the two forms an open class has today: an **initializer** `C#init` that runs the steps on an object it is given, and an **allocating** function named like the class that allocates the object zeroed, calls the initializer and gives the object. So:

- **The primary constructor's** initializer is today's: the superclass's construction, the constructor properties, the property initializers and `init` blocks as written.
- **A delegating constructor's** initializer evaluates the arguments of `this(...)`, with its parameters in scope and no `this` (a use of the object or a member is `E4045`, as in a supertype argument), calls the chosen constructor's initializer on the object, then runs its body, where every property is initialized.
- **In a class without a primary constructor**, a constructor that does not delegate evaluates the arguments of `super(...)` (or calls the superclass's constructor without arguments, `E4044` when it has none, Kotlin's "explicit 'this' or 'super' call is required"), runs the superclass's initializer, runs the property initializers and `init` blocks, then its body: the JVM's shape, each such constructor holding the initializers' code. Their errors are reported once.
- **Rules of the header**: a class with a primary constructor whose secondary constructor does not delegate is `E4044` ("primary constructor call expected"); a cycle of `this(...)` delegations is `E4044` at each constructor of the cycle; a supertype written with arguments in a class without a primary constructor is `E4045`; a class without a primary constructor and with no constructor at all keeps today's implied primary constructor without parameters (`class C : A` still needs `A()`).

An allocating function allocates zeroed because its initializer's entry can raise before any property is written: this is the rule `error-unwinding` D13 already applies to open classes, so a raise in a constructor body before a property is written frees the object whole.

- *Compile time:* each constructor is checked once; the property initializers are checked once per constructor that does not delegate, which only a class without a primary constructor has several of (one in the common case, `k` for `k` such constructors). A class with secondary constructors gains one function per constructor (its allocating form). A class without secondary constructors is compiled as today.
- *As applied (changed from the proposal):* the proposal had the initializers in one body, `C#initializers`, checked once and called by each constructor that does not delegate. That needs the initialization pass to carry a state across two bodies; checking the initializers in each such constructor reuses the pass as it is, and costs a re-check only in a class with several constructors that do not delegate, which is rare (Kotlin's exception classes have no initializers). `C#initializers` stays the way to remove that cost if a measured class needs it.

### D7. The initialization pass over constructor bodies

`class_initialization::check_from` (`classes` D13) walks each initializer body as today: a constructor that does not delegate holds the super call, the initializers and its body, and reports at the property (`E4042`) a property some path leaves uninitialized, and at the read (`E4042`) a direct read before initialization; a delegating constructor's body starts with every property initialized, so assigning a `val` there is `E4003` (Kotlin's "'val' cannot be reassigned") and no write is a first one, whose old value would not be released. Proved reads and first writes are marked as today. The checked early read (`uninitialized property`) and the zero or `null` reads through other references are unchanged.

- *Compile time:* linear in the nodes of each body, as today.

### D8. Hot reload

By D2 and D-015, a member function that becomes overloaded, or stops being, changes its symbol: the reload reports it as for a function (`reload: main::main.C.step is now main::main.C.step(Int); code already running keeps calling its previous version`). When it is overridable its key, a position of the class's tables, changes too, and by D-019 `main` runs again with the line `reload: the supertypes or overridable members of main::C changed; running main again`; a final member's key is no position, so its reload is applied like a function's (both are fixtures). A constructor that becomes overloaded changes its symbol and its initializer's, reported the same way; existing objects keep their state (no layout change). A body edit of one overload repoints its slot only.

### D9. A lambda prefers a function type to a `fun interface`

When candidates that remain after `overloads` D6 and D7 differ only in that one gives a lambda argument a function type and the other a `fun interface` (whose one function has the same parameter types), the function type wins: a tie-breaker before the three of `overloads` D6. Kotlin 2.1.10 prints `fn` for `g { it }` with `g(f: F)` and `g(f: (Int) -> Int)`. *Compile time:* one comparison per remaining pair.

### D10. Members of the declared type after a type test

A member access on a narrowed path whose narrowed type has no member of the name is looked up in the other types known of the path (the facts tested earlier, last first), then in its declared type, and is made on the path read as that type, a cast that cannot fail. So `if (x is Named) x.area()` on an `x: Shape` calls `Shape.area`, as Kotlin does with its intersection type; `E4006` remains for a name none of them has. *Compile time:* one more member lookup per type known of the path, only when the first lookup fails.

### D11. Errors

No new code. `E4044` gains the constructor rules of D6; `E4045` the supertype written with arguments in a class without a primary constructor, and a use of the object in `this(...)`'s arguments; `E4046` the "not supported yet" join of D4; `E4041` and `E4004` list members and constructors as candidates as they list functions (`C(Int)`, `add(Int, E)`).

### D12. Tests, Kotlin and costs

Fixtures for every scenario, executable ones under `--check-allocations`, a raise between two property writes in a constructor body among them. A generator of its own, `crates/prism-cli/tests/overload_programs.rs` (rather than more cases in `hierarchy_programs.rs`, whose translation has no overloads to translate to): an interface and a chain of three classes overloading one name on `Int`, `Long`, `String` and `Boolean`, overriding some inherited overloads and adding others, an extension beside them, secondary constructors (a class without a primary constructor, `super(...)`, `this(...)`), calls through every static type, and an oracle written apart from the compiler; `PRISM_OVERLOAD_KOTLIN` writes each program's Kotlin form, which Kotlin 2.1.10 ran offline with the oracle's output. A `compile_timing` shape `overloaded-members`: classes of eight overloads of four names each, and as many call sites, at 256 to 4,096 classes.

### Measurements (apply)

The whole `compile_timing` suite ran with `PRISM_ASSERT_TIMING=1` at loads of 13 to 25. The new shape `overloaded-members` grows x4.18 per x4 in the `type` stage's instructions (x4.0 to x4.1 elsewhere). Two shapes were over their bounds and fixed: `class-members` (`type` x4.28, a scan of a class's members per declaration to find its key; x4.00 after) and `hierarchy-depth` (`type` x2.93 per x2, a member-set computation on every lookup of an inherited name and a supertype walk per class; x2.54 after). **`hierarchy-depth` stays over its bound of x2.5**: the keys of each class are given after a look at each ancestor's record per name it declares, which is quadratic in the depth of a chain (64 levels: 78.8 million instructions in `type` against 71.5 with the step skipped). An index of the function names a type inherits, built once per type from its parent's, is the follow-up (`ROADMAP.md`). Timings in time alone were undecided on a loaded machine.

## For the owner

- **The join of D4 is rejected rather than built.** Kotlin accepts a class that inherits `f(Int)` from one supertype and `f(String)` from another when each declares `f` once. Prism rejects it with `E4046`, "not supported yet". Options: (a) reject (chosen: no ported program or collection needs it, and its cost is a key per signature everywhere, which changes every symbol); (b) keys with parameter types for every member, a flag day for symbols and slots and the end of shared positions between `Comparator<T>.compare` and a class's `compare(Int, Int)`; (c) aliases, one member under two keys in a table (a second key list per member; possible later without changing what users write).

## Risks / Trade-offs

- A key depends on the supertypes (D2), so adding an overload to a superclass changes a subclass's keys: its tables change and a watched program restarts, as any table change does (D-019).
- An allocating function and an initializer per constructor cost one call per construction of a class with secondary constructors (about 1 ns), as open classes already pay.

## Migration Plan

Six task groups, each committed green: overloaded members (registration, keys, calls, overrides, imports); secondary constructors (grammar, sets, forms, order); the initialization pass over them; the two fidelity fixes; hot reload and the generator; measurements and documents.

## Open Questions

None that changes what is built.

## Review

A fresh adversarial review (2026-11-16) probed constructors, overload choice, keys across files, hot reload and the cache with small programs, compared every probe that runs with Kotlin 2.1.10 (offline, from the local Maven cache, JDK 21), extended the generator and ran it. Fixes, each with a fixture named after its scenario:

- **R1 (memory).** An extension of a class or interface named like a member declared once there, declared in another file, keeps the key `name()` (its own file does not overload the name), and `member_callee` dispatched it through the member's position: `A().f(false)` with `fun A.f(b: Boolean)` beside a member `f(c: Child, n: Long)` called the member with a `Boolean` and no second argument. A call is dispatched only when the type's member under the key is the function called ("An extension beside a member of another file"). The generator's three-file programs found it.
- **R2 (memory, crash).** The ABI entry of a class without a primary constructor named its superclass, written without arguments, as an interface: an importer did not know `B : A` as a subclass, and reading an inherited property of `B` overflowed the checker's stack; its layouts and tables would have been wrong too. The ABI takes the supertype that binds to a class for the superclass, as the checker does ("A class without a primary constructor in another file"). Found by the generator.
- **R3 (crash, fidelity).** The property initializers and `init` blocks of a class without a primary constructor saw the parameters of the secondary constructor that ran them, which Kotlin rejects; with two constructors whose parameter types differ, the second check's errors were dropped as duplicates by span and the backend panicked on an error node. A constructor's parameters are in scope in its own `super(...)` arguments and body only, and a later constructor drops only an error equal to one reported ("Initializers do not see a constructor's parameters").
- **R4 (crash).** Two constructors of one signature reached the backend (`DuplicateDefinition`): `E4010` now, as for two functions ("Two constructors of one signature").
- **R5 (silent wrong choice).** Members whose parameter types a type argument makes equal (`remove(element: E)` and `remove(index: Int)` on a `Box<Int>`, or two such constructors) were taken by the shortcut for duplicates and the first was called: `E4041` now, as Kotlin and D3 say ("Overloads that a type argument makes equal").
- **R6 (fidelity).** The most specific candidate ignored class subtyping (`f(Dog)` against `f(Animal)` was `E4041`); it is judged under the hierarchy ("A class before its superclass", a scenario added to the main `type-system` spec: the bug predates this change, which made it reachable through members).
- **R7 (fidelity).** A `fun interface` parameter was not comparable with a function type for a lambda argument, so D9 decided ahead of the other arguments (`pick({ it }, 1)` chose `(Int) -> Int, Long` where Kotlin chooses `F, Int`). It takes the lambda as its function's type does ("Another argument decides before the lambda").
- **R8 (fidelity).** A `fun interface` whose abstract function shares its name with a member that has a body was rejected with "has an abstract property" (a key test on `()`), and its SAM function was looked up by name ("A fun interface whose function is overloaded").
- **R9 (fidelity).** An extension of an interface of another file named like one of its members was `E4010` by name, and an extension of a sub-interface was never reached because the receiver was upcast to the member's owner before the choice. Interfaces follow D3 as classes do, and the upcast waits for the choice when the receiver's type has an extension of the name.
- **R10 (fidelity).** D10 covered reads and calls but not writes: `x.count += 1` after `x is Named` on an `x: Shape` was `E4006` ("A property of the declared type written after a test").
- **R11 (diagnostic).** D4's other half, one signature that two supertypes give two keys (overloaded in one, declared once in the other), was only a misleading `E4047`; it is `E4046` "not supported yet" too ("One signature overloaded in one supertype and not in the other").
- **R12 (diagnostic).** An `override` of a member that a supertype of a file not imported declares said "overrides nothing; the inherited ones are 'f(Int)'": it is `E4014` with the import to add ("An override of a member of a file not imported"). Kotlin needs no such import; the explicit-imports invariant does.
- **R13 (compile time).** `hierarchy-depth`'s `type` stage was over its bound (x2.52 per x2 at the review's start): `superclass_chain` tested a cycle with a linear scan, so each call was quadratic in the depth, and `overridden` built the whole candidate list for an override of the superclass's member. The chain uses a set and `overridden` walks the superclass chain lazily: 78.8 to 65.6 million instructions at depth 64, x2.36 per x2 (2048 levels: 28.6 s to 3.2 s). What stays quadratic is `record_overrides_below` and each class's walk of its ancestors for its keys, both cheap per step.
- **R14 (generator).** `overload_programs.rs` now also draws introducers that declare `f` once (keys by name alone, overloads below with parameter types) and splits half of the programs into three files, whose keys reach `B` and `C` from ABI entries. It found R1 and R2 on its fixed seeds. A cache test covers an interface that gains an overload ("An interface that gains an overload rechecks its implementers").
- **Runs.** The whole `compile_timing` suite with `PRISM_ASSERT_TIMING=1` after the fixes: every shape of this change within its bounds in instructions (`hierarchy-depth` `type` 4.99 to 65.59 million instructions from depth 8 to 64; `overloaded-members` x4.17 per x4); only `data-enum-sealed`'s `data-class-properties` (known, `ROADMAP.md`) and `data-classes` in time over theirs. The generator ran 7,234 and 7,934 programs in two four-minute runs, all as the oracle says; Kotlin 2.1.10 printed the oracle's output for 600 of them.
- **R15 (fidelity).** With a private primary constructor and one public secondary constructor, a construction outside the class took the first declared constructor and reported it private: the visible ones are chosen among whenever the class has several ("A private primary constructor beside a public one").

Differences from Kotlin left: an extension declared on a superclass is not found on a subclass's value (older, `ROADMAP.md`); `return` in a constructor body is rejected with a confusing `E4005` (Kotlin accepts it; `ROADMAP.md`); D4's joins; a `val` local with a written nullable type is narrowed by its initializer, so `val n: Int? = 3; f(n)` calls `f(Int)` where Kotlin calls `f(Int?)` (older, "Facts About Var Locals"); the checked early read of an object property where Kotlin reads `null`.

**D4 for the owner, measured against use.** The join is rare in UI code and absent from Kotlin's collections: it needs a class implementing two interfaces that both declare one function name with different parameters, or one overloading it and one not (two listener interfaces with an `onEvent` each). The error says what to write. Building it means filling a position by signature rather than by key: `implementation` and the class and interface tables would match an introducer's key to the member of its name and substituted parameter types, a lookup per inherited name that an index of names per type keeps linear; no key, symbol or position of today's programs would change (option (c)).
