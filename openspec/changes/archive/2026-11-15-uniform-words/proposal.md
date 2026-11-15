# Proposal: uniform-words

## Why

[D-009](../../../docs/decision-log.md) compiles generic code once, over a uniform 64-bit word: null, a pointer to an object, or a tagged immediate ([`docs/design/generics.md`](../../../docs/design/generics.md), sections 3.1 to 3.5). Stage 2 of the migration ([D-004](../../../docs/decision-log.md), [`docs/design/memory-model.md`](../../../docs/design/memory-model.md)) starts with it: `class`, interfaces, generic classes compiled once and function values with a uniform entry all put values in word positions, so the word, its coercions and its run-time operations must exist first. `object-headers` (stage 1, applied before this packet) guarantees what a word needs: a reference is a non-zero multiple of 16, and an object's header names a type descriptor.

The decision also carries a risk that only generated code can retire (`generics.md`, risk 1): every run-time figure behind D-009 is `rustc` output, and Cranelift may do worse on the three coercion sequences. This packet measures them.

## What Changes

Everything is additive: today's programs, generics by instances included, compile and run as before, and nothing is deleted.

- **The word is a specified representation.** 0 is `null`; a non-zero multiple of 16 is a reference to an object; a word with bit 0 set and bit 1 clear is a narrow immediate, a 32-bit payload in the high half and `type id << 2 | 1` in the low half. Bit 1 is reserved for wide immediates, which are not built. The constants live in `prism-object`, whose layout version becomes 2.
- **`Any` and `Any?`** are built-in types whose values are words. `Any?` is the same word, `null` being 0. Under today's ownership rules an `Any` is `Clone` and never `Copy`, like an `Rc<T>`.
- **Scalars have one word form, fixed by their width.** `Boolean`, `Char` and every number type of at most 32 bits are immediates and never allocate; a 64-bit number is a box, an object of a descriptor the runtime owns. Today that makes `Int` and `Double` boxes; when `numeric-tower` lands, `Int`, `Byte`, `Short` and `Float` become immediates and `Long` takes the integer box. The design states what each order of landing has to do.
- **A share is already a word.** An `Rc<T>` becomes an `Any` without a conversion. Strings, structs, enums, lists, boxes (`Heap<T>`) and function values have no word form until the stage that makes them objects, and are rejected with help.
- **Two coercions**, as typed-tree coercion nodes, MIR operations and generated code: a box where a typed value meets a word position, and a checked unbox where a word meets a typed position. A failed unbox is a located run-time error, `class cast: <found> cannot be cast to <type>`, which becomes Kotlin's `ClassCastException` when [D-010](../../../docs/decision-log.md)'s mechanism lands.
- **`is`, `!is`, `as` and `as?`**, between `Any` and the types that have a word form. `is` and `as` stay ordinary identifiers outside infix position. No smart cast yet: that is the surface's `smart-casts` and `interfaces-and-inheritance` packets.
- **Words are counted, compared, hashed and printed without their static type**: retain and release test for an immediate first; `==` on two `Any` values, `hashCode()` and `toString()` are answered in the runtime for the built-in immediates and through the object's descriptor, or the registry's, otherwise. The descriptor's hash and text entries get their signatures and their defaults.
- **A share's descriptor carries its type's equality**, so that two shares compare as words exactly as they compare as `Rc<T>` values.
- **The type-id registry.** Ids 1 to 15 are the runtime's; from 16 they are assigned by the runtime, by type fingerprint, when a unit is linked, fresh or from the cache, and across hot reloads. An id never enters an artifact, a cache key or an ABI hash. No Prism type asks for one yet (value classes will): the descriptor gets its tag word (112 to 120 bytes) and the link path is built and tested from Rust.
- **Leak reports and trace glue see through words**: a word that is an object is traced like a share, a leaked box is listed by its type and creation site, and a cycle through an `Any` field is named.
- **Boxes are counted per type** while the allocation check or frame statistics are on, so that a test can bound the boxes of a frame (`generics.md`, risk 2).
- **`word_timing`**, beside `share_timing`: tag and checked untag, and box and unbox, against typed loops, with targets of 1.5 times the figures of `generics.md` section 2; and a `word-coercions` shape in `compile_timing`.
- A new error code, `E4039`, for a type test or cast that cannot be checked.

Not in scope (later packets of stage 2): `class`, interfaces and method tables; generic classes compiled once; function values with the uniform entry; value classes; smart casts and `is` branches of `when`; `Int?` as the word (typed nullables keep their layouts); wide immediates; entries of the runtime table for foreign code.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `syntax`: `is`, `!is`, `as` and `as?` as operators, their precedence, and the words `is` and `as` staying identifiers elsewhere.
- `type-system`: `Any` and `Any?`, which types convert to them, type tests and casts and their operand rules, equality of words, `E4039`.
- `ownership`: `Any` is `Clone` and never `Copy`; what a cast consumes.
- `typed-tree`: the box and unbox coercions and type tests as nodes.
- `mir`: box, unbox and type-test rvalues and their operands.
- `code-generation`: the word and its constants, word forms of scalars, boxes, the generated sequences, counts over words, descriptors (tag word, hash and text entries, equality of shares, flags), trace glue over words, the registry and type ids at link.
- `execution`: what boxing, casts, tests, equality, hash and text do when a program runs; the cast error; words in the leak report; box counts.
- `hot-reload`: type ids across reloads; an object of a changed type held in an `Any`.
- `standard-library`: `Any` as a built-in type, its members in the member file `kotlin/Primitives.prism`.
- `compilation-and-abi`: `Any` in signatures and the ABI hash; nothing of the word's encoding in the ABI.
- `formatting`: type tests and casts printed.
- `diagnostics` (catalog rows, edited in place as its changes always are): the new `E4039`, and the rows of `E4002`, `E4004`, `E4005`, `E4010` and `E4017`.

## Impact

- `crates/prism-object`: a `word` module (encoding constants, ids, `OBJECT_LAYOUT_VERSION` 2), the descriptor's tag word and typed hash and text entries.
- `crates/prism-runtime`: new `word.rs` (boxes and their descriptors, retain, release, equality, hash, text, the cast error, box counts) and `type_registry.rs`; `functions.rs` (entry points), `panic.rs` (`PanicKind::ClassCast`), `object.rs` (defaults for absent entries).
- `crates/prism-lexer`, `crates/prism-ast`, `crates/prism-parser`, `crates/prism-formatter`: `!is`, the two infix words, two expression kinds.
- `crates/prism-typed-tree`: `Type::Any`, `CoercionKind::Box`, `Unbox` and `UnboxOrNull`, `ExpressionKind::TypeTest`; `crates/prism-typechecker`: assignability to `Any`, `coerce_to`, tests and casts, `E4039`; `crates/prism-abi`: `PrimKind::Any`.
- `crates/prism-mir`: three rvalues, the builder, validator, dump, codec (a new format version), instantiation; `crates/prism-borrowck` and `crates/prism-compose-transform`: the new rvalues in their visitors.
- `crates/prism-codegen`: `representation.rs`, `layout.rs`, a new `word.rs`, `lower.rs`, `equality.rs`, `glue.rs` (trace), `unit.rs` (descriptors), `contract.rs`, `supported.rs`, `artifact.rs`, `link.rs` and `reload.rs` (type ids).
- `library/kotlin/Primitives.prism`: `Any.hashCode()` and `Any.toString()`.
- Tests: about 60 fixtures and Rust tests, `crates/prism-cli/tests/word_timing.rs` with four benchmark programs, one `compile_timing` shape.
- Compile time: a coercion costs a constant in the checker, one rvalue in MIR and two to six instructions of code; a unit gets one equality function per type it constructs a share of. No stage or analysis is added.
- Other packets: `numeric-tower` and this one meet at the word forms of numbers (design, "Landing orders"); `object-headers` must be applied first.
