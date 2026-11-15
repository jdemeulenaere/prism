# Design: classes

## Context

See `proposal.md`. This packet is packet 8 of [`docs/design/surface.md`](../../../docs/design/surface.md) and the core of stage 2 of [`docs/design/memory-model.md`](../../../docs/design/memory-model.md). Every decision here is the owner's ([D-003](../../../docs/decision-log.md)).

**Baseline.** `main` at `82acd350` plus the `uniform-words` implementation (`60cdf5e2`), which is applied before this packet. `object-headers` is archived. `smart-casts` is applied and `packages-and-imports` nearly, both unarchived; `overloads` and `numeric-tower` are proposed. Six probes on the release binary of `main` (2026-11-15 01:58) confirmed what this design says of shares today: `E4003` for `add` on a `val` list field, `E4017` for a string or a function value taken out, the guard's error for a `var` string lent across a write (D7); `E5004` for a field assigned through a local that a live closure borrows, and the same assignment accepted through a second share (D4). The first task reconciles this packet with what has landed since.

What the code does today, where this packet touches it:

- **Declarations.** A file holds functions, structs, enums, top-level values and extension properties (`prism_ast::Declaration`). `parse_declaration_after_annotations` reads the visibility, then the words `internal` and `const` as modifiers where a declaration starts, since no declaration starts with a name. Default visibility is private; `public-by-default` (packet 5) is not proposed yet.
- **Structs.** `Type::Struct { id, arguments }`, with its fields in `TypeTable` (`TypeDef::Struct`). A construction is `ExpressionKind::Construct`; a field is hidden where its modifier says (`E4007`); defaults are generators of the constructor path `<module>::<Struct>`. An importer lays structs out itself: their definitions, private fields included, are in the ABI and its hash.
- **Methods** are extension functions. A bare name in an extension body is `this.name` when the receiver has that field or extension (`implicit_this_field`, `implicit_this_callee` in `checker/names.rs`), and only the innermost `this` is consulted (`outer_receiver_with` reports the others).
- **Shares.** `Type::Rc(T)` is a counted reference to an object whose header names a descriptor of `T`; the reference is the contents' address. Reads look through it like a shared reference; `var` fields are writable through it; the contents are never moved out (`E4017`). An `Rc` is `Clone` and never `Copy`: a second use is `.clone()`, or `E5001`. A closure that owns its captures takes a share of the first `Rc` on each path it reads, before any `var` field (`CaptureMode::Share`, `decide_captures`). A composable's reference argument reached through an `Rc` is kept by a share (`KeepKind::Share`, `decide_durability`). A clone is an addition in place (`clone_share_inline`); a drop calls `prism_rt_object_release`.
- **The field guard.** A `var` field of a type that is not `Copy` is guarded: a borrow of it holds a run-time access until its statement or binding block ends, and a write during it ends the program (`field accessed while borrowed`).
- **Words.** An `Rc<T>` is already a word and converts to `Any` unchanged; `is` and `as` test the object's descriptor, in place for the unit's own and by `prism_rt_word_is` for a matching one of another unit.
- **Hot reload.** A slot records the contract of its code, built from type fingerprints, which are structural: a struct's covers its fields. Code with another contract gets a new slot, and code compiled before keeps the old one, so old values stay with old code. That works because every unit that mentions a struct is rechecked and regenerated when the struct changes.
- **Measured for this design** (release `prism` of 2026-11-15 01:58, the reference machine at 91% idle, best of 5 runs of 300 million iterations; programs in the proposer's scratch directory, to be rebuilt as `class_timing`): a loop reading a field through a share costs the same as the empty loop (172 ms each); the same read through a getter declared in another file costs 396 ms, 0.75 ns more per read; a read whose position is loaded from a list through two bounds checks, an upper bound for an offset loaded from memory, costs 277 ms, 0.35 ns more.

## Reconciliation

**2026-11-15, the first task of the apply**, against `main` at `28a9f250` (`uniform-words` archived with its review; `packages-and-imports` and `smart-casts` applied and under review; `overloads`, `public-by-default` and `numeric-tower` not landed).

- **Codes.** `E4041` is `overloads`'. The packet keeps the codes it listed: `E4042` `PropertyNotInitialized`, `E4043` `TypeNotWritten` (for members only) and `E4044` `InvalidClassDeclaration`. (For a few hours `public-by-default` was to land first with `E4042` for `TypeNotWritten`, and the first commit of this apply swapped the first two codes; that packet is withdrawn, see the note of D-012 below, and the artifacts are back to the numbering above. No code was written against the swapped numbers.)
- **Visibility stays private by default (D-012, the user's decision, relayed by the orchestrator on 2026-11-15).** `public-by-default` is withdrawn and will not land. For this packet: a class declared at top level is private to its file unless marked `package`, `internal` or `public`, as every top-level declaration is today, and nothing here assumes or implements a public default; a class's members are as visible as the class unless marked `private` (`protected` is reserved), as D14 has it; the written-type rule for members stays as D14 states it (usable in its file, `E4043` at a use from another file, quoting the text to write), and it is now the only "error at the first use" form: a marked top-level declaration without a readable type keeps today's error at the declaration (`E3001`). D14's last sentence ("`public-by-default` extends the same error to top-level declarations") and D23's remark that the member rule arrives before that packet no longer apply. Every scenario and fixture that uses a class or a function from another file marks it `public` or `internal`; the delta specs already did.
- **Imports are the original, explicit ones (the user's decision, relayed by the orchestrator on 2026-11-15).** A restore packet, `explicit-file-imports`, will remove the Kotlin package semantics of `packages-and-imports` (no implicit visibility between the files of a directory, no dotted `import a.b.C`, no default imports) and move the library back to its `/prism/...` module files; the old forms still work on `main`. This packet is written to be compatible now. Every fixture, sample port and document of it uses only root-anchored imports of library modules (`import /prism/core` for `println`, `import /prism/collections` for `listOf`, `import /prism/compose/runtime`, ...) and plain or root-anchored imports of workspace files, imports explicitly everything it uses from another file, and relies on no default import and on no declaration of another file of its directory being visible without one. Nothing of the design hooks into the package index or the "mentioned names" machinery: another file learns a class from the ABI of a file it imports directly, either as that file's own exported class (`ExportedSymbol::Class`) or as a type its exported signatures reach (the reachable definitions of `codegen-aggregates`, which carry a class's entry instead of a layout), and its members, accessors and offset cells all come from that entry. The one piece that the package index reads is the outline's entry for a class (`OutlineKind::Type` in `crates/prism-parser/src/outline.rs`), which lists a class by name as it lists a struct, so that a name-based lookup finds it while that machinery exists; the restore packet deletes it with the rest of the outline.
- **Delta specs.** Every block is ADDED but one REMOVED requirement (`extension-functions`, "Only the Innermost Receiver Is Implicit"), which the main spec still holds under that name. No requirement this packet adds exists in a main spec or in a delta of `overloads`, `public-by-default`, `numeric-tower`, `smart-casts` or `packages-and-imports`. `openspec validate classes --strict` is clean.
- **`uniform-words` as archived.** Its review made `e as? T` a conversion when it cannot fail (R3), so `t as? Todo` on a `Todo` is one here too, and gave the runtime's entry points a path that reaches the program thread's cache without a call (R4): an object constructed and dropped costs 2.6 ns, not the 3.34 ns D12 quotes, and a box 2.3 ns. D12's and D24's targets are differences against `Rc(struct)` and stand. Its R7 lists what is different from Kotlin for shares: the default text of a share is its type's name and a hash of the type; D16 keeps the identity hash for classes, which is one more runtime entry (`prism_rt_object_identity_hash`), and finds the members of `Any` on a class value, which R7 item 6 says no other type has yet.
- **Bit 3 of `TypeDescriptor::flags`** is free: bits 0 and 1 are `NO_CYCLE_FLAG` and `BOX_FLAG`, bit 2 is reserved by `uniform-words` D12.
- **Files and functions.** Every function the tasks name exists under that name on `main`; the type checker is split as `crates/prism-typechecker/README.md` says, and the tasks already name its modules. Two differences: the body of a secondary and of a primary constructor is built in `checker/classes.rs`, not in `bodies.rs`; and member functions, getters and setters are checked as the functions `ClassDecl::member_function`, `getter_function` and `setter_function` build (`crates/prism-ast/src/class.rs`), as the accessors of an extension property already are, with the class as a by-value receiver (`ReceiverMode::Consuming`, which no source can write on a class). That is D5 in the terms the checker has, and it puts a member's symbol, slot and default generators where an extension's are.
- **`smart-casts`** wants the "stored and final" flag of class properties: the ABI entry keeps `default_accessors` per property as D17 says, and group 8.4 reads it.
- **`overloads` has not landed** (task 1.2): group 9 waits, and until then two members or two constructors of one name are `E4010` (D9). **`public-by-default` is withdrawn** (D-012): group 10.1 adds `TypeNotWritten` itself, as `E4043`, and task 1.2's alternative ("D14's `E4043` is its error") does not arise.
- **Fixtures of group 2.** The parse-only scenarios of the `syntax` delta that declare a class are covered by `crates/prism-parser/tests/class_tests.rs` in group 2 and get their `prism check` fixtures in group 4, when a class checks; the rejected forms and "The words as names" have fixtures from group 2. The Rust test of task 2.5 is not written: the stub it would pin lives for one commit.

**2026-11-15, later in the apply**, after the rebases on `main` at `39727e5c` and `1e97e5a0`:

- **`overloads` landed and is archived** while groups 3 to 8 were applied. Group 9 (secondary constructors, overloaded members) is not applied: it was unblocked when the rest was being measured, and it needs a class's constructors and member functions as candidates of `overloads`' resolution (`checker/overloads.rs`, `Source` and `candidates`), which is a change of that machinery, not of this packet's. Until it lands a secondary constructor is `E4044` ("not supported until functions can be overloaded") and two member functions of one name are `E4010`. The scenarios of the two requirements on secondary constructors, and "A private constructor" as written (its class has one), have no fixture; `classes/a-private-constructor--called-by-a-member` covers the visibility of a constructor.
- **`InferenceKey` carries where a declaration is** (`overloads`, D15): member functions are keyed by their declaration's start, as extensions are.
- **The member-clash error of an extension** (`E4010`, "can never be called") is skipped for a class receiver of another file, where D9 accepts the extension silently.

## What the apply changed

Each line is a difference from the decisions below, with its reason. The delta specs are edited to match where a scenario said otherwise.

- **D2, how a class is recorded.** There is no `TypeDef::Class`: a class's contents are a `TypeDef::Struct` under the class's id, and a side table of the type table (`ClassDef`: which fields are checked, and whether another file declares the class) says that the struct is a class's contents. Every rule for a struct in an `Rc` then applies from MIR on with no new arm, and `Type::Class` is lowered to `Rc(Struct)` once, by `TypedFile::with_lowered_classes`, where a file's MIR is built.
- **D9, one table per class.** A member function is kept under its name with `()` appended, so a function and a property of one name coexist, as in Kotlin (`fun pet()` beside `val pet`, which a scenario of D13 writes); a property with a written accessor and a function of one name is `E4010`, since both would be the function `m::C.name`.
- **D9, operator members.** Only the conventions whose receiver is a value are accepted as members (`plus`, `minus`, `times`, `div`, `rem`, `unaryMinus`, `not`, `invoke`); `get`, `set`, `contains`, `compareTo`, `iterator` and `equals` as members are `E4044` until their conventions take an owned receiver. An `equals` operator extension on a class is `E4044` too.
- **D11, accessors need a written type.** A property with a written getter or setter and no written type is `E4044`. `field` is resolved as a member no source can spell (`name#field`), stored where the property is.
- **D12, errors in a constructor are located where they are written.** A constructor receives its caller's location for one use, the creation site of its object: its body is not a `@TrackCaller` body, so a run-time error or a state created in an initializer is located in the class, not at the construction.
- **D13, the check is a MIR statement**, `check initialized <place>`, before the read of the payload, not a branch to a block: no block is added per read, and the error is raised through `prism_rt_panic` with `PanicKind::UninitializedProperty` (22), with no new runtime entry point. `prism_rt_object_allocate_zeroed` is called for contents over 128 bytes; smaller ones are cleared in place, a store per word.
- **D13, a share is read under the guard.** `Rvalue::Share` of a place that crosses a guarded field takes a momentary shared access, as a `Copy` read does not: without it a generic writer's drop-then-assign of a `var` property of class type could be observed between the two.
- **D13, the message of a property left uninitialized** names the `if` or `when` whose branches disagree as a related location, not the condition's text.
- **D14, `E4043`'s help** says what to write in general terms (`val name: Type = ...`); it does not quote the inferred type, which would need the summary of the defining file's check in the importer. (The review made it quote the line: R6.)
- **D16, `===` on `Any`** is `==` on `Any`: identical for objects of classes, boxes and immediates, and different only for an `Rc<T>` held in an `Any`, compared by contents until `Rc` goes. A cast of an `Any` place to a class clones the word, so the `Any` stays usable.
- **D17, the ABI.** `AbiType` has no `Class` variant: a nominal type carries its kind (`NominalKind::Class`). A private class reachable through a signature has an entry without members. The hash covers the presence of each default and what it reads, as for functions.
- **D18, what an importer sees.** The contents of another file's class, in the importer's type table, are the stored properties its ABI entry gives with default accessors and a written type, in the entry's order; their positions are not the object's, and every access goes through a cell. A generic instance takes the view of the file that declares the generic (`TypeTable::extend_from` prefers the declaring file's record), so an index never meets another view's field list.
- **D19, the layout fingerprint** covers offsets and storage type fingerprints, not names: renaming a property restarts nothing. (Unsound, and reversed by the review: R3.)
- **D20, how the restart is asked.** The session requests a `PendingReload::restart`: at its next reload point the program thread prints the lines and ends its run as after a runtime error, with no lock held, and the session starts `main` in a fresh program. The prepared module is never applied.
- **D22, a reference parameter given a class value that is not durable** is kept as a share moved into the composition (`ArgumentKeep::Moved` over `Rvalue::Share`), compared by identity through its slot's equality entry, and passed as the address of that slot. So `TodoRow(todo: &Todo)` skips when it is given the same object, and the todo app with its model as classes recomposes exactly what `examples/apps/todo` does. A parameter of class type by value is still not keepable.
- **D10 costs one probe for most names.** A bare name is looked for on the receivers in scope only when some field, member or extension is declared under that name (a set of names kept by the checker): `Column`, `Row` or `println` nested in receivers cost one hash probe, where the rule as written cost one per enclosing receiver and made `nested-receiver-lambdas` grow x2.5 per doubling.
- **Found by the timing shapes.** `class-members` showed the backend's support check walking a class's stored properties at every use of the class (x11 per x4): it now stops at an object, whose contents are the constructor's business.
- **Not written.** The Rust tests of tasks 7.3, 10.3, 10.4 (`lowering_tests.rs`, `contract.rs`) and 12.2's trace test, and the fixtures `compilation-and-abi/*` and the parse-only `syntax` fixtures of group 4: the same behaviour is pinned by executable fixtures and by `cache_tests.rs` (a private property added to an imported class; edits that keep and that change the hash), but not at the level of an artifact. Smart casts on `val` properties (8.4) needed no code: the flow pass already narrows a path of `val` fields, and says of a `var` property why it does not.

## Goals / Non-Goals

**Goals:**
- A Kotlin model class compiles and behaves as in Kotlin, with no memory syntax on its instances.
- No memory unsafety from any mix of classes with structs, references, `Rc`, closures and composables, argued from rules that exist.
- No error about moves, borrows or lifetimes on a class value.
- A class's private members, initializers and bodies outside its ABI hash, and its layout outside every other file's code.
- Nothing built that stage 3 or stage 7 must delete beyond what the hybrid period requires, each such piece named.

**Non-Goals:**
- Generic classes, shared function values, interfaces, inheritance, `override`, data, enum, sealed and value classes, `object`, `companion object`, `inner`, `by`, `lateinit`, member extensions, labels (`this@Outer`), `inline`. See "What comes next".
- Removing counts (stage 5), making strings and lists objects (stage 3), composables that keep class parameters (stage 4).
- Exceptions: run-time errors stay located panics until `exceptions-surface`.

## Decisions

### D1. `class` is Kotlin's grammar, read through words that stay identifiers

```
[visibility] class Name [[visibility] constructor] [(parameters)] [{ members }]
parameter:  [visibility] (val | var) name: Type [= default]  |  name: Type [= default]
member:     [visibility] (val | var) name[: Type] [= initializer] [accessors]
            init { ... }
            [visibility] [operator] fun name(parameters)[: Type] body
            [visibility] constructor(parameters) [: this(arguments)] [{ ... }]
            [visibility] class ...
accessors:  get() = expression | get() { ... }      on the lines after the property,
            [visibility] set(value) { ... } | [visibility] set     in either order
```

- `class` is a declaration word where a declaration starts, as `internal` and `const` are: no declaration starts with a name, so `val class = 1` keeps its meaning. `init` and `constructor` are words at the start of a member; `get` and `set` after a property, as they already are after an extension property; `field` is a name bound inside an accessor of a property with a backing field.
- A member function may be `@Composable` and may be an `operator`. Annotations are read as on any declaration.
- `===` and `!==` are new tokens at the precedence of `==`.
- Rejected by the parser with `E2001` and a message naming what is missing: type parameters on a class or on a member function; a supertype list; the modifiers `open`, `abstract`, `sealed`, `data`, `enum`, `value`, `inner`, `annotation`, `override`, `protected`, `lateinit`, `inline`, `infix` and `suspend`; `object` and `companion object`; `by`; an extension function or property as a member; a class in a function body; `this@Label`.

**Compile-time cost.** One comparison of an identifier's text where a declaration or a member starts.

Rejected: **`class` as a keyword now.** Reserving a word is `old-surface-removal`'s kind of change, as `uniform-words` decided for `is` and `as`; the other five words are soft keywords in Kotlin too. **Leaving out accessors or `init`**: four of the six study programs write `get()`, `private set` or `init`. None writes a secondary constructor; they stay in because a secondary constructor is only a function that calls another constructor, in a task group of its own.

### D2. In the type checker a class is its own type; from MIR on it is the share of its contents

`Type::Class { id, arguments }` is a new variant of `prism_typed_tree::Type` (`arguments` is always empty in this packet). `TypeDef::Class` holds the class's stored properties as storage fields, so `TypeTable::struct_fields(id)` answers for a class's **contents**: the struct, never written in source, that an object holds. `Type::Struct { id }` with a class's id is the type of those contents and appears only under a dereference of a class value.

- The type checker and the typed tree see `Type::Class`. Diagnostics and `prism dump-typed-tree` print `Todo`. Where a rule of `ownership` or `references` speaks of an `Rc`, it applies to a class value: one function, `Type::shared_contents`, gives the contents of an `Rc<T>` and of a class, and the checker's sites that mean "a counted reference" call it; the sites that mean "the user wrote `Rc`" keep matching `Type::Rc`.
- The MIR builder maps `Type::Class { id }` to `Type::Rc(Type::Struct { id })` where types enter a body. The borrow checker, the compose transform and code generation see a share of a struct, and `prism dump-mir` prints `Rc<Todo>`. They read the class flag of the definition in four places only: loans (D4), fingerprints (D19), the layout of another unit's class (D18) and equality (D16).

**Compile-time cost.** One match arm at each mapped site; nothing per class.

Rejected:
- **A class as `Rc<struct>` in the checker too.** Every rule about what the user wrote (`*c`, patterns over a struct's fields, `Rc(...)`, help that names `.clone()`) would need an exception for classes, and a missed one shows the contents to the program.
- **`Type::Class` through MIR and code generation.** About fifty sites that handle `Rc` would gain an arm, and "judged by the machinery that exists" ([migration study](../../../docs/design/studies/migration.md), section 3) would become "judged by new arms".

### D3. A class value is shared wherever another value would move; it is never moved from a place

A class type is `Clone` and never `Copy`, as `Rc<T>` is. The one new rule: **a consuming use of a place of class type takes a share and leaves the place as it was.** A place is a local, a parameter, `this`, a property, an element, a top-level value, the referent of a reference, a capture. A consuming position is what `ownership` lists: an initializer, an assigned value, a by-value argument, a receiver passed by value, a returned value, a stored property or element. A temporary (a call's result, a construction) is moved, as today: it has no other holder.

So counting is naive, as the migration plans for stage 2: every owning use retains and every scope end releases. A binding of class type holds its share from its initialization to the end of its scope.

- In the typed tree a share is a new node, `ExpressionKind::Share { place }`, built by `consume` (`checker/ownership.rs`) where it builds `Move` today. `check_move_source` returns at once for a class type.
- In MIR it is `Rvalue::Share(Place)`: read the reference at the place, add one reference to its count, give the reference. It is a statement, not a call, so it ends no block. The borrow checker treats it as a read of the place.
- In code it is the load and `retain_share`: three instructions.

**Run-time cost.** A share taken and dropped costs 0.57 ns (`object-headers`, measured). The stage 0 spike ran the todo app with every model shared and no count removed: 5% on a typing pass.

**Compile-time cost.** One node and one statement per share; a drop per binding, which exists today for every `Rc`.

Rejected:
- **The last use of a local moves**, as this packet was first asked to do. It is stage 5's first removal. Decided after the judge it needs to know that no borrow of the object reached through the local is live, which is the judge's own loan data; decided before, a wrong answer is a spurious `E5003` on a class value. And it changes when an object dies (D-drop), which stage 5 must decide once for every removal. Naive counts are also what stage 5's differential runs compare against.
- **A class type as `Copy` whose copies count.** Every site that asks `is_copy` would have to be audited for "plain bits", and a missed one is a missing count: a use after free. With `Clone` and an inserted share, a missed site is a spurious error.
- **Implicit copies for every `Clone` type** (strings included): a hidden allocation per use, which stage 3 replaces with a count.

### D4. How each ownership rule treats a class value

| Rule (spec) | A value of class type |
|---|---|
| Consuming positions, moves (`ownership`) | Shared from a place, moved from a temporary (D3). `E5001` cannot name a class value: no place of class type is ever moved. |
| Moves take whole values (`E4017`) | Never applies: a property, an element, a referent, a top-level value or a capture of class type is shared out. |
| Explicit `.clone()` | Accepted and redundant: it is the share D3 inserts. |
| Markers | A struct or enum that holds a class value cannot be `Copy` (`E4016`); it may be `Clone`. A class satisfies a `Clone` bound and not a `Copy` bound. |
| Borrows (`references`) | `&Todo` is a reference to a place that holds a reference; reading through it shares out. Nothing lends an object's contents as a struct: a `&` of the contents has no spelling. A borrow of a property of single-owner type borrows through the class value as through an `Rc` (D7). |
| Borrowed values cannot be assigned or moved (`E5003`, `E5004`) | A class place is never moved. A borrow of or through a class value locks only the place that holds the reference: assigning that `var` local while the borrow is live is still rejected, and no assignment to a property is ("Loans stop at an object", below). |
| Parameters and receivers | Owned values: the caller shares in, the callee releases (D5). |
| `var` properties | Writable through any reference: `var` fields are already writable through any path. The new value is written, then the old one released. |
| The field guard | A read of a `var` property of class type shares out and holds no access past the read. A path that continues through such a property reads a temporary share first (D6), so no access is held on it across a call. A `var` property of a single-owner type keeps the guard (D7). |
| Closures that borrow | Capture their paths by borrow, as today, through the class value as through an `Rc`. The borrow locks the place that holds the reference and nothing inside the object. |
| Closures that own their captures | Take a share of the first class value on each path they read, before any `var` property, and read the rest when they run: the rule for `Rc`, which is how a Kotlin lambda reads a property. They never copy a path through a class value, so a closure built in an initializer sees later initializations (D13). `E4028`'s second case (a non-`Copy` capture the builder does not own) cannot name a class value: it is shared. |
| A captured `var` local (`E4028`) | Unchanged, whatever its type: the error is about the variable, which an owning closure cannot share until captured variables are cells (`inline-functions`). |
| Closures the composition keeps | Capture a class value by share when the place is not durable, by pointer when it is. Never `E4037`. |
| Arguments of composables, durability | A class value given to a parameter of class type is an owned argument, shared in. Given to a reference parameter, it is passed as a pointer when its place is durable, and otherwise the group keeps a share (D22). A `val` property is a durable step; a `var` property is not. Never `E4037` or `E5001`. |
| Drop | D-drop below. |

**Loans stop at an object.** Today a borrow of a local that holds an `Rc`, or of a path through it, makes every assignment through that local an error while the borrow is live. Probed on the release binary: `val show = { println(c.n) }; c.n = 3; show()` is `E5004` for `c: Rc<Counter>`, and so is the same program when the closure captures `c` whole. For a class that would reject a lambda kept in a local across a property write, which is ordinary Kotlin. So, for a class value: a loan whose path dereferences it restricts the path up to the place that holds the reference, and nothing after it. The local cannot be assigned while the borrow lives, which keeps the object alive; a write of a property never conflicts.

This gives up no soundness, because the static conflict never carried any: the same write through a second reference (`c.clone().n = 3`) is accepted today. What protects a borrow into an object is what protects it against that second reference: a `val` property is not assigned after construction, a guarded `var` property holds a run-time access while it is borrowed, and any other `var` property is `Copy` data that a write cannot invalidate. `Rc<T>` keeps today's conflicts: no existing program changes. Compile-time cost: one test per loan when it is gathered.

**Drop order (D-drop).** An object is destroyed when its last reference is released, through its header's descriptor (`object-headers`). A reference is released: a local's at the end of its scope, in reverse order of declaration; a parameter's and `this` at the end of the callee; a temporary's at the end of its statement; a property's when it is assigned (after the write) and when its object is destroyed, properties in declaration order; an element's and a capture's with their owner. Stage 5 may move the release of a local earlier where its last use hands the reference on; it decides whether that is observable through library destructors. No class has a drop hook in this packet (D23).

### D5. Parameters and receivers of class type are owned

A parameter or receiver whose declared type is a class is passed by value: the argument is consumed (D3), and the callee releases it when it returns. This holds for members (D9) and for extensions on a class type, whose `this` is the class value where an extension on a struct gets a `&T`.

Why owned, when the target convention is "parameters and receivers are borrowed": borrowed needs a rule for which arguments the caller must retain for the call (one read from a `var` property, an element or a variable a closure assigns) and a parameter local that is not released. Both are stage 5's borrowed reads, checked against naive counts. Owned is expressible in today's language, which is what the soundness argument rests on (D8).

**Run-time cost.** One count pair per class argument and per member call: 0.57 ns. `class_timing` reports a member call against a call of an extension on `&T` (target: at most 1.2 ns more).

**Compile-time cost.** A share at the call and a drop in the callee, both existing shapes.

Rejected:
- **`this` as `&contents`**, as an extension on a struct called through an `Rc` gets today. `this` could then not be shared again (stored, captured by an owning closure, passed on) without a new conversion from a borrow to a share, and a receiver read from a `var` property would hold the guard's access for the whole call: `holder.current.rename()` would end the program when `rename` replaces `holder.current`, which Kotlin runs.
- **`this` as `&Todo`** (a borrow of the place): the same guard, and two loads per property read.

### D6. A path through a `var` property of class type reads a temporary share

Where a place expression continues after a `var` property, a list element or a top-level value of class type (`holder.current.title`, `todos[i].done`), the object read there is shared into a temporary that lives to the end of the statement, or of the binding's block when a borrow of what follows is bound to a `val`. The rest of the path is read from the temporary. A `val` property of class type is read in place: it cannot be assigned after construction, and its object lives as long as the one that holds it.

Why: without it, `show(holder.current.title)` borrows through the guarded field `current` for the call, and a callee that assigns `holder.current` ends the program with `field accessed while borrowed`. With it the access ends with the read, and the temporary keeps the object alive: the count pair that replaces the guard in the target.

**Run-time cost.** One count pair per such step. **Compile-time cost.** One temporary and one share.

### D7. Properties of single-owner types keep today's rules for fields of shares

Until stage 3, `String`, `List<T>`, structs that are not `Copy`, enums with payloads and function values are single-owner values. As a property of a class they behave as a field of a struct in an `Rc` does today:

| The program writes | It gets |
|---|---|
| `todo.title.length`, `println(todo.title)`, `"${todo.title}"`, `show(todo.title)` for a `&String` parameter, `for (x in model.items)`, `model.onDone()` | Accepted: the property is lent for the statement or the loop. |
| `model.items.add(x)` | Accepted for a `var` property. For a `val` property of type `List<T>` it is `E4003`, as through any share today: until stage 3 a list that changes is a `var` property, or a state list, where Kotlin writes `val items = mutableListOf<T>()`. |
| `val t = todo.title`, `take(todo.title)` for a `String` parameter, `other.title = todo.title`, `return title`, `val f = model.onDone` | `E4017`, with help naming `.clone()` where the type has it, and a borrow. |
| a `var` property of such a type written while it is lent (`for (x in model.items) { model.items.add(x) }`, or a callee assigning `model.name` while it was lent to it) | The run-time error `field accessed while borrowed`. |
| `model.name = "new"`, `model.items = listOf()` outside such a borrow | Accepted: the new value is written and the old one dropped. |

Scalars, `Copy` structs, class values, `Rc` and `Any` are copied or shared out and never lent. So what a user of this packet still sees of the old model is confined to strings, lists, inline structs and function values, and goes with the stages that make them objects (3 for strings, collections and structs; `shared-function-values` for function values). Fixtures written now use `.clone()` there; stage 7's codemod removes it.

Rejected: **copying a string out of an object implicitly.** It would give Kotlin's meaning (strings are immutable) at the price of a hidden allocation per read, in code whose allocation counts the frame tests pin; and it is a second kind of implicit copy, deleted one stage later.

### D8. Why mixing classes with structs, references and `Rc` is sound

Every program with classes has the same meaning as a program in today's language, its translation, plus four additions, each argued here.

**The translation.** A class `C` is a struct `C'` whose fields are the class's stored properties (`val` for `val`, `var` for `var`, hidden outside the class), and the type `C` is `Rc<C'>`. A member function is a function whose first parameter is an `Rc<C'>`. A constructor is a function that makes `Rc(C'(...))` and returns it. A consuming use of a place is `place.clone()`. A path through a `var` property of class type (D6) is `val t = holder.current.clone()` before the statement. An assignment to a property is made through a second reference (`val w = c.clone(); w.n = v`), which is what "Loans stop at an object" (D4) amounts to. Every rule of `ownership` and `references`, the judge and the guard then apply as they do to that program, which today's compiler accepts or rejects soundly.

**What the translation does not cover.**

1. **Initialization in place.** A constructor allocates the object zeroed and writes its properties one by one while `this` is already a reference (D12), where `Rc(C'(...))` builds the contents first. A `val` property is therefore written once after `this` may have been seen. Sound because: a property whose zero bytes are not a value of its type is stored as a nullable and read through a check (D13), so no reference is ever formed to an uninitialized value of such a type; a property whose zero bytes are a value (a number, a `Boolean`, a `Char`, a nullable) reads as that value. The single write of a `val` happens in the constructor, which no borrow of that property can be live across: a borrow lives at most to the end of its statement or binding block in the code that took it, a callee cannot return a borrow of a property it read through a share it was given by value, and a property of a checked type has no borrow before its write.
2. **Rules that assume a `val` field never changes.** Three read a `val` field as fixed: copies captured by owning closures (they share the object instead, D4, since the path goes through a class value); copies captured by closures the composition keeps (such a closure is built only in a composable body, which no constructor can be running below: constructors are not composable and cannot call composables); and smart casts on `val` properties, which use only "is not null", a fact initialization cannot undo.
3. **`this` as an owned share in the constructor**, released if construction does not finish. Until exceptions exist nothing leaves a constructor but its return or the end of the program.
4. **Layout the unit does not know** (D18): another unit reads a property at an offset loaded from a cell. The cell is filled from the layout of the unit that allocates the object, and a program never holds two layouts of one class (D20).

The contents `C'` are never a value: nothing constructs one outside an object, takes one out, or names its type. So every `C'` lives at the contents' address of an object with a header, which D3's share (an addition to the count word at minus 16) relies on.

**How it is checked.** A generator of programs (`class_programs`, task group 12) writes each program twice: with classes, and as its translation above in today's language (`Rc`, `.clone()`, extension functions). It mixes classes with structs, references, `Rc`, lists, nullables, closures that borrow and that own, and `var` properties replaced during calls. Both forms must give the same verdict from `prism check` and, when accepted, the same output under `--check-allocations`, which fills and quarantines freed memory, with no leak and no invalid free. The nightly workflow runs it for a time budget; a fixed seed runs in the suite. This is the fuzzer the migration study asks for from stage 2 on.

### D9. Members: one lookup, members first, symbols from the class's path

A member function is a function declared in the class body, with the receiver `this` of the class type (D5). A member property is D11. A class's members are in one table per class, by name (`TypeDef::Class`), so a lookup is a hash probe.

`value.name` and `value.name(...)` on a class value resolve in this order: a member of the class visible at the use (D14); then a member of `Any` (`toString()`, `hashCode()`, D16); then a receiver function value named `name`; then an extension. A member that is not visible does not count, as a hidden field does not today. An extension declared in the class's own file with the name of a visible member (and, once `overloads` lands, its parameter types) is `E4010`, as an extension named like a field is today: Kotlin only warns that it is shadowed.

Overloaded members and several constructors are resolved by `overloads`' rules. Until it lands, a class with two members or two constructors of one name is `E4010`; the task group for secondary constructors waits for it.

**Symbols.** A constructor is a function named like its class, as Kotlin's `::Todo` is: `m::Todo`, and `m::Todo(Int, String)` when the class has several (`overloads`, D13). A member function is `m::Todo.toggle`, a getter `m::Todo.label`, a setter `m::Todo.label#set`, as extension properties are named. A nested class is `m::Outer.Inner`. Default generators, closures and slots derive from these as for any function.

**Compile-time cost.** One hash probe per member access; one per enclosing receiver for a bare name (D10).

### D10. Every enclosing receiver is implicit, innermost first

A bare name that is no local resolves through each enclosing `this` in turn, innermost first: at each receiver, a visible member, field or member property of its type, then an extension on it; then the file's and the imports' declarations. The first receiver that has the name wins. `this` alone is the innermost receiver. An outer receiver used inside a lambda is a capture of that lambda, by the capture rules (a class `this` by share when the lambda owns its captures).

This replaces "Only the Innermost Receiver Is Implicit" and its `E4001` help. Context parameters keep their rule: a call's context is the innermost receiver or the enclosing function's (`extension-functions`).

**Compile-time cost.** One member probe and one extension probe per enclosing receiver for a bare name that is no local; the nesting is lexical and shallow. The shape `nested-receivers` holds it linear in the depth.

Rejected: **`@DslMarker` now.** It restricts this rule for scope types, and the toolkit's scopes become interfaces in packet 9; it comes with them.

### D11. Properties: a backing field unless every accessor is written without `field`

A property is **stored** when it is a constructor `val` or `var`, when one of its accessors is the default one (a `val` without a written getter, a `var` without a written getter or setter), or when a written accessor uses `field`: Kotlin's rule. Otherwise it is **computed** and takes no room in the object. Kotlin's rules for what may be written are kept: a computed property takes no initializer and a `val` no setter (`E4044`); a stored property without an initializer is assigned in an `init` block or a constructor body (D13). An accessor follows the property's type on the same line or on the next lines, and starts on a next line after an initializer, where a word after the expression would read as part of it.

- A read of a property with the default getter is a read of its place in the object, as a field's. With a written getter it is a call of the getter.
- A write of a `var` with the default setter is a write of the place. With a written setter it is a call of the setter, as for a writable extension property (`#set`), and a compound assignment reads then writes with its receiver evaluated once.
- `private set`, or any visibility on `set`, hides the write where that visibility says (`E4003` with a note naming the setter's visibility).
- In an accessor `field` is the place of the backing field.

A property has **default accessors** when neither accessor is written. That is read from syntax, is in the ABI (D17), and is what makes a `val` stable for smart casts (`surface.md` section 2, rule 3) and readable in place from another file (D18).

**Compile-time cost.** None beyond the member probe.

### D12. A constructor is a function; construction follows Kotlin's order

`Todo(1, "a")` is a call of the constructor `m::Todo`, never an `ExpressionKind::Construct`. The primary constructor's body, in order:

1. allocate the object, zeroed, from the class's descriptor and the caller's location, and bind `this` to it;
2. store each `val` or `var` parameter in its property, in parameter order;
3. run the property initializers and `init` blocks in the order they are written;
4. return `this`, moved out of its local: the one move of a class value from a place, written by the compiler where nothing can use the local afterwards.

`this` is a class value from step 1: initializers and `init` blocks may call members, pass it and capture it. Plain parameters are in scope in initializers and `init` blocks only. The name of a `val` or `var` parameter denotes its property there, not a second binding: a `String` argument has one owner, which step 2 makes the object, so `val size = text.length` reads the property. Kotlin reads the parameter; the two differ only when an `init` block assigns the property through `this` and then reads the bare name, or assigns the bare name, which Kotlin rejects. Stage 3 can make the name the parameter again, once a second reference to a string costs a count. Defaults are generators called by the caller, as for any function, so their text is in no caller.

A secondary constructor evaluates the arguments of `this(...)`, calls that constructor, binds `this` to its result and runs its body. In a class with a primary constructor every secondary one delegates, directly or through another (`E4044` otherwise, and for a cycle). In a class without one, a constructor that does not delegate does steps 1 and 3 itself before its body.

The constructor tracks its caller, as a `@TrackCaller` function does, so that an object's creation site in a leak report is the `Todo(...)` expression.

**Run-time cost.** One call per construction where a struct in an `Rc` is built in place: `class_timing` reports an object of two properties constructed and dropped against `Rc(struct)` (3.34 ns today; target at most 1.5 ns more). The zero fill is skipped when D13's pass proves that no property is read or `this` used before every property is written, which holds for a class whose properties are constructor parameters and initializers that do not mention `this`.

**Compile-time cost.** A function per constructor.

Rejected: **construction in place at the call** (as a struct's): the caller would need the layout (D18) and the initializers' text.

### D13. Early reads: checked where zero is not a value, and proved away where the pass can

**Storage.** A property whose type is a number, a `Boolean`, a `Char` or a nullable is stored as its type: before its initialization it reads as zero, `false` or `null`, as in Kotlin. A property of any other type `T` is **checked**: its storage is a `T?`, `null` until initialized. For a class, an `Rc`, a `Heap` or an `Any` that is the same word, with zero for uninitialized. For a `String`, a `List`, a function value, a struct or an enum it is the nullable's tag and the value, 8 bytes more per property, until stage 3 makes them references.

**The check.** A read of a checked property tests the storage for `null` and, when it is, ends the program with the located error `uninitialized property: '<name>' of <class> was read before it was initialized` (`PanicKind::UninitializedProperty`, status 101). `exceptions-surface` turns it into `UninitializedPropertyAccessException`. For a reference the test is a comparison of the word the read loads anyway.

**The pass.** One forward pass over each class body, in the order construction runs it (constructor properties, then initializers and `init` blocks as written, then each constructor body), over a bit set of stored properties:

- a property that is not initialized on every path to the end of construction is `E4042`, at the property;
- a direct read of a property (`name` or `this.name`) in an initializer or `init` block before it is definitely initialized is `E4042`, at the read, as Kotlin's "must be initialized";
- an assignment to a `val` that is already or possibly initialized is `E4003`;
- a direct read after the property is definitely initialized carries no check;
- the first write of a property, where the pass proves it is the first, stores without dropping an old value; any other write is an ordinary assignment, whose drop of a `null` old value does nothing;
- when no `this` is used, other than in such direct reads and writes, before every property is initialized, the allocation is not zeroed.

Every other read keeps its check: in members, in lambdas, in other files. `surface.md` (section 9, item 3) asks this packet to keep it and measure before proving more; `class_timing` reports a read of a `String` property and of a class property with and without it.

**Run-time cost.** For a reference property, a compare and a branch never taken on a loaded word. For a string or a list, one more byte load. **Compile-time cost.** The pass is linear in the constructor's statements times the properties divided by 64.

Rejected:
- **Forbidding `this` before every property is initialized**: D-007 rejected it; view models pass `this` and capture it in initializers.
- **A bit per property in a hidden word**, set at initialization: a second kind of check, and a store per initialization, for types that become references in stage 3.
- **Testing a word of the value that is never zero** (a string's pointer) instead of a nullable: no tag byte, but a struct or an enum has no such word at a fixed place, so two kinds of check again.

### D14. Visibility of members, and members without a written type

A member takes the visibility words of declarations. Unmarked, it is visible wherever its class is, as an unmarked struct field is; that is Kotlin's public member, whatever `public-by-default` later does to top-level declarations. `private` is Kotlin's: visible in the class body, its nested classes and the lambdas written there, and nowhere else in the file. A constructor's visibility is written before `constructor`. A use where the member is not visible is `E4007`.

**The written-type rule, for members.** A member's type is written when its text gives it: a written property or return type, `Unit` for a block body, the type of a literal initializer. Any other member (`val items = mutableStateListOf<Todo>()`, `fun count() = items.size`) is inferred in Phase 2, is usable in its file, and is in the ABI by name only. A use from another file is `E4043`, quoting the declaration with the text to write. This is `surface.md` section 4 applied to members now, because today's rule (an exported declaration without a written type is an error where it is declared) would reject most property declarations of a Kotlin class. `public-by-default` extends the same error to top-level declarations.

**Compile-time cost.** None: Phase 1 reads the member's own text.

### D15. Nested classes

A class declared in a class body is `Outer.Inner`: its own type, with no reference to an `Outer` instance. It is named `Inner` in `Outer`'s body and `Outer.Inner` elsewhere; it sees `Outer`'s private members when it holds an `Outer`. Its identity is `<module>::Outer.Inner`. A file that can name `Outer` can name `Outer.Inner` where `Inner` is visible.

### D16. Identity, `Any`, text and hash

- `==` and `!=` on two class values compare the references, with `null` for nullable ones. One operand converts to the other's type, as for any `==`. `===` and `!==` do the same, and are accepted on class values and on `Any` (where two boxes of equal value are identical, `generics.md` 3.5); on any other type they are `E4002` with help naming `==`, until that type's stage.
- A class value is a word: it converts to `Any` unchanged (`uniform-words`, D5), `x is Todo` and `x as Todo` test the object's descriptor (D19), and `Todo?` is one word with zero for `null`.
- `toString()` and `hashCode()` are the members of `Any`, found on a class value after its own members: `<class>@<hash in hexadecimal>` with the class's qualified name, and the identity hash. `print`, `println` and templates accept a class value through them.
- A member named `toString`, `hashCode` or `equals` with `Any`'s parameters is `E4044`: it hides a member of `Any` and needs `override`, which `interfaces-and-inheritance` brings. Until then no class can make the member and the `Any` view of one object disagree.

**Run-time cost.** A comparison of two words. **Compile-time cost.** None.

### D17. The ABI entry of a class

`ExportedSymbol::Class`, for a class that is not private:

- its name, visibility and (later) type parameters and supertypes;
- each constructor that is not private: its visibility and parameters, with the presence, not the text, of each default;
- each member function that is not private, as a function entry;
- each property that is not private: name, `val` or `var`, its type when written (D14), the setter's visibility when it differs, and whether each accessor is the default one;
- the names of its nested classes that are not private, which have entries of their own.

The hash covers exactly that. It covers no private member, no initializer, no accessor or function body, no `init` block, and not the order or types of stored properties: a property is found by name. So adding a private property, changing an initializer or reordering members rechecks no other file.

A class type in a signature is `AbiType::Class`, by its identity.

**Compile-time cost.** Phase 1 reads the class header and member signatures from syntax, linear in the members.

### D18. Another file reads a stored property at an offset loaded from a cell filled at link

A class's layout depends on its private properties and on types Phase 2 infers (`private val cache = build()`), so it cannot be in the ABI, and a unit's code must not depend on another file's Phase 2 (the hermetic-builds invariant). Three ways for another unit to read `todo.title`:

| | Run time, per read | Compile time and machinery |
|---|---|---|
| **An accessor call** in the class's unit, through the function table | 0.75 ns more than a direct read, measured (396 against 172 ms for 300 million reads); a call's code at each read, and D-010's test after it | Nothing new at link. But a read of a single-owner property must return a borrow with its guard bracket (3.1 ns measured for a returned borrow), and the typed tree needs two shapes for one access. |
| **An offset cell**: the unit declares a 4-byte cell per property of another unit's class it uses; the linker fills it from the layout the class's unit exports | At most 0.35 ns more, measured with two bounds checks the cell does not have; one load from the unit's own data, which does not depend on the object | One shape of access in the tree and MIR (a place); a list of cells and a list of layouts per artifact, one lookup per cell at link. |
| **Constants**, with the class's layout in the dependents' code keys | None | A unit's code would depend on another file's Phase 2; a private property edit regenerates every unit that reaches the class through its types. |

**Decision: the cell.** A unit reads a property of its own classes at a constant offset. For a class of another unit, a property with default accessors is the place `object + cell`, where the cell is `<unit>#offset(<class>.<property>)`, zero in the artifact and filled by `Linker::define_artifact` from the `layouts` of the artifact that defines the class (the path that fills type ids). A property with a written accessor is a call, in any unit. What the dependent compiles in is the property's storage form (D13), which follows from its declared type, in the ABI.

So no unit's code holds another unit's layout: a private property changes without rechecking or regenerating any other file, and an artifact still depends only on its file, its imports' ABI hashes, the compiler and the target.

**Compile-time cost.** One cell and one artifact entry per property of another unit's class a unit reads; at link one hash lookup per cell. Three or four instructions at such a read where an own property takes one.

Rejected, beyond the table: **importing the class unit's layout as a data symbol.** A unit's data would point into another unit's module, a link dependency units do not have today, and after a reload a kept module would read the old table.

### D19. Descriptors and fingerprints

- **One descriptor per class and unit that needs it**, `<unit>#type(<class>)`, by the rule of `object-headers` D4. The class's unit defines it with the contents' size, the drop and trace entries of the contents, no equality entry (identity, `uniform-words` D11 rule 5), no hash and no text entry (the defaults), and the class's qualified name. Bit 0 of its flags is set when no property can hold a share, a word, a class value or a function value.
- **A unit that tests for another unit's class** (`is`, `as`) defines a descriptor with the name and fingerprint, size and alignment zero and no entry: it is only matched against.
- **Bit 3 of the flags marks a class**: two class descriptors match when their fingerprints do, whatever their sizes. Bit 2 stays reserved (`uniform-words` D12).
- **A class's type fingerprint is nominal**: its module and name (and later its type arguments). It covers no property, so every unit computes it from the ABI, and a contract that mentions a class does not change when the class's private parts do. What a layout change does is D20.
- The **layout fingerprint** of a class, in its unit's artifact beside its layout, covers the stored properties in storage order with their storage types' fingerprints (structural for inline structs, nominal for classes).

**Compile-time cost.** One record per class per unit that constructs or tests it, as for shares today; no equality function.

### D20. Hot reload: members like functions; a changed layout runs `main` again

A member, an accessor and a constructor are functions with slots: a body edit repoints the slot, and every object, old or new, runs the new body. A changed signature gets a new slot, as today.

A slot's contract cannot separate objects of two layouts of one class: the fingerprint is nominal (D19), and it must be, since a dependent cannot know the layout. And after a private property is added, the units that hold objects of the class are not recompiled, so nothing gives them new slots. So: **a reload in which the layout fingerprint of a class differs from the running program's is applied by ending the program and running `main` again in a fresh program**, as after a run-time error: `reload: the layout of <class> changed; running main again`. No object of the old layout meets code of the new one. A reload that adds or removes a class, or changes only members, bodies and initializers, keeps the program.

**Cost.** One comparison per class per reload. State is lost on such an edit; today a changed struct resets only the state that reaches it.

Rejected:
- **Structural fingerprints resolved at link**, so that contracts split as they do for structs and only the state that reaches the class is reset. It is the better behaviour and the plan: contracts would be finished by the linker from the layout fingerprints, and units whose contracts changed re-defined from their cached artifacts. About 500 lines of link and reload machinery, with a transitive walk over layouts; it changes no program's meaning, so it follows as `class-layout-reloads` when ported apps show the restart hurts.
- **A descriptor check at every property access**: a load and a compare per read, to turn a wrong read into an error instead of preventing it.

### D21. The leak report and trace

A leaked object of a class is a line `  <module>::<Class>, created at <file>:<line>:<column>: <count>`, the site being the constructor call in the program (D12). Trace glue of a class's contents visits the class values, shares and words its properties hold, as for any struct, so a cycle of objects is named as a cycle. A function value held in a property is not traced until environments are objects (`shared-function-values`): an object kept alive only through a lambda that captures it is reported as leaked, without the cycle line.

### D22. Composables and class values

- A parameter of class type cannot be kept in this packet (`is_keepable`, `prism-compose-transform/src/stability.rs`): a composable with one is not skippable and runs when its caller does, as one taking an `Rc<T>` by value today. Stage 4 keeps it by a share compared by identity (`keep_share`).
- A class value given to a reference parameter (`&Todo`, or a library composable's `&T`) is passed as a pointer when its place is durable; otherwise the group open at the call keeps a share and passes the address of its slot, by the rule for arguments reached through an `Rc`.
- `remember { Model() }` gives a `&Model`, as for any value that is not `Copy`; used as a value it is shared out.

### D23. Errors

New codes, the next free of the type checker's range when this was written (`E4041` is `overloads`'); the first task re-checks.

- `E4042` `PropertyNotInitialized`: a stored property that no path of construction initializes, or a direct read of a property in an initializer or `init` block before it is initialized.
- `E4043` `TypeNotWritten`: a member used from another file whose declaration does not write its type. Help quotes the declaration with the text to add.
- `E4044` `InvalidClassDeclaration`: a class or member declaration that breaks a rule of its form: an initializer on a computed property, a setter on a `val`, a setter more visible than its property, a secondary constructor that does not delegate to the primary one, a delegation cycle, a member that hides a member of `Any`, a drop or clone hook for a class, `mut fun` or `consuming fun` with a class receiver.

Existing codes gain cases: `E4003` (a `val` property assigned outside its initialization, a hidden setter), `E4007` (a member that is not visible), `E4010` (two members of one name, an extension named like a visible member), `E2001` (the forms D1 rejects). `E4017`, `E4028`, `E4037`, `E5001` and `E5004` get a sentence saying what they no longer cover.

### D24. Measurements

`crates/prism-cli/tests/class_timing.rs`, built like `share_timing.rs` (ignored, release, each program against a baseline, medians of 15 interleaved runs):

| Program | Reports | Target |
|---|---|---|
| a class property read in its own file, and from another file | the cell (D18) | at most 0.4 ns more than the own-file read |
| the same for a `String` property and a class property, with the check and with a proved read | the check (D13) | reported; at most 0.3 ns |
| a member call against a call of an extension on `&T` | the owned receiver (D5) | at most 1.2 ns more |
| an object of two properties constructed and dropped, against `Rc(struct)` | the constructor call (D12) | at most 1.5 ns more |
| a class value passed down five calls | naive counts (D3) | reported |

`compile_timing.rs` gains `class-objects` (n classes, each with a constructor property, an initializer, an `init` block, a member function, a computed property and a function that constructs and uses it), `class-members` (one class with n properties and n functions, each used once) and `nested-receivers` (lambdas with receivers nested to depth d, a name of the outermost receiver read at the innermost). Each stage must grow at most x4.6 per x4, and `nested-receivers` at most x2.5 per doubling. `app_frame_timing` must not move: no app uses a class yet.

## What comes next, and what this packet leaves ready

**`generic-classes`, right after this packet.** A generic class is compiled once: a property declared `T` is a word, and a member has one entry whose type-parameter positions are words (`generics.md` 3.3). It needs three things this packet does not build: a type parameter with a representation of its own (today a `Type::Parameter` exists only until an instance substitutes it); the box and checked-unbox coercions inserted at every member access and call from typed code; and a rule for which type arguments are accepted while strings, lists and structs have no word form, with its error. It also meets function types over type parameters (`fun map(f: (T) -> R)`), which need the uniform entry of function values. That is a packet of its own size, with its own timing shape (`generic-class-members`). Left ready: `Type::Class` and `AbiType::Class` carry type arguments from the first day; a class has one descriptor, one layout and one symbol per member, none of which mentions a type argument; fingerprints take type arguments by position; the parser's `E2001` for a class's type parameters is the only thing to remove. No fixture of this packet declares a generic class, so none is written against instances.

**`shared-function-values`.** Today a lambda stored in a property owns its captures in one allocation; it is called in place and lent to a callback parameter, and it captures class values by share, so `val onDone: () -> Unit = { save() }` works. What does not: reading a function value out of a property as a value, since it has one owner (`E4017`); a `var` property holding one being assigned while it runs (the guard); and a closure that owns more than one word of shares being allocated each time it is written and not only when stored, which costs a typing frame 1,001 allocations ([stage 0 spikes](../../../docs/design/studies/stage0-spikes.md)). The packet makes an environment a counted object, built in the frame and promoted on store, with its trace entry and the promotion entry of the runtime table (`interop.md`, request 4). It needs nothing of a class's layout: a function-typed property stays two words.

**`interfaces-and-inheritance`** (packet 9): the descriptor's method tables, `open`, `override` and the members of `Any`, `protected`, object expressions, member extensions and `@DslMarker`. Left ready: the supertype list has its place in the grammar and the ABI entry; bit 2 of the descriptor's flags; members are already found before extensions; `E4044` already says where `override` is needed.

**`inline-functions`** (packet 10): shared captured variables, which end `E4028` for `var` locals; labels, with `inner` classes and `this@Outer`. **`data-enum-sealed`** (12): data classes replace D16's defaults per class. **`operators-and-delegation`** (13): `by`, `lateinit` (whose check is D13's). **`exceptions-surface`** (14): D13's error becomes an exception, and the zero fill is then required wherever something between the allocation and the last first write can throw.

**Interoperability** (`interop.md` section 2). A foreign class needs four things of this representation, and has them: an object is a header and contents whose descriptor may live in any library; a constructor is a call, never an allocation in the caller; a class is recognised by its descriptor's fingerprint (bit 3), not by a layout the compiler made; and a property's offset comes from a layout record outside the ABI entry, which for a Rust record is the macro's metadata.

## Costs in one place

| | Run time | Compile time |
|---|---|---|
| A class value used a second time | a count pair, 0.57 ns | a node, a statement |
| A member call | a call and a count pair | as an extension call |
| A property read, own unit | a load (and a never-taken branch if checked) | as a field read |
| A property read, another unit | one more load, at most 0.35 ns | a cell per property used; a lookup at link |
| A construction | a call, an allocation, a zero fill unless proved away | a function per constructor |
| A class declaration | a descriptor; no equality function | one linear pass over its body |
| A bare name under receivers | none | two probes per enclosing receiver |
| A `String` or `List` property | 8 bytes more, until stage 3 | none |
| A reload that changes a layout | the program runs again | a comparison per class |

## Risks / Trade-offs

- **[Objects beside borrows]** A wrong interaction is a use after free → D8's translation, and the generator that runs every program against its translation.
- **[A rule of the judge is relaxed for class values]** (D4, loans) → argued from the aliasing the judge already allows; the generator writes every property through the same local and through a second reference and compares.
- **[Naive counts cost frames]** → the spike measured 5%; `class_timing` reports; stage 5 removes.
- **[The old model still shows through strings and lists]** (`E4017`, the guard) → stated in D7 and in the guide's stage note; fixtures use `.clone()`, which the codemod removes.
- **[A layout edit loses the app's state under `--watch`]** → D20 names the follow-up and why it is invisible to programs.
- **[`E4028` on a captured `var` local of class type]** → the variable's error, ended by `inline-functions`.
- **[Composables that take a class are not skippable until stage 4]** → correct, slower; no reference app uses classes before stage 4.
- **[Two more packets before stage 2 has what `memory-model.md` lists]** → both named, each with what it needs.

## What a reviewer should attack

1. **D8, point 1 and 2**: find a borrow, a copy or a fact about a `val` property that is taken before the constructor writes it and used after. In particular a library composable or a generic function instantiated at a class type.
1. **D4, "Loans stop at an object"**: find a borrow into an object that a write through the same local invalidates and that neither the guard nor `val` protects: an element of a list property, the payload of a nullable or enum property, a path through a `Heap` inside the object.
2. **D6**: find a path through a `var` property, an element or a top-level value that still holds a guard access across a call.
3. **D5 against D3**: a parameter that is released twice or never, in a default generator, a secondary constructor, a setter, an operator function.
4. **D18**: a way for a unit to compile in something of another unit's layout (a size, an alignment, a storage form that depends on a private property), and what `Linker::prepare` does when a cell names a property the class no longer has.
5. **D20**: a reload that changes what an offset cell holds without changing the layout fingerprint.
6. **D13**: a read that the pass proves and that can run before the write (a loop, a `when`, a secondary constructor); a checked property whose `null` storage can be observed as a value.
7. **D10**: a program that compiled before and resolves a bare name differently now.
8. **D14**: whether class-private is enforced in lambdas and nested classes, and whether a member listed by name only can change a dependent's check.

## The decisions I am least sure of

1. **Naive counts with owned parameters (D3, D5)**, where this packet was asked for "the last use moves". It is the plan of the migration study, and it keeps this packet's soundness argument a translation; but it defers the convention the target wants, and stage 5 will change every class-typed signature's lowering at once.
2. **The offset cell (D18)** against accessor calls. The cell is faster and keeps one shape of access, but it is new link machinery, and it leaves the layout change to D20.
3. **Restarting on a layout change (D20).** It is simple and sound, and worse than what structs do today.
4. **Checked properties stored as nullables (D13)**: 8 bytes per string or list property until stage 3, to have one kind of check.
5. **The written-type rule arriving for members first (D14)**, before `public-by-default` decides its error's wording for top-level declarations.

## Measurements of the apply

Release build, 2026-11-15, on the reference machine while other agents were building: `top -l 1 -o cpu` gave load averages between 5.6 and 26.5 over the runs, never an idle machine. Each figure is a difference of medians of interleaved runs, which a steady load cancels; the frame figures are instruction counts, which do not depend on the load. They should be taken again on an idle machine before they are quoted.

`class_timing` (medians of 15 interleaved runs; load averages 23.2, 26.5, 24.2 at the start):

| Figure | Measured | Target |
|---|---|---|
| a property of another file's class, over one of its own file (the cell, D18) | +0.01 ns | at most 0.4 ns |
| a checked read of a `String` property, over the field of a struct in an `Rc` (D13) | +0.03 ns | at most 0.3 ns |
| a checked read of a class property, over the same | +0.16 ns | at most 0.3 ns |
| a member call, over an extension on a struct reference (D5) | +0.89 ns | at most 1.2 ns |
| an object of two properties constructed and dropped, over `Rc(struct)` (D12) | +0.76 ns | at most 1.5 ns |
| a class value passed down five calls, over a borrow (D3) | +2.62 ns (0.52 ns a call) | reported |
| an owning closure sharing an object, over one copying an `Int` (D4) | +1.56 ns | reported |

`compile_timing` with `PRISM_ASSERT_TIMING=1` and `PRISM_TIMING_SHAPES=class,nested-receivers,ui-calls,kept-callbacks,shared-captures,nested-compose-ui,nested-receiver-lambdas,nested-trailing` (load averages 7.7, 9.5, 14.7), growth per x4, or per doubling for the depth shapes:

| Shape | type | mir | borrow | lower | clif |
|---|---|---|---|---|---|
| `class-objects` (256 to 4,096 classes) | x4.54 | x4.51 to x4.90 over three runs | x4.45 | x4.19 | x4.10 |
| `class-members` (256 to 4,096 properties and functions) | x4.25 | x4.52 | x4.12 | x4.16 | x4.13 |
| `nested-receivers` (depth 16 to 128) | x1.82 | x1.94 | x2.01 | x2.03 | x1.89 |

`class-objects` was over its MIR bound of x4.6 in one run of three; `prism dump-mir` on the shape at 4,096 and 16,384 classes takes 569 and 2,378 ms, x4.18 for x4, so the stage is linear and the run was the machine. The existing shapes did not move: `nested-receiver-lambdas` x1.98 (type), `nested-compose-ui` x1.95, `nested-trailing-lambdas` x1.92, `kept-callbacks` x4.22 (borrow); `ui-calls` and `shared-captures` are within their bounds. Before the name filter of D10 (see "What the apply changed") `nested-receiver-lambdas` grew x2.54 per doubling in the type checker and `nested-receivers` x3.03; before the support check stopped at an object, `class-members` grew x11.2 per x4 in `lower`.

`app_frame_timing` (ten interleaved runs; load averages 10.1, 8.8, 13.3 at the start): 14 targets met, none missed, none undecided. Cold start 44.4 ms (bound 50), warm 6.1 ms (bound 20). No app uses a class, so these are the figures of `main`.

The 1,000-item todo screen with its model as classes (the port of `classes/the-todo-list-s-model--in-the-todo-app`, with the list built from 1,000 items), against `examples/apps/todo/large.prism`, on the sessions of `app_frame_timing`, one run each:

| Session | Median instructions of a frame, structs | classes | Frame time on performance cores, median, structs | classes |
|---|---|---|---|---|
| `click checkbox 2`, `frame`, 300 times | 3,852,906 | 3,856,349 (+0.09%) | 0.193 ms | 0.189 ms |
| `type "a"`, `frame`, 200 times | 6,680,911 | 6,885,711 (+3.1%) | 0.301 ms | 0.297 ms |

Typing recomposes the screen, which gives each of the 1,000 rows its item again: a share taken, compared with the kept one by identity and released, about 205 instructions a row where the struct model keeps a share only when the `Rc` changed. Allocations per frame are the same (median 4). The recomposition counts of the two apps are equal on the fixture's session, line for line.

The generator (`class_programs`): 10,413 programs against their translations in 150 s with no difference, and the fixed 200 in the suite in 5 s. It found nothing; what it does not generate is listed in its header (early reads, captured `var` locals, guard conflicts, casts).

## Gate 1 evidence

The model classes of two study programs are fixtures (`classes/the-todo-list-s-model`, `classes/the-settings-form-s-state-holder`); `counter.kt` has no class, and its fixture is the model of `examples/apps/counter`. Counted by hand on the class declarations alone, body lines as `line-diff.py` counts them, against the Kotlin text; the composables around them are stage 4's.

| Class (file) | Kotlin lines | Lines that differ | Removed by |
|---|---|---|---|
| `TodoItem` (`todo.kt`) | 3 | 1: `var done by mutableStateOf(initialDone)` is `val done: MutableState<Boolean> = mutableStateOf(initialDone)` | 13 `operators-and-delegation` (`by`) |
| `TodoFilter` (`todo.kt`) | 10 | 8: `enum class` with a constructor property and a member function is an `enum` with an extension; its `when` names its entries qualified | 12 `data-enum-sealed`; 13 for `.value` in two of them |
| `TodoViewModel` (`todo.kt`) | 26 | 10: the supertype (1); `by mutableStateOf` and `.value` (3); `nextId++` as an expression (1); `todos`, `visibleTodos`, `trim`, `isEmpty`, `removeAll` (5) | 9 `interfaces-and-inheritance` and 16 for `ViewModel`; 13; 13 (`inc`); 15 `stdlib-core` (state lists as `List`, the collection operators, string functions) |
| `SettingsUiState` (`settings.kt`) | 17 | 17: a `data class` with defaults, computed properties and a `Regex` is a `struct` with an extension property | 12 (`data class`, `copy`), 15 and 17 (`Regex`, `isBlank`) |
| `SettingsViewModel` (`settings.kt`) | 31 | 15: the supertype (1); `by mutableStateOf`, `private set` on it and `.value` (7); `copy(...)` (7, four of them one call) | 9 and 16; 13; 12, with stage 3 removing the `.clone()` of the strings the port copies |

Of the 87 lines, 51 differ; none of them is a line this packet was to make equal. What this packet makes equal: the class headers with `val`, `var` and plain parameters and defaults, `private val`, `private set`, properties with initializers, computed properties (`val itemsLeft: Int get() = ...`), member functions with bare property names, `this.filter = filter`, items shared between the list, the caller and callbacks with no `Rc` and no `.clone()` of an item. In `TodoViewModel` the 16 lines that are equal are those.

## Review (2026-11-15)

A fresh reviewer attacked the change before archiving it: about 150 hand-written programs run under `--check-allocations`, watch sessions and headless sessions, the two generators below, and the measurements retaken. Eight findings are fixed, each in a commit "Fix … in classes" with fixtures named after the scenarios added to the delta specs. Three of them were memory-unsafe: R1, R2 and R3.

### R1. The initialization pass follows evaluation order (D13)

The pass walked the arguments of a call and the fields of a construction in parameter order (`ExpressionKind::children`), and they are evaluated in the order they are written (`Call::evaluation_order`). With `pick(b = text.length, a = if (long) { text = "hello"; 1 } else { text = "hi"; 2 })`, and with `text.length in if (long) { text = …; sizes } else { … }` (`a in b` is `b.contains(a)`), the read written first was taken as proved: it lost its check, the object was not zeroed, and the program read the length of a string that was never built (`-6148914691236517205`, the allocation check's fill pattern). The pass now lists a call's and a construction's children by `evaluation_order`, as the MIR builder does. Cost: none.

### R2. A constructor property stores no borrow (D1)

The parser rejected a borrowed type on a member property, as on a struct field, and not on a `val` or `var` constructor parameter: `class Holder(val text: &String)` kept a reference to a string of a frame that had returned, and `class Callback(val onClick: &() -> Unit)` a pointer to a closure of a dead frame. The rule for stored borrows now applies to constructor properties; a plain parameter may still be a reference. The syntax delta gains the requirement "Properties Cannot Store Borrowed References".

### R3. The layout fingerprint covers names and mutability (D19, D20)

"What the apply changed" took names out of the layout fingerprint, so that a renamed property restarts nothing. That made two reloads applicable that are not sound:

- two properties of one type changing places: every offset and storage type is what it was, so the reload was applied and the object made before it was read with each property where the other was (the question D20 asks of a reviewer: a reload that changes what an offset cell holds without changing the fingerprint);
- a `val` made a `var`: code that is still running lends a `val` property in place, with no temporary reference and no guard, because nothing assigns it (D6, D8), and the reloaded code assigned it. `use(m.pet.name, m)`, whose callee was reloaded to replace `m.pet`, read a freed string and aborted.

The fingerprint now covers each stored property's name and whether it is a `var`, as a struct's type fingerprint does, so both run `main` again, and so does a rename. Rejected: keeping renames free by fingerprinting the set of names and their order separately (a rename is as rare as a swap, and both are a second of restart). Cost: two writes per property into a hash that already exists.

### R4. An extension sees no private member (D14)

A member arrives at the checker as a function with its class as receiver, and so does an extension on the class: the body of both was checked in the class's scope, and `fun Account.peek(): Int = id` read a private property, called private functions and assigned through a private setter. Only the function a class built is in its scope now (`class_receiver_declaration` gives the other). A bare name that only a hidden member of a receiver's class has is `E4007`, not `E4001`.

### R5. Bare `toString()` and `hashCode()` (D9, D10)

The members of `Any` were found on `value.toString()` and not where the object is an implicit receiver: `fun text(): String = toString()` was `E4001`, or silently called a function of the file with that name. `implicit_this_callee` now asks the members of `Any` at each receiver that is an object. The name filter of D10 (a bare name is looked for on receivers only when something declares it) was checked for a missed member with members, properties with accessors, nested classes and extensions of another file, innermost receiver first: this was the one miss, and not the filter's.

### R6. `E4043` quotes the line to write (D14)

`help: write its type where 'app/model' declares it: 'val items: List<Int> = listOf(1, 2)'`. The type is in no ABI and no summary: when the error is reported, the driver checks the declaring file once (`unwritten_members.rs`) and quotes the first line of the declaration with the inferred type written where Kotlin writes it. A program without the error pays nothing; the general help remains when that check gives no type.

### R7. Diagnostics of later stages name classes as written (D2)

The borrow checker printed the lowered type: a `List<Todo>` moved twice was "of type 'List<Rc<Todo>>'", and help wrote `'&Rc<Model>'` and `escaping (Rc<Model>) -> Unit`. `TypeTable::written_classes` gives a type back as written. A member that returns a borrow of a property was told to use `fun` instead of `consuming fun`, the mode members have internally; it is told to return the value.

### R8. An event script goes on after a layout restart (D20)

In a headless session the fresh `runApp` took the whole event script again. A script whose `edit` changed a layout edited again and restarted again, without end (found with the todo app's model edited under its script, which printed "running main again" until it was killed). The headless host counts the lines it hands out and the session drops them from the configured script when it restarts for a layout.

### What was attacked and held

- **Loans that stop at an object (D4).** A `String`, a `List`, a struct, an enum payload, a nullable and a boxed property borrowed, then the holder replaced (`E5004`), a path through a `var` property bound to a `val` (`E5006`), the element removed, the property written through the same local, a second reference, a callee, a loop body and a closure: the field guard ends the program in each case that is not rejected, and a `val` property is never written. A reference returned from a member or from a function taking the object by value is `E5008`; one returned from a `&C` parameter borrows the caller's place.
- **Moves out of an object.** `unbox()`, a consuming receiver, a destructuring, a `when` over a payload, an element, a function value, a share and an `Any` taken out of a property are `E4017`; the borrow checker would no longer see them, since an access through an object is a read of its holder.
- **Counts.** Early `return`, `break`, `continue` and `when` arms, temporaries in argument lists, method chains, a member returning `this`, objects in lists, nullables, `Any`, states, struct fields and closures, a class holding a struct holding a class, a cycle (reported with its line, status 102), a runtime error in the middle of an expression under `--watch`: no leak, no invalid release.
- **Composables.** A class value given to a `&C` parameter, then replaced, mutated or dropped while the composable skips, restarts alone or runs again; an element of a state list removed while its row restarts; `&C?`; callbacks capturing their item: the group keeps its object, compares by identity, and releases it with its slots.
- **Other files.** Two files declaring a class of one name, generics instantiated at both, properties read through cells after private properties were added, removed and retyped and public ones reordered in the declaring file: the importer is `reused` each time (`--explain-cache`), its output is the same, and the ABI hash moves only with the five edits the delta lists.
- **Hot reload.** With objects in a remembered state list and in states: a member body (applied, objects kept), a new member and a computed property (applied, dependents recompiled), a private stored property (restart, state lost), an initializer (applied to new objects), a constructor signature (new slot).
- **`E5001`, `E4017`, `E4028`, `E4037`** did not fire on a class value. `E5001` still fires on a struct or a list that holds objects, which is a value until stage 3.

### The generators

`class_programs` listed what it did not generate; it now does (commit "Generate guard conflicts, casts, captured vars and early reads for classes").

- **Against the translation:** properties lent to a callee or a loop while it changes them through another reference (both forms must be ended by the field guard at the same point of their output), values of type `Any` tested and cast back, closures naming `var` locals and struct fields (both forms rejected with the same codes). 40,000 programs: 27,249 clean, 4,726 leaking the same cycles, 7,675 ended by the guard, 350 rejected alike; no difference.
- **With an oracle:** early reads have no translation. `construction_programs_run_as_computed` writes a class whose initializers and `init` blocks read properties through members, lambdas and other references, assign them in branches and in arguments written out of parameter order, and write them through members before their initializers run, and computes each printed line or the property whose early read ends the program. 30,000 programs: 16,960 to the end, 13,040 ended by the early read computed; no difference.

200 of each run in the suite, and the nightly workflow runs both on new seeds.

### Measurements retaken

The machine was never idle (other agents building): `top -l 1 -o cpu` gave load averages between 6 and 32. The frame figures are instruction counts and do not depend on it; `class_timing` is differences of medians of interleaved runs.

`class_timing` (load average 18.7, 70% idle):

| Figure | Apply | Review | Target |
|---|---|---|---|
| a property of another file's class, over one of its own file | +0.01 ns | +0.02 ns | at most 0.4 ns |
| a checked read of a `String` property | +0.03 ns | +0.03 ns | at most 0.3 ns |
| a checked read of a class property | +0.16 ns | +0.15 ns | at most 0.3 ns |
| a member call, over an extension on a struct reference | +0.89 ns | +0.85 ns | at most 1.2 ns |
| an object of two properties constructed and dropped | +0.76 ns | +0.75 ns | at most 1.5 ns |
| a class value passed down five calls | +2.62 ns | +2.62 ns | reported |
| an owning closure sharing an object | +1.56 ns | +1.53 ns | reported |

The 1,000-item todo screen, median instructions of a frame over 300 frames, three runs each, identical to 0.02%: toggle 3,852,7xx with structs and 3,856,5xx to 3,857,2xx with classes (+0.10%); typing 6,681,2xx and 6,888,2xx (+3.10%); 4 allocations a frame in both.

**The MIR stage of `class-objects`.** Nothing in it is super-linear in the number of classes. `lower_file` lowered a file that knows a class from a copy of its whole typed tree: 27% of the stage (44 of 161 ms at 4,096 classes), and the part whose time grew with the size of the tree under memory pressure (a copy of the tree of 16,384 classes took x6.0 the time of one of 4,096; the rest of the stage x4.08 from 1,024 to 4,096, best of five). The pipeline now lowers the tree in place (`lower_owned_file`): the stage takes 146 to 152 ms at 4,096 classes where it took 175 to 202, and grows x4.31, x4.43 and x4.44 per x4 in three runs. `class-members` reads x4.5 to x4.8 between 256 and 4,096 members and x4.19 from 4,096 to 16,384, x2.03 from 16,384 to 32,768: its cost per member rises by a third up to 4,096 members and is flat from there, which is the machine's caches and not the algorithm. Its bound of x4.6 was crossed in two runs of three under load and should be judged on an idle machine.

### Gate 1, recounted

"Gate 1 evidence" counts 51 of 87 lines. Counted by a script over the same texts (`line-diff.py`'s body lines, a diff per class): 54 Kotlin lines had no equal line in the ports, not 51. The settings port leaves out `onEmailChange` and `onWeeklyDigestChange` (4 lines), and one line of `SettingsUiState` is common. By the measure gate 1 uses, the larger side of each changed block, the five classes measured 89 against 87 Kotlin lines: the ports are longer than the Kotlin where `copy` and a collection operator are written out. Two lines were this packet's own and are fixed in the todo port: `nextId++` used for its value works in a member (the port wrote two statements), and a getter may follow its property's type on one line. After that: 53 Kotlin lines without an equal, 88 by the gate's measure. Every other line waits for the packets the table names.

### Not fixed, with where it goes

- **A function-typed constructor property needs `escaping`** (`class Row(val onClick: () -> Unit)` is `E5007`). A property parameter is always stored, so it could be `escaping` without the word; left to `shared-function-values`, which removes the word.
- **A closure that owns its captures and borrows a class value held in a struct field as a place** (`Button({ peek(row.item) })` for `peek(c: &C)`) takes the whole struct, so a later use of `row` is `E5001` on the struct. D4's "the first class value on the path" does not cover a path that ends at the class value. The generator found it; the translation does the same; it ends when structs are data classes.
- **`x is Todo` does not narrow an `Any?`**: a cast must follow the test. `smart-casts` narrows nullability only.
- **A member function and an extension function on a property's name** (`fun Model.name()` beside `val name`) is `E4010`, where Kotlin accepts both.
- **The artifact-level tests** of tasks 7.3, 10.3, 10.4 and 12.2 are still not written; the behaviours were checked from outside again (the printed ABI entry, the edits that keep and that change the hash, the importer reused and relinked).
- **`the_same_clicks_run_the_same_instructions`** (`run_cli_tests.rs`, of `frame-measurement`) failed once in about twenty runs of the suite under load (345,564 against 338,152 instructions for one script) and passed alone.

### What group 9 needs

Secondary constructors and overloaded member functions are not applied. The parser, the formatter and the ABI entry have them; the checker reports `E4044` for the first and `E4010` for the second, and the delta specs say so (the two requirements on delegation are replaced by "Secondary Constructors Are Not Supported Yet"). What is missing is in `checker/overloads.rs`, not in this packet's code:

1. **Constructors as a set.** A class has one constructor symbol today. Each secondary constructor must be a function symbol named like the class with its `Signature` (D13 of `overloads`: a symbol carries parameter types once the name is overloaded), listed by `candidates` for `Source::Name`, as a struct's constructor already is through `constructor_signature`.
2. **Members as a set.** The class's member table holds one function per name (`name()`), and `class_member_extension` gives one `Extension`. Overloaded members need a set per name and a layer of `choose_extension` before the extensions' layers, so that members still win.
3. **`this(...)`** resolved among the class's own constructors by the same resolution, with `E4044` for a missing delegation and for a cycle.
4. **Bodies in D12's order**: the arguments of `this(...)`, the delegate, then the body; for a class without a primary constructor, the initializers and `init` blocks before each constructor that does not delegate.
5. **The initialization pass over constructor bodies** (D13): a property assigned in each of them, the zeroing decision per constructor.
6. **Symbols** with parameter types for several constructors (`symbols.rs`, through `Signature`), and the three scenarios this review took out of the delta.

## Migration Plan

Twelve task groups, each committed with the suite green; nothing existing changes meaning, so a group can be reverted alone in reverse order. Groups 1 to 5 make a single-file class work end to end; 6 to 8 add the rest of the surface; 9 and 10 the ABI, other files and reloads; 11 the measurements; 12 the documents and final checks. The guide (`docs/guide/prism-for-kotlin-developers.md`) gets a note on what strings and lists in a class still require until stage 3.

## Open Questions

None that changes what is built. Two are for the orchestrator: whether D18 and D20 get decision-log entries (they amend `surface.md` section 4's sentence on layout), and the order of `generic-classes` and `shared-function-values` after this packet.
