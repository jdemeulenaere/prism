# Design: uniform-words

## Context

See `proposal.md`. This packet opens stage 2 of the migration of [D-004](../../../docs/decision-log.md) and builds sections 3.1, 3.2 and 3.5 of [`docs/design/generics.md`](../../../docs/design/generics.md) ([D-009](../../../docs/decision-log.md)); sections 3.3 and 3.4 (calling conventions of generic members, function values, `inline`) belong to the packets after it. Every decision here is the owner's ([D-003](../../../docs/decision-log.md)).

**Baseline.** The main specs and the code at `a8d566d8` (2026-11-14), plus `object-headers` as proposed (`851bf2f4`), which is applied before this packet: its header, count word, `TypeDescriptor`, `prism-object` crate, object entry points, trace glue, leak report and D15 are taken as given. Five requirements that `object-headers` adds to `code-generation` are rewritten by this packet ("The Object Layout Is a Crate of Its Own", "Type Descriptors Describe a Type to the Runtime", "Descriptors Flag Types That Can Be in No Cycle", "A Unit Defines the Descriptors Its Code Needs", "Trace Glue Enumerates the Shares a Value Holds"). The main spec does not hold them yet, so this delta carries them as ADDED blocks under their own names, with every scenario of `object-headers`' text; the first task turns them into MODIFIED blocks over what landed. `kotlin-spellings` is nearly applied (`Boolean` is printed). `numeric-tower` is proposed and may land before or after this packet (see "Landing orders").

**Baseline update (2026-11-14, from the apply of `object-headers`).** What landed differs from the packet as proposed in these points, which this packet's first task should take in:

- **A box does not meet D18's target through the entry points as they are, but D18's first fix is in.** On generated code, an object of 8 bytes without a drop entry costs 3.3 ns to construct and drop through `prism_rt_object_allocate` and `prism_rt_object_release` (3.6 ns for a share before headers; 5.8 ns as `object-headers` was first implemented), where D18 targets 2.4 ns for a box and takes 3.2 ns as the threshold. The review of `object-headers` did fix (1) of D18: an object whose descriptor has no drop entry is freed at once by the release that gave up its last reference, without the destruction state (`execution`, "Objects That Need No Drop Are Freed at Once", a requirement of its own rather than the sentence D18 planned to add), and the entry points pop and push the pool's list in place with no callee-saved register. What is left is two calls from generated code and the pool's two thread-local accesses, so fix (2), the allocation's fast path in place, is what the target still needs. The figures and how they were taken are in `object-headers`' `design.md`, "Review", R2.
- `TypeDescriptor::fingerprint` is `[u8; 32]`, and `TypeDescriptor::new(name, size, alignment, fingerprint)` and `Location::new(file, line, column)` are `const fn`; `prism-object` is `no_std`.
- A descriptor's `size` is the storage size, at least one byte, for objects as for slots.
- `prism_rt_object_allocate` and destruction take the pool's fast paths in place (`allocation::allocate_plain`, `free_plain`, which give up when `INSTRUMENTED` is set) and do everything else out of line (`allocate_slowly`, `free_slowly`, which read `allocation::is_checking()` and call `record_object` and `forget_object`); D16's count per box descriptor belongs on those out-of-line paths, not in the entry points' bodies, which keep no callee-saved register.
- `destroy` has the C convention and is reached by a jump from `prism_rt_object_release`, whose path for a count that stays above zero is seven instructions; a word-shaped release should keep that shape (the test of the word before the load, the jump after). `destroy` frees an object without a drop entry itself and calls `destroy_in_turn`, which holds the queue, for the others.
- Trace glue loops in place over at most eight lists per function (`TRACE_INLINE_LOOPS`) and calls `<unit>#trace(List<...>)` beyond; a field that is a word is one more inline test, which is linear.
- The `object-descriptors` shape restarts its chain of types every 32, because the backend's support check rejects a type that reaches more than 127 others through shares (`ROADMAP.md`); its `lower` and `clif` at 4,096 are 233 and 290 ms before this packet's equality entry.
- `prism_runtime::object_report()` gives the report's object lines to Rust tests; `OBJECT_THREAD_MESSAGE` is the thread check's message.

**Reconciliation (2026-11-15, the first task of the apply).** Checked against `main` at `dcfa1cb9`: `object-headers` archived (`openspec/changes/archive/2026-11-15-object-headers`, with its review notes R1 to R5), the type checker split into `checker/*.rs`, `packages-and-imports` and `smart-casts` being applied beside this packet, `numeric-tower` not started.

- **Specs.** The five requirements of `code-generation` named in "Baseline" are in the main spec as `object-headers` wrote them, each with the scenarios this delta already carried, so the five blocks moved from ADDED to MODIFIED with no scenario renamed or lost: "The Object Layout Is a Crate of Its Own" (1 scenario), "Type Descriptors Describe a Type to the Runtime" (1), "Descriptors Flag Types That Can Be in No Cycle" (1, and one added), "A Unit Defines the Descriptors Its Code Needs" (1, and one added), "Trace Glue Enumerates the Shares a Value Holds" (2, and one added). No other requirement this delta adds exists in a main spec. `openspec validate uniform-words --strict` prints `Change 'uniform-words' is valid` and no INFO line.
- **One requirement more is MODIFIED.** "The Runtime Table Gives Foreign Code the Object Entry Points" pins "the table's two versions are 1" in its scenario "An object made and released through the table"; with D12's layout version 2 it reads "the table's version is 1 and its object layout's version is 2". The packet as proposed changed the constant and not that scenario.
- **`E4039`** is still the next free code of the catalog (`E4038`, `NotAConstant`, is its last row); `smart-casts` keeps `E4040` and `overloads` `E4041`.
- **D18's first fix is already in** (`object-headers` R2): `execution` has "Objects That Need No Drop Are Freed at Once" as a requirement of its own, so this packet adds no sentence to "Objects Are Destroyed One at a Time". A box made and released through the entry points starts from 3.34 ns, not 5.8.
- **Landing order.** `numeric-tower` has not landed (none of its tasks is ticked), so this packet lands first: the boxes are `Int` (64 bits) and `Double`, the immediates `Boolean` and `Char`, and task 1.2's note goes to `numeric-tower`'s design with group 3.
- **Files that moved with the checker's split** (the functions are the tasks' reference; the names below are where they are now): `coerce_to` and `converts_function_value` are in `checker/coercions.rs`; `lower_type` and `is_primitive_name` in `checker/names.rs`; `check_type_parameter_names` in `checker/declarations.rs`; `infer_expr_kind` in `checker/expressions.rs`; `consume` in `checker/ownership.rs`; the mismatch help in `checker/diagnostics.rs`. `names.rs` and `declarations.rs` are being edited by `packages-and-imports`, `expressions.rs` and `statements.rs` by `smart-casts`: this packet's edits there are single arms. `is_assignable_to` and `type_from_abi` stay in `src/types.rs`; `captures.rs`, `durability.rs` and `exhaustiveness.rs` stay in `src/`.
- **Every other function the tasks name exists under its name**: `lower_coercion` (`prism-mir/src/build/place.rs`), `comparison_operand` and `lower_binary` (`build/comparison.rs`), `machine_type` and `is_pointer` (`representation.rs`), `runtime_type` (`externals.rs`), `TypeFingerprints::hash_type` (`contract.rs`), `classify` (`supported.rs`), `BodyLowering::rvalue`, `caller_location` and `location_values` (`lower.rs`), `owns_storage`, `needs_trace` and `UnitContext::glue` (`glue.rs`), `UnitContext::type_descriptor` and `stack_limit` (`unit.rs`), `Linker::define_artifact`, `finalize` and `prepare` (`link.rs`), `ReloadWrites::apply` (`reload.rs`), `encode_artifact` and `decode_artifact` (`artifact.rs`), `receiver_name` (`prism-cli/src/library_index.rs`), `constructor_name` (`intrinsics.rs`), `hash_expr_span_free` (`prism-abi/src/signature.rs`), `current_precedence` and `parse_infix` (`parser.rs`), `erase_expression` (`verify.rs`), `at_not_in` (`lexer.rs`).
- **The descriptor's record is asserted in two places** that task 2.1 edits together: `the_layout_crates_types` in `prism-object` and the constant assertion beside `DESCRIPTOR_SIZE` in `prism-codegen/src/unit.rs` (112 to 120). The Rust-defined descriptors of the tests use `..TypeDescriptor::new(...)`, except `STORE` of `object_tests.rs`, which writes its null `hash` and `text` words.
- **D16's count** goes in `allocate_slowly` (`object.rs`), as the baseline update says: it is reached with the instrumented flag set, and also when the thread's list is empty, so it reads the flag before counting.

What the code does today, where this packet touches it:

- **Types.** `prism_typed_tree::Type` has no top type. `is_assignable_to` (`crates/prism-typechecker/src/types.rs`) knows `Nothing <= T`, `T <= T?`, `&mut T <= &T` and function variance, and nothing else. A name `Any` with no declaration is an `Opaque` type that the backend rejects (`E6001`).
- **Coercions.** `coerce_to` (`checker.rs`) wraps a value that fits only by assignability in `ExpressionKind::Coerce` with a `CoercionKind` (`WrapNullable`, `Diverge`, `Subtype`); `lower_coercion` (`crates/prism-mir/src/build/place.rs`) turns them into `Rvalue::WrapNullable` and `Rvalue::Subtype`. `==` coerces one operand to the other's type when one is assignable to the other, and reads operands that are not `Copy` through shared borrows (`lower_binary`, `comparison_operand`).
- **Representations.** `representation.rs` maps `Int` to `I64`, `Double` to `F64`, `Bool` to `I8`, `Char` to `I32`, and a reference, `Heap<T>` or `Rc<T>` to a pointer whose nullable is one pointer (`is_pointer`); every other nullable has a tag byte (`layout.rs`). A type parameter has no representation: generic bodies run as instances, in which nullables of nullable arguments are flattened.
- **Syntax.** There is no `is` and no `as` operator. `as` is a word of destructuring entries (`val (name as n) = u`), and a `syntax` fixture binds a local named `as`.
- **Glue.** Drop, clone and equality of a `String` are runtime functions (`Glue::Runtime`); other types get generated glue per unit. After `object-headers`, dropping a share is `prism_rt_object_release`, a unit defines `<unit>#type(<type>)` for each type it constructs a share of, with a drop and a trace entry, and the hash, text and method words of a descriptor are null.
- **Linking.** `Linker::define_artifact` (`link.rs`) defines every unit, fresh or cached, from a `UnitArtifact`, resolving what an artifact names symbolically (slots, top-level storage) to this process's addresses. A reload is prepared off the program thread (`Linker::prepare`) and applied on it (`ReloadWrites::apply`).
- **Runtime errors** are `panic: <message>` and a location line, status 101 (`PanicKind`, `prism_rt_panic`).

## Goals / Non-Goals

**Goals:**
- The word's encoding fixed once, with its constants in one crate, so that the packets after this one add no bit.
- `Any` usable end to end on today's compiler: built, passed, stored, compared, hashed, printed, tested and cast, under `--check-allocations`.
- No unbox that can read a pointer as a number or a number as a pointer, whatever a program or a hot reload does.
- The two measurements D-009 is waiting for: the coercions as Cranelift compiles them, and the boxes a program makes.
- The registry and the descriptor's tag word in place, so that value classes need no layout change.

**Non-Goals:**
- `class`, interfaces, method tables, generic classes compiled once, function values with the uniform entry, value classes, `inline`. None of them is started.
- Removing or changing generic instances, nullable layouts or flattening: typed code keeps every representation it has.
- Smart casts, `is` branches of `when`, `===`, nullable receivers (`Any?.toString()`): the surface packets own them.
- Wide immediates (bit 1), an inlined box allocation, or any removal of counts (stage 5).
- Entries of the runtime table for foreign code (`box`, `unbox`, "tag of a fingerprint"): they are appended by interop's packets, which are their only callers.

## Decisions

### D1. The word: null, a reference, or a narrow immediate; bit 1 reserved

```
63              32 31               2  1  0
[ payload, 32 bits ][ type id, 30 bits ][0][1]   narrow immediate
[ reserved                             ][1][1]   wide immediate (never built here)
[ address, low four bits zero             ]      reference to an object; 0 is null
```

- A **reference** is what `object-headers` guarantees: a non-zero multiple of 16.
- A **narrow immediate** has its value in canonical form in the high half (a `Boolean` as 0 or 1, a `Char` zero-extended, an integer of at most 32 bits sign-extended to 32, the bits of a `Float`) and its **tag**, `id << 2 | 1`, in the low half. A type test is one 32-bit comparison of the low half with a constant, an untag one shift, a tag one shift and one or.
- No other word is ever built. A word with bit 1 set is reserved for a `Long` that fits 62 bits and for self-tagged doubles (`generics.md` 3.8); code of this packet never makes one, and the runtime's entry points treat one as an immediate that owns nothing.

The constants are a module of `prism-object`, `word`: `IMMEDIATE_BIT`, `WIDE_BIT`, `TAG_SHIFT`, `PAYLOAD_SHIFT`, the ids of D2, `tag(id)`, `is_reference(word)` and `narrow(id, payload)`. Generated code, the runtime crates and, later, bindings take them from there. `true` is the word `0x0000_0001_0000_0005` and `'a'` is `0x0000_0061_0000_0011` on every machine and in every run.

Why the payload is the high half: the type test then needs no shift and no mask (the low half of a register is free on arm64 and x86-64), and a tag is a 32-bit constant.

**Run-time cost.** Measured in `generics.md` section 2 with `rustc`: an untag and a retag add 0.02 to 0.18 ns to a loop. D18 measures Cranelift's. **Compile-time cost.** None: constants.

Rejected: NaN-boxing and 63-bit integers (`generics.md` 3.1); the tag in the high half (a type test would need a shift or a 64-bit constant); a one-bit tag with the type in a side word (two words per value).

### D2. Type ids: 1 to 15 are the runtime's, 16 and up come from the registry

| Id | Type | | Id | Type |
|---|---|---|---|---|
| 0 | never used: a low half of 1 is no value | | 4 | `Char` |
| 1 | `Boolean` | | 5 | `Int` (32 bits) |
| 2 | `Byte` | | 6 | `Float` (32 bits) |
| 3 | `Short` | | 7 to 15 | reserved (the unsigned types) |

Ids from 16 are assigned by the registry (D14) to types whose values are narrow immediates and that the runtime does not know: value classes over a 32-bit value, in a later packet. An id is 30 bits; the registry refuses to assign more than 2^24 of them (it ends the program with `out of memory`), which no program reaches.

The numbers 1 to 6 are fixed now although `Byte`, `Short`, a 32-bit `Int` and a 32-bit `Float` do not exist before `numeric-tower`: constants cost nothing, and both orders of landing then agree.

### D3. A scalar's word form follows its width; 64-bit numbers are boxes the runtime owns

One function, `word_form(ty)` in a new `crates/prism-codegen/src/word.rs`, says how a type's values sit in a word. For scalars it reads the machine type that `representation.rs` already gives:

| Machine type | Word form |
|---|---|
| `I8` (`Boolean`), `I32` (`Char`) | narrow immediate, ids 1 and 4 |
| an integer type of 8, 16 or 32 bits | narrow immediate, ids 2, 3 and 5 |
| `F32` | narrow immediate, id 6 |
| a 64-bit integer type | a box of the runtime's integer descriptor |
| `F64` | a box of the runtime's floating descriptor |

A **box** is an object (`object-headers`): a 16-byte header and 8 bytes of contents, the number: an allocation of 24 bytes, which the pool serves from its 32-byte class. Its descriptor is one of two statics of `prism-runtime`, `prism_rt_long_descriptor` and `prism_rt_double_descriptor`: size 8, alignment 8, no drop and no trace entry, flags bits 0 and 1 (D12), equality, hash and text entries written in Rust, and a fingerprint in a form no type fingerprint has (the text `prism-runtime:` and the kind's name, zero padded). Boxes are made only by `prism_rt_box_long(value, site)` and `prism_rt_box_double(value, site)`, which call `prism_rt_object_allocate` with that descriptor and store the number.

So "is this word a `Double`" is: not null, bit 0 clear, and the descriptor word of its header equal to the address of `prism_rt_double_descriptor`. Comparing addresses is right here and only here: there is one such descriptor per process and only the runtime allocates with it. Generated code imports the two statics as data symbols, as it imports `STACK_LIMIT`.

An `Rc<Int>` is therefore never an `Int`: its object's descriptor is its unit's `<unit>#type(Int)`, another address and another fingerprint. A scenario pins it.

**Run-time cost.** A box is one runtime call that allocates 32 bytes; D18 has the target. **Compile-time cost.** One call per boxing site and one location record per site (24 bytes, shared per line and column, as for `Rc(...)`).

Rejected:
- **A descriptor per unit for boxes** (as for shares): the test would need a fingerprint comparison, and boxes of one number type would have many descriptors for no reason.
- **Boxes without a creation site**: a leaked box would be listed as `created by foreign code`. The site is one more argument register and nothing when the check is off.
- **An allocation in place in generated code**: five more instructions and a block per site in the stage that is already the largest; stage 5 or a wide immediate is the remedy if D18 says boxes are too slow.
- **Caching small boxes** (the JVM's -128 to 127): it makes `===` on boxes observable later, and wide immediates remove the allocation for every value that fits 62 bits.

### D4. `Any` and `Any?` are built-in types whose values are words

`Type::Any` is a new variant of `prism_typed_tree::Type`. Its name is in scope everywhere, like `Int`; a declaration or a type parameter named `Any` is `E4010`. An `Any` is one machine word (`I64`) that is never 0; `Any?` is the same word with 0 for `null`, so `Any` joins the types whose nullable has no tag (`is_pointer` in `representation.rs` gains the case, and its documentation says "one word that is never 0"), and `Any??` flattens as every nullable does.

Under today's ownership rules, until the count pass replaces them (stage 5):

- an `Any` is **never `Copy`**, because copying one that holds an object must count it, and **always `Clone`**: `a.clone()` retains (D10). This is exactly `Rc<T>`'s rule, so the checker, the borrow checker and drop elaboration treat an `Any` as they treat a share whose contents they cannot see: there is no place inside an `Any`, so no rule about paths through shares applies to it;
- an `Any` holds no borrow: a `&T` has no word form (D5);
- dropping an `Any` releases it (D10).

`Any` has two members, declared in the member file `kotlin/Primitives.prism` (D11), and the built-in `clone()`. It has `==` and `!=` (D11). It is an ordinary type argument: `List<Any>`, `Rc<Any>`, `Heap<Any>`, a struct field of type `Any?` and an instance of a generic at `Any` need nothing new, since drop, clone, equality and trace of an `Any` are glue like any other (D10, D11, D15).

In the ABI an `Any` is `PrimKind::Any` (`crates/prism-abi/src/abi_type.rs`); its type fingerprint is a new tag in `TypeFingerprints::hash_type`. Neither mentions the word's encoding.

Rejected:
- **`Any` as `Copy`**, with counts inserted by the compiler: that is the count pass of stage 5, and until it exists every other counted value in the language is explicit.
- **A flag layout for `Any?`**: 16 bytes for a value whose 0 is free.
- **No `Any` yet, only the runtime side**: the coercions could then be tested only from hand-built MIR, and D18 could not measure what programs will run.

### D5. What has a word form today: scalars, shares and `Any`

| Type | Word form |
|---|---|
| `Boolean`, `Char`, the number types | D3 |
| `Rc<T>`, for any `T` | the reference itself: a share is already a counted pointer to an object |
| `Any` | itself |
| `T?` of one of these | `null` as 0, else the form of `T` |
| `String`, structs, enums, `List<T>`, `Heap<T>`, function types, `Unit`, references, type parameters | none yet |

A type of the last row is not assignable to `Any`: the ordinary mismatch of its site (`E4002`, `E4004` at an argument, `E4005` at a return), with help saying that the value is not an object yet and can be shared (`Rc(value)`), or, for a type parameter, that it is not known to be one. Each such type gets its word form from the stage that makes it an object: classes and stored closures in stage 2, strings, collections and data classes in stage 3. Nothing is added now that those stages would have to delete.

Function types do not convert by boxing either: `(Any) -> Boolean` is not usable as a `(Char) -> Any`, because a function value converts only without changing its representation (`type-system`); the uniform entry of function values is a later packet. `is_assignable_to` would accept it by variance, and `converts_function_value` already rejects it; a scenario pins that.

Rejected: **boxing a struct or a string by moving it into an object where it meets an `Any`.** It needs clone glue behind a descriptor to unbox a value that is still shared, or a uniqueness test, and all of it is thrown away when the type becomes an object.

### D6. The box coercion

`is_assignable_to` gains two rules: a type with a word form is assignable to `Any`, and (by the existing rules for nullables) to `Any?`, its nullable to `Any?`. `coerce_to` then wraps the value in `ExpressionKind::Coerce` with the new `CoercionKind::Box`, whose node has the type `Any` or `Any?` and whose value is consumed, like any coerced value: a `Copy` scalar is copied, a share is moved (`todo.clone()` keeps the caller's).

In MIR it is `Rvalue::Box(Operand)`, typed by the assigned place; the dump prints `box <operand>`. Generated code, by the operand's type:

| Operand | Code |
|---|---|
| immediate kind | zero-extend to 64 bits, shift left by 32, or with the tag |
| 64-bit number | `prism_rt_box_long` or `prism_rt_box_double` with the value and the location record of the expression |
| `Rc<T>`, `Any` | the word, unchanged |
| `T?` with a tag byte | 0 when the tag is 0, else the code of `T` on the payload |
| `Rc<T>?` | the word, unchanged |

In a `@TrackCaller` body a box passes the location that body received, as a share constructed there does.

**Compile-time cost.** In the checker, one more arm of `is_assignable_to` (a match on the type's variant) and one node; in MIR one statement; in code two instructions, or one call.

Rejected: **`T` to `Any?` as one coercion.** The existing rule (convert to the payload type, then wrap) already composes: `Box` to `Any`, then `WrapNullable`, which is free for a one-word nullable.

### D7. The checked unbox: `as` and `as?`

`e as T` and `e as? T` are new expressions (D8 for the syntax). When `e`'s type is assignable to `T`, `e as T` is the coercion to `T` and nothing else (`1.5 as Any`). Otherwise `e` must be an `Any` or an `Any?` and `T` a type with a word form (D5), or the nullable of one; anything else is `E4039` (D9).

In the typed tree an unbox is `ExpressionKind::Coerce` with `CoercionKind::Unbox` (the node's type is `T`) or `CoercionKind::UnboxOrNull` (the node's type is `T?`). Later packets insert the same nodes where a word meets a typed position without a written cast: the result of a member declared to return `T`, a read of a `T` field.

**What the operand is.** A cast behaves like reading a field of that type out of the `Any`:

- to a `Copy` type (a scalar), the operand is read in place and stays usable: `val n = x as Double` leaves `x` alone, and it works through a `&Any`;
- to a share, the operand is consumed, because an `Rc<T>` is not `Copy` and the word *is* the share: a local is moved, and a field, an element or a borrow is `E4017` with help naming `.clone()`, as for any move out of them. `x.clone() as Rc<Todo>` keeps `x`.

The validator of the typed tree checks that rule (`validate.rs`).

In MIR: `Rvalue::Unbox(Operand)` and `Rvalue::UnboxOrNull(Operand)`, typed by the assigned place. The operand is a shared borrow of the tested place (origin `Operator`, as `==` uses for operands that are not `Copy`) when the target is `Copy`, and a move otherwise. The dump prints `unbox <operand>` and `unbox or null <operand>`.

**The check**, by target type:

| Target | Passes when |
|---|---|
| immediate kind of id `k` | the low half of the word equals `tag(k)` |
| 64-bit number | the word is not 0, bit 0 is clear, and the header's descriptor word is the address of the runtime's descriptor |
| `Rc<T>` | the word is not 0, bit 0 is clear, and the header's descriptor is the unit's own `<unit>#type(T)` or, tested out of line by `prism_rt_word_is(word, descriptor)`, one that matches it (same fingerprint, size and alignment) |
| `Any` | the word is not 0 |
| a nullable target | the word is 0, or the check of its payload type |

The out-of-line test exists because descriptors are per unit: an object made by another file, or by an earlier version of this one, has another record of the same type. A unit that tests for `Rc<T>` therefore defines a descriptor of `T`, with no entry of its own when it constructs none (D12).

**A failed `as`** calls `prism_rt_class_cast_failed` from a cold block with the word, the descriptor tested for (or null), the target's name and the location: `panic: class cast: <found> cannot be cast to <type>`, status 101, where `<type>` is the cast's type as written, its nominal names qualified (`Rc<main::Todo>`), and `<found>` is `null`, the name of the immediate's kind, or the name in the object's descriptor, followed by ` of another definition` when that name is also the name in the descriptor tested for (an object of a type a reload changed). It is `PanicKind::ClassCast`. When [D-010](../../../docs/decision-log.md)'s mechanism is built (`exceptions-surface`), the cold block throws `ClassCastException` instead, with this message; nothing else of this packet depends on how errors propagate. A consumed operand is not released before the error: the program ends.

**A failed `as?`** gives `null`, and releases a consumed operand: the value it held is dropped.

**Run-time cost.** A compare and a branch never taken for an immediate, a load more for a box or a share. **Compile-time cost.** A constant per cast: one node, one rvalue, three to seven instructions and one cold block.

Rejected:
- **An unchecked unbox where the checker "knows" the type.** It never does: an `Any` comes from anywhere, and after a reload from code of another version. `generics.md` 3.2 makes every unbox checked for the same reason.
- **Every check as a runtime call.** A call per element read from a generic collection, where the measurement is 0.01 ns.
- **`as` always consuming its operand.** `x as Double` would move `x`, and every test would need a `.clone()`.
- **`as` never consuming** (a cast to a share retains): an implicit count in a language whose counts are still explicit; the count pass makes it so in stage 5.
- **Comparing fingerprints in place** for shares: four 64-bit comparisons per cast, to save a call that only objects of another unit take.

### D8. `is` and `!is`; the operators are words in infix position

`e is T` and `e !is T` give a `Boolean`. `e` must be an `Any` or `Any?`, read in place like an operand of `==`, and `T` as in D7. The typed tree gets `ExpressionKind::TypeTest { value, target, negated }`, MIR `Rvalue::IsType(Operand, Type)` over a shared borrow of the tested place, printed `is <operand> <type>`; `!is` is the test followed by a `not`. The generated test is D7's check without the cold block. For a nullable target `null` passes, as in Kotlin (`x is Double?`).

No smart cast follows: `if (x is Double) x + 1.0` is a type error until the surface's `smart-casts` and `interfaces-and-inheritance` packets, which reuse this node for their facts. `is` branches of `when` come with them.

**Syntax.** After an operand, on the operand's line:

- the identifier `as` is a cast, and `as` directly followed by `?` a safe cast; they bind tighter than `*` and looser than a prefix operator (a new `Precedence::Cast` between `Product` and `Prefix`), as in Kotlin, and are left-associative;
- the identifier `is`, and the new token `!is` (`TokenKind::NotIs`, lexed like `!in`: one token unless `is` starts a longer name), are type tests at `Precedence::Membership`, beside `in`.

The right operand is a type (`parse_type`), so a `<` right after its name starts type arguments, as in Kotlin. `is` and `as` stay ordinary identifiers everywhere else: `val as = 1` and the `as` of destructuring entries keep their meaning, and no existing program changes.

One difference from Kotlin follows from that: Kotlin continues an expression onto a line that starts with `as`, and Prism does not, because a line may start with an identifier named `as`. `old-surface-removal` reserves the two words and removes the difference.

**Compile-time cost.** One comparison of an identifier's text in `current_precedence` when the token after an operand is an identifier, which no accepted program has today.

Rejected:
- **Keywords**, as in Kotlin: `syntax`'s "Parsing destructuring declarations" binds a local named `as`, and reserving two words is the `old-surface-removal` packet's kind of change, not an additive one. A Kotlin file never uses them as names, so nothing a port writes is affected.
- **`is` giving facts to the checker now**: it is the flow pass of `smart-casts`, which is designed and sized on its own.

### D9. One new error, `E4039`, for a test or cast that cannot be checked

`InvalidTypeTest` (`E4039`, the next free code of the type checker's range when this was written; the first task re-checks): the operand of `is`, `!is` or `as?`, or of an `as` that is not a plain coercion, is not an `Any` or `Any?`; or the type named has no word form, or is a type parameter. Its help says which, and for a type without a word form what D5's help says. It is a new kind of error, so it takes a new code (`diagnostics`).

Rejected: reusing `E4002`. A mismatch says "expected X, found Y" about a value; here no value is wrong, the question is.

### D10. Counting words: retain in place behind one test, release through the runtime

- **Clone.** `a.clone()` of an `Any` in a variable: when the word is a reference (not 0 and bit 0 clear), add 65536 to the count word at minus 16, in place; then copy the word. Clone glue of the type `Any`, for a value in memory, is the runtime function `prism_rt_word_clone_at(destination, source)`.
- **Drop.** One call: `prism_rt_word_release(word)` for a word in a variable, `prism_rt_word_release_at(place)` as the drop glue of the type `Any` (`Glue::Runtime`, as a `String`'s). The runtime tests for null and for an immediate and otherwise does what `prism_rt_object_release` does.
- `owns_storage` (`glue.rs`) is true for `Any`, so structs, enums, lists, boxes, environments, kept values and top-level values that hold one drop and clone it with no new case.

`prism_rt_word_retain(word)` exists too, for the runtime crates.

**Run-time cost.** `generics.md` measured a count pair on a word that may be an immediate at the cost of one on a known object (0.39 ns), in place. Here the release is a call, as `object-headers` D6 chose for shares, so an immediate dropped costs a call that returns after two tests. `word_timing` reports both pairs (D18); they have no target.

**Compile-time cost.** A clone is a test and four instructions; a drop is one call and no block.

Rejected: **the immediate test in place at every drop**, to skip the call. Two more instructions and a block per drop site, at every scope end of every word once generics are compiled once. Stage 5 owns that trade with numbers, as it owns the in-place release of shares.

**Changed in the apply (group 5): the drop of a word held in a local is tested in place.** The numbers came with `word_timing`, and they decide it: see "Group 5" in the implementation notes. A drop of an `Any` or an `Any?` local is the test for a reference and, on that path alone, one call of `prism_rt_object_release`; `prism_rt_word_release` stays an entry point for the runtime crates, and `prism_rt_word_release_at` the drop glue of words in memory (fields, elements).

### D11. `==`, `hashCode()` and `toString()` over words

**`==` and `!=`** on two `Any` (or `Any?`) operands is one call, `prism_rt_word_equals(left, right)`, from the equality expansion (`equality.rs`), which already calls the runtime for strings; equality glue of the type `Any` is `prism_rt_word_equals_at`. The rule, Kotlin's `equals` on boxed values:

1. identical words are equal;
2. else a null and anything, an immediate and a reference, and two immediates (which are not identical) differ, except two `Float` immediates that are both NaN, which are equal;
3. else both are references. If either descriptor has the box flag, they are equal when both descriptors are the same box descriptor and its equality entry says so: an integer box compares the numbers, a floating box compares the bits with every NaN equal, so `NaN == NaN` and `0.0 != -0.0` as `Any` values, where typed `Double` code keeps IEEE comparison. This is Kotlin's own split;
4. else two objects whose descriptors match are compared by the left one's equality entry, called with the two references (an entry takes the addresses of two values of its type, and an object's reference is the address of its contents);
5. an object whose descriptor has no equality entry equals only itself, as a Kotlin class that does not override `equals`.

Since one operand converts to the other's type, `x == 1.5` with `x: Any` boxes `1.5` for the comparison and releases the box after it. That is one allocation per such comparison, as on the JVM; comparing a word with a typed operand without boxing is a follow-up for the count optimizer's stage.

**`hashCode()`** is `prism_rt_word_hash`: 1231 or 1237 for a `Boolean` and the code for a `Char`, as Kotlin; for the other immediates Kotlin's value (the integer, the bits of a `Float` with one NaN); through the hash entry for an object (Kotlin's `Long.hashCode()` and `Double.hashCode()` for the boxes). Without a hash entry: when the descriptor has an equality entry, a hash of its fingerprint (D12 says why that is correct), otherwise a hash of the address, the identity hash.

**`toString()`** is `prism_rt_word_to_string`: the text `print` writes for the scalars, the text entry for an object, and without one `<name>@<hash in hexadecimal>`, Kotlin's default.

**The entries' signatures**, now typed in `prism_object::TypeDescriptor`:

- `hash: fn(value) -> i32`. The hash is the low 32 bits of the result register, so an entry may be a compiled function returning a 64-bit `Int` today and a 32-bit one after `numeric-tower`;
- `text: fn(result, value)`, which writes a `String` (the runtime's four-word string, owned by the caller) to `result`: the machine signature of a Prism function from a borrowed value to a `String`, so that a class's `toString` can be the entry itself. When strings become objects (stage 3) the entry returns a reference instead, with the language's own convention, and the layout version rises.

**The members** are written in Prism in `library/kotlin/Primitives.prism`, like `Int.toString()`: `public fun Any.hashCode(): Int = prism_rt_word_hash(this)` and `public fun Any.toString(): String = prism_rt_word_to_string(this)`, over two private externals that take a `&Any`. So `print`, `println` and string templates accept an `Any` through the existing rule (a value with a `toString()`), with no new built-in.

"Inline for the built-in immediates" means: in the runtime's own code, by the tag, reading no descriptor and no registry row. Immediates of ids from 16 go through the registry's row (D14).

**Compile-time cost.** A comparison, a hash or a text is one call.

Rejected:
- **Identity for shares compared as words.** See D12.
- **`equals` as a member now.** `a.equals(b)` needs `Any?` parameters and overriding to be worth having; `==` is the operator.
- **Typed IEEE comparison for boxed doubles.** A `List<Any>` could then hold a NaN that `contains` never finds, where Kotlin's finds it.

### D12. Descriptors: equality for every share, a box flag, a tag word; layout version 2

Three changes to what `object-headers` defines.

**A share's descriptor always has its type's equality entry.** Today `Rc<T> == Rc<T>` compares the contents (`shared-references`). Compared as `Any` values, the same two shares must give the same answer, and the only thing shared code can ask is the object's descriptor. So the union of entries that `UnitContext::type_descriptor` records for a constructed share becomes drop, trace and equality (the equality glue of the contents' type, as a slot type record has it; `prism_rt_string_equals` for a `String`). The hash and text entries of generated descriptors stay null in this packet: equal values then have equal hashes because the default hash of a type with an equality entry depends on the type alone, which is correct and slow only as a key of a hash table, and hash tables arrive in stage 3 together with data classes and their generated `hashCode`.

A unit that only tests for `Rc<T>` (D7) and constructs none defines the descriptor with no entry: objects never point at it, it is only matched against.

**Compile-time cost.** One equality function per type a unit constructs a share of (and what that function calls beyond its inline budget of 32 comparisons). Measured by the `object-descriptors` shape of `object-headers` before and after, and by `library-state-uses`, whose instances construct `Rc<T>`. Classes will not pay it: their `==` is identity, a null entry.

Rejected: **identity when the entry is null, and no entry for shares.** No compile-time cost, but `(a as Any) == (b as Any)` would differ from `a == b`, and a generic body moved from instances to one compiled body (the packets after this one) would silently change what `contains` finds.

**Flags.** Bit 0 ("can be in no cycle") is now set exactly when a value can hold neither a share, a word nor a function value. Bit 1 marks a **box**: an object that stands for a value and has no identity; only the runtime's two descriptors set it now, and value classes over 64-bit values will. The other bits stay zero. Bit 2 is where a class descriptor will say that its equality entry takes any word as its second argument (`object-headers` D15); nothing sets or reads it here.

**The tag word.** `TypeDescriptor` grows from 112 to 120 bytes: a 32-bit `tag` at offset 112 and 32 reserved bits. It is 0 for a type whose values are not narrow immediates, a constant for the runtime's own kinds, and filled at link for a descriptor that asks for an id (D14). `OBJECT_LAYOUT_VERSION` becomes 2; `RUNTIME_TABLE_VERSION` stays 1.

Rejected: **the tag in the flags word** (a link-time value in a word that is otherwise a constant of the type), and **a side table from descriptor to tag** (a lookup where a load does).

### D13. What the word does not change in typed code

Typed code keeps every representation: an `Int?` is still a tag byte and an `Int`, a struct is still inline, a generic body still runs as instances. `generics.md` 3.2 makes `Int?` the word; that removes the flag layouts and flattening, which stage 7 deletes with their last client, and it would re-bless every layout snapshot that `numeric-tower` is about to re-bless. The box coercion from `Int?` to `Any?` (D6) is all the two representations need to meet.

### D14. The type-id registry

`crates/prism-runtime/src/type_registry.rs`, one registry per process:

- **`type_id(fingerprint) -> id`**: the id of a fingerprint, assigned on first sight, from 16 upward, under a mutex. The same fingerprint always gives the same id; an id is never reassigned and never reused.
- **`descriptor(id)`**: the descriptor currently published for an id, read without a lock from a table of rows that are allocated once and never move, like the function table's chunks. Ids 1 to 15 are published from the start with the runtime's own descriptors.
- **`publish(id, descriptor)`** and **`retract(id, descriptor)`**: set the row, and clear it if it still holds that descriptor.

**At link.** An artifact lists the data objects that are descriptors asking for an id (`UnitArtifact::type_ids`); their tag words are zero in the artifact. `Linker::define_artifact`, the one path for fresh and cached units, reads each one's fingerprint from its bytes, asks the registry for the id, writes `tag(id)` into the copy of the bytes it defines, and remembers the pair. `finalize` turns each pair into a write of `ReloadWrites`, which `apply` publishes: at `Linker::link` for a first load, on the program thread at its next call for a reload. A `LiveProgram` retracts what it published when it is dropped, so a registry row never points into a freed module (tests link many programs in one process, and a watch session frees a program when `main` runs again).

So an id is never in an artifact, a cache key or an ABI hash: what a unit's bytes depend on is the fingerprint, which they already hold. Two processes may give one type two different ids, and nothing observes it.

**Across a reload.** An unchanged type keeps its fingerprint, so its id; after the reload is applied its row points at the new unit's descriptor. Old code and old values stay valid either way: old modules stay mapped (`hot-reload`), and a descriptor of the old unit has the same layout. A type whose definition changed has a new fingerprint and gets a new id; values tagged with the old id keep decoding through the old row, which is not overwritten, and they reach new code only through channels whose contracts changed (slots, values) or through an `Any`, where D7's check answers.

**Races.** Ids are assigned under the mutex, off the program thread during `Linker::prepare` or on it. Rows are atomic pointers, written by `apply` on the program thread (or by the session when no program thread runs) and by a program's drop after its thread has ended, and read on the program thread. A prepared reload that is never applied has assigned ids and published nothing. Two linkers in one process (tests) share the registry and agree by construction.

**Who uses it in this packet.** The runtime's word entry points, for an immediate whose id is 16 or more; and Rust tests of `prism-codegen` and `prism-runtime` that play a unit with a value class. No Prism type asks for an id yet.

**Compile-time cost.** None in any compiler stage. At link: one registry lookup per asking descriptor per unit, today zero.

Rejected:
- **An id derived from the fingerprint** (its low 30 bits): no registry at link, and a collision between two types of one program every 2^15 types or so.
- **Ids assigned by the compiler and stored in artifacts**: a cached unit would hold another build's numbering, and the cache key would have to cover every type of the program.
- **A registry per program**: the runtime's entry points have no program to ask, and two programs of one process would tag one type differently in values a test could mix.
- **Publishing at `prepare`**: a reload that fails or is replaced would have repointed rows to code that never became current.

### D15. Trace glue and the leak report see words as references

Trace glue (`GlueKind::Trace`) visits, besides the shares a value holds, each `Any` or `Any?` it holds whose word is a reference: not 0 and bit 0 clear. `needs_trace` is true for a type that reaches an `Any`. The visitor is still only given references, so the leak report and the collector need no change: a box is an object of the object table with a null trace entry and flags bit 0, a leaf.

In the report:

- a leaked box is a line like any object's, `  Double, created at main.prism:6:27: 1`, the site being the boxed expression;
- an object held through an `Any` field is found through it, so a cycle through a word is named as a cycle;
- an immediate is nothing: it is not an object and holds none.

What the report still cannot see is what it could not see before: words held by closure environments (until environments are objects) and by slots of an undisposed composition (which has its own report).

**Compile-time cost.** Two instructions and a branch per `Any` field in a trace function.

### D16. Boxes are counted per descriptor where objects are allocated

`generics.md` risk 2 is a 64-bit box on a path nobody listed. To find one, a test must be able to ask how many boxes of each type a stretch of a program made. `prism_rt_object_allocate` already loads one flag, to know whether the allocation check records the object. This packet makes that the flag which says allocations are instrumented at all (`INSTRUMENTED` in `allocation.rs`, which `--check-allocations` and `--frame-stats` both set). On the instrumented path, for a descriptor with the box flag, it adds one to the calling thread's count for that descriptor, in a fixed table of 64 descriptors per thread (by address; the rest under one `other` row), so counting never allocates. `prism_runtime::box_counts()` returns the thread's counts by descriptor name, sorted, and `reset_box_counts()` clears them.

This packet uses it in Rust tests (a compiled function boxes three doubles: `Double` 3; tagging a `Boolean` counts nothing). Stage 4's exit test reads it around the frames of an app animating colours and offsets. The leak report needs none of it: a leaked box is in the object table.

**Run-time cost.** Nothing when neither option is on: the flag is the one allocation already loads. With one on: a search of a few rows per box.

Rejected:
- **A count per descriptor of every object.** The object table already answers "what is live"; "what was made" matters for boxes, which should not be made at all on a hot path.
- **A line in the `--frame-stats` report now.** It changes two scenarios of `ui` for a number no app can produce yet; stage 4 adds the line when its test needs to read it from a session.

### D17. What else carries a type: ABI, fingerprints, MIR encoding, the support check

- `PrimKind::Any` in the ABI and in `prism abi`'s text; a signature's hash covers it as it covers `Int`.
- `TypeFingerprints::hash_type` gets a tag for `Any`.
- The MIR codec (`crates/prism-mir/src/codec.rs`) encodes the three rvalues and gets a new format version, which invalidates cached check entries once.
- `supported.rs` accepts `Any`, `Any?` and the three rvalues; `instantiate.rs` substitutes the type of `Rvalue::IsType`.
- The borrow checker and the compose transform visit the new rvalues: a box and a moved unbox consume their operand, the others read a borrow.
- `prism dump-layout` prints `Any` and `Any?` as one word of 8 bytes.

### D18. Measurements: `word_timing`, its targets, and `word-coercions`

`crates/prism-cli/tests/word_timing.rs`, beside `share_timing.rs` and built like it (ignored, release build, median of 10 runs of `prism run`, startup cancelled by a baseline program):

| Program (`tests/benchmarks/`) | Loop | Baseline | Reports | Target |
|---|---|---|---|---|
| `word_tags.prism` | 100 million iterations: `tag(c)` returns a `Char` as an `Any`, `untag(a)` casts it back | `word_tags_baseline.prism`: the same calls on `Char`s | a tag and a checked untag | at most 0.3 ns |
| `word_boxes.prism` | 10 million iterations: `box(d)` returns a `Double` as an `Any`, `unbox(a)` casts it back, the box is released | `word_boxes_baseline.prism` | a box made, checked, read and released | at most 2.4 ns |
| the same two | | | a word cloned and dropped, immediate and box; `==` on two words; `is` | reported, no target |

The functions are called, not expanded, so Cranelift cannot fold a tag into its untag; the baseline makes the same calls. The targets are 1.5 times `generics.md` section 2 (0.18 ns for an untag and a retag, 1.6 ns for a box), as its risk 1 asks. The first number needs 100 million iterations to rise above the noise of a process's start.

**When.** As soon as values can be boxed and cast end to end (task group 5, right after groups 3 and 4), before the equality entry, the registry at link and the reports are built on top. `generics.md` says "the first task"; nothing can be measured before the coercions exist, and a benchmark over hand-built MIR would measure a lowering the real one may not match. The runtime half is checked earlier: group 2 times `prism_rt_box_double` and its release from a Rust loop.

**If a target is missed.** Measure again on an idle machine, then record the numbers in this file and tell the orchestrator before going on: D-009 is reversed by Cranelift doing more than twice `generics.md`'s figures (0.36 ns and 3.2 ns) with no fix, and only then. The fixes, in order: (1) free an object whose descriptor has no drop entry at once, without entering the destruction queue of `object-headers` D7 (it can release nothing, so nothing can nest; `execution`'s "Objects Are Destroyed One at a Time" gets the sentence "an object whose descriptor has no drop entry runs no code and MAY be freed at once"); (2) the box allocation's fast path in place; (3) wide immediates.

**Compile time.** A `word-coercions` shape in `compile_timing.rs`: `n` functions, each boxing a `Boolean`, a `Char` and a `Double`, testing and casting an `Any` parameter three ways, comparing two words and cloning one. `type`, `mir`, `borrow`, `lower` and `clif` must each grow at most x4.6 per x4. Existing shapes to compare before and after group 6, which gives shares their equality entry: `object-descriptors`, `traced-fields`, `library-state-uses`, `shared-captures`.

## Implementation notes and measurements (apply)

**Reconciled with `packages-and-imports` (2026-11-15, between groups 6 and 7).** That change's "the library's packages" landed on `main` while this packet was applied: `library/prism/core.prism` is gone, and the members of the built-in types are declared by the member files `kotlin/Primitives.prism` and `kotlin/collections/List.prism`. `Any.hashCode()` and `Any.toString()`, with their two externals, moved to `kotlin/Primitives.prism`, beside `Int.toString()`; the typed tree names them `kotlin/Primitives::Any.toString` and `kotlin/Primitives::Any.hashCode`. The `standard-library` and `type-system` deltas, D5 and D11 say "the member file" where they said `/prism/core`; nothing else changed. This packet's fixtures still write `import /prism/core` and `import /prism/collections`, which that change keeps working until `old-surface-removal` rewrites every fixture at once.

What the implementation settled that the decisions left open, where it differs from them, and every figure D18 asks for. Figures are from the 14-core machine the suite runs on, release builds, while two other implementers (`packages-and-imports`, `smart-casts`) built and tested in the shared checkout: the load is stated with each.

**Group 2, the runtime.**

- `prism-object`'s `word` module also has `id_of`, `tag_of`, `is_immediate`, `is_narrow` and `ID_LIMIT`, beside the names the tasks list: the runtime needs them to read a word, and bindings will. `TypeDescriptor` has `hash: Option<HashEntry>` and `text: Option<TextEntry>`, a `tag` and a `reserved` word; `BOX_FLAG` is bit 1 of the flags.
- The two box descriptors are the statics `LONG_DESCRIPTOR` and `DOUBLE_DESCRIPTOR` of `prism-runtime`, exported under the symbols `prism_rt_long_descriptor` and `prism_rt_double_descriptor` (`#[export_name]`, as `STACK_LIMIT` is). `prism_rt_box_long` and `prism_rt_box_double` are built from `object::allocate`, the body of `prism_rt_object_allocate` in its caller's code, so that the size class of a box is a constant there: the entry is one thread-local access, a pop and three stores. `prism_rt_word_release` is the test of the word, the decrement in place and a jump to `destroy` (nine instructions when the count stays above zero).
- The registry's rows are in chunks of 4,096 ids behind a static table of 4,096 chunk addresses (32 KiB of zero pages), so a row's address never changes and a read is two loads; ids 1 to 15 are answered from the runtime's own statics without touching the table. A chunk is allocated zeroed under the registry's lock.
- **Equality of two immediates of one assigned type goes through that type's equality entry**, given the addresses of the two payloads: D11's rule 2 says two immediates that are not identical differ "except two `Float` NaNs", and a value class over a `Float` has the same exception, which only its entry knows. The runtime's own kinds are compared by value with no descriptor read. `hashCode()` and `toString()` of an assigned immediate without a published descriptor fall back to the payload and to `?@<payload>`; nothing can build such a word.
- **The cast error does not say "of another definition" for a box.** A boxed `Int` cast to `Rc<Int>` finds a descriptor named `Int` and tests against the unit's `#type(Int)`, also named `Int`: the suffix is added only when neither descriptor has the box flag. A share of an `Int` cast to `Int` still reads `Int cannot be cast to Int`, since a share is named by its contents (as `main::Todo` is in D7's scenarios); it goes with `Rc` in stage 7.
- Box counts are taken in `allocate_slowly`, which is where an instrumented run allocates; it is also the path of an empty list of the pool, so it reads the instrumented flag before counting. Counts of descriptors with one name are added together, and the 65th descriptor of a thread goes to the row `other`.
- `PanicKind::ClassCast` is code 21.

**Task 2.5, the runtime's half of a box** (`box_and_release_cost`, 10 million pairs, best of 9; load average 8.5, 66% to 81% idle): a `Double` boxed by `prism_rt_box_double` and released by `prism_rt_word_release` from a Rust loop costs **3.56 ns**. That is two calls, two thread-local accesses (each a call of the system's thunk on macOS) and about forty instructions, the same shape as the 3.34 ns of `object-headers` R2 for an object without a drop entry. So the runtime's half alone is over D18's 2.4 ns target for the whole sequence, as that review predicted; what generated code adds is measured in group 5.

**Group 3, `Any` and the box coercion.**

- **A share whose contents may carry loans has no word form** (D4, D5; a rule the design did not state). `Rc<() -> Unit>` may hold a closure that borrows what it captured, and a share of a keeper (`Rc<Modifier>`) the borrows of the call that made it: the borrow checker tracks loans through exactly these types (`carries_loans`), and the type `Any` would hide them, so `fun keep(a: Any): Any = a` would return a borrow as a value that holds none. `TypeTable::has_word_form` is therefore `Type::has_word_form` (the table of D5, from the type alone) minus the types `TypeTable::carries_loans` accepts; the borrow checker's `carries_loans` now delegates to the table's, so the two cannot drift. `is_assignable_to` has no type table and keeps the structural rule; `coerce_to`, the one place a box is made, asks the table and reports the site's mismatch with help. `type-system` gains "A Share That May Hold Borrows Has No Word Form". Rejected: making a closure stored in a share own its captures whenever the share meets an `Any` (an analysis across statements); leaving it to the borrow checker (it sees no loan in an `Any`, by D4).
- **A `Copy` value is still copied out of a reference or a box on its way to a word**, as on its way to any other type (`reference-access` D10): `val a: Any = n` with `n: &Double` holds the number. States lend their values (`i.value` is a `&Int`), so refusing would put a `.clone()` at every `Show(key, state.value)`; the copy then the box is the two steps `&Int` given for an `Int?` already takes. A word or a share behind a reference is not `Copy` and is `E4017` with help naming `.clone()`, as any move out of a borrow. `type-system` gains "Values Are Copied Out of References on Their Way to Any". So D5's "references have no word form" reads: a reference is never held in a word, and a `&String` given for an `Any` is the mismatch with that help.
- **The box coercion's rule, in one place for the checker and for adapters**: a value whose payload type is neither a word nor `Nothing` is boxed when it is given for a word of the same nullability (`T` for `Any`, `T?` for `Any?`); `T` for `Any?` is the box to `Any` and the existing wrap, and `null` alone stays the `Subtype` step that writes the null word. `Builder::convert_operand` (`build/closure.rs`) applies the same rule, so a named function given for a function type over words converts in its adapter.
- **MIR plumbing of group 4 landed with group 3**: the four rvalues (`Box`, `Unbox`, `UnboxOrNull`, `IsType`), the typed tree's two unbox kinds and its `TypeTest` node, their dumps, validation, codec, instantiation and visitors, and their lowering in `crates/prism-codegen/src/lower/words.rs`. Each visitor is edited once that way. Group 4 adds what builds them: the syntax, the checker and the tests. The borrow checker gives the value of every word rvalue no loan: nothing with a word form holds a borrow.
- **Trace glue visits words from group 3 on** (task 6.2's glue): `needs_trace` and `holds_reference` share one walk, so a type that reaches an `Any` gets trace glue the day `Any` exists, and the glue must then know what a word is. Its Rust test stays in group 6.
- **`==` over two `Any?` operands borrows the whole words** (`comparison_operand`): there is no tag to switch on and no payload to borrow apart, since the runtime compares the word 0 like any other. A word that is never `null` compared with one that may be is borrowed where it lives, as a `&Any`, and read as a `&Any?` by a `Subtype` step, which changes no representation. `f(a: &Any, b: &Any?) = a == b` is two loads and one call.
- **The test for a reference is one comparison**: the word rotated right by one bit is positive exactly for a reference (bit 0 lands in the sign bit, so an immediate is negative, and `null` is 0). It is two instructions and one branch where testing for 0 and for bit 0 apart is two branches. The scenarios that say "tests the word for 0 and for bit 0" are met by it; `crates/prism-codegen/src/word.rs` documents the sequence.
- **`prism dump-layout` prints `nullable Any? (size 8, align 8, null word)`**, where a nullable pointer prints `null pointer`.
- **Kept words.** A composable's `Any` argument is kept like a `String`: a slot type record with the runtime's `prism_rt_word_release_at` and `prism_rt_word_equals_at` as its entries (no `#equals(Any)` is generated), never skipped, since it is not `Copy`. A closure that captures an `Any` by value is not comparable, like one that captures a `String`. `remember(key)` needs a `Copy` key, so a word is no key yet (stage 4).
- **The help of an `Any` given where another type is expected** is the site's generic one; a help naming the cast comes with the casts.
- **One test of task 3.6 is with group 4**: "Any and its nullable differ in the hash, bodies do not" changes a body to `value is Char`, which the parser reads from group 4 on.

**Group 4, type tests and casts.**

- **The checker's part is a module of its own**, `crates/prism-typechecker/src/checker/words.rs` (`infer_type_test`, `infer_cast`), reached from two arms of `infer_expr_kind`: `expressions.rs` is being edited by `smart-casts`. `E4039` is `TypeError::InvalidTypeTest` with a reason (`InvalidTypeTestReason`: the operand is no word, the type has no word form, the type is a share that may hold borrows, the type is a type parameter); the span is the operand's or the type's.
- **A cast consumes its operand through `fit`**, the function that fits any value to an expected type: the operand is inferred where it is, then, for a cast to a share or to `Any`, fitted as a consumed value of its own word type. So a local moves, a word behind a reference is `E4017` by the rule for moves out of borrows, and a field, an element and a top-level value by the rule for moves of parts, each with the help it has everywhere else. A cast to a `Copy` type peels the references and reads the word in place. The plain conversion (`1.5 as Any`) is `fit` to the cast's type.
- **Only `as` has the plain conversion.** `e as? T` is always a checked read of a word, as D9 says ("the operand of `is`, `!is` or `as?`, or of an `as` that is not a plain coercion"): `1.5 as? Any` is `E4039`.
- **An operand is a word through references only.** Operators read through `Heap<T>` and `Rc<T>` too, but `h is Double` with `h: Heap<Any>` is `E4039`: a test of a box's contents would be the one place where `is` looks inside an object. For the same reason `x == t` with `x: Any` and `t: Rc<Todo>` is the mismatch `E4002`: `==` reads `t` through its share, as a `Todo`, which is no word; `x == (t.clone() as Any)` compares the words.
- **The type of a test or cast may start on the next line** (`x as` at the end of a line), as the right operand of every binary operator may; the operator itself stays on its operand's line (D8). A `<` right after the type's name starts type arguments, so a comparison of a cast is written `(x as Double) < y`.
- **The formatter keeps the parentheses the author wrote** and adds those the grammar needs: around a binary operand of a cast, around an operand of a test that binds no tighter than `in`, around a test or cast under a prefix operator or at the head of a call chain, and around a test that is the operand of an operator binding tighter than `in`.
- **A mismatch of an `Any` given where a type with a word form is expected** has help naming the cast (`'x as Double'`), before the help `smart-casts` gives a nullable.
- **A fix on the way**: `UnitContext::define_type_descriptor` asked for a type's drop glue before it looked at whether the record was asked for a drop entry, so the entry-less record of a type a unit only tests for queued `#drop(<type>)`. The Rust test of "A unit that only tests for a share" found it.
- **A borrowed word is spilled.** An unbox to a `Copy` type and a type test read the word through a shared borrow (D7), so a word held in a variable lives in a stack slot of the function that tests it. Group 5 measures what that costs.

**Group 5, the measurements (D18).** Release builds on the 14-core machine, on 2026-11-15, while two other implementers built and tested in the shared checkout: load averages of 4.7 to 8.1 and 83% to 91% of the CPU idle during the runs below (runs taken at a load average of 14 to 19 moved a median by 0.5 ns per iteration and are not used). Every program is run 15 times in turn with its baseline (`word_timing` does so itself); a figure is the difference of the two medians, with the difference of the two best runs in parentheses.

| `word_timing` | As designed (a call at every drop) | As landed (the drop tested in place) | Target |
|---|---|---|---|
| A `Char` tagged, cast back and dropped | 0.50 ns (0.33) | **0.04 ns** (0.05); 0.05 (0.01) in a second run | 0.3 ns: met |
| A `Double` boxed, cast back and released | 3.39 ns (3.04) | **3.42 ns** (2.98); 3.25 (3.18) in a second run | 2.4 ns: **missed by 0.85 to 1.0 ns** |
| A word holding a `Char` cloned and dropped | 0.76 ns (0.53) | 0.24 ns (0.25) | none |
| A word holding a boxed `Double` cloned and dropped | 0.51 ns (0.50) | 0.75 ns (0.73) | none |
| `==` on two boxed words | | 1.65 ns (1.50) | none |
| `is` on a boxed word | | 0.26 ns (0.25) | none |

- **Tags: risk 1 of `generics.md` is retired.** Cranelift's tag is `uextend`, `ishl`, `bor` and its checked untag `ireduce`, `icmp`, `brif`, `ushr`: with the drop tested in place, a `Char` that becomes an `Any` and comes back costs 0.04 ns over the `Char`, inside the 0.02 to 0.18 ns `rustc` gave. A call per function is in both programs, so nothing is folded.
- **The drop decided D10.** As designed, a word's life ended with a call of `prism_rt_word_release`, whatever it held: the tag benchmark, whose every iteration drops one immediate, cost 0.33 to 0.50 ns and missed its target on the median. `generics.md` 3.5 assumes the test in place ("retain and release of a word that may be an immediate test bit 0 and null first; measured free"), and with it an immediate's whole life is 0.04 ns. The price is on the other side: a reference dropped costs 0.25 ns more (one comparison and a branch before the call), and each drop of a word local is three instructions and one block more, which is 4% of `clif` on the `word-coercions` shape (652 ms with the call, 678 ms with the test, at 4,096 functions of six drops each). Words that hold `Int`s, `Boolean`s, `Dp`s and `null` are what generic UI code will mostly drop, so the test is in place; stage 5 can still move the release itself in place.
- **Boxes: 3.3 ns against 2.4, as `object-headers` R2 predicted.** It is at the edge of the 3.2 ns at which D18 asks that the owner be told (twice `generics.md`'s 1.6 ns): the median is above it in two runs of three, the best runs below it. The sequence is one call of `prism_rt_box_double` (whose size class is a constant: a flag, one thread-local access, a pop, two header stores), the checked unbox in place (0.26 ns by the `is` line), and the release (the test, a call, the jump to `destroy`, a second thread-local access, a push). What is left is two calls and two thread-local accesses, each of which is a call of the system's thunk on macOS: the runtime's half alone is 3.56 ns from a Rust loop (task 2.5).
- **Fix (2), the allocation's fast path in generated code, is not done, because it is not clean today.** Generated code cannot reach the thread's cache: a thread-local access is the system's, not Cranelift's, and the only state it reads without a call is a process-wide static (`STACK_LIMIT`). A second static holding "the program thread's free list" would make the heap's integrity depend on one thread running generated code at a time, an assumption that today costs a wrong stack check when it is broken and would then cost a corrupted list; it would also put the pool's list layout and its instrumented flag into every boxing site. The clean form is a per-thread context that generated code holds (a pinned register or a hidden argument), which is the kind of convention D-010 introduces for the error word and should be decided with it, not inside this packet. Until then the remedies are the ones D18 lists after it: wide immediates (fix 3), which remove the box for every `Long` that fits 62 bits and for most doubles, and stage 5's work on the release. Nothing in this packet depends on the figure: D-009's own threshold is "more than twice with no fix", and two fixes remain.
- **`word-coercions`** (`compile_timing`, under `PRISM_ASSERT_TIMING=1`, 91% idle): at 4,096 functions `type` 81.5 ms, `mir` 101.2, `borrow` 520.2, `lower` 214.0, `clif` 653.4; growth per x4 on average `type` x4.43, `mir` x4.51, `borrow` x4.21, `lower` x4.32, `clif` x4.02, each under the x4.6 the shape asserts for those five stages (`LINEAR_STAGES`, a new list beside `LINEAR_BACKEND`).
- **The four shapes before group 6**, `lower` and `clif` at 4,096, in ms: `object-descriptors` 223.8 and 276.2; `traced-fields` 17.9 and 17.4; `library-state-uses` 109.6 and 157.5; `shared-captures` 267.6 and 699.6.
- `word_timing` has five programs beside the four the task names (`word_loop_baseline`, `word_clone_immediate`, `word_clone_box`, `word_equals`, `word_is`): the costs without a target need loops of their own to be told apart.

**Group 6, shares as words.**

- The equality entry is the one `UnitContext::glue` gives for the type: the runtime's function where the type has one (`prism_rt_string_equals` for a `String`, `prism_rt_word_equals_at` for a word) and the unit's `#equals(<type>)` otherwise. A slot type record asks through the same code, so a remembered `String`'s record now names the runtime's function too and the unit generates no `#equals(String)` for it.
- The flags and the trace glue of words (6.1's second half and 6.2) landed with group 3, where `reaches_reference` learned that a word may be a reference; this group adds their tests ("Flags of a holder of a word", "Tracing visits words that are references").
- A share whose contents have an `equals` operator compares through it as a word too, since the equality glue calls the operator: the fixture `shares-compare-as-words-as-they-compare-as-shares--with-an-equals-operator`.
- **The four shapes after the equality entry** (release, 2026-11-15, load averages of 4.4 to 6.5), `lower` and `clif` at 4,096 in ms, with the figures before it from group 5 and the average growth per x4:

| Shape | `lower` before | `lower` after | growth | `clif` before | `clif` after | growth |
|---|---|---|---|---|---|---|
| `object-descriptors` | 223.8 | 238.9 | x4.15 | 276.2 | 365.2 | x4.07 |
| `traced-fields` | 17.9 | 21.0 | x3.85 | 17.4 | 28.8 | x3.28 |
| `library-state-uses` | 109.6 | 110.1 | x4.21 | 157.5 | 157.5 | x4.28 |
| `shared-captures` | 267.6 | 260.1 | x4.16 | 699.6 | 716.6 | x4.05 |

  The cost is where D12 put it: `object-descriptors` constructs a share of 4,096 struct types, and each now has an equality function, 22 µs of `clif` and 4 µs of `lower` per type (32% and 7% of the shape); `traced-fields` constructs shares of structs with many fields, whose equality compares each. The two shapes that construct shares of few types (`library-state-uses`, whose instances construct `Rc<T>` of types that already had equality glue as slot types, and `shared-captures`) are unchanged within the noise. Every growth stays linear.

**Group 7, type ids at link and across reloads.**

- `UnitArtifact::type_ids` lists the asking descriptors by the names of their data objects. `Linker::define_artifact` refuses an artifact whose listed descriptor already holds a tag, is not a descriptor's size, or is not a data object of the unit: an id can only come from the registry of the process that loads.
- What a load publishes travels with its `ReloadWrites` (`descriptors()`), and `apply` publishes it after the slots and values. `LiveProgram` keeps the pairs of the loads it made current (`published_descriptors()`) and retracts them before it frees its modules. A reload that was held and withdrawn (`settle(false)`) is retracted too, which clears nothing unless the program applied it after the session last looked: that case exists when a program is dropped with a reload it never settled.
- The six Rust scenarios are in one file, `crates/prism-codegen/tests/type_id_tests.rs`, and not split between `link.rs` and `reload_tests.rs` as the tasks said: they build artifacts by hand, so they need neither the front end nor the reload request of the runtime, and one helper serves them all. A seventh test covers the refusals above.
- The build cache's `FORMAT_VERSION` goes from 6 to 7, once for the packet: the MIR codec's new rvalues and type (D17) and the artifact's new list.
- **Cached and fresh units agree.** Besides "A cached unit gets its id like a fresh one", every executable fixture of this packet runs twice, cold and from the cache (`fixture_tests` compares the two runs' output and status, and requires that the warm run writes no entry): the words, boxes, tests and casts of its 26 executable fixtures come out of cached code as out of fresh code.
- The watch fixtures gained two forms beside the three scenarios: a safe cast of an object of a changed type (`null`, and the clone it was given is released), and a box and an immediate made before a reload, which the new code tests, unboxes and compares (the runtime's descriptors do not change with a reload).

**Group 9, the final checks** (2026-11-15, on `main` at `82acd350`, which holds `packages-and-imports` up to "the index entry and watched packages" and all of `smart-casts`; run a first time at `3a0c43ea`, and again after the last rebase).

- `cargo test --workspace`: 106 result lines, all `ok`, 5,027 tests passed, none failed. `cargo clippy --workspace --all-targets -- -D warnings` is clean, `bash .github/scripts/check-examples.sh` prints `examples: ok`, and this change and `numeric-tower` validate with `--strict`.
- `cargo fmt --all -- --check` reports nothing.
- `word_timing` once more on the code of this change (at `3a0c43ea`; release; load average 12 to 14 from other work, 91% of the CPU idle): a tag, a checked untag and the drop 0.05 ns (best runs 0.05); a box, a checked unbox and the release 3.39 ns (best runs 3.16); a word cloned and dropped 0.25 ns holding a `Char` and 0.75 ns holding a box; `==` on two boxed words 1.71 ns; `is` on a boxed word 0.26 ns. The figures of group 5 stand.

## Review (2026-11-15)

A fresh reviewer attacked the list below ("What a reviewer should attack") with about 90 `.prism` probes, the sanitizers and the timing suites, on the branch rebased on `main` at `82acd350`. Each of the eleven commits of the apply builds from its own snapshot (`cargo check --workspace --all-targets` on each). Five things were wrong and are fixed (R1 to R3 and R8), one target that was missed is met (R4), and one decision is confirmed with numbers (R5).

**R1. A share of a type argument made the compiler panic in an instance (fixed).** `fun <T> hide(x: T): Any = Rc(x)` and `fun <T> holds(x: &Any): Boolean = x is Rc<T>` check, since a share of a type parameter has a word form, and then a debug build of the compiler panicked when either was instantiated with a function type (`hide({ ... })`): the MIR validator applied the rule on shares that may hold borrows (`TypeTable::has_word_form`) to the instance's substituted types, where `Rc<() -> Int>` fails it. The rule is the type checker's, applied where a conversion is written. In an instance it has nothing to protect: a type argument holds no borrow (a closure given for a type parameter owns its captures, and a keeper that holds a borrow is `E5007` there), which the probes confirmed for closures, keepers, function-typed parameters and references. The MIR validator now reads the form the type alone gives (`Type::has_word_form`); the typed tree's validator, which only sees declared types, keeps the table's rule. Rejected: refusing `Rc<T>` for an `Any` in a generic body (it would take away the one way a generic can hide a value today), and checking the rule again per instance (a check per instance is what the compile-speed principle rules out).

**R2. An adapter boxed a share the rule refuses (fixed), and the help suggested a share that is refused (fixed).** A named function given for a function type converts in its adapter, and `converts_function_value` accepted any step `is_assignable_to` allows, so `call(make)` with `make(): Rc<() -> Int>` and `f: () -> Any` boxed a share that `val a: Any = make()` refuses. No loan can actually be in such a share today: a closure stored in a share always owns its captures (`E4028` for a captured `var`), and a keeper holding a borrow is `E5007` when it is stored in one, so every probe that tried to carry a borrow through `Rc<() -> Unit>`, `Rc<Composition>`, generic parameters, struct fields, enum payloads and lists was refused by rules older than this packet. The rule of D5 is therefore a second line, and the adapter was a place where it was not applied; it is now, so the requirement reads the same everywhere. The help for a function value or a keeper given for an `Any`, or named by a test or cast, suggested `Rc(g)` and `Rc<() -> Unit>`, which are refused in turn; it now says that the value may hold borrows (`InvalidTypeTestReason::MayHoldBorrows` covers function types and keepers, not only shares of them).

**R3. `e as? T` is a conversion when it cannot fail (changed).** The apply made only `as` a plain conversion, so `1.5 as? Any` and `t as? Rc<Todo>` were `E4039`. Kotlin accepts a safe cast that cannot fail, and with classes an upcast written `as?` is ordinary; it costs one more arm in `infer_cast`. `e as? T` with `e` assignable to `T` is now the conversion, as a `T?`. `is` on an operand that is not a word stays `E4039`: what `n is Int` means for a typed operand is decided with classes.

**R4. The box met its target without inlining anything into generated code (fixed: 2.3 ns against 2.4).** The apply measured 3.25 to 3.42 ns and left fix (2) of D18 for a later packet, because generated code cannot reach the thread's cache without a call. Measured again in one session, release, 90% to 95% of the CPU idle (`word_timing`, medians of 15 interleaved runs, best runs in parentheses):

| | Before the review | After |
|---|---|---|
| A `Double` boxed, cast back and released (`word_timing`) | 3.27 ns (3.19) | 2.24, 2.25, 2.29, 2.37 and 2.37 ns in five runs, the last on the head rebased on `main` (2.23) |
| An object of 8 bytes constructed and dropped (`share_timing`) | 3.33 ns | 2.59 and 2.54 ns |
| An allocation of 32 bytes and its free (`allocation_timing`) | 3.12 ns | 2.44 to 2.50 ns |
| Bursts of 1,000 allocations of 32 bytes (`allocation_timing`) | 3.41 ns | 2.87 to 3.08 ns |
| An allocation of 128 bytes and its free, with its copy (`allocation_timing`) | 4.56 ns | 4.73 to 4.79 ns |

What the two calls of the runtime cost was not the calls: each entry point made a thread-local access, which on macOS is a call of the system's resolver, and so each kept a frame and saved its arguments around that call (the fast path of `prism_rt_box_double` was 28 instructions, two `stp` and two `ldp` among them, and the resolver's eight; it is 26 with no memory traffic but the list's and the box's). The fix is in the runtime alone:

- **One thread at a time is the program thread** (`pool::adopt_program_thread`, asked by `start` on the thread that runs a program). Its cache is reached through a static, behind one comparison that proves the caller is that thread: the thread register on macOS on arm64 (`TPIDRRO_EL0`, masked as the system's own resolver masks it), the address of a thread-local byte elsewhere, where thread-locals cost no call.
- **The entry points' fast paths are built on that alone** (`pop_program_block`, `push_program_block` behind `allocate_plain` and `free_plain`): `prism_rt_allocate`, `prism_rt_free`, `prism_rt_object_allocate`, the destruction of an object without a drop entry, and the two box entries, which are no longer built from `object::allocate` with a store after it but jump to a slow function of their own. Every out-of-line path they reach (`allocate`, `free`, `allocate_slowly`, `free_slowly`, `destroy_in_turn`, the boxes' slow functions) has the C convention, so that reaching it is a jump and the entry is a leaf function.
- **Soundness.** Only the adopted thread ever reads the static cache pointer, which is its own cache; it is written under a lock, and only while no thread is adopted. The adoption is ended by the thread itself, before its thread-locals are freed: at the end of a run (`leave_program_thread`, before the session is told, so that the next run's thread finds the place free), when it gives its cache away, and by the pool's exit guard when it ends. So the value compared never names a dead thread, whose thread pointer the system may give to a new one. Any other thread calling an entry point takes its out-of-line path and its own cache: correct, and two calls slower than before, which only tests do.
- Rust's own allocations (`PoolAllocator`: the compose and UI runtimes, the compiler) keep the thread-local access on every thread, so the compiler pays nothing; giving the program thread's Rust allocations the same path is a `ROADMAP.md` line.

Rejected: **the pop in generated code through a static** (what D18's fix (2) meant): safe only with the same proof of the thread, which generated code cannot make in fewer instructions than the entry does, and it would put the pool's list layout in every boxing site; **a static list for boxes alone, without the proof**: one thread running generated code at a time is an assumption that tests of `prism-codegen` already break; **shrinking the entry without removing the thread-local access**: the resolver is a call, so the frame stays. Not understood, and stated so: in a loop written in Rust, where the two calls follow each other with nothing between them, the same change gains 0.25 ns only (3.60 to 3.35 ns, `box_and_release_cost`), and a standalone model of the sequence shows the pair moving between 2.9 and 3.9 ns with one more predictable branch per function; generated code, which is what programs run, shows the full gain in every run.

**Compile-time cost.** None. **Risk.** A target met by 0.03 to 0.16 ns is met on an idle machine only: under load the median of a sixth run was 2.61 ns (best runs 2.26).

**R5. The equality entry stays where D12 put it (decided with numbers).** The orchestrator asked whether it can be generated on demand, only for types that reach an `Any`, since it adds 32% to `clif` on the `object-descriptors` shape (364 ms against 276 at 4,096 types). It cannot be, cleanly: a share reaches an `Any` in any unit, and the unit that constructs it is compiled without knowing the others, so an entry made on demand cannot be in the descriptor the object's header names. It would have to be published by the units that box a share of the type, in a second registry keyed by fingerprint, read by `==` and by the default hash on a slow path, with entries listed in artifacts and retracted with programs: about as much machinery as the type-id registry, for `Rc<struct>`, which stage 7 deletes. And real programs do not pay what the shape pays: measured on the three reference apps (release, best of 12 cold runs each, with the entry and with `DescriptorEntries::OBJECT.equals` turned off), code generation takes 24.18 against 24.13 ms for the 1,000-item todo app, 27.53 against 27.50 ms for the toolkit tour and 18.82 against 18.78 ms for the counter, because the types an app shares are remembered or kept, and a slot's type record already needs the equality function. The shape constructs a share of 4,096 struct types that nothing else uses. With classes the descriptor belongs to the unit that declares the class, once per program, with a null entry for a class and the generated `equals` of a data class, which Kotlin needs anyway: the entry in the descriptor is the long-term shape, and a registry would not be.

**R6. What was attacked and held.**

- *A wrong unbox.* The reference test is one rotation and one signed comparison: a word rotated right by one bit is positive exactly when bit 0 is clear and some other bit is set, so 0, every narrow immediate and the reserved wide form fail it, and every load through a word (a header, a box's number, a count) is dominated by it or by the tag comparison, in `word_check`, `lower_is_type`, `release_word`, `retain_word` and the trace glue. A probe cast and tested twelve kinds of word (`null`, both booleans, two characters, a boxed `Double` and `Int`, shares of an `Int`, a `Double`, two structs of one shape and a share of a share) against thirteen targets with `as?`, `is` and `!is`, nullable targets included, under the allocation check: each type passes for its own words only. The destination of a cast never widens it (`val d: Double? = y as Double` with `y` null is the cast error; `val a: Any? = x as? Double` with a `Char` is `null`).
- *Ownership of casts.* A failed `as?` to a share, to a number and to another struct, on locals, temporaries, clones of fields and elements; `as` on a temporary box; assignments of casts into `var` locals, fields of structs and of shares that already hold a value: one release on every path, by the allocation check and by drop hooks that print.
- *Words in every place.* Struct fields, enum payloads and patterns over them, `List<Any>` and `List<Any?>` (`add`, `removeAt`, element assignment, `contains`, `indexOf`, `map`, `clone`, `==`), `Heap<Any>`, `Rc<Any>`, borrowed and owned captures, a closure stored in a field, top-level values, `vararg` parameters and spreads, default arguments and field defaults, extensions on `Any`, generic instances at `Any` and `Any?` with flattening, `?.`, `?:`, `when`, smart casts on `Any?`; composable arguments by value and by reference, `MutableState<Any>` (a write of an equal box does not recompose), `SnapshotStateList<Any>`, remembered words, and a branch that leaves with a kept word. `key(any)` and `remember(any)` are `E4004` and `E4021`: their keys are `Copy`, as the apply noted.
- *Equality, hash and text.* An `Int` against a `Double` of the same value, NaN and its negation, the two zeros, integers at the 32-bit and 64-bit edges, a box against a share of the same number, `x == 1.5` both ways; `hashCode()` equal for equal words and Kotlin's value for each kind, 2147483648 and both ends of the 64-bit range included; a cycle compared with another is the `stack overflow` error.
- *Hot reload.* A watch session that changes a struct while objects of the old definition are held by a top-level `Any`, a top-level list, a state and a field of a share: the new code's `is` is false, `as?` is `null`, `==` with a new object is false, `hashCode()` and `toString()` answer through the old descriptor, and the old objects are dropped by the old drop hook at the end. A cast that fails under `--watch`, then an edit and a second run, with and without the allocation check.
- *The cache.* Two cold runs of a program of words in two processes with two cache directories write the same 31 files byte for byte, and the warm run prints what the cold one did. A test now runs itself as two processes that define two units in opposite orders: the types get each other's ids and the encoded artifacts are the same bytes ("Two processes that number types differently").
- *Sanitizers.* Miri (`-Zmiri-ignore-leaks`, as `object-headers` R3): `prism-object`, the runtime's `word_tests`, `object_tests`, `program_thread` and `pool_stress`, and the unit tests of `word`, `type_registry`, `object` and `pool`. AddressSanitizer and ThreadSanitizer (`-Zbuild-std`): every unit and integration test of `prism-object`, `prism-runtime` and `prism-compose`. No finding, before the review's change of the runtime and after it. Under ThreadSanitizer the doc-tests of `prism-compose` do not build (the flag does not reach `rustdoc`); they hold no test.

**R7. Differences from Kotlin today** (those marked *later* have a `ROADMAP.md` line or a packet that owns them):

1. No smart cast follows `is`, and `when` has no `is` branch (*later*: `interfaces-and-inheritance`).
2. `is` and `!is` need an `Any` or `Any?` operand: `n is Int` and `s is String` are `E4039` where Kotlin answers `true`, or `!= null` for a nullable (*later*, with classes).
3. A cast to a share or to `Any` consumes its operand, and is `E4017` on a field, an element or a borrow: `.clone()` is written where Kotlin writes nothing (stage 5).
4. `as`, `is` and `!is` must be on their operand's line (*later*: `old-surface-removal`).
5. A test or cast does not look through `Heap<Any>` or `Rc<Any>`, and `x == t` with a share `t` is `E4002` (*later*: classes make the share the value).
6. `Any` has `==`, `hashCode()` and `toString()` and no `equals(other)`; its members are not found on other types (`1.5.hashCode()`, an extension on `Any` called on an `Int` or a share are `E4006`); `hashCode()` is a 64-bit `Int` until `numeric-tower` (*later*).
7. An `Any?` has no text (`println(x)` and `"$x"` are `E4026`, where Kotlin prints `null`), and no extension takes a nullable receiver: the rules of every nullable today (*later*).
8. A `String`, a struct, an enum, a list and a function value are no `Any` yet, and `List<Double>` is no `List<Any>` (stages 2 and 3).
9. A failed cast ends the program (D-010's exceptions are not built), and `null as Char` is the class-cast error where Kotlin throws `NullPointerException`.
10. The default text of a share is its type's qualified name and a hash of the type (`main::Todo@4201d82f`, the same for every `Todo`), where Kotlin prints an identity hash for a class and the properties of a data class.
11. `x == null` with `x: Any` is `E4002`, as for every type that is not nullable; Kotlin warns.

Fixed in the review: the safe cast that cannot fail (R3). Not worth fixing on today's types: 5 needs a new coercion that reads a share as a word in place, for a type that stage 7 deletes.

**R8. `!is` before a value named `is` was a syntax error (fixed).** `!is` is one token since this packet, so `fun f(is: Boolean): Boolean = !is`, which negated a value named `is` before, did not parse, against the requirement that a program accepted before type tests existed parses as it did. The token is one only as an infix operator: where an operand starts, the parser splits it into `!` and the name `is` (`split_token`, as `&&` is split into two borrows). The outline's scanner, which delimits declarations without parsing them, takes such a `!is` as a token that can end a declaration (the corpus test that compares every source's outline with its parse found that it did not), and a file's mentions hold the name `is` and the `not` it may call.

**Final checks** (the branch rebased on `main` at `4c878121`, the change archived). `cargo test --workspace`: 107 result lines, all `ok`, 5,036 tests passed, none failed. `cargo fmt --all -- --check` and `cargo clippy --workspace --all-targets -- -D warnings` report nothing, `bash .github/scripts/check-examples.sh` prints `examples: ok`. `compile_timing` under `PRISM_ASSERT_TIMING=1` for the three shapes this change owns or moved (92% idle): `word-coercions` `type` x4.33, `mir` x4.25, `borrow` x4.09, `lower` x4.18 and `clif` x4.00 per x4; `object-descriptors` `lower` x4.19 and `clif` x4.10; `traced-fields` x3.84 and x3.32.

**Not verified.** x86-64 and Linux: the program thread's comparison there is the address of a thread-local byte, built by no machine this review had. `app_frame_timing` was not rerun: the paced sessions are too noisy to gate on (`north-star.md`). The landing order with `numeric-tower` (item 11 of the list) was read, not run: that packet's "Baseline update" note carries the five edits.

## Landing orders: this packet and `numeric-tower`

The two packets meet at D3's table and at the four rows below. Whichever lands second does the edits; the first task of this packet does them on its own delta if `numeric-tower` is already in, and otherwise adds a "Baseline update" note with this list to `openspec/changes/numeric-tower/design.md`.

| | `uniform-words` first (the baseline of this packet's specs) | `numeric-tower` first |
|---|---|---|
| Immediates | `Boolean`, `Char` | also `Byte`, `Short`, `Int`, `Float` |
| Boxes | `Int` (64 bits), `Double` | `Long`, `Double` |
| The integer box's name in reports and cast errors | `Int` | `Long` |
| `prism_rt_word_hash`'s result, `Any.hashCode()` | a 64-bit `Int` holding the 32-bit hash | a 32-bit `Int` |

What the second packet edits:

1. `word_form` needs no edit when it reads `machine_type`, which is why it is written that way: the flag day that makes `Int` 32 bits makes it an immediate.
2. The runtime's kinds 2, 3, 5 and 6 (`crates/prism-runtime/src/word.rs`): their names, text, hash, and the rule that two `Float` NaNs are equal.
3. The integer box's descriptor name, one constant, `Int` to `Long`.
4. `prism_rt_word_hash` in the entry-point table, `I64` to `I32` (`numeric-tower` D10's rule).
5. Scenarios. The two that need a boxed integer say `Long` instead (`code-generation`: "A 64-bit integer is a box", and the boxed 7 of "Every kind of word against every kind of type", which also gains a test for `Long`). Four are added with their fixtures: an `Int` in an `Any` allocates nothing (a Rust test reads the word `0x0000_0007_0000_0015` for 7); `x is Int` is false for a `Long` of the same value and the reverse; two `Float` NaNs are equal as `Any` values and `0.0f != -0.0f`; `hashCode()` of a `Long` is Kotlin's. Every other scenario of this packet reads the same in both orders: where one converts a `7`, it prints, compares and hashes the same whether the `7` is a box or an immediate.

This packet's fixtures use `Double` for boxes and `Boolean` and `Char` for immediates wherever the integer is not the point, so that no snapshot depends on the order.

## Costs in one place

**Run time.**

| | Cost |
|---|---|
| A `Boolean`, a `Char` or a number of at most 32 bits into an `Any` | 2 instructions, no allocation |
| A 64-bit number into an `Any` | one runtime call, 32 bytes; target 2.4 ns with its cast and release |
| A share into an `Any` | nothing |
| `as` or `is` of an immediate kind | a 32-bit compare and a branch; target 0.3 ns with the tag |
| `as` or `is` of a box or of a share made by this unit | two tests, a load, a compare |
| `as` or `is` of a share made by another unit or another load | one more call, a 32-byte comparison |
| `==`, `hashCode()`, `toString()` on words | one call |
| A word cloned | a test and four instructions; dropped: the test, and one call when it is a reference |
| Bytes | 8 per `Any`; 8 more per descriptor |
| Programs that use no `Any` | nothing, except the equality function of D12 per constructed share type (compile time and code size, never run) |

**Compile time.** No stage and no analysis is added. Per coercion, test or cast: one arm of a match in the checker, one typed-tree node, one MIR statement, two to seven instructions. Per unit: one equality function per type it constructs a share of; one entry-less descriptor per share type it only tests for. At link: nothing until a type asks for an id.

## Risks / Trade-offs

- **[Cranelift misses the targets]** → D18: measured in group 5, three fixes listed, and a clear threshold for telling the owner.
- **[A wrong check reads memory]**: an unbox of a box that loads from an immediate, or a share test that accepts a box → every check tests bit 0 and null before any load; a Rust test feeds every kind of word to every kind of target; the reviewer's first item.
- **[Two packets edit the word forms]** → "Landing orders"; `word_form` reads widths, so the flag day flips it.
- **[Five requirements rewritten before the packet that adds them has landed]** (`object-headers`) → they are named in "Baseline", and the first task turns them into MODIFIED blocks over the landed text.
- **[The equality entry costs every program that shares]** → measured on four shapes in group 6; classes do not pay it; the rejected alternative is recorded with what it breaks.
- **[`Rc<T>` values as words are transitional]**: `Rc` leaves in stage 7 → they are today's only objects, so they are what makes the checks, the trace and the reload rule testable now; a class is lowered as one.
- **[A hash that depends on the type alone]** for shares → correct; no hash table exists before stage 3, which gives data classes their own.
- **[A registry with no Prism client]** → about 150 lines and a link path tested from Rust, as `object-headers` tests its runtime table; value classes are the next packets' and need the tag word in the layout now.
- **[Words in places the leak report cannot trace]** (environments, slots) → as for shares today; stage 2's shared function values complete it.

## What a reviewer should attack

1. **A wrong unbox reading a pointer, or a pointer read as a number (D7).** Cast and test every kind of word (null, `true`, a `Char`, a boxed integer, a boxed `Double`, an `Rc<Int>`, an `Rc<Todo>`, a share made by another file) against every target, with `as`, `as?`, `is`, `!is` and nullable targets, under `--check-allocations`. Any result but a value of the right type, `null`, `false` or the located error is a memory-safety bug. Try `Rc<Int>` against the integer box both ways.
2. **Ownership of casts.** `as?` to a share that fails (is the operand released exactly once?); `as` to a share on a field, an element, a borrow and a temporary; `as` to a scalar on a temporary box (is the box freed?); a failed `as` under `--watch`, then a second run.
3. **Tags and descriptors across hot reload (D7, D14).** An object of a type the reload changes, held in a local `Any`, a top-level `val` of type `Any`, a `List<Any>` and a struct field, then tested and cast by new code; a share made by old code of an unchanged type tested by new code (must pass, through the out-of-line test); with the Rust tests, an id of an unchanged and of a changed fingerprint, a reload prepared and never applied, a reload replaced by a newer one.
4. **Registry races and lifetimes (D14).** Two linkers defining the same fingerprint at once; a program dropped while another of the same process still uses the id; a row read while `prepare` runs on the watcher thread; 2^24 ids.
5. **Equality (D11, D12).** `(a as Any) == (b as Any)` against `a == b` for shares of structs with an `equals` operator, with strings, lists, nullables and function values in them, made in two files; NaN and signed zeros boxed and typed; a box against a share of the same number; `x == 1.5` (one box, freed); a cycle compared with itself (stack overflow, not a crash).
6. **Counts (D10).** An `Any` in every place a value can be: a struct field, an enum payload, `Any?`, `List<Any>`, `Heap<Any>`, `Rc<Any>`, a closure's capture (borrowed and owned), a top-level value, an argument of a composable, a generic instance at `Any`; each cloned and dropped under the allocation check.
7. **The leak report (D15).** A cycle through an `Any?` field; through a `List<Any>`; a leaked box's line and its site in a `@TrackCaller` body; determinism of the lines.
8. **The syntax (D8).** `as` and `is` as names in every position they are accepted today; `a as B < c`; `-x as T`; `x as? T ?: y`; `x is T == true`; a line break before `as` and `is`; `!is` against `!isEmpty()`; what `prism fmt` does to each.
9. **The checker.** Which types convert to `Any` and which are refused with which code and help; a function value converted through `Any` in a parameter or result; `E4039` for each wrong operand and target; a literal given for an `Any`; a branch join of an `Int` and a `Char` (it must not silently become `Any`).
10. **Compile time and the timing targets (D18).** The `word-coercions` shape at 4,096; `object-descriptors` and `library-state-uses` before and after the equality entry; whether the benchmark loops measure the sequences or something Cranelift folded.
11. **Both landing orders.** Read "Landing orders" against `numeric-tower`'s tasks: is anything missing from the list of five?
12. **D12's choice.** Is an equality function per constructed share type worth coherence for a type that stage 7 deletes? The alternative is recorded; the reviewer may disagree with numbers from item 10.

## Migration Plan

No existing Prism source changes meaning, and no fixture source is edited. Additive order, each group one commit with `cargo test --workspace` green:

1. Reconcile with what landed, and settle the landing order with `numeric-tower`.
2. The word's constants, the descriptor's new shape (120 bytes, typed entries, layout version 2), and the runtime's boxes, word entry points, registry and box counts, unused by generated code. The record that code generation writes grows by eight zero bytes in the same commit.
3. `Any` and the box coercion, for scalars and shares; counts, `==`, `hashCode()` and `toString()`.
4. `is`, `!is`, `as` and `as?`, for every type with a word form.
5. The measurements of D18.
6. The equality entry of shares, trace glue over words and the leak report. Between groups 3 and 6 two shares compared as words compare by identity; no fixture pins that state.
7. Type ids at link and across reloads.
8. Documents, then the final checks.

Snapshots that change: the layout and descriptor bytes that tests of `object-headers` assert (112 to 120, the equality entry of constructed shares), and nothing else; the MIR codec's version bump recompiles cached entries once.

Rollback is a revert of the groups in reverse order: nothing outside this packet depends on any of them until the `class` packet.

## Open Questions

None that blocks. Left to the packets that can measure or need them: whether a drop of a word tests for an immediate in place (stage 5); whether boxes get a creation-site record in release builds of `prism build` (stage 4, with ahead-of-time builds); what `===` means on words (`interfaces-and-inheritance`, which `generics.md` 3.5 already answers: equality for boxes).
