# Design: generic-classes

## Context

See `proposal.md`. This is the generic half of packet 9 of [`docs/design/surface.md`](../../../docs/design/surface.md) (moved here from `interfaces-and-inheritance` by the owner on 2026-11-16) and the part of packet 11 (`generics-surface`) that a compiled-once class needs: bounds, declaration-site variance and `*`. It implements [D-009](../../../docs/decision-log.md) and [`generics.md`](../../../docs/design/generics.md) for classes and interfaces, under [D-017](../../../docs/decision-log.md)'s rule for differences from Kotlin and [D-019](../../../docs/decision-log.md)'s ids, tables and calls. Every decision is the owner's ([D-003](../../../docs/decision-log.md)).

**Baseline.** `main` at `1c22248a` (2026-11-16): `interfaces-and-inheritance` and `numeric-tower` archived; `strings-as-objects` (stage 3, first half) merged and not yet reviewed or archived, so the main specs do not say it yet and its deltas under `openspec/changes/strings-as-objects/specs/` do (a new capability `strings`); `error-unwinding` (D-018) being implemented in another worktree. The probes and measurements below were taken at `78af6163`, before the merge; nothing they measure is a string. What the code does today, where this packet touches it:

- **Parsing.** `class Box<T>` is `E2001` ("type parameters on a class are not supported yet", `parser/classes.rs`); an interface's type parameters parse into `ClassDecl::type_parameters` and are `E4044` in `register_members_of` (`checker/classes.rs:462`). `out`/`in` are `E2001`. A function's type parameter takes only `Copy` or `Clone` as a bound.
- **Types.** `Type::Class { id, arguments }` and `Type::Interface { id, arguments }` exist with `arguments` always empty; `lower_type`'s `bind_type_name` returns them without arguments and drops written ones (`names.rs:117`). `TypeParameter` is `{ index, name, bound: Option<TypeMarker> }`; it does not know whether a function or a class declares it. `Type::has_word_form` is false for every `Type::Parameter`. `ClassHierarchy::interfaces`, `ClassHierarchy::superclass` and `InterfaceDef::supertypes` hold ids only; `is_assignable_in` relates class and interface types only when neither has arguments.
- **Generic functions and structs are instantiated**: a body is checked once and run as an instance per list of type arguments (`generics`, "Generic Code Runs as Instances"; `compilation-and-abi`, instance planning). Unbounded function type parameters are move-only. This stays until stage 6.
- **Words.** `Any`, the box and checked unbox coercions, `is`/`as`, word `==`, hash and text exist (`uniform-words`); an `Any` is moved and cloned, an interface value shared (`interfaces-and-inheritance` D3).
- **Tables.** A position's key is a member's name (`compare()`), and `Position::introducer` already records the type whose declaration gives the member's convention (the former D11's placeholder). Overloaded members do not exist (`E4010`), so no key carries parameter types yet.
- **Operators.** A `compareTo` or `contains` member is `E4035` ("has a shared receiver"): the conventions are written for extensions over `&T`.

Probes of the release binary of `78af6163` confirmed these: `class Box<T>` is `E2001`, an `operator fun compareTo` member `E4035` with `E4002` at its use, and `Box(null)` for a generic struct infers a type. Kotlin 2.1.10, run offline from the local Maven cache, confirmed the Kotlin behaviours this design cites (each marked "Kotlin 2.1" below; programs in the scratch directory of this proposal, not committed).

## Reconciliation

**At the proposal (2026-11-16, `1c22248a`).** `strings-as-objects` is merged, not archived. Every MODIFIED block is copied from the main specs of that day; `type-system`'s "Types Without a Word Form Do Not Convert to Any" and "Type Tests Have Type Boolean", which `strings-as-objects`' delta also modifies, carry that delta's edits as well (a string is assignable to `Any` and testable), so that the two packets' texts agree in either order of archive; and "Tests and Casts That Cannot Be Checked Are Rejected", whose main scenario still tests `x is String` as untestable (that delta does not touch it), tests a `Heap<Int>` instead. Whichever packet archives second re-copies these three blocks.

The first task of the apply adds what changed since: whether `strings-as-objects` is archived (re-copy if so), whether `error-unwinding` has landed and what D19 asks of it, and the codes checked free.

**At the apply (2026-11-16, `58a36f02`).** Nothing in `openspec/specs/` moved since the proposal (the only commits after `1c22248a` are this packet's own), so no MODIFIED block is re-copied. `strings-as-objects` is merged and not archived: its deltas still modify "Types Without a Word Form Do Not Convert to Any" and "Type Tests Have Type Boolean", whose edits this packet's blocks already carry; no other requirement of this packet is touched by it or by `error-unwinding`. `error-unwinding`'s second half (the flip that removes `PRISM_ERROR_RETURNS`) has not landed: the suite runs both modes, and thunks and an override's entry unbox are written as ordinary bodies whose calls are raise sites (D19). `E4048` and `E4049` are free in the catalog, in the type checker's codes and in both packets in flight. `openspec validate generic-classes --strict` passes.

**After the archive of `strings-as-objects` (rebased on `987d70e0`, after group 4).** Its requirements are in the main specs now. Each MODIFIED block of this packet still holds every scenario of the main block, with the same text, except the edits this packet makes: `type-system`'s "A type without a word form rejected" keeps this packet's `x is Heap<Int>` (the main text still tests `x is String`, which a string now passes), and `syntax`'s scenarios of type parameter lists and class forms. Nothing is re-copied; `openspec validate generic-classes --strict` passes.

## What the apply changed

Each line is a difference from the decisions below, with its reason and its cost.

- **Group 2, a star projection is a type kind, not a type-argument kind.** `prism_ast::TypeKind::Star` (and `AbiType::Star`) rather than a `TypeArgument` enum around `Type`: type arguments stay `Vec<Type>` everywhere, the parser accepts `*` only where a type argument starts, and every walk over written types gains one arm. Cost: none.
- **Group 2, a type parameter's bound is two fields, never both set**: the marker (`bound: Option<TypeMarker>`, as before) and `upper_bound: Option<Type>`, in the syntax tree and in the typed tree, rather than one enum: every reader of markers is unchanged. The parser enforces one bound. Cost: none.
- **Group 2, `in` is the keyword token and `out` an identifier**: a type parameter or argument starts with variance when `out` or the keyword `in` is followed by a name, so `class Holder<out>(val out: out)` keeps `out` as a name, as Kotlin's soft keyword does; `in` cannot be a name, as before. `Copy` or `Clone` bounding a class's or an interface's parameter is `E2001`, with help to bound it by a type.
- **Group 3, a type parameter knows its owner, and two parameters are equal by index, name and owner.** `TypeParameter` gains `owner` (`Function`, `Class`), `variance`, `upper_bound` and `is_word`, and compares and hashes by index, name and owner only: what its declaration says of it is the same wherever it occurs, and a bound that mentions the parameter (`T : Comparable<T>`) holds a copy of it lowered before the bound was. Erasure (D11) then needs no mark per body: `Type::lowered_classes` maps a parameter whose owner is a class to `Any?`, and a class's parameters occur only in its own bodies. Cost: none.
- **Group 3, supertype records keep their arguments in parallel fields**: `ClassHierarchy::superclass_arguments` and `interface_arguments`, `InterfaceDef::supertype_arguments` (and the same on the checker's `ClassInfo`), beside the ids, rather than `(NominalId, Vec<Type>)` pairs: every id-only query is unchanged. `TypeTable::supertype_arguments(class, ancestor)` is memoized in the same cache as the class tables (`TableCache`), emptied by every record write. Cost: one map entry per pair asked.
- **Group 3, the supertypes and the class bounds are registered with the class names**, before any signature is lowered, since a written `Repository<Post>` is checked against its bound through the hierarchy. An object expression's class registers them where it is declared, as before. Cost: none.
- **Group 3, a function's type parameter is a word when its signature gives it to a class or an interface** by a walk of the written signature (`gives_to_object`), or when it has a type bound. The walk through a generic struct whose fields give the parameter to a class (D4's second form) is not done: such a function needs `<T : Any?>`. The ABI records a function's type bound but not whether the signature makes the parameter a word; an importer reads the bound only (group 10 reads the signature).
- **Group 3, an invalid bound** (a struct, a list, a function type) is `E4044` at the bound, with the message naming what a bound may be.
- **Group 3, until star projections (group 8), `*` lowers to the error type**: a program writing one checks with no further error at the star. The substitution by polarity (task 3.1) and the joins of two instantiations into a star (task 3.5) move to group 8 with the star itself; two different classes still join at their common superclass without its arguments.
- **Group 3's fixtures that construct an object** (`type-system`'s "Supertypes With Arguments", the `Point` form of `generics`' "Types That Are Not Objects Yet") land with constructor inference in group 4.
- **Group 4, a use records the erased form, and a read of a word position is a value.** A call of a member of a generic class records `Any?` at each word position and the substituted type elsewhere (`generic_members::recorded_type`), so that `Box<Int>` and `Box<T>` record what lowers alike; the call's own type is `Any?` and the result is read out by `read_word`: the checked unbox to the substituted type, a word left as it is, another class's parameter an upcast that changes no bit. A property read is the field, typed `Any?`, read the same way (a `Copy` result out of the word in place, any other from a share of it); a write is checked against the substituted type and stored by one box (`into_word`). The typed-tree validator compares types with a class's arguments and parameters erased (`same_erased`). Cost: one substitution per member use, at most one node per argument and result.
- **Group 4, the value of a word type parameter is used as its word.** `==`, `!=`, `===`, `?:` (when its bound is nullable), `is`, templates, `print` and the members of `Any` read the value as the word `Any?` it holds (`word_value`), and text and the members of `Any` as an `Any` over the same word, which the runtime prints `null` for 0 (`any_value`); a member of a class or interface bound is called on the checked unbox of the word to the bound (`bound_receiver`), an interface bound included (a test that D6 leaves to the call: slower, not unsound).
- **Group 4, a member's declaration path names its class without arguments** (`DeclarationPath::extension` erases them): a member of `Box<T>` is `main::Box.get` wherever it is reached, and two extensions of one class that differ only by arguments are one path, as their keys already were.
- **Group 4, a compound assignment to a property of a type parameter** (`b.value += 1`) is `E4044` (not supported yet), with help to write the assignment out; D3's read, unbox, add, box and write waits for the generator to attack it.
- **Group 4, inference matches a class's or an interface's arguments exactly** (`Unknowns::match_exact`, `match_lower`), by position for the same class; a subclass given for a generic class's parameter (`Box<T>` given a `Labeled<Int>`) infers nothing through the supertype map yet: write the type argument.
- **Group 5, nothing marks a body over words.** Erasure is by a parameter's owner (group 3): `Type::lowered_classes` makes a class's parameter `Any?` and drops a class's arguments, and `TypeTable::lowered_classes` empties the parameters of a class's contents, so layout, glue, descriptors and tables take the paths of a class that is not generic. A member's `FunctionItem` records no type parameter, so MIR makes no generic record and plans no instance for it; a generic function called from such a body is called at `Any?` because its type argument is lowered so.
- **Group 5, a word read into a function's type parameter is read in place in every instance** (`unwrap(b: Box<U>): U = b.value`): the MIR borrows the word whatever `U` is, and the backend's unbox takes a reference to what the word holds when the instance's argument is not `Copy` (a class, a string, `Any?`), which the unbox of a borrowed word did not do before; a consumed word into a `Copy` type, which an instance at `Int` would otherwise give, would leak a box. The typed-tree and MIR validators accept such an unbox. Cost at run time: a retain behind the reference test on the success path, which the share it replaces cost too.
- **Group 5, a box of a word into the same word** is the word (an instance at `Any?` of a function that boxes its `U`); the MIR validator accepts it, and the backend already gave the word itself.
- **Group 5, a generic struct's type parameter is a word when a field gives it to a class or an interface**, directly or through another generic struct (`struct Holder<T>(val b: Box<T>)`), and a function's when its signature gives it to such a struct's word parameter: D4's second form, which group 3 left out, is in.
- **Group 5, the instantiation graph walks a class's or an interface's arguments**, so a generic function growing its argument through a class is `E4027` (the scenario's `fun <T> nest` is also `E4048`, `<T : Any?>` being needed by D4); a type reaching itself through a class's argument makes no edge, its applications stopping at the class.
- **Group 5, `generics`' "No instance of a generic class"** is a test of the binary (`run_cli_tests.rs`, `no_instance_of_a_generic_class`), which also asserts one body of `Box.get`, one constructor and one drop glue for five type arguments; the backend's member symbol is `main::main.Box.get`, the module twice as every member symbol writes it.
- **Group 6, an override's form is its symbol's type, and its written signature is kept beside it.** After the members are registered, bases first, an override of a member whose declared parameter or result is a type parameter (or was given the word form above it) takes `Any?` there (`apply_override_conventions`); the written signature goes into `TypeChecker::written_views`, by the member's path, which callers check arguments against before boxing them, `check_override_of` compares, and the body binds: a word parameter `a#word`, then `val a: Int` by the checked unbox in a prologue block, and a result boxed at every `return` and at the tail (`word_return`). The member's `Extension` is unchanged; an importer reading the form from the introducer's entry is group 10's.
- **Group 6, a thunk is a function the checker writes**, `<class>.<member>#as(<Interface>)`, at a position past the source: it takes the interface's form with the class's arguments substituted and calls the member by name on `this`, each word cast (the checked unbox) to the type the class gives it, so the call dispatches through the class table and reaches a subclass's override, and a `return` raises like any call. `ClassHierarchy::thunks` records the (key, introducer) pairs a class joins; the class joins them when an interface member it implements is filled by a class's member of another machine form (`lowered_classes` of the two signatures differ) and its superclass did not join them already. `tables.rs` fills an interface table's position with the thunk of the nearest class in the superclass chain that joined it. A thunk of a generic class over its own parameters is not written yet (no such class can join two forms through its parameters without being rejected first), nor are thunks across files (group 10).
- **Group 6, a property of a type parameter overridden with another type** (`override val value: Int` over `val value: T`) is `E4046`, not supported yet, with help to declare a function: its accessors would need thunks of their own.
- **Group 6, a function's word type parameter is shared, whatever its bound** (`fun <T> first(a: T, b: T, order: Comparator<T>)` uses `a` twice, as `inheritance`'s scenario requires), where D10 shared only one bounded by a class or an interface: MIR's instantiation turns the share of a value whose argument is `Copy` into a copy. An unbounded function type parameter that is no word stays move-only.
- **Group 6, a read of a word position into `Nothing?`** (a `Box(null)`) is the word itself, typed `Any?`, since the backend has no conversion to `Nothing?`.

- **Group 6, the new hierarchy walks stay linear on a chain of classes.** `compile_timing` (release, at load averages of 25 to 43) found `hierarchy-depth`'s `type` stage at x2.70 per x2 in instructions after group 6: the one-argument-list check, the thunk search and the override forms each walked the chain per class. A class with one supertype brings no new argument list (the check returns), one that lists no interface joins nothing its superclass did not (the search returns), and a file that knows no generic class or interface gives no override another form (the pass is skipped); `hierarchy-depth` is back under its bound. What remains: `overridden` walks the superclass chain per override, as it did before this packet, so a file with a generic type and a deep chain of overrides pays it twice; group 11's `generic-hierarchies` shape measures it. The other shapes over a bound in that run are `arguments-clone` and `moves-and-drops` (`lower` in instructions), the regression from `strings-as-objects` known on `main`.

**Stopping point (group 6).** Generic classes and interfaces check, run and dispatch within one file. The tested head of the branch is the commit "Implement generic-classes: generic interfaces, overrides and conventions"; `cargo test --workspace` green, `cargo clippy --workspace --all-targets` clean, `prism check` on every file under `examples/`, the executable example and the UI entries headless pass. Not done by the first half: the generator (group 7), variance checks (`E4049`), star projections and tests with arguments (group 8), object expressions and SAM conversion in generic code, `Comparable` and `Comparator` in the library, operator members (group 9), other files, the cache and reloads (group 10), measurements and shapes (group 11).

**Second half: a word is shared where it is read by value (the owner's decision, before group 7).**

- **`Type::is_shared_value` covers every word**, `Any` and `Any?` beside a word type parameter (`Type::is_word_value`), so a consuming use of a place of word type is the `Share` node strings and class values already get, and `E4017`, `E5001` and `E4037` cannot name one; `.clone()` of a word stays accepted and gives the same share. A predicate `Type::is_counted_reference` (a string or a word) replaces `is_string_value` at the sites of `strings-as-objects` D11: `TypeTable::is_guarded_field` leaves a `var` field of word type unguarded, `is_var_counted_field` (was `is_var_string_field`) and `lend_counted_field` (was `lend_string_field`) lend a share at a shared borrow of one, the accesses past such a place are those of a `Copy` value, and a closure's or the composition's share of a place takes the share statement. No rule was added to the borrow checker; a case left it. A word local read by value is a counted reference like a string, so one live over many branches takes the stack-slot path of the lowering (it needs drop glue); `compile_timing` gains `word-locals` (thousands of word locals read from properties, live over many branches), held to the backend bound of `moves-and-drops`. Cost: a count pair per read of an object held in a word (none for an immediate), and in MIR a share into a temporary where a cast to a share moved its operand (`x as Rc<Todo>` keeps `x`).
- **Specs.** `ownership`'s "Any Is Clone and Never Copy", "A Cast to a Share Consumes Its Operand" and "Consuming an Interface Value Takes a Share" said an `Any` moves; an archive refuses a MODIFIED block that drops a scenario, so they are REMOVED and ADDED again under names that say the new rule ("Any Is Clone, Never Copy, and Shared", ...), their scenarios that flip renamed and their fixtures made runnable programs under the new names. `mir`'s "Casts Are Unbox Rvalues" and `typed-tree`'s "Casts Are Unbox Coercions" keep their names: the cast moves a share of the word. `execution`'s "A failed safe cast drops what it consumed" consumes a call's result, since a place's share no longer frees anything. `code-generation`'s two cast dumps ("Casting to a share in the IR dump", "A safe cast in the IR dump") cast a call's result, so that they still show a cast that changes no count; "Failed Casts Are Raised From Cold Blocks" is also modified by `error-unwinding`, whose renaming of the raise entry (`prism_rt_raise_class_cast`) this block carries, so the two texts agree in either order of archive. `references` gains "A Var Field of Word Type Is Not Guarded" and "A Shared Borrow of a Var Word Field Lends a Share"; "A Var String Field Is Not Guarded" names the exception.
- **A compound assignment to a word property runs** (`box.value += 1` for a `Box<Int>`): `check_compound_word_property` binds the receiver once and checks `receiver.value = receiver.value op v`, each crossing of the word converted once by the read and the write. `++` and `--` add the type's own one (`Int`, `Long`, `Float`, `Double`); of a `Byte`, `Short` or `Char` property they stay `E4044`, not supported yet. `E4046` (a `T` property overridden with a concrete type) stays: it needs accessor thunks.
- **Plain fix found on the way: an inherited property of a type parameter written through a subclass with concrete arguments** (`class Clicks : Counter<Int>(0) { fun reset() { count = 0 } }`) reached the backend as an error node; a write now goes through the supertype that declares the property, as a read does (`receiver_for_inherited`), with the arguments the receiver gives it.





**Group 7, the generator** (`crates/prism-cli/tests/generic_programs.rs`). Each program declares one to three generic classes `G<k><T>` (open or final; a `var a: T` and a `val b: T?`; members returning, taking and replacing a `T`; an open `pick`; a template over `T` in `text` and `toString`; `again`, which calls a generic function from the class's own body), a class `E<T>` read early, a class `H<T>` holding a `G0<T>`, a class `P<A, B>` whose `flip` swaps its parameters, subclasses with concrete arguments overriding `pick` at the concrete type and subclasses forwarding their own parameter, generic interfaces `Src<j><T>` (a default body printing a `T`) and `Sink<j><T>` (a default body calling the abstract member twice) implemented at concrete types (typed overrides behind thunks) and by a generic class, and generic functions `wrap`, `unwrap` and `swap` over each class; the type arguments are `Int`, `Long`, `Double`, `Int?`, `String`, a class and an interface. `main` reads, writes, replaces and compound-assigns, prints templates whose middle part replaces what the first read, compares with `==` and `===`, captures in closures, reads into `Any?` and tests, loops over reads and writes, and calls the generic functions. The oracle is the erasure by hand: `Any?` at every type-parameter position, a cast at every read at a concrete type, typed overrides as members over `Any?` casting on entry, templates over `(x ?: "null")`. Not yet in it: `is G<*>` and `as G<A>` (group 8), object expressions and SAM conversions (group 9), and programs split over files, which group 10 turns on (`MULTI_FILE`).

What it found, each fixed with a fixture named after the scenario it protects:

- **`b ?: x` with `b: T?` and `x: T` was an `Any`** (`E4005` at `fun orElse(x: T): T = b ?: x`): the elvis read the nullable parameter as its word and joined it with the fallback as `Any`. It is now a `T`, the elvis of words read back as the parameter (`type-system/comparing-printing-and-testing-the-value-of-a-box--an-elvis-over-the-parameter`).
- **An instance of a generic function at an interface or `Any`** (`wrap<Named>(x)`) boxed an `Any` into an `Any?`, which the MIR validator rejected in the backend's debug check (an internal error); the box of an `Any` into an `Any?` is the word, as the box of a word into the same word already was (`generics/one-box-at-five-type-arguments--wrapped-at-an-interface`).
- **A subclass given for a generic class's parameter inferred nothing** (`unwrap(F1<Named>(...))` for `fun <T> unwrap(g: G<T>): T` was `E4013`): an argument is now matched through the supertype map with the arguments its class gives the parameter's class (`supertype_found_for_pattern`, one memoized lookup), as in Kotlin; the first half's departure "a subclass ... infers nothing through the supertype map yet" is withdrawn (`generics/arguments-the-expected-type-and-a-lambda-s-parameters--a-subclass-argument`).
- **Across files** (group 10's), with programs split over two or three files: a call from another file of an override at a concrete type (`C2.pick(11.5, true)`, `C2 : G0<Double>`) passed the raw `Double` where the override reads a word, ending with `class cast: an unknown value cannot be cast to Double` (a word read as the wrong type), a leaked `Long` box, and one run killed by a signal. Group 10 fixes it; until then the generator writes one file.

Runs: the fixed set (120 seeds) in the suite; 11,960 programs in 240 s before the early reads were added; 15,595 programs in a run of 300 s from seed 900000 with the early reads, none differing.

**Group 8, variance, star projections, tests and casts.**

- **One walk for D5 and D8.** `check_member_declared_types` (`checker/type_arguments.rs`) lowers each declared type of a generic class's members and its supertype list once and runs both checks on it: `E4044` for a parameter a word cannot fill (members only), and `E4049` (`VarianceConflict`, Kotlin's words: "type parameter 'T' is declared as 'out' but occurs in 'invariant' position in type 'T'") for an occurrence its position contradicts. A class whose parameters are all invariant skips the variance half. Private members (a `private` constructor property, property or function) are exempt; `@UnsafeVariance` exempts the declared type it is written on, not a part nested in it (Kotlin allows it anywhere; the case the collections need, `contains(element: @UnsafeVariance E)`, is the whole type). The annotation is accepted by name (`prism_ast::UNSAFE_VARIANCE_ANNOTATION`). Cost: one more match per occurrence, in the walk that was already made.
- **A star is a type parameter of its own kind** (`ParameterOwner::Star`, `Type::star()`), not a type-argument enum around `Type`: arguments stay `Vec<Type>` everywhere, a star is a word (`is_word`), lowers to `Any?` like a class's parameter (and vanishes with a class's arguments), is skipped by the typed-tree validator's foreign-parameter check and by `mentions_parameter`, and is encoded as owner 2 in MIR. Every `C<A>` conforms to `C<*>` (`arguments_conform`), and inference learns nothing from a star (`match_exact`, `match_lower`). Member uses substitute by polarity (`Type::substitute_projected`): a property read and a member's result read a star parameter as its bound (`Any?` without one), a member's parameter and a property write as `Nothing`, so `b.value = 1` on a `Box<*>` is `E4002` ("expected 'Nothing'"). The join of two instantiations of one class, or of two classes at their common superclass, keeps equal arguments, joins an `out` parameter's and makes any other a star (`join_arguments`); before, the join dropped the arguments. Cost: a scan of the arguments for a star at each member use, nothing more when there is none.
- **Tests with arguments** (`tested_arguments` in `checker/words.rs`): a test of `C<A1..An>` is accepted when each argument is a star or the argument the operand's type implies: the operand is a class or an interface type that `C` reaches through its supertypes, giving it its own parameter, with that argument (`s: Source<Int>`, `s is Cell<Int>`); a star the operand implies is replaced by the implied argument, so the smart cast narrows to `Cell<Int>`. Any other argument is `E4039` with help naming `C<*>`. Implication is read from the supertype map's direct parameters only (a `Cell<T> : Source<List<T>>` implies nothing); Kotlin's inference of captured types goes further and accepts more. A cast checks the class only, as before. Cost: one memoized supertype-map lookup per test with arguments.
- **The generator** writes `out` sources and `in` sinks, assigns a source of `K` to a `Src<Any?>` and a sink of words to a `Sink<K>`, reads through a `G<*>`, tests through `Any` with stars and narrows on them, and tests a superclass value for a forwarding subclass with the argument it implies. 8,645 programs in 150 s from seed 2000000 found nothing new in the first half; a failure in its own model (a sibling class tested, which Kotlin rejects too) was the generator's.

**Plain fix, `object-expressions` quadratic in `type`** (x10.18 per x4 in instructions, found by the orchestrator's timing run after the merge of groups 1 to 6). Each object expression registers its class's members through `register_class_members`, which probed every class the file knows for a generic one (`any_generic`) to decide whether overrides take another form: a walk of all classes per object expression. The probe is now made once per file (`TypeChecker::knows_generic_classes`), and an object class with its own type parameters counts as well; the shape is back to x4.13 per x4 in instructions.

**Group 10 (task 10.1), overrides in other files.** An override's form is its function's (group 6), but a file calling another file's override (`c.pick(11.5, true)` with `C : G<Double>` declared in `m1`) read the override's written signature from `m1`'s entry and passed a raw `Double` where the function reads a word: `class cast: an unknown value cannot be cast to Double`, a leaked `Long` box, and a run killed by a signal, found by the generator's programs over two and three files. The importer now gives each override of another file's classes the form the class's own file gave it, before its own classes and bases first (`apply_override_conventions` over the imported classes, once per file): the overridden member is read from the supertype's entry when its file is imported, and otherwise from the declared types of the member functions of the generic classes and interfaces the file knows for their contents alone (`hidden_member_signatures`, filled by `ingest_class`). Phase 1 cannot write the form into the overriding file's entry, which is extracted from syntax. Cost: one pass over the imported classes with overrides, per file. The generator now writes programs over one to three files: 10,985 programs in 150 s from seed 3000000 (3,670, 3,693 and 3,622 in one, two and three files), none differing.

What was not done of group 10 then: the cache (10.2) and reload (10.3) tests, with a hole recorded: "a caller's check key covers its direct imports' ABI hashes only, and an override's form depends on its supertype's file, which the caller need not import".

**Group 10, the cache and reloads (third implementer).** The hole did not reproduce. An exported class's entry lists its supertypes, and Phase 1 records in a file's ABI the definitions of every type its exports reach, over the program's definitions and transitively (`reachable_definitions`, the mechanism `codegen-aggregates` built for structs, which `interfaces-and-inheritance` extended to class entries and their supertypes): `m1`'s hash covers `G`'s entry, so the edit of `G.pick` changes `m1`'s hash and `main`'s key, and through a chain (`main` imports `model`, whose `C` extends `middle`'s `M`, which extends `base`'s `G`) each level's hash covers the next. A public class cannot list a supertype less visible than itself (`E4045`), and a private class's entry is empty but no other file can name it, so no override a caller can call has a supertype outside its file's hash. The edit sequences of task 10.2 (`cache_tests.rs`, `an_override_s_form_follows_its_supertypes_edits`: the introducer's parameter made concrete and back, a type parameter added, a bound changed, variance changed, an override added in the middle file, the member moved to the middle file) each check `main` again and print what an uncached run prints. Cost: none new; such an edit already re-checks every file whose exports reach the edited class, the transitive importers through exported supertypes, which is what the hermetic-builds invariant requires.

What the sequences did find is that **two files could give one override different forms** (a plain fix): an importer computed the forms of other files' overrides in an order of its own (classes sorted by superclass depth, then by name) and from the declared types of the *generic* classes it knew for their contents alone, while the overriding file had computed them in its own order. So `class C : Base(), Src<Double>` in `m2`, whose `Base` (in `m1`, not generic) introduces `pick(x: Double)`, took raw numbers in `m2` (the superclass's form) and words in a `main` importing `m2` alone, which skipped `Base` and found `Src`'s form: a `Double` box leaked, and with another argument type a raw value read as a word. And an interface `J : Src<Double>` overriding `pick`, declared after the class `A : J` that implements it, gave `A.pick` the word form in its file and the raw one in an importer (or the reverse), failing a cast. Now every file gives every class it knows its overrides' forms by one rule, each class after its supertypes (`give_override_forms`, a recursion over direct supertypes with a set of classes done, so each class once): an override takes the form of the nearest member it overrides (`override_candidates`, the order `overridden` already used), whether the file registered that member or knows its class for its contents alone, and the entries of classes known for their contents alone record every member function with whether it overrides, generic or not, their forms given in the same pass. Fixtures: `inheritance`'s "Overrides declared in other files" `--a-plain-introducer-not-imported` and `--an-interface-override-declared-after-its-implementer`. Cost: one map of member signatures per class known for its contents alone (before, per generic one), and one visit per class and supertype edge in the pass, which still runs only in a file that knows a generic class or interface.

Also a plain fix: **`super.pick(x)` in `class C : G<Double>` was checked against `G<T>`'s declared types** (`expected 'T', found 'Double'`): `super_receiver` made `this` a `G` without arguments. It now gives the supertype the arguments the class gives it, as the receiver of an inherited member already had (`inheritance`'s "A labelled box and a box of numbers" `--super-at-concrete-arguments`).

Reloads (task 10.3, `hot-reload`'s "An override's form changed in a file main does not import", one fixture per edit, objects made before the edit alive in the running `main`): an edit that changes `C.pick`'s form (the introducer's parameter made concrete, made `T` again) or adds an override in the middle file changes the tables fingerprints of the classes involved and runs `main` again, naming them; an edit of type parameters alone (one added, a bound changed, variance changed) is applied and the running `main` goes on with its objects, D18's rule. "A bound loosened, then a property retyped" runs as a scripted session over a top-level `val` rather than a UI frame (the same rule, without a window): the first edit is applied and the state kept, the second runs `main` again naming `main::Repository`'s layout. "A parameter made nullable under a dispatched call" (`T` to `T?` with the override's `Int` to `Int?`) is applied: the member's form is a word before and after, so neither its slot nor a table changes, and the new override body reads the kept object.

**Group 9, object expressions, SAM conversions, `Comparable` and `Comparator` (third implementer).**

- **An object expression in a generic class** needed only its capture rule changed: a capture whose type mentions a class's type parameter (the enclosing `this`, a `T` value) is a property of the object's class, a word, since the class's parameters are erased wherever they occur (D11); only a function's parameter, which is instantiated, is refused (`Type::mentions_function_parameter`).
- **An object expression in a generic function** (D12): its class takes the function's type parameters that are words, all of them in order with their bounds, rather than only those it mentions, so that no walk of the object's bodies is needed: a word parameter it does not use costs one unused argument at the construction. A function's parameter that is no word and that the object's signature (its supertypes and members' declared types, by name) or a capture mentions is `E4048` with the `<T : Any?>` help; one mentioned only inside a member body is an unknown type there. The types the checker wrote for the object (captures, a converted function value, a converted lambda's signature) are given the class's parameters in place of the function's (`Type::map_parameters`). The construction passes the function's parameters as type arguments. Cost: one pass over the object's declared types and captures per object expression in a generic function.
- **SAM conversion of a generic `fun interface`** (D7): the arguments are the written ones (`Comparator<Int> { ... }`, `E4020` for a wrong count), else the expected type's when it names the same interface, else the lambda's written parameter types read directly against the abstract function's declared ones; else `E4013` naming the parameter, with help `Comparator<Int> { ... }`. The function's types are substituted before the object is written. An expected supertype of the `fun interface` gives nothing (Kotlin would map it through the supertype; rare, and the error says what to write).
- **Operator members** (D13): `compareTo` and `contains` members are accepted with the object as receiver (`check_operator_declaration` takes whether it checks a member; extensions keep `E4035`). An operator use resolves a member the receiver's class inherits on the receiver upcast to the declaring supertype, as a method call does, and a value of a type parameter bounded by a class or an interface takes its bound's operators (`operand_as_bound`). An override of an operator member is an operator without writing it: the use asks whether the found member overrides one, through the overridden chain, whether its file registered the supertype's members or knows it for its contents alone (`hidden_operator_members`), so `a < b` on another file's `Money : Comparable<Money>` works without importing `comparable`. Cost: one walk of the overridden chain at an operator use whose member is not marked `operator`.
- **Library**: `/prism/core/comparable` and `/prism/core/comparator`, ten lines each. The fixtures that declared a local `Comparator` import the library's.
- **Not done: a property of a type parameter overridden at a concrete type stays `E4046`.** Accessor thunks would be needed for the getter's word result and the setter's word parameter, and the paths that read a property in place (direct reads at the subclass's own type, written views for properties, the tables' property positions and the importer's forms) each grow a case; that is not a reasonable cost beside the rest of this group. The help now says what to write: give the value through the superclass's constructor, or read it through an open function (`open fun getValue(): T = value`) and override that. `ROADMAP.md` has the line.
- **The generator** writes, in each program, a `fun interface Pick<T>`, a generic function returning a `Pick` made from a lambda (`chooser`), `Rank : Comparable<Rank>` with a function bounded by `Comparable` (`higher`), a generic function and a generic class's member making objects of `Src<j>`; `main` makes `Pick`s from lambdas typed by written arguments, by the expected type and by their own parameter types, a library `Comparator<K>` from a lambda, compares `Rank`s with `<`, and makes objects of `Src<j><K>` (with a capture) and `Sink<j><K>` with typed overrides. The erasures are `fun interface`s over `Any?`, objects over `Any?` with casts, and `Rank` compared by hand. The fixed set passes; 8,062 programs in 150 s from seed 4000000 (2,688, 2,675 and 2,699 in one, two and three files), none differing.

## Measurements of the apply

**`generic_timing`** (release, medians of 15 interleaved runs, 2026-11-16 at load averages 12 to 19 from other agents' builds; the targets are not loosened):

| Figure, over its baseline | ns | Target |
|---|---|---|
| a `Box<Int>` property read, over a final class's `Int` | +0.03 | 0.2, met |
| a `Box<Long>` property read | +0.28 | reported |
| a call through `Comparator<Int>` reaching a typed override through its thunk, over a final member of two `Int`s | +1.61 | 1.2, **missed** |
| a call through `Comparator<Int>` to a generic class (no thunk; its body compares two words with `==`) | +3.28 | reported |
| a direct call of an override in the generic form | +1.52 | 0.9, **missed** |
| a `Box<Int>` made and dropped, over a final class holding an `Any?` | +0.01 | 0.3, met |
| a `Box<Long>` made and dropped | +3.26 | reported |

The early +1.82 ns of a `Box<Int>` made and dropped is gone against the baseline the requirement names (a class holding an `Any?` pays the same drop glue). **Where the two missed calls go**, counted in the CLIF of `IntOrder.compare(a: Int, b: Int)` in the generic form against the final member: 90 values against 30. The two word parameters are stored to stack slots and registered in the function's shadow frame as roots for the cycle collector (five stores and the head's update and restore), each is loaded and untagged with a checked test (a compare and a branch to a cold raise), and each is released at the end behind a tag test, its root slot cleared. A word that unboxed to an immediate holds no object, so neither its release nor its root is needed: removing them is a MIR fact ("this word is an immediate after the unbox") that the count optimizer of stage 5 is designed to carry, not a cheap local change, and it is left with its line in `ROADMAP.md`. The drop glue that tests a word field in place (task 11.1) was not tried: the made-and-dropped figure it was meant to shrink now meets its target.

**`compile_timing`** (release, `PRISM_ASSERT_TIMING=1`, the same load), the new shapes, in instructions per x4 on average from 256 to 4,096: `generic-classes` type x4.11, mir x4.06, borrow x4.01, lower x4.10, clif x4.04; `generic-uses` type x4.15, mir x4.01, lower x4.16, `inst` 0.7 to 11.5 ms (no instance is made; the stage scans `main`, which grows with the shape, so it is linear, not flat); `generic-hierarchies` type x4.23, lower x4.25; `variance-checks` type x3.91; `generic-overrides` type x4.43, mir x4.05, lower x4.12; `word-locals` lower x3.91, clif x4.01. `object-expressions` type x4.13 after its fix. The whole suite (`PRISM_ASSERT_TIMING=1`, 601 s at load averages 10 to 13) passes: no shape is over a bound in instructions; three are over theirs in time alone and undecided under load (`class-objects` type x4.19, `deep-hierarchies` x4.17, `generic-overrides` x4.42 in instructions).

## Goals / Non-Goals

**Goals:**
- Kotlin's generic declarations compile and behave as in Kotlin wherever both compile, and where Prism rejects, the error says what to write (D-017).
- One body per member of a generic class, whatever its arguments: nothing grows with the number of type arguments in use, and a generic body edit recompiles one unit.
- Nothing the collections packet, `data-enum-sealed`, the state library of stage 4 or stage 6 must redo (D20).
- Costs stated and bounded, measured where a figure decides (D22).

**Non-Goals:**
- Collections, iteration, `get`/`set`/`iterator` members; `inline` and `reified`; deleting the instances of generic functions (stage 6); type aliases; secondary constructors (`class-constructors-and-overloads`); type parameters on member functions; `where` and several bounds (`generics-surface`); use-site projections; boxing structs (D4).
- Removing counts, specializing hot generics, wide immediates (`generics.md` §3.8).

## Decisions

### D1. Grammar: Kotlin's type parameter lists on classes and interfaces

```
class-or-interface:  ... Name [<type-parameter, ...>] ...
type-parameter:      [out | in] Name [: Type]                 variance on classes and interfaces only
function:            fun [<Name [: Type | Copy | Clone], ...>] ...
type-argument:       Type | *                                 `out T` and `in T` here are E2001
annotation on type:  @UnsafeVariance Type
```

- `out` and `in` are words where a type parameter starts, as Kotlin's soft keywords are; a type parameter named `out` stays legal elsewhere.
- One bound. `where`, a second bound and a bound on a struct's or enum's type parameter stay `E2001` (structs leave at stage 3).
- A use-site projection is `E2001` whose message says that variance is declared on the type parameter and suggests `*` or a type parameter: the guide already says so (§6).
- A type parameter list on a member function stays `E2001` (Non-Goals; Kotlin's collection interfaces declare none).
- `@UnsafeVariance` joins the annotations the checker reads, on a type in a member's signature (D8).

**Compile-time cost.** One token test where a type parameter or a type argument starts.

Rejected: **use-site projections now.** Their only reasons are in Kotlin's own library signatures (`Comparator<in T>` parameters, `Array<out T>`); D13 declares `Comparator` contravariant instead, and a projection doubles the subtype test's cases and complicates one-pass inference (`surface.md` §9 item 4). Reversible: adding them later accepts more programs.

### D2. Representation: one class, words in type-parameter positions

A generic class is one class: one layout, one descriptor, one id (D-019 hashes the name; arguments are erased), one set of tables, one compiled body per member, accessor, constructor, initializer and default value. A property, parameter or result whose declared type is one of the class's type parameters is a word, and the class's contents are laid out once with each such property an `Any?` (8 bytes, 0 for null).

| `Box<A>` | The word in `value` | Construction `Box(x)` | Read `b.value` into an `A` |
|---|---|---|---|
| `Box<Int>`, `Float`, `Char`, `Boolean`, `Byte`, `Short` | a narrow immediate | tag: a shift and an or, no allocation | checked untag: one compare, one shift |
| `Box<Long>`, `Box<Double>` | a runtime box (32 bytes) | `prism_rt_box_long`: an allocation | descriptor compare and a load |
| `Box<String>` | the string's reference (one counted word since `strings-as-objects`) | a share (count pair) | descriptor compare and a share |
| `Box<Pet>` (a class), `Box<Named>` (an interface), `Box<Any>` | the reference | a share | a class test (0.15 ns); nothing for an interface or `Any` (the call checks) |
| `Box<Int?>`, `Box<Pet?>`, `Box<T?>` | the word, 0 for null | as above, null as 0 | unbox-or-null into today's flag layout of `Int?`, or the word |
| `Box<Point>` (a struct), `Box<List<Int>>`, `Box<() -> Unit>`, `Box<Unit>` | none: `E4048` (D4) | | |

- **Type ids are erased.** `Box<Int>` and `Box<Pet>` objects have one descriptor and one id; the descriptor's name is `main::Box`, which the leak report, a failed cast and the default `toString()` print (`main::Box@1f`).
- **Tests and casts** (D16): `x is Box<Int>` is `E4039`, as Kotlin's "cannot check for instance of erased type" (Kotlin 2.1); `x is Box<*>` tests the id; `x as Box<Int>` tests the class and nothing of the argument, as Kotlin's unchecked cast does, and the word read later is checked where it meets `Int` (D3). Prism has no warnings, so the cast is silent where Kotlin warns.
- **`T` inside the class's bodies** is the word itself: no coercion when a word meets a word.

**Run-time cost** (D22, measured): a `Box<Int>` read +0.12 ns over a field read, a `Box<Long>` read +0.33 ns; making and dropping a `Box<Int>` costs what any class holding a word or an object costs (its drop glue), and a `Box<Long>` adds a box (+4.4 ns made and dropped).

**Compile-time cost.** None per type argument: the layout, glue and tables are made once per class.

Rejected:
- **(R) of `generics.md`, an instance per representation**: D-009 rejected it; for classes it would bring back instance planning, per-instance descriptors and ids, and the invariance of `List<Int>` against `List<Any>`.
- **Instantiating generic classes like generic structs until stage 6**: one body per argument list is the cost D-009 removes, the class's tables and ids would need instance names, and a `List<T>` interface could not have one table.

### D3. Where a word meets a typed value: coercions by declared positions

The checker decides by the **declared** type of each position, never by the call site. A position is a *word position* when the declaration it belongs to (a member, constructor, accessor or property of a class or interface) writes one of its own type parameters there. Then:

- **into a word position** (an argument, a property write, an initializer, a returned value of a body compiled once when the use site's type is not a word): `CoercionKind::Box` to `Any?`, the existing node and code;
- **out of a word position** (a call's result, a property read) into a position of any other type: `CoercionKind::Unbox` (or `UnboxOrNull` for a nullable) to the substituted type, checked (`generics.md` §3.2, "every unbox is checked");
- **word to word** (a class's own `T` in its body, `Any`, an interface, another class's `T`): no node.

A read of a property declared `T` is a value, never a place: it is shared or copied out and unboxed, so it is never lent, never guarded (D10), and a compound assignment `b.value += 1` reads, unboxes, adds, boxes and writes, with `b` evaluated once. A path that continues after such a property (`b.value.id`) reads it into a temporary first, as `classes` D6 does for a `var` property of class type.

**Generic functions meet generic classes (instances).** A function's type parameter `U` is instantiated per type argument until stage 6, so in its body the checker cannot know `U`'s representation. The rule above already handles it, because it looks at declared positions only: in `fun <U> unwrap(b: Box<U>): U = b.value` the read is `Unbox` to `U`, which each instance resolves (to `Int`: the checked untag; to `Pet`: the class test; to `Any?`, the instance a body compiled once requests (D11): no code). In `fun <U> wrap(x: U): Box<U> = Box(x)` the argument is `Box` from `U`, which the instance at `Int` tags and the instance at `Pet` passes as is. So an instance and the class always agree on the word, and **no class body is ever instantiated**: a call of a class's constructor or member records no type argument for planning (its `Call::type_arguments` stay empty; the node's type carries them for dumps), so instance planning never sees one.

**Generic structs stay instantiated.** `struct Holder<T>(val b: Box<T>)` is laid out per argument as today, its field a class pointer in every instance; `Holder<Point>` is `E4048` at the annotation, because `Box<Point>` is (the struct's field types are in its ABI, so this is a check of the signature). A class holding a generic struct of its own `T` in a member's declared type is `E4044` (D5); in a body it is the struct at `Any?`.

**Run-time cost.** A tag and a checked untag per 32-bit value crossing (0.01 to 0.18 ns, `generics.md`; 0.12 ns measured here for a read); a box per `Long` or `Double` entering (2.3 ns, `uniform-words`). **Compile-time cost.** One substitution per use of a member (linear in its signature) and at most one node per argument and result.

Rejected:
- **Coercions decided by the call site's types** (box only when the argument is a scalar): wrong under instances, where `U` is a scalar in one instance and an object in another.
- **Places of type `T` that can be borrowed** (`&b.value` as `&Int`): a word is not an `Int` in memory. The old model's borrows are not extended (AGENTS.md §4).

### D4. What may be a type argument

A type argument of a class or interface, written or inferred, must have a word form: a number type, `Char`, `Boolean`, `String`, a class, an interface, `Any`, `Rc<T>`, `Nothing`, a type parameter that is a word, or the nullable of one. Anything else is the new **`E4048` `TypeArgumentNotAnObject`** (reserved by `interfaces-and-inheritance` G2, never reported, so free), with help by kind: a struct "is not an object yet; declare it as a class" (stage 3 makes immutable structs data classes, which are objects); a `List` "is not an object until the collections"; a function type "until function values are objects (`shared-function-values`)"; `Unit` and an enum likewise.

**Structs are not boxed.** `generics.md`'s stage-2 row says "a struct may be a type argument of a class only if it is immutable; it is boxed". This packet does not do it: a box of a struct needs a descriptor per struct per unit with equality, hash and text entries built from struct glue, a box kind the runtime does not own, an unbox that copies contents and an `is` that matches by fingerprint, all deleted one stage later when immutable structs become data classes (objects). No study program declares a generic class, and the first library generic over models (the state library) is stage 4, after data classes. **This changes the accepted design's stage-2 row**, so it is listed for the decision log.

**A function's type parameter is a word** when it is bounded by a class, an interface, `Any` or `Any?`, or when the function's signature gives it to a class or interface (`fun <T> wrap(x: T): Box<T>`, or through a generic struct whose fields do); the signature is in the ABI, so a call is checked against it alone (a `Point` given to `wrap` is `E4048` at the call). A function whose **body** alone gives an unbounded `T` to a class is `E4048` with help `<T : Any?>`. Why: whether a type argument may be a struct must be decided from the signature, or a body edit would change which calls are accepted (the hermetic-builds invariant).

Options for that last rule, for the owner (it changes what a Kotlin developer writes):
- (a) **`<T : Any?>` where the body alone needs it** (chosen): valid Kotlin, rare in app code (the six study programs declare no generic function), and lifted for free when the last type without a word form goes (stage 3 for data classes and lists, `shared-function-values` for function types): then every type parameter is a word and the bound is implied.
- (b) record "needs a word form" from the body in the ABI: a body edit would change the ABI hash; rejected.
- (c) box any value at the instance: needs (D4's) struct boxes and clone glue for single-owner values; rejected above.
- (d) require the bound on every generic function that mentions a class: more to write than (a) for no soundness gain.

**Compile-time cost.** One walk of a function's signature to mark its word parameters; one check per type argument.

### D5. In members' declared types, a type parameter is a word or inside a class or interface type

In the declared types of a generic class's or interface's constructor parameters, properties and member functions (private ones included), a type parameter may occur only as itself, as `T?`, or within the type arguments of a class or interface type (`Box<T>`, `Comparator<in T>`, `Map<K, Box<V>>` once it is an interface). Inside a struct, an enum, a `List`, a `Heap`, an `Rc` or a function type it is `E4044` ("not supported yet"), with help suggesting an extension function (which is instantiated) or a `fun interface`.

Why: those types are laid out, or called, per argument. In the class's body `List<T>` is a list of words and `(T) -> R` a closure taking a word, but a user of `Holder<Int>` reads `items` as a `List<Int>` of 32-bit elements, and a caller of `Button<Int>(onClick)` builds a closure whose code takes a raw `Int`. Nothing can convert between them without a copy or the uniform entry of function values (`generics.md` §3.3, not built). Private members are included because a nested class may read them on a `Holder<Int>`.

Inside bodies there is no restriction: a local `List<T>` is a list of words, a local lambda `{ x: T -> x }` takes and gives words, and a generic function called with `T` is instantiated at `Any?` (D11).

What it rejects that Kotlin accepts, and when it lifts: a `List<T>` property (the collections packet makes `List` an interface, so `List<T>` is then allowed by this very rule); a property or parameter of function type over `T` (`class Button<T>(val onClick: (T) -> Unit)`, `shared-function-values` with the uniform entry); a struct of `T` (stage 3). `ROADMAP.md` gets the function-type line.

**Compile-time cost.** One walk of each member's declared types, shared with D8's variance walk.

Rejected: **allowing private members** (a nested class reads them on a substituted receiver); **a conversion copy at each crossing** (a list copied per read).

### D6. Checking: scope, substitution, supertypes, bounds

- **Scope.** A class's or interface's type parameters are in scope in its supertype list, constructor, members, accessors, initializers and default values, and in object expressions and lambdas inside them; `with_type_parameters` already scopes them. A nested class does not see them (it is not `inner`).
- **Substitution at a use.** A member found on `C<A>` (directly or in an ancestor) has its declared types substituted by the ancestor's arguments expressed in `C`'s parameters, then by `A`. The **supertype map**, `TypeTable::supertype_arguments(class, ancestor) -> Vec<Type>`, walks the supertype list with each step's arguments substituted, and is memoized per pair in the table cache beside `TableCache`; a chain of depth `d` costs `d` substitutions once per pair.
- **Supertype records keep arguments.** `ClassHierarchy::superclass` and `interfaces`, and `InterfaceDef::supertypes`, become `(NominalId, Vec<Type>)`; ids-only queries (`implemented_interfaces`, the directory) keep working on the ids.
- **One argument list per interface.** A class or interface whose supertypes reach one interface with two different argument lists is `E4045` at the supertype bringing the second, naming both (Kotlin 2.1: "type parameter 'T' of 'Source' has inconsistent values"). Needed, not only Kotlin's: a class has one table per interface id.
- **Overriding** (`inheritance`, "An Override Matches What It Overrides", already worded for arguments): the overridden member's types with the supertype's arguments substituted. A member's key stays its name; when overloaded members land (`class-constructors-and-overloads`), keys that spell parameter types must spell a type parameter by its position (`compare(#0,#0)`), since the ABI hash ignores type parameter names and a renaming must not reorder positions.
- **Bounds.** One upper bound (D1): a class, an interface (possibly mentioning the declaration's parameters: `T : Comparable<T>`), `Any` or `Any?`; no bound means `Any?`. A type argument not assignable to its bound with the arguments substituted is `E4021`, written or inferred, at the type or the call. `TypeParameter::bound` becomes `Option<Bound>` with `Bound::Marker(TypeMarker)` and `Bound::Type(Box<Type>)`.
- **Members of a bound.** On a value of type `T`, a member is looked up in `T`'s bound after `Any`'s members are tried; the receiver is converted to the bound: to a class bound by the checked unbox (a class test, 0.15 ns, which a reload that changes the bound needs: D18), to an interface bound by nothing (the interface call checks). Operators resolve the same way (`a > b` on `T : Comparable<T>` calls `compareTo` through the bound).
- **Members of `Any` on a word type parameter** (a class's, or a function's that is a word, D4): `==`, `!=`, `===`, `hashCode()`, `toString()`, templates, `print` and `println` (which print `null` for null), `?:`, `!!` and `is` tests, as on `Any?`. A function's type parameter that is not a word keeps today's rules (`E4002`, `E4026`, `structurallyEqual`). `is T` stays `E4039` (no `reified`).
- **Equality between generic class values** relates the classes by subtyping with arguments ignored: `Box<Int> == Box<String>` is accepted, as for any two values whose classes are related; the words compare by `equals`.

**Compile-time cost.** A substitution per member use; one memoized walk per (class, ancestor) pair; one assignability test per bound check.

Rejected: **re-deriving the supertype map at each use** (the `d²` walk `interfaces-and-inheritance` removed from tables); **class-bound receivers converted without a check** (0.15 ns saved, unsound under a reload that changes a bound).

### D7. Inference: one pass, what is written and what is inferred

A generic class's constructor is inferred as a generic function's call is today (`generics`, "Type Argument Inference"; `surface.md` §2): the expected type first (through the supertype map when the expected class is an ancestor: `val s: Source<Int> = Cell(1)` gives `Cell` `Int`), then the arguments left to right, lambdas last, several lower bounds joined (D8's join). A lone `null` gives `Nothing?`, as Kotlin (Kotlin 2.1 prints `null` for `Box(null).value`). A `fun interface` written with a lambda (`Comparator { a: Int, b: Int -> a - b }`) takes its arguments from written type arguments, else the expected type, else the lambda's written parameter types read directly against the abstract member's declared ones, with no solving; else `E4013` asking for `Comparator<Int> { ... }`. Supertype arguments are always written, as in Kotlin.

What a Kotlin developer writes that Kotlin infers: an argument only builder inference or cross-argument constraints would find (`buildList`-style, already the rule for functions); a SAM lambda without parameter types where no type is expected (Kotlin infers from the body's use; Prism asks).

**Compile-time cost.** Linear in the arguments, as for functions; the expected-type step costs one supertype-map lookup.

### D8. Variance and star projections

- **Declaration-site `out` and `in`** on a class's or interface's type parameters (not a function's). `C<A> <: C<B>` per parameter by its variance; across classes through the supertype map (`ArrayList<String> <: List<Any>` once `List` is `out E`). This is what the collections packet needs for a read-only `List<String>` passed where `List<Any>` is expected.
- **Positions are checked** at the declaration, in one walk of each member's declared types (shared with D5): parameter types are in-positions; results, `val` types and the supertype list out-positions; a `var` type both; an argument of an `in` parameter flips the position, of an invariant one makes it both. A violation is the new **`E4049` `VarianceConflict`** at the occurrence, worded as Kotlin's ("type parameter 'T' is declared as 'out' but occurs in 'in' position in type 'T'"). **Exempt**, as in Kotlin 2.1 (checked): private members, and an occurrence annotated `@UnsafeVariance` (which `List<out E>.contains(element: @UnsafeVariance E)` needs).
- **Star projections.** `C<*>` is a type: every `C<A>` is assignable to it; on a `C<*>` value a member's declared types are substituted by polarity, a `*` parameter reading as its bound (default `Any?`) in an out-position and as `Nothing` in an in-position (so `b.value = 1` on a `Box<*>` is `E4002`). Joins of two instantiations of one class: equal arguments stay; an `out` parameter joins its arguments; otherwise the argument becomes `*` (Kotlin builds an intersection type, which Prism does not have; a member Kotlin then allows on the intersection is a rejection here, never a different result).
- **Use-site projections** are `E2001` (D1).

Sound with erasure: every position is a word whatever the argument, so reading a `List<String>` as a `List<Any>` reads the same words.

**Compile-time cost.** One walk per member signature at the declaration; a subtype test of two instantiations costs one supertype-map lookup and one comparison per argument.

Rejected: **all parameters invariant** (the collections packet could not type `List<String>` as `List<Any>`; Kotlin code does it constantly); **leaving `*` to `generics-surface`** (`is Box<*>` is the only test Kotlin allows on an erased type, and a smart cast after it needs the type).

### D9. Conventions and thunks (the former D11)

**The convention of a member is its introducing declaration's**: each parameter and the result is a raw scalar, an object pointer, or a word (a type parameter of the introducer, an interface, `Any`, a nullable scalar). `Position::introducer` names it. So:

- `interface Comparator<in T> { fun compare(a: T, b: T): Int }` takes two words and returns a raw `Int`. `class ByPrice : Comparator<Money> { override fun compare(a: Money, b: Money): Int }` has **one body** with that convention: it receives two words and binds `a` and `b` as `Money` locals by the checked unbox on entry (the typed tree's override prologue, `typed-tree`, "Overrides Take Their Parameters in the Overridden Member's Form"). A narrower written result is boxed at its return when the introducer's is a word.
- **A dispatched call** through `Comparator<Money>` passes words: the interface call of D-019 (+0.48 ns) and, per argument, the box at the caller and the checked unbox at the callee.
- **A direct call** (`byPrice.compare(m1, m2)`, a final class) uses the same function, so it boxes too: measured +0.81 ns for two `Int` arguments, a few hundredths for object arguments. On the JVM a direct call reaches the typed method and only the bridge boxes; Prism has no bridge (`generics.md` §3.3).
- **Thunks.** When one member implements members whose introducers give different conventions (a superclass's `open fun compare(a: Int, b: Int)` and `Comparator<Int>`'s, or an inherited member implementing an interface's), the function has the first introducer's convention, the superclass's before interfaces in written order, and the class that joins them defines `<class>.<member>#as(<supertype>)` with a slot: it takes the other convention, converts, and calls the member through the class table's position (so a subclass's override is reached, the scenario of `inheritance`), or directly when the member has no position. The supertype's table holds the thunk. A subclass's table for that supertype holds the same thunk, which reaches the subclass's override through the class table: the filler of a position whose implementing function has another convention than the position's introducer is the thunk of the nearest class, itself or an ancestor, that joined the two, and only the class that joins them first defines one.

**Positions and tables (D-019).** Positions are unchanged: keys are names (D6), the class table is ordered from ABI entries, and a generic interface has one table whatever its arguments. A thunk is a filler like any slot, so `tables_fingerprint` covers its symbol, and `contract.rs` gives it the contract of its convention: a reload that changes which forms meet changes the fingerprint and restarts (`interfaces-and-inheritance` D20), and a reload of a thunk's target swaps its body.

**`error-unwinding`.** A thunk is an ordinary body: its call of the member is a raise site; it holds nothing across it, since the receiver and the converted arguments are passed on owned (a box it makes for a `Long` is the callee's). An override's entry unbox is a raise site after its owned word parameters are recorded, by that packet's rule for owned arguments.

**Run-time cost** (measured, D22): words over a typed interface call +0.69 ns for two `Int`s; a thunk one more call and its conversions. **Compile-time cost.** A comparison of conventions per member with two introducers; a thunk is a function of a few instructions.

Rejected: **bridges (a typed body and a word thunk per override)**: direct calls would be typed, but every dispatched call, which is what a generic interface is for (a sort calls `compare` through `Comparator`), would pay a second call; and `generics.md` §3.3 decided it. **A convention per call site**: costs compile time and breaks function-table slots.

### D10. Ownership under the old model, until stage 7

The ownership, borrowing and field-guard machinery is not extended; generic values reuse the rules of words and of interface values:

- **A value of a class's type parameter** is treated as an interface value is (`interfaces-and-inheritance` D3): `Clone`, never `Copy`, holding no borrow, and a consuming use of its place takes a share (`ExpressionKind::Share`, `Rvalue::Share` over a word, a retain behind the immediate test). So `E5001`, `E4017` and `E4037` never name one; `Box(x)` inside the class and `return value` share. One predicate, `Type::is_shared_word`, gains the case.
- **A value given for a type-parameter position** from typed code is consumed as a value given for `Any` is today: a `Copy` scalar copied, a class, interface or string value shared, an `Any` or an `Rc` moved.
- **A property declared `T`** is a word: never lent, never guarded; a write stores the new word, then releases the old one (`classes` D7's rule for class values).
- **A function's type parameter bounded by a class or an interface** is shared like its bound (`ownership`, ADDED): every argument it can have is a class or interface value. Unbounded and `Any`-bounded ones stay move-only, as `generics` says today.

**`Box<String>`** (today, since `strings-as-objects`): a `String` is one counted word, so `Box(s)` stores the string's reference with a share, no box and no move of `s`; `b.value` shares it out after a check of the string descriptor (one compare), and `b.value.length` reads through that share. Nothing of the old model applies to it: a string is never lent or guarded any more.

**Compile-time cost.** One arm in the share predicate.

### D11. MIR and code generation: bodies over words

- **Erasure.** The checker marks every body it makes for a declaration of a generic class or interface (members, accessors, constructors, `#init`, initializers, default-value generators, and the closures and object expressions in them). `TypedFile::with_lowered_classes` maps, in those bodies only, each `Type::Parameter` to `Any?` (the word, which may be null since an argument may be nullable; `T?` flattens to the same). Function bodies keep their parameters for instances.
- **Contents.** `Type::Class { id, arguments }` lowers to `Rc<Struct { id, arguments: [] }>` whatever the arguments, and `TypeTable::lowered_classes` lays a generic class's contents out once with each type-parameter field an `Any?`. Layout, drop and trace glue, descriptors and tables are then the non-generic class's code paths, unchanged; a word field is released by `prism_rt_word_release_at` and traced as a reference (`uniform-words` D15).
- **Not generic in MIR.** Such bodies record no type parameter, so they get no generic record, no Monomorphization Hash, no instance and no cache entry; a call of a class's member or constructor carries no type argument for planning (D3).
- **Calls out of them.** A call of a generic function from such a body passes `Any?` for each class type parameter, so it requests the function's instance at `Any?` (one per function, shared by all such callers).
- **Representation everywhere else is unchanged**: `Box` and `Unbox` rvalues, the checked unbox, the interface call, class tests.

**Compile-time cost.** One flag per body; the type mapping is the pass that already lowers class types. Fewer instances than today's struct generics would make.

### D12. Object expressions and SAM conversions in generic code

- In a **generic class**, an object expression is a class nested in it (`interfaces-and-inheritance` group 8 names them `Box.source#object0`), whose bodies are erased with the enclosing class's (D11); its supertypes and members may name the class's type parameters, and a capture of a `T` value is a word property. The `E4044` that object expressions give today for "a value whose type has a type parameter of the enclosing declaration" goes for class type parameters.
- In a **generic function**, the object class the checker writes takes, as **its own class type parameters**, the function's type parameters that its supertypes, members or captures mention, with their bounds, and is constructed with them as arguments. So `fun <T : Comparable<T>> natural(): Comparator<T> = Comparator { a, b -> a.compareTo(b) }` declares `natural#object0<T : Comparable<T>> : Comparator<T>`, compiled once; each instance of `natural` constructs it, its captures boxed by D3. Those function parameters must be words (D4); otherwise `E4048` with the `<T : Any?>` help.
- **SAM conversion** of a generic `fun interface` writes the same object expression with the interface's arguments from D7.

**Compile-time cost.** As for any object expression: a class per expression, whatever the instances of its function.

Rejected: **an object class per instance of the function**: per-instance classes, ids and tables, the machinery this packet avoids.

### D13. Comparable, Comparator and the ordering operators as members

- **Library.** `/prism/core/comparable.prism`: `public interface Comparable<in T> { public operator fun compareTo(other: T): Int }`; `/prism/core/comparator.prism`: `public fun interface Comparator<in T> { public fun compare(a: T, b: T): Int }`, each its own small file (D-013), registered in `crates/prism-library`. Kotlin's common library declares `Comparator<T>` invariant and its sorting functions take `Comparator<in T>`, a use-site projection Prism does not have; declaring it `in T` gives the library's `sortedWith(comparator: Comparator<T>)` Kotlin's acceptance of a `Comparator<Any>` for a `List<String>`. The only program it accepts that Kotlin rejects assigns a `Comparator<Any>` to a `Comparator<String>` variable, which is sound: D-017's third clause (harmless, and removing it costs use-site projections).
- **Operators as members.** `compareTo` and `contains` become legal operator members of classes and interfaces, whose receiver is the object (owned, as every class receiver); `a < b`, `x in c` and their siblings resolve a member, the class's own or inherited (through the bound for a type parameter), before an extension. An override of an operator member is an operator without writing `operator` (Kotlin). `E4035` keeps its rule for extensions. `get`, `set` and `iterator` as members stay rejected: they belong to indexing places and the cursor protocol, which the collections packet reworks.
- **Numbers and strings are not `Comparable` yet**: their descriptors have no tables until `stdlib-core` gives immediates and boxes theirs (`interfaces-and-inheritance` D21). So `larger(1, 2)` with `T : Comparable<T>` is `E4021`, with help to compare with `<` directly. Kotlin accepts it: a rejection, listed in the guide.

**Compile-time cost.** One member probe before the extension lookup of an operator on a class or interface type.

### D14. Initialization: an early read of a `T` property

A property declared `T` is stored as a word and never checked (`classes` D13's storage rule for nullables): read before its initialization it is the null word, which is a value of `T` in the class's body (`T`'s bound is `Any?`). Inside the body this is what Kotlin does (Kotlin 2.1 prints `null` for `"" + value` read early, for `Early<Int>` and `Early<String>` alike); `==`, text and `?:` treat it as null. Where it meets a non-nullable typed position (`val n: Int = late.first`) the checked unbox fails with `class cast: null cannot be cast to Int`. Kotlin raises a `NullPointerException` there for an `Int` and nothing for a `String` until the value is dereferenced: both report an error for the program that reads early, with another exception (and, for strings, earlier), which D-017 counts as a rejection of a broken program, not a different result of a correct one. `exceptions-surface` makes the failed unbox of a null a `NullPointerException`, Kotlin's class for it, at no cost here. A direct read in an initializer stays `E4042`.

Rejected: **a reserved "uninitialized" immediate** written at allocation and tested at every read in the body: a store per property per object and a test per read, to name an error better.

### D15. Equality, hash and text of generic objects

A generic class is a class: `==` calls `equals` (identity unless overridden), `hashCode()` and `toString()` default to the identity hash and `main::Box@<hash>`, with no type argument; overrides work as in `interfaces-and-inheritance` D15. A `data class Pair<A, B>` (`data-enum-sealed`) will generate them over words, which `==`, hash and text of words already do.

### D16. Tests and casts with type arguments

`e is C<args>` is accepted when each argument is `*`, or is implied by `e`'s static type: `C`'s supertype map to the operand's class gives that parameter exactly that argument (`x: List<Int>; x is ArrayList<Int>`, Kotlin 2.1 accepts it). Otherwise `E4039`, help "write `C<*>`". The test itself compares the class id; a smart cast narrows to `C` with the implied arguments and `*` for the others. `as` and `as?` accept any arguments and check the class only. Cost: one supertype-map lookup per test with arguments.

### D17. ABI and builds

- **Entries.** `AbiClass` gains `type_parameters: Vec<AbiTypeParameter>`, and `AbiTypeParameter` gains `variance` and a bound that is a marker or an `AbiType`; supertypes already carry arguments (`AbiType::Nominal { args }`), member types already use `AbiType::Parameter { index }`. `prism abi` prints `Cell<T : Any>`, `Source<out T>`. The hash covers the count, variance and bounds of type parameters and the references to them, never their names (`compilation-and-abi`).
- **Nothing per use.** No instance planning, no record, no instance cache entry for a class; a body edit regenerates the class's unit only, and a hot reload swaps its slots. This holds for generic class bodies from day one, where generic functions wait for stage 6.
- **Importers** read a generic class's type parameters, bounds and variance from its entry and its members' types as written over parameters; the erased contents layout is the class unit's business (D-016 cells, unchanged).

**Compile-time cost.** Phase 1: linear in the parameters. Nothing in Phase 2 per type argument.

### D18. Hot reload

- **Type parameter edits swap**: adding, removing or renaming one, or changing its bound or variance, changes the ABI hash (dependents are checked again) but no layout fingerprint (a word stays a word) and no tables fingerprint (keys are names; conventions read from declared types are unchanged unless a declared type changes). Old objects work with new code because nothing in them depends on arguments; a loosened or tightened class bound is safe because a word converted to a class bound is checked (D6).
- **Declared-type edits** follow the existing rules: a property going from `T` to `Entity` changes its storage fingerprint and restarts (D-016); a member parameter going from `T` to `Int` changes its convention, so its slot splits and the tables fingerprint restarts if the member has a position (D-019).
- **Type ids survive reloads** (they are names), and an object made before a reload passes `is Box<*>` after it.

### D19. Packets in flight

- **`strings-as-objects`** is merged (not archived). `String` is a word: a valid type argument, shared into and out of `T` positions (D10), tested by its descriptor; the string library's `compareTo` member is a member of `String`, not of `Comparable<String>` (D13). Its type-system delta modifies "Values With a Word Form Convert to Any", "Types Without a Word Form Do Not Convert to Any" and "Type Tests Have Type Boolean"; this packet modifies the last two as well and carries its edits ("Reconciliation"), and whichever archives second re-copies them. Its review may still change string code this packet's fixtures use (`Box("hi").value.length`); such a change is that review's.
- **`error-unwinding`.** Nothing is asked of it. This packet's implementer follows its rules: a thunk and an override's entry unbox are ordinary bodies and raise sites (D9); the allocating constructor of an open generic class keeps `this` recorded across `#init`, as any; an object whose construction raises is zeroed, and its drop skips a null word, which is what a word field's release already does. If it has not flipped when this packet is applied, the suite must stay green in both modes as its tasks require.
- **Both** edit the runtime and `prism-codegen`; this packet adds no runtime entry (boxes, unboxes and word releases exist), so conflicts are confined to `glue.rs` and `tables.rs`.

### D20. What the next packets get

**The collections packet** can rely on exactly this:
- `interface Iterable<out T>`, `Collection<out E> : Iterable<E>`, `List<out E> : Collection<E>`, `MutableList<E> : List<E>, MutableCollection<E>`, `Map<K, out V>`, `Set<out E>` and their mutable forms declare as Kotlin's do, with `@UnsafeVariance` where Kotlin writes it; `List<String>` is a `List<Any>`; `List<*>` is a type and a test.
- `class ArrayList<E> : MutableList<E>` and `HashMap<K, V>` compile once; their members over `E` take and give words; `==` and `hashCode()` on `E` values are the word operations (`indexOf`, `contains`, hashing keys); `toString()` overrides work.
- Members of those interfaces are reached by D-019's interface calls with one table per interface; extension functions over them (`fun <T> List<T>.first(): T`) are generic functions, instantiated until stage 6, whose lambdas see typed values.
- `compareTo` and `contains` members work as operators; `Comparable<in T>` and `Comparator<in T>` exist.
- **What it must bring itself:** storage of words (an `Array<T>`-like class over a runtime buffer, since a member may not declare `List<T>` of the old built-in list, D5); `get`, `set` and `iterator` as operator members and `for` over an `Iterable`; replacing the built-in `List<T>` type by the interface (the flag day for every signature that names it); `Int`, `String` and the other scalars implementing `Comparable` (tables for the descriptors of immediates and boxes, `interfaces-and-inheritance` D21); lifting D5 for `List<T>` follows from `List` being an interface.

**Others.** `data-enum-sealed`: generic data classes over words (`Pair<A, B>`), and immutable structs become valid type arguments as data classes (D4's struct line goes). `generics-surface`: `where` and several bounds, type parameters on member functions, generic and nullable receivers; use-site projections stay a decision of its own. `shared-function-values`: lifts D5's function-type line with the uniform entry. Stage 4: `interface State<out T>`, `interface MutableState<T> : State<T>` and one class, after which `@Embedded` is deleted. Stage 6 (`generic-functions-once`): the `<T : Any?>` rule of D4 goes with instances, and D12's object classes are already compiled once.

### D21. Errors

New codes, the next free of the type checker's range (`E4047` is the last assigned; `E4048` was reserved by `interfaces-and-inheritance` and never reported or catalogued, so it is not a retired code); the first task re-checks against the packets in flight:

- `E4048` `TypeArgumentNotAnObject`: a type argument of a class or interface without a word form (D4), and a function's unbounded type parameter given to a class in its body.
- `E4049` `VarianceConflict`: an `out` or `in` type parameter in a position its variance forbids (D8).

Catalog rows edited in place: `E2001` (variance on a function's type parameter, a second bound, use-site projections; no longer type parameters on a class or variance on an interface), `E4021` (bounds that are types), `E4026` (a word type parameter has a text form), `E4035` (`compareTo` and `contains` members), `E4039` (erased type arguments in a test), `E4044` (type parameters in members' declared types, D5; no longer an interface's type parameters; object expressions may capture class type parameters), `E4045` (two argument lists for one interface). No message uses the words owner, borrow, move or lifetime.

### D22. Costs and measurements

**Measured for this design** with the release `prism` of `78af6163` on the reference machine (M4 Pro), 2026-11-16, at load averages 12 to 17 (other agents' builds): each figure is the difference of the medians of 11 interleaved `prism run` pairs, compilation and startup cancelled by the difference. The programs model this packet's code with what exists: a `val n: Any` property read as `n as Int` is the read of `Box<Int>.value` with its checked unbox, and an interface whose member takes `Any` parameters and casts them is `Comparator<Int>` with an override's entry unboxes. They are upper bounds, to be retaken by `generic_timing` on a quiet machine.

| Program, over its baseline | ns |
|---|---|
| a word property read as an `Int`, over an `Int` property (50 M reads) | +0.12 |
| the same as a `Long` (a box) | +0.33 |
| a direct call of a final member taking two words, given two `Int`s, over one taking two `Int`s | +0.81 |
| a call through an interface taking two `Int`s, over a direct call | +0.46 |
| a call through an interface taking two words, over a direct call | +1.15 |
| a class holding a word (given an `Int`) made and dropped, over one holding two `Int`s | +2.43 |
| a class holding an `Any?` given null, over one holding two `Int`s | +3.13 |
| a class holding a nullable object given null, over one holding two `Int`s | +4.20 |
| a class holding a word given a `Long` (a box), over one holding a `Long` | +4.40 |

What follows: tagging is nearly free; the cost of a `Box<Int>` over a class of scalars is its drop glue (any class holding a word or an object pays it: a word property is no dearer than an object property), not the tag; a `Comparator<Int>` call costs the interface call plus about 0.7 ns of words for two `Int`s. So the targets of `generic_timing` (`execution`) are: read +0.2 ns; `Comparator<Int>` call +1.2 ns; direct call in the generic form +0.9 ns; a `Box<Int>` made and dropped +0.3 ns over a final class holding an `Any?` (generics add nothing to holding a word). The +2.4 to +4.2 ns of drop glue for any class holding a reference is reported, not targeted: testing the word in place in glue, as `uniform-words` group 5 did for locals, is a candidate for the measurement group, kept only if it shrinks the frame records.

**Costs in one place.**

| | Run time | Compile time |
|---|---|---|
| A use of a generic class at a new argument | nothing | a substitution per member use |
| A value crossing a type-parameter position | a tag and a checked untag (32-bit), a box (64-bit), a share (objects) | one coercion node |
| A call through a generic interface | the interface call (+0.48) and the words of its arguments | as any interface call |
| A direct call of an override in the generic form | the words (+0.81 for two `Int`s) | none |
| A thunk | one call and conversions | a function per joined member |
| A subtype test with arguments | none at run time | a memoized supertype map and a comparison per argument |
| Variance and declared-type checks | none | one walk per member signature |
| A generic body edit | | one unit regenerated, nothing else |

**`compile_timing.rs` shapes** (each stage at most x4.6 per x4 in instructions, judged at any load; time only on a quiet machine): `generic-classes` (n generic classes, each with two type parameters, a property, two members and a constructor, each used at four arguments: `Int`, `Long`, a class, an interface); `generic-uses` (one `Box<T>` used at n distinct classes, so the `inst` stage must not grow); `generic-hierarchies` (n chains of depth 8 of generic interfaces and classes passing their parameter down, each leaf tested against its root with arguments: the supertype map); `variance-checks` (n `out`/`in` interfaces of 8 members over their parameter); `generic-overrides` (n classes implementing `Comparator<C_i>` with typed overrides, called through the interface, and n/16 joined members with thunks). `many-instances`, `class-objects`, `class-members`, `interface-calls` and `word-coercions` must not move.

## The study programs' generic lines

The six programs of `docs/design/studies/user-code-samples/*.kt` declare no generic class, interface or function of their own; every generic line uses a library type. Each, and what it waits for:

| Lines | What | Writable |
|---|---|---|
| feed.kt 104, 105 | `private val _uiState = MutableStateFlow<FeedUiState>(FeedUiState.Loading)`, `val uiState: StateFlow<FeedUiState> = _uiState.asStateFlow()` | **with this packet**, against stand-ins for `StateFlow<out T>` and `MutableStateFlow<T>` (`inheritance`, "The Study Programs' Generic Declarations Are Expressible"); the library classes come with `coroutines-surface`, `FeedUiState.Loading` with `data-enum-sealed` (`data object`) |
| feed.kt 113 | `_uiState.update { state -> ... }` | **with this packet**, as a generic extension (Kotlin's is `inline`; a plain one behaves alike here) |
| chat.kt 75, todo.kt 60 | `val messages: List<Message> get() = _messages` (a `SnapshotStateList` as a `List`) | collections (`List` as an interface) and stage 4 (`mutableStateListOf`) |
| chat.kt 74, todo.kt 59 | `mutableStateListOf<Message>()` | stage 4 |
| chat.kt 81 | `val messageCounts: List<Pair<String, Int>>` | `data-enum-sealed` (`Pair` as a generic data class over this packet) and collections |
| chat.kt 84, todo.kt 65, feed.kt 128, calc.kt 174, 199 | `sortedByDescending`, `filter`, `firstOrNull`, `sorted()` | collections (operators, `inline`), and `String : Comparable` |
| calc.kt 14, 91, 92, 126, 155, 164; feed.kt 99, 185 | `List<Expr>`, `mutableListOf<Expr>()`, `Map<String, Double>`, `Set<String>`, `MutableMap<String, Double>`, `List<Post>` | collections (written today with the built-in list where it has one) |
| calc.kt 119 | `Map<String, (List<Double>) -> Double>` | collections and `shared-function-values` (a function value in a map) |
| chat.kt 64, feed.kt 70, 79 | `Flow<Message>`, `suspend fun loadPosts(): List<Post>` | `coroutines-surface` |
| counter.kt 26, chat.kt 77, todo.kt 62, settings.kt 64, 67, feed.kt 161 | `by remember { mutableIntStateOf(0) }`, `by mutableStateOf(...)`, `by ...collectAsState()` | `operators-and-delegation` and stage 4; `mutableStateOf(SettingsUiState())` also needs data classes as objects (D4) |

## Scope cuts

Collections (the next packet); `inline` and `reified` (`inline-functions`); deleting function instances (stage 6); generic type aliases (`data-enum-sealed` has type aliases, generic ones follow); secondary constructors and overloaded members (`class-constructors-and-overloads`); type parameters on member functions, `where`, several bounds (`generics-surface`); use-site projections; structs, lists and function types as type arguments (D4); function types over a type parameter in members (D5); `get`/`set`/`iterator` members; scalars implementing `Comparable`.

## Decisions a Kotlin developer would notice

1. **`<T : Any?>` on a generic function whose body alone gives its `T` to a generic class** (D4). Kotlin needs nothing. Lifted at stage 3 or 6.
2. **A type parameter inside a list, struct, `Rc` or function type in a generic class's member signature is rejected** (D5): `class Holder<T>(val items: List<T>)`, `class Button<T>(val onClick: (T) -> Unit)`. Lifted by the collections packet and `shared-function-values`.
3. **Structs, lists, function types and `Unit` are not type arguments of classes** (D4): the stand-ins for data classes cannot fill a `Box` until data classes.
4. **Use-site projections are rejected** (D1); `out`/`in` belong on the declaration, and `*` works.
5. **Type parameters on member functions are still rejected** (Non-Goals).
6. **`is Box<Int>` is rejected and `as Box<Int>` is silent**, where Kotlin rejects the first too and warns on the second; a wrong element is caught where it is read.
7. **An interface bound excludes numbers and strings** until they implement `Comparable` (D13).
8. **An early read of a `T` property fails where it meets a non-null type**, with a class cast where Kotlin throws a `NullPointerException` there or later (D14).
9. **`Comparator<in T>`** accepts one assignment Kotlin rejects (D13).
10. A `Long` or `Double` at a type-parameter position is boxed on direct calls of an override too (D9): performance only.

## Risks / Trade-offs

- **[An instance and a class disagree on a word]** → coercions are decided by declared positions only (D3), so the same rule serves typed code, instances and bodies over words; the generator compares every program with its erasure written by hand (task group 7), which is exactly D3 in source.
- **[A convention mismatch: a raw value passed where a word is read]** → conventions come from `Position::introducer` alone; `prism dump-clif` shows signatures; scenarios cover a class joining two forms, a subclass below the joint, and `Long` through both paths; the generator writes typed overrides of generic members.
- **[Variance unsoundness]** → the position walk is Kotlin's rule; the generator assigns through `out` and `in` and reads back through the erasure; values are words, so a wrong acceptance is a type error at an unbox, never memory unsafety.
- **[The supertype map is quadratic in deep chains]** → memoized per pair, built from the parent's (as `TableCache` does); `generic-hierarchies` shape.
- **[Drop glue of word fields costs 2.4 ns per object]** → reported; it is today's cost of any class holding a reference; the in-place test is a measured candidate.
- **[`strings-as-objects`' review or archive changes a block this packet modifies]** → "Reconciliation": the second to archive re-copies.
- **[The packet is large]** → eleven groups, each green; a stopping point after group 6 with generic classes and interfaces running in one file.

## What a reviewer should attack

1. **D3**: any path where a word reaches typed code without an unbox, or a typed value a word position without a box: compound assignments on `T` properties, `?:` and `!!` on a `T?` read, a `T` property read through a smart cast, a default value of type `T`, a `T` captured by a lambda in an initializer, `super.value` from a subclass with concrete arguments, a generic function's instance at `Any?` called from a class body.
2. **D9**: a call that passes a raw value where the callee reads a word: a member reached through a superclass and a generic interface, a covariant result over a word, a thunk inherited by a subclass that overrides, a composable member of a generic interface, an object expression implementing a generic interface with typed members, a property (getter and setter) declared `T` in an interface and overridden with a concrete type.
3. **D6, D8**: a `C<A>` accepted where `C<B>` is needed against the declared variance; a supertype map wrong after two levels with permuted parameters (`class X<A, B> : Y<B, A>`); an `E4045` missed through a super-interface; a star projection that allows a write.
4. **D4, D5**: a struct, list or function value reaching a word position through a generic function, a generic struct, an inferred argument, a nested class reading a private member, an object expression in a generic function.
5. **D10**: a `T` value moved where it must be shared, or shared where an `Any` must move; a `var` property of type `T` written while a callee reads it.
6. **D11**: an instance planned for a class member; a body over words that still mentions a type parameter in MIR; a generic function's instance requested at a class's parameter rather than at `Any?`.
7. **D14**: an early read that yields a typed value from the null word without a check.
8. **D18**: an edit that changes a convention without changing a fingerprint (a member's parameter from `T` to `T?`, an interface's argument in a supertype list changed from `Int` to `Long`).

## The decisions I am least sure of

1. **D4's `<T : Any?>` rule.** It is the cheapest sound rule, but it is a Kotlin difference users will meet in their own generic helpers until stage 6.
2. **D5 applying to private members.** It costs a list or a callback of `T` as a private field until the collections and function values arrive.
3. **Not boxing structs (D4)**, against `generics.md`'s stage-2 row.
4. **`Comparator<in T>` (D13)** instead of Kotlin's invariant declaration.
5. **Sharing a function's class-bounded type parameter (D10)**: one more arm in the ownership rules the migration is deleting.
6. **Star projections here (D8)** rather than in `generics-surface`.

## Migration Plan

Eleven task groups, each one commit with the suite green; nothing existing changes meaning (every program accepted today is accepted and gives the same output), so a group reverts alone in reverse order. Group 1 reconciles; 2 to 6 make generic classes and interfaces check, run and dispatch within and across a file's declarations (the stopping point: a second implementer takes groups 7 to 11); 7 is the generator; 8 variance, stars, tests and casts; 9 object expressions, SAM, `Comparable` and `Comparator`; 10 other files, the cache and reloads; 11 measurements, shapes and documents (the guide's §5 and §6).

## Open Questions

For the owner, none blocking the apply (each has a recommendation above): D4's `<T : Any?>` rule and the struct line of `generics.md` (decision-log candidates); D5's restriction on members' declared types (decision-log candidate); `Comparator<in T>`.

**Owner's answers, 2026-11-16.**

- **D4, `<T : Any?>` where a body alone gives an unbounded `T` to a class: accepted as proposed (a).** It is valid Kotlin, the error names the bound to write, and it disappears when the last type without a word form does. A body edit must never change which calls are accepted.
- **D4, structs are not boxed: accepted.** Nothing is built for a representation that data classes replace one stage later. The implementer updates the stage-2 row of `docs/design/generics.md` in the documents group, saying what was built instead and why.
- **D5, a type parameter in members' declared types only as itself, nullable, or inside a class or interface type, private members included: accepted**, with the `ROADMAP.md` line for function types (`shared-function-values`). The error must name the two ways out (an extension function, a `fun interface`), since `class Button<T>(val onClick: (T) -> Unit)` is the first thing a Compose developer will write.
- **D13, `Comparator<in T>`: accepted.** It accepts an assignment Kotlin rejects (D-017's third kind: harmless, and removing it would cost use-site projections); the guide lists it.
- **D8, star projections in this packet: accepted**, for `is Box<*>` and the smart cast after it.
- A decision-log entry for these is written when the change is archived, after the review.
- **Added at the merge of groups 1 to 6 (2026-11-16): a word is shared where it is read by value.** The apply reads a `T` property in place, under the field guard ("A word read into a `U` is read in place"). The owner's probe: `class Box<T>(var value: T) { fun replace(next: T): T { val old = value; value = next; return old } }` and `"${box.value} ${box.replace(7)} ${box.get()}"` end with `panic: field accessed while borrowed`, where Kotlin prints `42 42 7`; and on an `Any` property `val old = item` is `E4017`. Rule, for `T` and for `Any` alike: a by-value read of a place of word type takes a share of the word (a retain for an object, nothing for an immediate) at the read and holds no access; a write stores the new word and releases the old one; `E4017`, `E5001` and the guard's run-time error never name a place of word type; `.clone()` on a word stays accepted and redundant. This is the rule class values and strings already follow (`classes`, `strings-as-objects`), so it removes a case from the old machinery and adds none. Cost: a count pair per read of an object held in a word, 0.6 ns measured for a share, none for a tagged number; stage 5 removes the pairs it can prove redundant. The second implementer does it before anything else, with the two programs above as fixtures and the `ownership` and `references` deltas amended.
