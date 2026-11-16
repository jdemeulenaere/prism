# Design: count-optimizer

## Context

Stage 5 of the memory-model migration ([`memory-model.md`](../../../docs/design/memory-model.md), "What the compiler does"; [migration study](../../../docs/design/studies/migration.md), "Counts in the MIR"). The model fixes the shape: conventions fixed by the language and nothing inferred across functions; lifetimes anchored to scopes; removals that are local and linear; naive insertion as the reference, every removal checked against it by differential runs. Everything here was measured on `main` at `282a9994` with the release binary of that commit (M4 Pro), instructions of `main`'s thread (`PRISM_INSTRUCTION_STATS=1`, least of three runs) unless a figure says otherwise. Scratch programs and a throwaway probe of the pass were run in `/private/tmp/claude-501/count-proposal-k7q2/` and are not committed.

### Where counts live today

Four layers insert or remove counts, and none of them knows the others' reasons:

1. **The type checker decides what is shared.** `consume` (`checker/ownership.rs`) wraps a place of a shared type (a class, interface or string value, a word, an array, their nullables) in `ExpressionKind::Share`; a temporary is moved. A receiver passed `ReceiverPass::Move` goes through the same `consume`. So every argument read from a place is a share, and every parameter of a counted type is owned by the callee (`classes` D5, `strings-as-objects` D10, `generic-classes` D10).
2. **The MIR builder makes the count explicit.** A share is `_t = share P` (`Rvalue::Share`), moved into its consumer; every local, temporary and argument whose type needs a drop is dropped where its scope ends (`build/scope.rs`); a write of a counted property shares the old value into a temporary, drops the field, writes, then drops the temporary (`replace` in the dump of `h.child = Child(9)`: one retain and two releases for one write).
3. **Drop elaboration** (`prism-borrowck/src/elaborate.rs`, `elaborate_body`) removes the drops of values moved on every path and flags the others. It is the only place a count disappears today, and only through moves the program or the builder wrote; a share is never a move.
4. **The backend** lowers `Rvalue::Share` to a retain in place (`retain_share`, `retain_word` behind a tag test, a null test for nullables), `Drop` of a counted pointer to an in-line release that calls the runtime only for the last reference (`release_counted`, at most 64 joins a body, `IN_LINE_JOINS`), other drops to glue; and plans the shadow frame (`plan_shadow`, `shadow.rs`): a record for **every owned argument with drop glue**, for every local that crosses a raise site, and for every access record of the field guard.

Around them, code written for the owned convention: the adapters of `equals`, `hashCode` and `toString` retain the receiver and the other word before calling the member (`adapters.rs`); `prism_rt_data_equals_owned` and the data hash release their operands (`data_class.rs`); thunks pass their converted arguments on owned (`generic-classes` D9); `FunctionValue::call_with_string` hands the new text of a text field to the handler, which releases it (`prism-ui/src/input.rs`). Every `external fun` of the library already takes counted values by reference (`&String`, `&Any`): no Rust entry consumes a counted argument.

### What the counts cost, and what the rules would remove

Instructions per operation over each benchmark's baseline (the programs of `collection_timing`, `class_timing`, `dispatch_timing`, `generic_timing`, `data_timing`):

| Operation | Instructions | Over |
|---|---|---|
| `ArrayList.add` of an `Int`, amortized | 183.8 | the loop without it |
| `xs[i]` through `MutableList<Int>` | 71.0 | the loop |
| the index loop over an `ArrayList`, per element | 45.1 | the loop |
| map `get`, `Int` keys / `String` keys | 469.1 / 766.8 | the loop |
| a class value passed down five calls | 140.0 | a borrow passed down them |
| a member call | 12.0 | an extension on `&T` |
| a direct call of an override in the generic form | 41.0 | a final member of two `Int`s |
| a call through `Comparator<Int>` and a thunk | 71.0 | the same |
| a two-level construction | 114.0 | a final class's |
| an object expression made and called | 249.0 | a lambda |
| an enum class's `String` property read | 80.0 | the entry chosen |
| a data class's `equals` / ten-`Int` `hashCode` | 83.0 / 228.0 | their baselines |
| an owning closure's share of what it reads | 36.0 | a closure copying an `Int` |
| `h.child.id`, `child` a `var` property of class type (scratch program) | 175 (190 against 15 for a `val` property) | `h.fixed.id` |

At ~30 instructions a nanosecond, these match the wall-clock misses the archived designs report (`generic-classes`: a generic-form call +1.34 ns; `interfaces-and-inheritance`: two levels +3.3 ns, an object expression +6.5 ns; `data-enum-sealed`: the enum property 3.6 ns, `hashCode` 7 ns).

**A probe of the rules.** A throwaway classifier in `prism-codegen` (not committed) walked every body the backend lowers and asked of each `share` which rule would remove it. Over 1,272 executable fixtures (those without a watch script or an event script; their own bodies, 135,465 MIR statements):

| | Count | Share |
|---|---|---|
| shares | 2,453 | |
| an argument for a lent parameter, read from a stable place (D5): removed by R1 | 789 | 32% |
| an argument read from an unstable place: retained anyway | 52 | 2% |
| a share whose use comes before any code can run (R2) | 271 | 11% |
| a `val` local bound to a stable place (R1b) | 12 | 0.5% |
| a local's last use in its run, handed on (R3, first cut) | 85 | 3.5% |
| stored, returned or passed to a constructor, not a last use: needed | 981 | 40% |
| other (crossing runs, loops) | 263 | 11% |
| counted drops / counted parameters of non-constructors (whose release the convention removes) / constructor parameters | 5,279 / 980 / 341 | |

So about half the shares go, and with them their releases and records; the convention alone removes 980 releases from the callees, and the records of those that held them across a raise site. In the program of the map benchmark with the library's own 145 bodies, the proportions are close (314 shares: 114 R1, 42 R2, 15 R3, 104 needed). The probe took 25 ns a statement (3.4 ms over the corpus, 0.18 ms of the 42.8 ms of code generation of the map program).

### The frame of `ArrayList.add` (the brief's item 5)

It holds three records, not none: `this` and `element` are owned arguments with drop glue, and `words`, a share of `storage`, crosses the bounds check of `words.set` and the call of `grow`. A body with raise sites past its entry and records links at entry (D6 of `error-unwinding`), as the spec requires. A replica with the same shape (`/private/tmp/.../addshape.prism`) dumps a 40-byte shadow slot: link, table, three records. So it is not a bug: the 27 instructions the profile attributed to "frames that hold no record" are the frame that stage 5 empties. They go when `this` and `element` are lent (D3) and `add` reads `storage` twice instead of holding `words` (D6, R2), which is what the kotlin-collections profile said.

### A finding outside counts: the field guard on reads of class values

Reading a `var` property of class type takes a run-time access of the old field guard around its share (`access begin shared (*_1).child; _6 = share ...; access end`), because `is_counted_reference` (`prism-typed-tree/src/types.rs`) counts strings, words and arrays but not class values, so `is_guarded_field` holds. Measured: `h.child.id` costs 190 instructions where `h.fixed.id` costs 15; with the share-read unguarded (a scratch build), 23. The access records it needs also take shadow records. A read that shares out is never invalidated by a later write and invalidates nothing, which is the argument `strings-as-objects` D11 made for strings; writes and lends of class places keep their accesses, since a `&` to the place can still reach into the contents (D8).

## Goals / Non-Goals

**Goals:**
- One pass that owns the counts of counted references, after which conventions and removals are rules of that pass.
- The fixed lent convention, landed in one flag day that leaves every program's output unchanged.
- Three removals of local, linear cost whose soundness rests on declaration facts and one syntactic scan per body, not on alias analysis.
- A differential check designed before the rules, that names the rule, body and statement that changed a program.
- Bounds in instructions for the measured rows, re-measured at each stopping point.

**Non-Goals:**
- Inference across functions, escape analysis, specialization per call site, loop hoisting, uniqueness and reuse (Perceus' reuse, Lobster's per-call-site specialization): each puts body facts where another file would read them, or is not linear.
- Unboxing data classes; a cycle collector (the tracer exists; the collector is its own packet); any deletion of the old ownership machinery (stage 7).
- Function values: they are single-owner values until `shared-function-values`, and keep moving; D15 says what that packet gets.
- Last-use moves across branches and loops (a liveness solve with drop flags): a later cut, only if the stopping points' measurements ask for it (D6).

## Decisions

### D1. The pass runs on composed MIR, per lowered body, beside drop elaboration

**Where.** A new phase, `MirPhase::Counted`, made by `prism_mir::counts::count_body(body, types, mode)`, called by the backend on each body it is about to lower (`unit.rs`, before `BodyLowering::lower`) and on each instance after substitution (`instances.rs`). Its input is composed MIR: borrow-checked, drops elaborated, rewritten by the compose transform. Its output is what `plan_shadow` and the lowering read. `prism dump-mir --counted` prints it.

**Which values.** A type is **counted** when its value is one reference the pass counts: `Rc<_>` (class values, which MIR lowers to shares of their contents, and the user's shares), `String`, `WordArray`, `IntArray`, a word (`Any`, an interface value, a class's type parameter, a function's bounded one), and the nullable of any of these. Every other type that needs a drop is **single-owner** (structs, enums with payloads, the built-in list, function values, `Heap<T>`) and keeps what elaboration decided. The pass never touches a drop of a single-owner value, nor a part of one.

**How the two coexist in one body.** A string in a struct: the struct is single-owner; its glue releases the string; the pass sees no counted local. A class holding a built-in list: the class value is counted and its drop glue (through the descriptor) frees the list; the pass counts only the class value. A closure that borrows a frame (`Capture::Borrowed`, `Capture::Pointer`): its environment is single-owner, and the captured local becomes *exposed* (D5), which makes the pass more cautious, never less. A struct local whose field holds an object reached as `s.f`: `s` is a root like any local (D5).

**Why after the borrow checker and the compose transform.** The judge keeps judging the MIR as built, where a call moves its argument temporaries: its verdicts stay what they are, and stage 7 deletes it without touching the pass. The compose transform's keeps (`keep share` retains in the runtime) and framed closures are already in place, so the pass sees every call the backend will emit. Running per lowered body puts instances under the same pass after substitution, where a type argument has decided whether a value is counted.

**Rejected.** *Inside elaboration* (the migration study's "`elaborate_body` becomes the count pass"): it runs before the judge and the compose transform, so the judge would see uncounted copies of non-`Copy` values and the transform would have to know which locals are lent. *In the type checker or the MIR builder*: two forms of every share in the typed tree, every MIR snapshot changed, and the judge sees them. *In the backend while lowering*: no dump, no checker, no per-body differential, and the rules mixed with Cranelift's SSA building.

**Compile-time cost.** A pre-scan of the body's statements (exposed locals, arguments ever assigned) and one forward walk per run of blocks with a table of pending shares per local: linear in statements and locals. The probe's first version followed each share forward to its use and was quadratic on one long run (`counted_calls`: 90 ms at 1,024 repetitions, 1,646 ms at 4,096); the pass must keep, for each local, the position of its last write, last mention and pending share, as `shadow.rs`' `Pending` does since its own quadratic fix.

### D2. Counted MIR

The vocabulary grows by one fact and one reading, not by statements:

- **Lent locals.** A body carries the set of its locals that hold a reference without a count: its lent parameters (D3) and the temporaries and `val` locals the removals make lent (D6). A side table on `Body` (empty before the pass), not a field of `LocalDeclaration`, which some fifty sites build. A lent local is never dropped, never recorded, never moved into an owned position; `prism dump-mir --counted` prints `(lent)` after its kind.
- **An uncounted copy.** In counted MIR, `Operand::Copy` of a counted type, and `Rvalue::Use` of it into a lent local, copies the reference and nothing else. The validator accepts it only in the counted phase, and only into a lent local or a lent parameter's position.
- **Retains and releases keep their forms**: `Rvalue::Share` is a retain into an owned local, `TerminatorKind::Drop` of a counted local a release.

The backend changes little: an uncounted copy is the bitwise copy `Operand::Copy` already lowers to; `plan_shadow` skips lent locals; a lent parameter is not dropped because the pass deleted its drops.

### D3. The conventions

As the memory model fixes them, applied to counted values only:

- **Lent**: every counted parameter of a Prism function, member, extension, accessor, operator function, default-value generator, closure or restart body, composable, override and thunk; every receiver (`this` of members and extensions, the receiver of a receiver lambda); context parameters; and `this` of a class initializer (`Base#init`, which writes the object but does not store it). The caller guarantees the object for the whole call; the callee neither releases nor records it, and retains it only to keep it (store, return, capture by an owned closure, pass to an owned parameter).
- **Owned**: every result; the value parameters of constructors and of initializers, which are stored. Which callee is a constructor or an initializer is its declaration's kind, in its ABI entry, never a fact of its body.
- **Unchanged**: externals, built-ins and composer operations keep their per-entry conventions (every external already takes counted values by reference; a built-in that stores consumes its operand, D6 changes the array `set`); single-owner values keep moving.

**The flag day changes**, in one commit (group 4): the pass's callee side (lent parameters lose their drops and records; a `move` of a lent parameter into an owned position becomes a `share`); its caller side (D4); `plan_shadow` (`LocalKind::Argument` is recorded only when owned); the adapters (no retain before the member; the member lends); the thunks of `generic-classes` (they lend on; a box a thunk makes for a `Long` is its own, released after the call, recorded across it); `prism_rt_data_equals_owned` and the data hash entry become their lent forms; `call_with_string` releases the text after the handler returns; and every place `runtime_calls.rs` lists that passes a counted value to generated code, re-read for which of them passed it owned (today: `call_with_string` only; `call_with_addresses` already lends by address).

**Hot reload, the cache and the library image.** A convention is a property of the compiler, as the calling convention of Cranelift is: no ABI hash covers it, no body fact enters one, and the compiler identity (the executable's hash) that every cache key already holds changes with the commit. The precompiled library is built by the same compiler crates, so the image agrees by construction. A `--watch` session runs one compiler: every reloaded body has the convention of the bodies it calls. Old modules stay mapped and an object created before a reload is released by its own descriptor, as today.

**Run-time effect.** Per argument from a stable place: the caller's retain, the callee's release and its record (and often the callee's whole frame): 18 instructions for `add`'s receiver, 28 per call of the five-call chain. One case gets no cheaper: a fresh owned result passed to a lent parameter (`take(a + b)`) is now released by the caller after the call and recorded by the caller across it, where today the callee owned and recorded it; the record moves, it does not multiply. **Compile-time effect**: fewer statements and blocks to lower.

**Rejected.** *Owned parameters* (today): a count pair and a record per argument, the cost measured above. *Inferred conventions* (Lean's borrow inference): a parameter's convention would follow from its body and its callees' bodies, which the hermetic-builds invariant forbids (an edit of a body would change its callers' code). *Owned setter arguments* (Swift): a default property write is not a call, written setters are rare, and one more convention costs a rule everywhere; revisit if a measured accessor-heavy program asks. *Owned parameters for members that store* (`add`, `put`): only an annotation (Kotlin has none) or inference could say which; the callee's retain costs a tag test for an immediate and three instructions for an object.

### D4. Naive insertion under the new convention is the reference

With every removal off, the pass still applies the convention, naively:

- **Caller**: a counted argument for a lent parameter is held in a temporary that owns a count (a share of a place, or an owned result), passed as an uncounted copy, and released after the call on its return edge; if the call raises, the temporary's record releases it (it crosses the call, so `crossing_locals` records it, as it records any owned local held across a call).
- **Callee**: lent parameters are never dropped or recorded; a consuming use of one takes a share.

This mode is **ABI-identical** to the optimized one: a body compiled naive and a body compiled with every removal call each other correctly, because removals change only what a body does inside itself. That is what makes the bisection of D9 work body by body, and what lets a naive run use the precompiled library.

**Rejected: today's owned convention as the reference.** A naive run would then need its own library image and could not mix with optimized bodies, and the flag day would be a removal checked by differential runs that can never mix modes. The flag day is instead checked like any flag day: the whole suite, injection and the generators, before and after, with outputs unchanged (group 4).

### D5. When a borrowed value must be retained anyway: stable places

**The rule.** A counted argument for a lent parameter may be passed without a count only when it is read from a **stable place** at the call; otherwise the caller retains it for the call (D4's naive form). A place is stable at a call when:

- **its root** is (a) a lent parameter or `this` of the body that the body never assigns; (b) a capture the closure owns and never assigns; or (c) a `User` or `Temporary` local that is not *exposed* and is neither assigned (whole or in part), moved, dropped nor taken apart between the read and the call, the read and the call being in one run of blocks (a block and those continued into it, each with its predecessor as only predecessor);
- **each projection** after the root is the contents of a counted share followed by a `val` property's field, a `val` field of a struct held inline, a nullable's payload, or an enum payload;
- and **no other argument of the call moves its root**.

A local is **exposed** when the body takes `&mut` of a place rooted at it, captures it by borrow or by pointer, or names it in a `Capture::Pointer`: one scan of the body's statements, no flow. Everything else is unstable: a `var` property or field, an element (`Index`), the referent of `&` or `&mut`, a box's contents, a captured cell or borrowed capture, a top-level `var` (none exist), a local written between the read and the call, a read and call in different runs.

**Proof, without alias analysis.** Code that runs during a call can change a reference stored in memory only by: writing a `var` property, field or element through any reference; writing through `&mut`; writing a captured or pointed-to local; writing its own frame; releasing a count it owns, which may destroy an object and release what that object's fields hold. The reference read from a stable place is protected from each: its root is a slot of the caller's frame that no `&mut`, capture or pointer reaches (by the scan) and that the caller does not write before the call ends (by the window and because the caller is suspended); or a lent parameter, which the caller's caller guarantees for a longer call (by induction on the stack), or an owned capture, held by the closure's environment that the caller of the closure lends. Each projection reads a field that no code writes after construction, *whatever references to its object exist*: immutability is a fact of the declaration, so aliases do not matter. And no object on the path can reach count zero: each is held by an unchanged reference in a live object or in the root. So the object at the end of the path is alive and the same for the whole call. This is the classic hazard `f(this.child)` where `f` assigns `this.child`: `child` is a `var` property, so the rule retains it.

**Proof obligations for the implementer**, each a test (group 5): no Rust code writes a `val` property of a Prism object after construction (`prism-object`'s contents readers, the toolkit's nodes); a `Field` projection of a `val` storage field is never the target of an assignment after the constructor's initializing writes (an `open val` overridden by a `var` is read through its accessor, a call, never as the base's field); the constructor's own early reads are checked before any call can see them.

**Adversarial programs** (fixtures and seeds of the generator, each under `--check-allocations`, whose quarantine fills freed memory with `0xDD`, so a read after a free prints a wrong number):
- `fun replace(h: Holder, c: Child): Int { h.child = Child(9); return c.id }` called as `replace(h, h.child)`: prints the old child's id.
- `fun clearing(xs: MutableList<Child>, c: Child): Int { xs.clear(); return c.id }` called as `clearing(xs, xs[0])`.
- A `var` local captured by a lambda the callee calls, which assigns it; the same local given to `&mut` and as a plain argument of one call.
- `f(v, if (c) { v = Child(2); 1 } else 0)`: a write of the root inside the argument list, in another run.
- `g(l.fixed, Unwrap(l))` where `Unwrap`'s constructor takes `l` owned and drops it: the root moved by another argument of the same call.
- A `val` path through three objects whose middle object is replaced in a `var` property of the first during the call: unstable from the `var` on.

**Cost on the measured operations.** Where the rule retains, the caller pays what naive pays: a retain and an in-line release, about 18 instructions and no call, and a record if the temporary crosses a raise site. Today's field guard costs about 150 for the same read (D8). Of the corpus' lent arguments, 52 of 841 are retained anyway.

### D6. The removals

Each rule is decided in the forward walk over a run (D1) and recorded in the bisection counter (D9) with its kind, body and statement.

**R1. Lent arguments and lent locals.** (a) A temporary `t = share P` whose only use is as an argument for a lent parameter of a call in the same run, with `P` stable at that call (D5): `t = copy P`, `t` lent, the caller's release of `t` deleted. (b) A `val` local `x = share P`, with `P` stable and rooted at a lent parameter, `this` or an owned capture (roots that live for the whole body), and `x` never consumed (never moved into an owned position, stored, returned, captured by an owned closure): `x` lent, its share and every drop of it deleted. *Linear*: decided at the call (a), or at the end of the body's walk for each candidate `val` local (b). *Adversarial*: D5's list; for (b), `val c = h.child` (a `var`: not stable) and `val c = p.fixed; return c` (consumed).

**R2. Fusion of a share with its release.** A temporary `t = share P`, never consumed, whose uses all lie in the same run after the share and before any **code point**, except that its last use may be an operand of a built-in that reads its operands before it runs code: `t = copy P`, `t` lent, its drops deleted. A code point is a call terminator, a drop terminator, and a built-in that releases or calls (classified by an exhaustive `match` over the built-ins, so a new built-in fails to compile until it is classified). *Why it is sound*: between the share and the last use no code runs, so nothing writes any reference (a write of a counted place is always preceded by the drop of its old value, a code point; a write of a `Copy` field changes no reference), nothing is released, and `P`'s object is the one the share would have counted. A raise in the window leaves the body; a lent temporary has no record, so nothing is released twice. Two typed facts join it: **known immediates** (a word made by `Box` of a scalar of at most 32 bits, or `null`, owns nothing: no drop, no record), and **lent results** of the built-ins that share out an element (the array `get` and the `ArrayList` fast path have a non-retaining form, used when their result meets the condition above). Built-ins that store an operand (`WordArray.set`, `fill`) take it lent and retain it after their checks, so that `add` holds no owned value across its bounds check. *Linear*: the walk keeps the pending fusible temporaries; a code point closes every window but the last use's. *Adversarial*: `words.set(i, x)` whose release of the old word runs a hook that assigns `this.storage` (allowed: `set` read `words` first); a built-in misclassified as pure (prevented by the exhaustive classification and caught by the counted-MIR checker); `h.child.bump()` (a call: not fused, R1 decides).

**R3. Last-use moves, first cut.** A share `t = share L` of a whole owned local `L` (not lent, not exposed), where `t` is consumed (stored, returned, passed to an owned parameter, captured by an owned closure, kept, boxed), and the next mention of `L` after the share in the same run is a whole drop of `L`, and no lent value rooted at `L` is used at or after the share: `t = move L`, the drop of `L` deleted. What is a last use across branches and loops: none, in this cut (a branch's drop of `L` is in another run). Raise sites between the move and the old drop: `L` is moved, so its record is cleared at the move and `t`'s is set, as `crossing_locals` already settles moves. *Linear*: decided at the drop, looking back to the last mention the walk keeps for `L`. *Adversarial*: `val q = Q(l); println(l.id)` (a later use: no move); `if (c) store(l)` (another run); `g(l.fixed, Q2(l))` with a lent `l.fixed` pending (no move); a loop body `while (..) { val l = make(); keep(l) }` (moved each iteration, the drop at the iteration's end deleted).

**Not in the first cut.** Last-use moves across runs (a backward liveness solve per body and drop flags, the existing elaboration code; the migration study counted liveness at 3% of checking), and lent locals rooted at owned locals (they need that solve to know the root outlives every use). The probe counts 263 shares in neither run nor rule; the stopping point after group 6 decides whether the solve is worth its compile time.

**Destruction order.** R3 is the only rule that changes when an object can be destroyed: the moved count is released by whoever received it, possibly before `L`'s scope ends. That is the memory model's lifetime rule ("a local lives to the end of its scope unless it is moved out: returned, stored, passed as an owned argument"), written into `ownership` by this packet. R1 and R2 never change it: they remove a count that a longer-lived reference already covers.

### D7. Records and frames

After the pass, a record is needed for an owned counted local that crosses a raise site, an owned argument (a constructor's or initializer's value, a single-owner value), and the field guard's access records; never for a lent local. `plan_shadow` reads the lent set; `crossing_locals` is unchanged (a lent local is never written whole by a share, so it is never pending). A frame with no record links nothing, the rule that exists. Expected after group 6: `ArrayList.add`, the five-call chain's callees, a member call, a generic-form call and both initializers of a two-level construction link no frame.

**The unwinder's balance is the test**: every executable fixture and example session under injection at its first, last and two chosen entries (default suite), and at every entry up to 2,000 (`PRISM_INJECT=all`, nightly), in both counting modes. A record set for a lent value would release a count never taken (an invalid free); a record missing for an owned value would leak; both fail the run.

### D8. A read that shares out a class value takes no access (a plain fix, group 2)

The MIR builder takes a shared access around `share` of a `var` property of class type, and gives it a shadow record. A read that shares out cannot be invalidated by a later write (the share is its own count) and invalidates nothing; the access only enforces exclusivity against a `&mut` of the place, which memory safety does not need for a read. So such a read takes none; writes, lends (`&h.child`) and `mut fun` receivers keep theirs, because a `&` to the place can still reach a single-owner property inside the contents. This is `strings-as-objects` D11's argument, restricted to reads. Measured on a scratch build: `h.child.id` from 190 to 23 instructions (15 for a `val`), and R2 removes most of the rest. It is a plain fix by `AGENTS.md`'s test (the spec says the read "holds no access past the read"; a scenario pins the new fact), placed first because it changes the rows this packet measures and empties frames whose only records were access records.

*Rejected*: making class values counted references for the guard entirely, as strings are: a write through `&mut` to a class place could then free an object a `&` into its contents reaches, which only the guard catches until stage 7.

### D9. The differential check

**Modes.** `PRISM_COUNTS` selects the rules: `all` (the default), `naive` (D4), or a comma list that removes rules from `all` (`-fusion`, `-lent`, `-last-use`, `-immediates`). `PRISM_COUNTS_LIMIT=<n>` applies only the first `n` removal decisions of the run, numbered in a fixed order (units in their order, bodies in theirs, statements in theirs). The mode string is part of every code cache key. A run in the default mode uses the precompiled library; any other mode uses it too (the modes are ABI-identical) unless `PRISM_COUNTS_LIBRARY=1`, which compiles the library's units from their sources in that mode, at about 67 ms more per run on this machine (4.4 ms to `main` with the image, 71.6 ms without, on the map benchmark).

**What runs where.**
- *Every suite run* (`cargo test --workspace`): the executable fixtures in the default mode against their expected output (written by naive runs before this packet, so the default mode is checked against the reference's recorded behaviour at every commit) with the allocation check and four injected runs, as today; **the counted-MIR checker** (below) over every passing fixture and example, as `verify_elaborated` runs; **a naive run of one executable fixture in four** (chosen by the hash of its name), compared with its expected output, so the reference mode cannot rot; and the fixed seeds of the aliasing generator in both modes. Estimated cost: the fixtures' release runs average 24 ms each (128 sampled, cold, with the check); 425 more runs in the debug binary at about five times that is some 50 s of processor time, 5 s of wall time on the suite's threads; measured in group 1, and sampled more thinly if it is over 10 s.
- *Nightly*: every executable fixture and session in both modes with `PRISM_INJECT=all`, with `PRISM_COUNTS_LIBRARY=1` for the naive pass; every program generator (`class_programs`, `generic_programs`, `raise_programs`, `string_programs`, `data_class_programs`, and `collection_programs` once it lands) with its output compared between the modes; the aliasing generator for a time budget.

**The aliasing generator** (`count_programs.rs`, new): programs over classes with `val` and `var` properties of class type, lists of objects, lambdas that capture and assign locals, struct locals lent by `&mut`, and argument lists that write or move their roots, calling functions that overwrite exactly what their arguments were read from (the hazards of D5 and D6), each printing what it read after the overwrite. The oracle is the naive mode's output and both runs' allocation reports; under the check, a read of a freed object prints `0xDD` bytes and a count written to it is reported at the quarantine.

**The counted-MIR checker** (`prism_mir::counts::verify_counted`, tests only): on every path, each owned counted local is released or moved exactly once after each write; no lent local is dropped, recorded or moved into an owned position; and each lent local's rule is re-checked by a second, deliberately simple implementation (a quadratic scan is fine in a test): a lent argument's place is stable by D5 at its call, a fused temporary has no code point before its last use, a moved local has no later mention. It runs over every fixture and example in both modes.

**What a developer sees when a rule is wrong.** A fixture that fails in the default mode is rerun naive; if naive passes, the harness bisects `PRISM_COUNTS_LIMIT` (about 15 runs for 30,000 decisions) and prints the first decision whose application changes the run: `counts: removal 1,214 (fusion) in main::f at main.prism:13:17 changes the output; PRISM_COUNTS_LIMIT=1213 passes`, with the statement as `--counted` prints it. A checker violation names the body and the rule directly.

**What keeping the naive mode costs.** Nothing in the backend: naive is the pass with its rule switches off, one branch per rule; the limit is one counter. The reference cannot be deleted while any rule is under change, and it is the bisection's ground.

### D10. Staging

Each group commits green on its own; the tasks say what each re-measures. Three implementers in sequence, a stopping point after each:

1. **The counted phase and the harness** (group 1): `MirPhase::Counted`, the lent set, the dump, the validator, the pass with no rule and no convention (identity), the modes, the cache key, the limit counter, the counted-MIR checker, the bisection, the aliasing generator's first seeds. Nothing in generated code changes; every snapshot but `--counted` stays.
2. **D8's plain fix** (group 2).
3. **Fusion and immediates** (group 3): R2, body-local, no convention change. **Stopping point 1** (first implementer): re-measure every row of D11; `xs[i]`, the loop and `h.child.id` should have moved.
4. **The flag day** (group 4): D3 and D4, naive under the new convention, with R2 on.
5. **Lent arguments and lent locals** (group 5): R1. **Stopping point 2** (second implementer): the chain, member calls, generic-form calls, construction, `add` and the maps re-measured.
6. **Last-use moves and the stores of built-ins** (group 6): R3; `WordArray.set` and `fill` take their element lent; `add` reads `storage` twice; the lifetime rule in the specs.
7. **Bounds, shapes and records** (group 7): the timing shapes, the bounds asserted, `app_frame_timing` re-recorded where it moved. **Stopping point 3** (third implementer): whether the liveness solve of D6 is worth its cost.

### D11. Bounds

In instructions per operation over each baseline, measured as above; each bound is the model plus about 5%, and a missed bound is recorded, not loosened. The model is the profile of `kotlin-collections` ("What is left, and what removes it") and the CLIF of the benchmarks read for this design.

| Row | Today | Rules | Model | Bound |
|---|---|---|---|---|
| `ArrayList.add` of an `Int` | 183.8 | lent receiver 18; element lent and retained by `set` after its check (−5); `storage` read twice and fused 15; no frame 27 | ~118 | ≤ 125 |
| `xs[i]` through `MutableList<Int>` | 71.0 | lent receiver 17; lent element result 11 | ~43 | ≤ 48 |
| index loop over an `ArrayList`, per element | 45.1 | lent element result 11 | ~34 | ≤ 36 |
| map `get`, `Int` keys | 469.1 | the profile's ~90 (receivers, `findEntry`'s `this`, the key, `valueWords`, fusion, frames) | ~380 | ≤ 400 |
| map `get`, `String` keys | 766.8 | the same rules, the key a lent string | ~670 | ≤ 705 |
| a class value down five calls | 140.0 | lent all the way | ~0 | ≤ 6 |
| a member call | 12.0 | lent receiver | ~0 | ≤ 4 |
| a direct call in the generic form | 41.0 | no records, spills or releases of the two words; immediates | ~15 | ≤ 18 |
| a call through `Comparator<Int>` and a thunk | 71.0 | the same in the thunk and the override | ~45 | ≤ 50 |
| a two-level construction | 114.0 | both initializers' `this` lent, no frames | ~45 | ≤ 55 |
| `h.child.id` (new row of `class_timing`) | 175 | D8, then R2 | ~5 | ≤ 10 |
| an object expression, an enum property, a data class's `equals` and `hashCode`, an owning closure's share | 249, 80, 83, 228, 36 | receivers only | | reported, no bound |

**Missed targets this closes**: `generic-classes`' direct call in the generic form (0.9 ns; ~0.5 ns modelled); `interfaces-and-inheritance`'s two-level construction (2.5 ns; ~1.5 ns); `kotlin-collections`' `xs[i]` (1.2 ns) and loop (1.0 ns), to within the wall-clock noise. **Possibly**: `Comparator<Int>` through a thunk (1.2 ns; ~1.5 ns modelled, an extra call and the interface call remain). **Not closed, and why**: `add` (3 ns; ~118 instructions is ~4 ns: the interface call, 28, and growth, 28, remain; an `add` fast path after the class test is `kotlin-collections`'); map `get` with `Int` keys (5 ns: the hash through `Any.hashCode` and two frames remain; an in-line hash of immediates and an `inline` `findEntry`); the object expression (+6.5 ns against 1.0: an allocation, which frame environments for object expressions would remove); the enum property (3.6 against 1.5: the accessor's result is owned by the fixed convention, so its share and release cross a function; reading an entry's `val` as a field would let R2 fuse it, `data-enum-sealed`'s choice); the data class's `hashCode` (7 against 2.5: the runtime's table walk dominates).

**Frames.** `app_frame_timing`'s sessions run little counted code today (the probe found 5 shares in the large todo screen's own bodies), so their records move by less than 1%, expected lighter; a record that moves is rewritten with its reason, as the file says.

### D12. Compile time

**The pass.** Linear by construction (D1); the probe's classification cost 25 ns a statement, 0.4% of code generation on the map program. Bound: the counted phase's own time at most 3% of the `lower` stage on every shape, and linear (`compile_timing`'s ×4.6 per ×4).

**New shapes** (`compile_timing.rs`): `counted-calls` (n repetitions, in one straight body, of a call lending a `val` path, a `var` property read into a `val` local, and a call lending that local: the shape on which the probe was quadratic); `fused-reads` (n `var` property reads of class and string type, each used at once, in one run); `last-use-moves` (n locals each stored into a new object at its last use, half of them inside a branch).

**The backend gets lighter.** Fewer retains, releases, records and in-line release joins: the corpus loses about half its shares and a quarter of its counted drops, and the 64-join cap of `IN_LINE_JOINS` is reached by fewer bodies. Modelled: `lower` and `clif` instructions −1% to −5% on `moves-and-drops`, `word-locals`, `class-objects` and `arguments-clone`; nothing promised, measured at each stopping point, and no shape may grow by more than 2% in the backend.

### D13. What the specs say about lifetimes

`ownership`'s "A Binding Holds Its Object Until Its Scope Ends" becomes: a binding holds its reference to the end of its scope, unless its last use in the same run of code hands it on, after which the receiver holds it; a parameter and `this` are lent by the caller and hold no count of their own. The `execution` spec states the modes and the bisection, and the system-invariant scenario "Deterministic release of the last reference" still holds: release points are fixed by the compiler's rules, not by run-time behaviour, in every build.

### D14. Composables, closures and the Rust side

- **Composables** lend their parameters like any function. The composition keeps what it is given by `keep share`, which retains in the runtime, so "the composition keeps a share of whatever it is given" holds unchanged. Skipping compares kept values by identity or `==`, untouched. Composer operations, restart functions' reads of kept values and `Remembered` keep their conventions.
- **Closures**: a closure body's counted parameters are lent; its owned captures are stable roots (D5); calling a function value lends its counted arguments.
- **Overrides, thunks and forms** (`generic-classes`): all lent; a thunk's conversion of a lent word to a typed value takes no count; one that boxes a `Long` owns the box and releases it after the call.
- **The Rust side**: `call_with_string` (text fields' `onValueChange`) keeps its reference and releases it after the call; the adapters and data-class entries stop retaining and releasing; externals are unchanged; `runtime_calls.rs`' table is re-read in the flag-day commit.

### D15. What it does not do, and what `shared-function-values` gets

No cross-function inference, no escape analysis, no unboxing of data classes, no cycle collector, no deletion of the old machinery. Function values stay single-owner and moved. `shared-function-values` gets: the lent convention to extend to function-typed parameters (a lent function value is called without a count; storing it promotes or retains its environment, the memory model's "built in the frame and promoted when stored"); the counted phase to give environments counts in; R1's stable places for passing a function value along; the differential modes and checker for its own rules.

## Costs in one place

| | Run time | Compile time |
|---|---|---|
| The counted phase | none | one pre-scan and one walk per run; ≤ 3% of `lower` |
| Lent convention | −1 pair and −1 record per counted argument; often −1 frame | none |
| Retain anyway (unstable place) | the naive pair, ~18 instructions, +1 record if crossing | none |
| R2 fusion, immediates, lent results | −1 pair per read used at once | a window per run |
| R3 last-use moves | −1 pair per handed-on local | a last mention per local |
| D8 | −~150 instructions per share-read of a class `var` property | none |
| Naive mode, kept | none in the default mode | one branch per rule |
| Differential in the suite | | ~5 s wall (estimated), checker over the fixtures |

## Risks / Trade-offs

- [A wrong rule is a use after free in every program] → the reference mode, the counted-MIR checker over every fixture, the quarantine's fills, injection, the aliasing generator, and the bisection that names the decision; the first cut of each rule is narrow (one run, one temporary, no flow).
- [The flag day changes every call at once] → it is not a removal but a convention: naive under the new convention with the suite, injection and generators green before and after, outputs unchanged, alone in its commit.
- [A built-in misclassified as running no code] → the classification is an exhaustive `match`; the checker re-derives windows independently.
- [R3 changes destruction order where a hook can see it] → only library hooks and old-model drop hooks can; fixtures whose expected output records such an order across a hand-on point are listed in the harness with their reason (expected under ten) and run in the default mode only.
- [Rust writes a `val` field] → a test that lists every place the runtimes write into Prism objects (group 5).
- [The pass after the compose transform misreads a composer operation] → composer operations keep their conventions and are code points; the counted-MIR checker covers composed bodies.
- [Measured gains smaller than modelled] → bounds are model plus 5%, misses recorded with their cause.

## What a reviewer should attack

- D5's proof: find a code path that writes a `val` field after construction (an `open val` overridden by a `var`, a data class `copy`, an initializer reading a property of a subclass, the runtime, hot reload), or a way to reach a non-exposed local's slot from a callee.
- The window of R1(c) and the "no other argument moves the root" clause: argument evaluation that branches, nested calls in argument lists, a default-value generator that runs between the read and the call.
- R2's built-in classification, especially built-ins that release (`set`, `fill`, `copyInto`), check (`get` with bounds) and those the compose transform introduces.
- R3 with raise sites between the move and the deleted drop, and with a lent local or argument rooted at the moved local.
- D8: whether any `&` borrow of a class place lets code reach inside the contents without a temporary share, so that a write while it lives needs the share-read's access after all.
- The flag day's inventory: every place generated code or Rust passes a counted value to Prism code (adapters, thunks, glue that calls user code, `call_with_*`, restart functions, measure policies).
- Whether naive mode in the suite at one fixture in four is enough to keep the reference honest.

## The decisions I am least sure of

1. **Running after the compose transform** rather than at elaboration: it keeps the judge and the transform untouched, but the pass must then understand every composer operation, and a framed closure's validator rule (no raise between build and keep) must survive the pass's rewrites.
2. **Stable temporaries** (D5 (c) for `Temporary` roots): the MIR builder sometimes assigns one temporary on several branches; the "same run, not written in the window" condition is meant to make that harmless, and a reviewer should try to break it.
3. **Built-ins that store taking lent operands** (group 6): it changes the meaning of `WordArray.set` and `fill` for their few callers, all in the library, to empty `add`'s frame.
4. **Lent `this` for initializers** (D3): `#init` does not store `this`, but a superclass initializer that leaks `this` (registers it in a list) must retain it, which the naive rule does; an initializer is the one place where an object under construction is lent.
5. **The default suite's naive sample** and its cost, which is estimated, not measured.

Nothing here touches a founding invariant: conventions stay out of every ABI hash, no file depends on another's body, and the lifetime rule is the one D-004 already decided. Nothing is for the user.

## Migration Plan

Groups 1 to 3 change no convention and can land while `data-enum-sealed` and the collections' switch are in flight. Group 4 (the flag day) lands after `data-enum-sealed` is merged, since it rewrites that packet's data-class entries, and touches no source program. Rollback: each group is one or a few commits; the modes let any removal be switched off without a revert while a fix is made.

## Open Questions

- The default suite's naive sample size, decided by group 1's measurement.
- Whether R3's liveness-based extension is worth its compile time, decided at stopping point 3.

## What the apply changed

### Group 1: the counted phase and the harness

Measured on an M4 Pro shared with one other agent's builds (load averages 4 to 20 during the runs), the suite's default limits (six `rustc`, four tests at a time).

- **The lent set is a field of `Body`, `lent_locals: Vec<bool>`, empty before the pass** (D2), as designed, but nothing copies it: the pass runs per body inside `CodeUnit::lower_named`, after instantiation and the compose transform, so `instantiate.rs` and the transform's renumbering never see a lent local; the codec writes none (`lent_locals: _`), so no ABI hash covers it. `MirPhase::Counted` marks a whole file of counted MIR, which only `prism dump-mir --counted` (`prism_mir::counts::count_file`) and the tests build; the backend lowers a `Composed` file and counts each body itself, or a `Counted` file as it is (the timing harness).
- **The mode is a process setting**, not a parameter threaded through `prism-pipeline`: `prism` reads `PRISM_COUNTS`, `PRISM_COUNTS_LIMIT`, `PRISM_COUNTS_FAULT` and `PRISM_COUNTS_LOG` once at the start of `main` (`prism_mir::counts::set_run_mode`) and the backend reads it where it lowers a body. Every compile entry (check, run, watch, reloads, dumps, the library's build script) then sees one mode without a new argument on each; the build script and in-process tests, which set nothing, get `all`. Rejected: an argument down `prism-pipeline`'s twenty-odd compile functions, which would buy nothing a process-wide environment variable does not already fix.
- **The cache** (D9): the mode's key (`counts[lent,fusion,immediates,last-use]`, `counts[]` for naive, with ` limit <n>` and ` fault <name>`) is hashed into the keys of unit, instance and library entries, not check or record entries, whose contents do not depend on it. A run under `PRISM_COUNTS_LIMIT` uses no cache at all: the numbering runs across units, so a unit loaded instead of compiled would shift every later number. **The precompiled library** is built by the build script in the default mode and serves every mode (they are ABI-identical; before the flag day, trivially); `PRISM_COUNTS_LIBRARY=1` makes `shipped_library_image()` return `None`, so the library is compiled from its sources in the run's mode and cached under that mode's key.
- **`continued_blocks` moved to `prism_mir::counts`** with `runs(body)`; `lower.rs` re-exports it, so the shadow plan, the lowering and the pass share one definition of a run.
- **The built-ins are classified** (`builtin_effect`, no wildcard arm) as runs no code, reads then releases (`ArraySet` alone), or runs code (`Clone`, `StructurallyEqual`, list `contains`/`indexOf`/`clear`, `copyInto`, `fill`, the composition's). Every call that is not a built-in, every drop and `Remembered` is a code point; `UnboxOrNull` of a moved word is the one rvalue that releases.
- **The checker** (`verify_counted`, tests only): a forward solve over (drop flag, content) pairs per owned counted local, the contents being nothing, a reference and `null` (a nullable whose tag switch says `null`, or `const null`, owns nothing to release, as elaboration reads it). It reports a use or release of a local that may hold nothing, a write, storage end or return while it may hold a reference, and — the records — a raise site (a statement or terminator that raises, a call that raises in its callee) while it may hold a reference that `prism_codegen::record_candidates` (the owned arguments and `crossing_locals`, never a lent local) does not record. Lent locals are re-checked by `check_lent`, a separate quadratic scan: never released, moved or recorded; written once, by an uncounted copy; every mention in the copy's run, after it; no code point or releasing rvalue between the copy and the last mention, which alone may be the operand of a built-in that reads first. **Proven by planted faults** (`crates/prism-codegen/src/counts_tests.rs`, real source through the front end): the share of `h.child.id` deleted (reported: `main::f: bb0[..] `_0 = copy (*_2).id` at 3:25: uses _2, which may hold no reference there` and `bb0 `drop _2 -> bb1` at 3:25: releases _2, which may hold no reference there (released twice, or never written)`); the share turned into a lent copy with its release kept (`main::f: bb0 releases the lent _2`, and the validator says so too); the release deleted (`main::f: bb1[0] `storage_dead _2` at 3:25: ends the storage of _2, which may still hold a reference (leaked)`); the use moved after the release (`main::f: bb1[0] `_0 = copy (*_2).id` at 3:25: uses _2 ... (used after its release`); and the record of `t` in `fun crossing(s: String) { val t = s + "!"; g(); println(t) }` removed (`main::crossing: bb.. `.. call main::g() ..`: may raise while _N (t) holds a reference it has no record of`). Over the corpus, `fixture_counted_mir_is_balanced` (every passing case's entry file, both modes) and `example_counted_mir_is_balanced` (every example program whole: its files, the library files it reaches compiled from their sources, and its instances, both modes) take 22 s together in the debug suite.
- **The naive sample** (D9): one executable case in four by the hash of its name (`PRISM_COUNTS_SAMPLE=all|none` overrides), run with `PRISM_COUNTS=naive` and no cache against the expected snapshots. Measured: `fixture_tests` 37.0 s without the sample, 39.3 s with it (+2.2 s wall, about 6%), so one in four stays. A case failing in the default mode is rerun naive and, when that passes, bisected over `PRISM_COUNTS_LIMIT` with the decisions logged by `PRISM_COUNTS_LOG`, printing the decision's log line (`counts: removal <k> (<rule>) in <body> at <file>:<line>:<column>: <statement>`) and the limit that passes; `the_bisection_finds_the_first_failing_decision` checks at most 17 runs for 100,000 decisions.
- **`count_programs.rs`**: hazards with an oracle of their own (a callee assigning the property its argument came from, clearing the list its element came from, a lambda the callee calls assigning the property of a captured object — a captured `var` local beside the lambda that assigns it is `E5003` in the old model, so it is reached through an object —, a later argument writing an earlier one's root, a `val` path through a replaced `var`, a read kept across an overwrite, write-and-read in a loop, an alias of the holder written through, a release freeing the holder of a later read), five per seed and five seeds a program, each program under `--check-allocations` in both modes. The 200 fixed seeds take 5 s; the nightly workflow runs 300 s of new seeds.
- **`count_timing.rs`** prints the rows of D11 in both modes (fewest instructions of three runs). At group 1 (identical modes): `add` 183.6, `xs[i]` 71.0, the loop 45.1, map `get` 469.0 / 772.7, five calls 140.0, member call 12.0, generic-form call 41.0, `Comparator<Int>` 71.0, two-level construction 114.0, `h.child.id` 177.0.
- **`compile_timing`** gains the stage `count` (listed last so the other stages keep their indices; the pass over every lowered body, timed apart, while `lower` still includes it) and the shapes `counted-calls`, `fused-reads` and `last-use-moves`.

### Group 2: a read that shares out a class value takes no access

- `share_into` (`build/access.rs`) takes no access when the shared value is a class value or its nullable (`TypeTable::is_object_reference`), at every site that shares (a read, an argument kept by the composition, a closure's share, a `var` counted field lent). Every access it took was held for the share alone, in which no code runs; a write of a class property releases the old value only after storing the new one while a share of the old one holds it (`_5 = share (*_1).child; drop (*_1).child; (*_1).child = move _2; drop _5`), so no read can see a freed object. Writes, `&` borrows and receivers keep their accesses: they are not taken by `share_into`. A user's `Rc<S>` keeps its accesses (only class values are in the requirement).
- Adversarial fixtures first, run on the build before the fix and after it with the same output: `classes/a-read-during-a-write-elsewhere--a-callee-assigns-the-property-it-was-given` (also through a nullable property), `--a-write-between-the-read-and-the-use` (through a second replaced `var`, and in a loop), `--a-closure-holds-the-read`, `--a-raise-between-the-read-and-the-use` (status 101, the frame's record releasing the read); the scenarios `classes/a-read-during-a-write-elsewhere` and `classes/no-access-in-the-mir-of-a-read` (MIR snapshot: the read with no access, the write with its exclusive access).
- Re-blessed: `mir/a-borrow-through-a-var-property/mir.snap` (the share of `h.current` loses its access record and its two statements). No other MIR, elaborated or composed snapshot moved; there is no CLIF snapshot kind.
- `count_timing`'s `h.child.id`: 177.0 to **8.0** instructions over `h.fixed.id` (the proposal's scratch build measured 23 with the share's access gone; the access record's frame went with it). The other rows did not move. `app_frame_timing` is measured once at stopping point 1, for groups 2 and 3 together.

### Group 3: fusion, immediates and lent results (stopping point 1)

- **R2 is one forward walk per run** (`fuse` in `counts.rs`), after a pre-scan that counts each local's mentions and whole writes over the body: per local it keeps the open window (origin, where written, mentions seen, valid, finished), and a table of borrows held by temporaries (`_3 = &(_4 as payload)`), whose uses are the candidate's and which may be read or lent but never kept (copied or moved whole into a place). A candidate is decided at its drop, in that run, when its mentions there are all its mentions in the body. Linear: each statement is visited once, each touch is a hash lookup; `compile_timing`'s `count` stage and the shapes below.
- **The window runs from the share to the drop, not to the last use** (a departure from D6's wording, "uses ... before any code point"): a code point between the last use and the drop could release the place's own reference and destroy the object at the code point instead of at the statement's end, which the `ownership` requirement "a temporary MUST hold its own to the end of its statement" forbids and which D6 says R2 never does. The one exception is D6's: the last use may be the operand of a built-in that reads first, then releases (`ArraySet`), after which only the drop may follow. Measured over the fixtures' entry files, temporaries only: 89 shares fused with the strict window, 204 with the window closed at the last use (3,036 shares), the latter also failing the checker's re-derivation, which is written for the strict rule. The rest waits for R1 and R3, which take what crosses calls.
- **Bindings the compiler introduces are candidates too** (a user local whose name holds `#`, written once), not only temporaries: with no code point before its drop such a binding holds its object to its scope's end all the same. This takes the loop element of the index form (`element#3`). A `val` the program writes stays R1(b)'s: fusing it changed `code-generation`'s scenario "A share is counted in place" (`val t = s; return t + s`), which a rule of group 3 may not do.
- **Known immediates** (`is_known_immediate`): a word made by `Box` of a scalar of at most 32 bits or of `null`, dropped in its run with no code point before, is lent. Before the flag day such a box is almost always moved into a call (the callee owns it), which no rule touches: the generic-form call row does not move until group 4.
- **Lent results**: `ArrayGet` and `ArrayListNext`, the built-ins that share out an element, give it without a count when their result meets R2's condition (`array_operation` and `array_list_element` skip the retain for a lent destination). **Not done: the `ArrayList` fast path of an interface `get`** (`xs[i]` through `MutableList<Int>`): its slow path is a call whose result is owned, so a lent destination needs a per-path ownership (a flag dropping the slow path's result after its last use); the row stays at 71 (bound 48) until the flag day lends the receiver (17) and that follow-up is done.
- **The checker** accepts the three origins (an uncounted copy, a known immediate, a lent element) and follows borrows of a lent local held by temporaries, so a code point before the borrow's use is reported. **The fault knob** (`PRISM_COUNTS_FAULT=fusion-ignores-calls`, debug builds only): `a_fusion_across_a_call_is_reported_by_the_checker` (prism-codegen) shows the checker reporting the faulty fusion (`main::main: bbN runs code (_ = call main::change(...)) while the lent _9 is in use`), and `a_wrong_removal_is_named` (fixture harness) shows a default run failing, the naive run passing and the harness printing `counts: removal 1 (fusion) in main::main at main.prism:16:18: _9 = share (*_1).name; PRISM_COUNTS_LIMIT=0 passes`. Departure: the program is `show(h.name, change(h))` with `show(s: &String, n: Int)`, not the scenario's `replace(h, h.child)`, whose share is moved into the call before the flag day (no rule may remove a consumed share).
- **Fixtures**: `mir/a-var-property-read-and-used-at-once` and `mir/a-call-between-the-read-and-the-use-keeps-the-count`, with a new snapshot kind `counted-mir.snap` (`COUNTED_SCENARIOS`).
- **The backend lowers composed MIR with the pass's lent set** (`counts::lent_locals_in`), reading a share into a lent local as an uncounted copy and a drop of one as nothing, rather than a rewritten copy of the body: writing counted MIR out (`count_body`, `count_file`) is for `prism dump-mir --counted` and the checker, which see exactly what the backend does. The copy of the body was half the pass's cost on `counted-calls` (9.6 to 4.8 ms at 4,096).
- **Compile time** (`compile_timing`, release, instructions at 4,096): the first walk was quadratic (`count` ×16 per ×4 on `counted-calls`, ×6.9 on `fused-reads`; a table of closed windows visited at each code point, and a scan of the borrows at each drop), found by the full run with `PRISM_ASSERT_TIMING=1` and fixed (windows leave the table when a code point closes them; borrows listed by candidate). `continued_blocks` builds no list per block any more and is computed once per body for the pass and the lowering, which made `lower` itself cheaper (`string-shares` 177.8 to 166.1 M instructions). The pass's own cost against `lower`: `counted-calls` 1.8%, `fused-reads` 2.6%, `last-use-moves` 1.5%, `generic-classes` 1.8%, `string-shares` 3.4%, `error-edges` 3.6%: two shapes over D12's 3%, both of short bodies of shares where `lower` is cheap; the pass plus `lower` is below `lower` alone before group 3 on every one of them. Every shape grows ×4.0 to ×4.9 per ×4 in `count`.
- **What fusion removed** (default mode): over the fixtures' entry files, 98 of 3,040 shares fused (3%) and 128 locals lent (fused shares, immediates and elements), so 128 of 6,533 counted drops gone (2%); the todo app program whole (its library files and instances), 7 of 130 shares and 9 drops. The window closed at the last use instead of the drop would fuse 204 of the fixtures' shares.
- **`count_timing` at stopping point 1** (default; naive with the library compiled naive): `add` 183.4 (183.4), `xs[i]` 71.0 (71.0), the index loop **34.1** (45.1; bound 36, met), map `get` `Int` keys **453.0** (469.0) and `String` keys **756.7** (772.7), five calls 140.0, member call 12.0, generic-form call 41.0, `Comparator<Int>` 71.0, two-level construction 114.0, `h.child.id` **0.0** (8.0; 177.0 before group 2). The rows that wait for the flag day (lent receivers and arguments) did not move, as D10 expects; `xs[i]` misses its bound until the flag day and the dispatched `get`'s lent result.
- **Generators**, each 90 s from seed 4242 in the default mode and again with `PRISM_COUNTS=naive`, one at a time (load averages 2 to 12 at their starts): `raise_programs` 3,084 / 3,446 programs, `generic_programs` 4,989 / 5,050, `hierarchy_programs` 13,075 / 13,235, `class_programs` 7,415 / 7,507, `data_class_programs` its fixed set (it has no time budget), `sealed_programs` and `string_programs` 32,484 / 33,208, all passing; `count_programs` 300 s from seed 1000, 11,755 seeds in both modes, no difference. **Injection** (`PRISM_INJECT=all`) over `classes/` (93 cases, 8,797 runs default, 8,932 naive, 68 s each) and `collections/` (53 cases, 3,207 runs each mode, 15 s each): no leak, invalid free or internal error. After the change to the lent-set lowering, `count_programs` 120 s, `class_programs`, `string_programs` and `raise_programs` 60 s each and the `classes/` injection again in the default mode.
- **Frames** (`app_frame_timing` at the head rebased on `7cf860d7`): every session within 2% of its record (counter click +1.27%, todo toggle +1.46% back to back and +1.60% paced, typing +0.00% and +0.06%, empty clicks +0.00%, resize +0.57%), allocations unchanged; nothing re-recorded. The same run with `PRISM_COUNTS=naive PRISM_COUNTS_LIBRARY=1` gave the same instructions within a few hundred a frame: the apps' frames run almost no code the pass changes yet. (Before the rebase, the resize frame was +3.92% in both modes, the drift `41a2252a` on `main` fixed.)
- **The full `compile_timing` run** with `PRISM_ASSERT_TIMING=1` (load averages 2 to 7): no shape over a bound in instructions; three `mir`-stage misses in time alone, `object-expressions` ×4.65, `word-coercions` ×4.60 and `generic-overrides` ×4.65 per ×4 against ×4.6, their instructions ×3.99 to ×4.06, repeated on a rerun at ×4.58 to ×4.67: MIR lowering's working set, a stage this change only removes statements from (group 2).
