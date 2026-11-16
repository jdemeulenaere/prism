# Design: numeric-tower

## Context

See `proposal.md` for the motivation. What the code does today:

- **Types.** `prism_typed_tree::Type` has `Int` (64 bits) and `Float`, which is the 64-bit type printed `Double`; the annotation `Float` is an alias of it. `representation.rs` maps them to `I64` and `F64`.
- **Literals.** The lexer's `lex_number` gives `TokenKind::Int(u64)` (at most 2^63) and `TokenKind::Float(f64)`; the AST holds `Literal::Int(i64)` and `Literal::Float(f64)`; `infer_expr_kind` types them `Int` and `Double` whatever is expected.
- **Operators.** `arithmetic_result` accepts `Int` with `Int`, `Double` with `Double` and `String + String`; `builtin_binary` accepts ordering of two `Int`s, two `Double`s or two `Char`s. `lower.rs` (`binary`) emits `sadd_overflow`, `ssub_overflow` and `smul_overflow` with a cold block that raises `PanicKind::IntegerOverflow`, and raises it too for the smallest value divided by `-1`.
- **Conversions.** `Int.toDouble()` and `Double.toInt()` are intrinsics of `/prism/core` (`BuiltinFunction::IntToDouble`, `DoubleToInt`), lowered as built-in calls.
- **Bits.** MIR has `Rvalue::Bits` (`&`, `|`, `<<`, `>>>`), which only the compose transform emits, for change words.
- **Words.** Composers, compositions, scopes, group keys, change words, observation records, node and handler ids and the hidden caller location are all typed `Int`: they are 64-bit words (generational handles of 32 + 32 bits, 64-bit hashes, addresses).
- **Entry points.** Of the 105 entry points in the three function tables, 71 take or return `RuntimeType::I64`. The backend checks each `external fun` against its table entry (`E6005`).
- **Sizes.** A list is `{ pointer, size, capacity }` and a string `{ pointer, bytes, characters, capacity }`, all machine words; `ZERO_SIZED_CAPACITY` is `i64::MAX`.

Baseline: `kotlin-spellings` (packet 1) is being implemented while this is written. It prints `Boolean` for `Bool`, adds `++` and `--` (built in for `Int` and `Double`), `const val` (of `Int`, `Double`, `Boolean`, `Char`, `String`) and takes `E4038`. This design assumes it has landed; the first task reconciles. D-009, decided the same day, compiles generic code once over a 64-bit word in which a 32-bit value is an immediate and a `Long` or a `Double` is boxed: nothing here depends on it, and a 32-bit `Int` is what it assumes.

**Baseline update (uniform-words, 2026-11-15).** `uniform-words` landed first: `Any`, the word and its coercions exist, with `Boolean` and `Char` as immediates and today's 64-bit `Int` and `Double` as boxes. This packet, landing second, does what `uniform-words`' design lists under "Landing orders":

1. **The word forms follow the flag day by themselves.** `word_form` (`crates/prism-codegen/src/word.rs`) reads a number's machine type: the day `Int` is `I32` it is the immediate of id 5, `Byte`, `Short` and `Float` of ids 2, 3 and 6, and a `Long` the integer box. One line is edited: the arm `Type::Int | Type::Float` of `word_form` gets the new number types, and `prism_typed_tree::Type::has_word_form` their variants.
2. **The runtime's kinds 2, 3, 5 and 6** (`crates/prism-runtime/src/word.rs`): `built_in_descriptor` gets descriptors named `Byte`, `Short`, `Int` and `Float` (sizes 1, 2, 4 and 4, tags from `prism_object::word::tag`), `prism_rt_word_to_string` their texts, `hash_of` Kotlin's `Float.hashCode()` (the bits, every NaN one value), and `different_words_equal` the rule that two `Float` immediates that are both NaN are equal (it returns `false` today for two immediates of one runtime kind with different payloads).
3. **The integer box's name**, one constant, `LONG_NAME` in the same file: `Int` becomes `Long`. Its fingerprint is built from it.
4. **`prism_rt_word_hash`** in the entry-point table (`functions.rs`) and in `library/kotlin/Primitives.prism` (`Any.hashCode(): Int`; the member file since `packages-and-imports`): its result goes from `I64` to `I32` by this packet's D10; the Rust function returns `i32`.
5. **Scenarios of `uniform-words`.** The two that need a boxed integer say `Long`: `code-generation`, "A 64-bit integer is a box" (`fun box(n: Long)`, the descriptor's name `Long`) and the boxed 7 of "Every kind of word against every kind of type", which also gains a test for `Long`. Four are added with their fixtures: an `Int` in an `Any` allocates nothing (a Rust test reads the word `0x0000_0007_0000_0015` for 7); `x is Int` is false for a `Long` of the same value and the reverse; two `Float` NaNs are equal as `Any` values and `0.0f != -0.0f`; `hashCode()` of a `Long` is Kotlin's. Fixtures of `uniform-words` that print or hash a boxed `7` read the same when it is an immediate.

**Reconciliation (2026-11-15, task 1.1).** Checked against `main` at `395742f8`: `kotlin-spellings`, `object-headers`, `uniform-words`, `smart-casts`, `overloads`, `frame-measurement` archived; `classes` and `explicit-file-imports` merged and under review; `packages-and-imports` archived and then reversed by `explicit-file-imports` (D-013); `error-returns` being implemented beside this packet.

- **Specs.** Every MODIFIED block was compared with its main requirement by a script (each main scenario kept, the text otherwise the main one). What moved: the main specs print `Boolean`, so the delta's messages and its new examples say `Boolean` (`'Boolean' and 'Boolean'`, the inferred `Boolean`), while lines copied from main keep main's spelling; "Compound operator not applicable rejected" had lost the smart-cast form `smart-casts` gave it (`var m = a` for `a: Int?`, and `var m: Int? = 1; m += 1` accepted), restored. New MODIFIED blocks for requirements added since the proposal: in `code-generation`, "A Box Is a Pointer to an Exactly Sized Allocation" (a box of two `Int`s is 8 bytes aligned to 4), "Objects Have a Sixteen-Byte Header" (`Rc(7)`'s descriptor has size 4), and `uniform-words`' "Scalars Have One Word Form, Fixed by Their Width" and "Every Unbox Checks the Word Before Reading It" (item 5 above, with "An Int is an immediate"); in `execution`, "Type Tests Tell What a Word Holds", "Words Compare as the Values They Hold" and "Words Have Kotlin's Hash Codes and Texts" (the other three scenarios of item 5); in `standard-library`, "Values Crossing an External Call" and "Externals Take Composable Content" (an `Int` crosses as 32 bits, a composition as a `Long`); in `type-system`, `overloads`' "The Most Specific Candidate Wins" and "Each Argument Is Checked Once": the integer literal's deferred road that `overloads` left to this packet (its design, D3, D6; `ROADMAP.md`), with the scenario "An integer literal among overloads". `openspec validate numeric-tower --strict` prints `Change 'numeric-tower' is valid` and no INFO line.
- **Codes.** No new code, as proposed; the catalog's last rows are `E4041` (`overloads`) and `E6005`.
- **Files that moved.** The type checker is split into `checker/*.rs` (`crates/prism-typechecker/README.md`): `infer_expr_kind`, `infer_binary_op`, `builtin_binary` and `arithmetic_result` are in `checker/expressions.rs`, `infer_unary_op` in `checker/ownership.rs`, `check_compound_assignment` and `compound_operand_help` in `checker/assignments.rs`, the operator table's users in `checker/operators.rs` and `checker/operator_declarations.rs`. The library is 68 small files under `library/prism/` with at most 200 lines each (D-013): `core.prism` holds only `print` and `println`, the members of the built-in types are in the member module `library/prism/core/primitives.prism` (not `library/kotlin/Primitives.prism`, which `packages-and-imports` had and `explicit-file-imports` removed), `/prism/compose/runtime` and `/prism/compose/ui` are directories of small files (`composition.prism`, `recompose_scope.prism`, `observer.prism`, `current_composer.prism`, `node.prism`, `handler_id.prism`, `color.prism`, `constraints.prism`, ...), and `composer.prism` is unchanged. So the new members go in member modules of their own beside `primitives.prism` (D16 below), not in one file. Every other function and file the tasks name exists under its name.
- **Recount of what the flag day invalidates** (2026-11-15, 3,735 fixture cases): 7 fixtures expect `integer overflow`; 15 fixture sources hold a literal over 32 bits (the 13 of the proposal and the two `syntax/out-of-range-numeric-literals-rejected` cases); 17 `layout.snap` files; 23 `stdout.snap` files hold a number of ten digits or more; 10 sources write `Float`; 52 sources import `/prism/composer`; 13 `composed-mir.snap`, 154 `mir.snap` and 121 `typed-tree.snap` files. The runtimes have 199 `extern "C"` functions; the entry tables list 91 64-bit integers (`prism-runtime` 20, `prism-compose` 45, `prism-ui` 26).
- **Since the proposal.** `classes` lays out an object's properties like a struct's fields, so classes holding `Int`s shrink too; `frame-measurement` compares each `app_frame_timing` scenario with a record of its instructions and allocations, which the flag day changes: the records are re-recorded in a commit of their own, with the figures before and after in its message (task 7.2).

## Goals / Non-Goals

**Goals:** Kotlin's six number types with Kotlin's literal typing, operators, conversions and bit functions; `Int` at 32 bits everywhere a program can see it; one flag day, in one commit, with everything around it additive; no analysis that is not linear in the source.

**Non-Goals:** unsigned types; companion constants (`Int.MAX_VALUE`); ranges over `Long` or `Char`; `Char` as a UTF-16 unit; the toolkit's `Float` signatures; `infix fun`; `String + Any?`; a debug mode that traps on overflow.

## Decisions

### D1. Six built-in number types; `Type::Float` becomes `Type::Double`

`Type` gets `Byte`, `Short`, `Long` and a new `Float` (binary32); today's `Type::Float` is renamed `Type::Double` first, in a commit that changes no behaviour. All six are `Copy` scalars, in scope in every file like `Int`, and their names cannot be declared (`E4010`, as for `Int`). Machine types: `I8`, `I16`, `I32`, `I64`, `F32`, `F64`. Wherever the specs list the scalars (`toString()`, text forms of template parts and `print`, equality, kept and remembered values, `const val`, `++` and `--`), the four new types behave as `Int` and `Double` do; one requirement says so rather than ten being rewritten.

- *Compile time:* none; a variant per type.
- *Run time:* an `Int` field, element or local is 4 bytes instead of 8.
- *Rejected:* keeping `Float` as an alias until `toolkit-as-compose` (a port's `0.5f` and `Float` would silently be doubles, and the flag day for `Float` would come later, on more fixtures: 10 files write it today).

### D2. `Int` is 32 bits, and integer arithmetic wraps

`+`, `-`, `*` and unary `-` of every integer type are `iadd`, `isub`, `imul` and `ineg` with no check. `/` and `%` keep their check for zero (D6). The smallest value divided by `-1` is itself and its remainder is 0: `binary` already tests that pair of operands in a cold block to raise an overflow, and now selects the result there instead, because Cranelift's `sdiv` traps on it. `PanicKind::IntegerOverflow` is deleted; the other kinds keep their numbers.

- *Compile time:* lower. Each `+`, `-` and `*` loses a branch and a cold block, so `lower` and `clif` do less; task 7.2 records by how much on the `many-statements` shape.
- *Run time:* lower, one instruction per operation instead of an operation and a branch.
- *Rejected:* trapping on overflow as today (not Kotlin's result, and hash functions written `31 * h + c` rely on wrapping; D-004 already lists "overflow wraps"); trapping only in development runs (a program would mean two things); doing the wrap in one packet and the width in another (the seven overflow fixtures would be rewritten twice, once for each width).

**What happens to the overflow scenarios.** `execution`'s "Overflowing addition", "Overflow in every form" and "An overflow inside a library helper" keep their names, and so their seven fixtures keep their directories; they now run the same operations at the 32-bit limits and expect the wrapped values on stdout with status 0 (`openspec validate` refuses a MODIFIED block that drops a scenario, and the names still say what the cases exercise). The third one no longer shows a runtime error located in library code, which was its requirement's point, so "A division by zero inside a library module" is added beside it: a Rust test of `run_library_tests.rs` over an injected module, since no bundled module divides.

### D3. Literals are typed from their text and their expected type

**Tokens.** `lex_number` gives `TokenKind::Int(u64)` for an unsuffixed integer, `TokenKind::Long(u64)` after `L`, `TokenKind::Double(f64)` for a decimal or an exponent (renamed from `Float`), and `TokenKind::Float(f32)` after `f` or `F`, on an integer or a decimal in base ten (`1f`, `1.5f`, `1e3F`); a `Float` is parsed from its text, never rounded twice through a `Double`. A lower-case `l` is an error whose message says to write `L`; `u`, `U` and `uL` are errors saying unsigned types are not supported yet; in a hexadecimal literal `f` is a digit. The largest integer literal is the largest `Long`, and `-9223372036854775808` stays accepted as written, as today. The AST gets `Literal::Long`, `Literal::Double` and `Literal::Float` beside `Literal::Int`. The formatter already prints literals as written.

**Typing** (`infer_expr_kind`, which already receives the expected type):

1. `1L` is a `Long`, `1.5` a `Double`, `1.5f` a `Float`. Nothing adapts them: `val f: Float = 1.5` and `val d: Double = 1` are `E4002`, as in Kotlin.
2. An unsuffixed integer literal takes the expected type when that is `Byte`, `Short`, `Int` or `Long` (looking through `T?`) and the value fits it; otherwise it is an `Int` when it fits 32 bits and a `Long` when it does not. So `val b: Byte = 200` is an `Int` given to a `Byte`, `E4002`.
3. A `-` applied directly to a literal is checked with it: the negated value must fit (`val b: Byte = -128`, `-2147483648` is an `Int`). The tree keeps its shape, a negation over a literal: the literal's constant is its magnitude wrapped to the type, which the wrapping negation turns into the right value.
4. *(Superseded at review by R1: Kotlin computes such an expression in `Int` and widens it.)* **A literal-only expression takes the expected type as its literals do.** An expression built only from unsuffixed integer literals, parentheses, unary `-` and `+`, and binary `+`, `-`, `*`, `/` and `%` is typed, under an expected integer type, with that type given to every literal; the operations then run in it. `val day: Long = 24 * 60 * 60 * 1000 * 365` is 31,536,000,000, as in Kotlin, and `val x: Byte = 1 + 2` is `E4002`, because `Byte + Byte` is an `Int` (D5). Without an expected integer type each literal is typed alone by rule 2. The bit functions are not part of the rule: `val x: Long = 1 shl 40` is an `Int` shift given to a `Long`, `E4002`.
5. In `a == b` and `a != b`, and in a `when` branch's value, an integer literal on one side takes the other side's integer type when it fits (`x == 0` for `x: Long`).

- *Compile time:* constant per literal. Rule 4 is one syntactic test at the root of an arithmetic expression that has an expected integer type (`integer_literal_expression`, which stops at the first node that is not one), and then a dedicated walk (`infer_literal_arithmetic`) that types the subtree without testing again: operands never receive the expected type through the generic path, so no subtree is tested twice. The shape `literal-chains` (D15) holds it to linear growth.
- *Run time:* none.
- *Rejected:* an "integer literal type" carried through the checker as Kotlin's front end does (every consumer of a type would have to resolve it; the syntactic rule gives the same answers for the expressions people write); giving the expected type to literals under any operator (`val x: Long = n + 1` for `n: Int` would compile by widening `n`, which Kotlin rejects, and a Prism file would stop being valid Kotlin); folding literal-only expressions (it would change every typed-tree and MIR snapshot that holds `1 + 2`).

### D4. Conversions are intrinsic members, lowered as one rvalue

`/prism/core` declares, as public intrinsics, `toByte()`, `toShort()`, `toInt()`, `toLong()`, `toFloat()` and `toDouble()` on `Byte`, `Short`, `Int` and `Long`; `toInt()`, `toLong()`, `toFloat()` and `toDouble()` on `Float` and `Double` (Kotlin has removed `toByte()` and `toShort()` there); and `Int.toChar()`. A conversion to the receiver's own type is accepted and does nothing, as in Kotlin. The catalog (`intrinsics.rs`) gains the entries, all signature-typed.

Semantics: between integers, the low bits, sign-extended when widening; integer to floating point, the nearest value, ties to even; floating point to `Int` or `Long`, truncation toward zero, 0 for NaN, the type's limits beyond them (Cranelift's `fcvt_to_sint_sat`); `Float` to `Double` exact; `Double` to `Float` the nearest value.

The typed tree keeps one built-in for all of them, `BuiltinFunction::ConvertNumber`, whose source and target are the types of its argument and of its node; `IntToDouble` and `DoubleToInt` are removed. MIR gets `Rvalue::Convert(Operand)`, typed by the assigned place, in place of a built-in call: a conversion no longer ends a block.

- *Compile time:* a member lookup per conversion, as today; fewer MIR blocks than today's built-in call.
- *Run time:* one instruction.
- *Rejected:* implicit widening (Kotlin has none, and it would make `Int` overloads ambiguous once overloading lands in packet 6); a `Number` supertype with virtual conversions (needs interfaces, packet 9, and would box); writing the conversions in Prism over runtime entry points (a call for a single instruction).

### D5. Operators on two number types are a table lookup

`arithmetic_result` becomes a rank: `Byte`, `Short` and `Int` are rank `Int`; then `Long`, `Float`, `Double`. The result of `+`, `-`, `*`, `/` and `%` on two numbers is the higher rank, which is what Kotlin's 6 × 6 overloads of each operator amount to (`Long + Float` is a `Float`). Unary `-` and `+` give the operand's rank, so `-b` for a `Byte` is an `Int`. `<`, `<=`, `>` and `>=` accept any two numbers and compare them at the higher rank. `==` and `!=` need one type on both sides, as Kotlin rejects `1 == 1L` (D3 rule 5 covers literals).

The checker wraps the operand of the lower rank in `ConvertNumber` (D4), so that from the typed tree down an operation has two operands of one type, as MIR's `Rvalue::Binary` requires today.

A compound assignment `t op= v` stays `t = t op v`: it typechecks when the result has the target's type. So `var l = 0L; l += 1` and `var d = 0.0; d += 1` are accepted, and `var b: Byte = 1; b += 1` and `var i = 0; i += 1L` are `E4002`, as in Kotlin. `++` and `--` (from `kotlin-spellings`) keep the operand's type for every number type, as Kotlin's `inc` and `dec` do, so `b++` is accepted where `b += 1` is not.

A mismatch between two number types (`val l: Long = n`, an `Int` argument for a `Double` parameter, an `Int` index of the wrong type) keeps its code (`E4002`, `E4004` at arguments) and gets help naming the conversion to write (`n.toLong()`).

- *Compile time:* constant per operator, with no search: the table is indexed by the two operand types.
- *Run time:* the conversion of the narrower operand, one instruction.
- *Rejected:* keeping mixed operands an error (every `n * 1.5` and `x / 2f` of a port changes); declaring the 6 × 6 overloads in the library and resolving them (overloading does not exist until packet 6, and a lookup per arithmetic operator is a cost the table avoids for good; packet 6 leaves the built-in operators on the table).

### D6. Integer division by zero is the located runtime error it is today

`/` and `%` of any integer type by zero raise `panic: division by zero` at the operator's location, with status 101, exactly as for `Int` today. That is where Kotlin throws `ArithmeticException` with the message `/ by zero`. D-010, decided while this was written, makes run-time errors Kotlin's exceptions, thrown over an error word every function returns; when `exceptions-surface` (packet 14) builds that, this panic becomes that exception, and the `execution` requirement says so. Nothing in this change depends on the mechanism: the cold block that raises the panic today is where the throw will be. Floating-point division never fails, as today.

- *Compile and run time:* unchanged, a compare and a cold block per division.
- *Rejected:* renaming the message to `/ by zero` now (about twenty fixtures and four specs quote today's text, and the exception's own text arrives with the exception).

### D7. The bit functions are members, callable infix

`/prism/core` declares the intrinsics `shl`, `shr`, `ushr` (taking an `Int` count), `and`, `or`, `xor` (taking the receiver's type) and `inv()` on `Int` and on `Long`, and `and`, `or`, `xor` on `Boolean`, which evaluate both operands. A shift uses the low 5 bits of its count for an `Int` and the low 6 for a `Long`, as on the JVM, which is what Cranelift's shifts do.

**Syntax.** After an operand, an identifier that is one of `shl`, `shr`, `ushr`, `and`, `or`, `xor`, on the operand's line, is an infix call: `a shl b` is `a.shl(b)`, written infix (the AST records it for the formatter). It binds tighter than comparison and looser than a range and arithmetic, as Kotlin's named infix calls do: `1 shl 2 + 3` is `1 shl 5`, and `a and b == c` is `(a and b) == c`. It is left-associative. The six words stay ordinary identifiers everywhere else. The checker resolves the call as it resolves the method call, so `a.shl(b)` and `a shl b` are one thing.

MIR's `BitOperator` gains `Xor` and an arithmetic shift right; `inv()` lowers to an exclusive or with `-1`. The dump prints `&`, `|`, `^`, `<<`, `>>` and `>>>`.

- *Compile time:* one token test after an operand in `parse_binary`; a member lookup per call.
- *Run time:* one instruction.
- *Rejected:* a general infix call for any identifier (it needs `infix fun` declarations, packet 13, to mean anything, and it would read today's one-line `get() = id set(value) { ... }` as an infix call of `set`: `extension-functions` has that form in a fixture); C's operators `<<` and `&` (not Kotlin; `&` is the borrow operator until stage 7).

An infix call of an extension a program declares under one of the six names (`fun Mask.and(other: Mask)`) is accepted without an `infix` modifier until packet 13 adds it.

### D8. Characters convert through their code

`Char.code` is an intrinsic `Int` property, and `Int.toChar()` keeps the low 16 bits, as in Kotlin. `Char + Int` and `Char - Int` are `Char`s (the code plus or minus the number, kept to 16 bits), and `Char - Char` is the `Int` difference of the codes; they are rows of D5's table.

A `Char` is still a 32-bit Unicode scalar value until stage 3 makes it a UTF-16 unit. Two consequences are stated in the specs rather than hidden: `code` of a character beyond the basic plane (`'🚀'.code`) is its scalar value, where Kotlin has no such `Char`; and `toChar()` can produce a surrogate (`0xD800.toChar()`), which is a valid `Char` in Kotlin but no scalar. Such a `Char` compares, converts back and is stored like any other, and its text form is U+FFFD until strings hold UTF-16 units. `format_char` (`output.rs`) already writes U+FFFD for a value that is no scalar; the other places where the runtime turns a `Char` into text (`prism_rt_char_to_string` and a template's character part in `string.rs`) must go through it rather than assume a scalar.

- *Compile and run time:* none beyond the operations.
- *Rejected:* a runtime error for a surrogate (Kotlin has none); leaving `toChar()` to stage 3 (lexers and parsers, the first things ported, compute characters).

### D9. Sizes and indices are `Int`

`List.size`, `String.length`, `indices`, `indexOf`, `count`, an index of `xs[i]`, `insert` and `removeAt`, `Range`'s bounds and the variable of a `for` over a range are `Int`, as in Kotlin. A `Long` index is `E4002`, with help naming `toInt()`.

The headers do not change: a list stays three machine words and a string four. Reading `size` or `length` truncates the word to 32 bits, and an index is sign-extended to a word before the unsigned bounds check, so a negative index still fails it. For the truncation to be exact, **a list holds at most 2,147,483,647 elements and a string at most 2,147,483,647 bytes**: `prism_rt_list_grow` and `prism_rt_list_with_capacity` refuse a larger capacity, `ZERO_SIZED_CAPACITY` becomes that number (so the 2^31st `add` of a zero-sized element reaches the growth path), and `prism_rt_string_concatenate` and `prism_rt_string_template` refuse a longer result, all with the existing runtime error `out of memory`. That is where Kotlin on the JVM throws `OutOfMemoryError`.

`Range` stays the one range type, over `Int`; `0L..<n` is `E4002` with help naming `toInt()`. `LongRange` and `CharRange` come with `stdlib-core`.

- *Compile time:* none.
- *Run time:* a compare on the growth path, which already calls the runtime; nothing on `add`'s fast path, an index or a `size` read.
- *Rejected:* `Long` sizes (every `for (i in 0..<xs.size)` and `xs[i]` of a port would need conversions); 32-bit header fields (the runtime's Rust code and the bounds check work in words, and stage 3 redesigns these headers as objects anyway); truncating silently (a `size` that lies).

### D10. An entry point takes the width of what it means

**The rule.** An `external fun` passes each parameter with the machine type of its Prism type: `Byte` and `Boolean` as `I8`, `Short` as `I16`, `Int` as `I32`, `Long` as `I64`, `Float` as `F32`, `Double` as `F64`, `Char` as `I32`. `RuntimeType` gains `I16` and `F32`. This is the mapping `#[prism::export]` will use for Rust's `i32` and `i64` ([interop](../../../docs/design/interop.md)), so the runtimes' own entry points follow the rule Rust bindings will. `E6005` already compares every declared external with its table entry, and `library_tests.rs` compiles every module: a mismatch cannot be missed.

**Entry points that only the compiler calls keep their signatures.** `prism_rt_print_int`, `prism_rt_string_character`, `prism_rt_list_open_gap` and `prism_rt_list_index_out_of_range`, which no `external fun` declares, take 64-bit integers as today; the backend sign-extends an `Int`, `Short` or `Byte` it passes them, and `prism_rt_print_int` prints every integer type. A composer operation that composed MIR emits and the library also declares has the one signature its declaration gives; the backend passes what the table lists.

**What changes in Rust**, by meaning of the parameter:

| Meaning | Prism type | Rust | Examples |
|---|---|---|---|
| Composer, composition, scope, group key, data key, change word, observation record, word slot's value | `Long` | `i64`, unchanged | `prism_compose_start_group(composer, key)` |
| Node id, handler id, measure policy id | `Long` | `i64`, unchanged | `prism_ui_set_text(node, text)` |
| Colour | `Long` | `i64`, unchanged | `prism_ui_set_content_color(node, color)` |
| Node kind, type tag, arrangement and alignment code, role code | `Int` | `i32` | `prism_compose_start_node_group(composer, key, kind)` |
| Pixels, font size, element index | `Int` | `i32` | `prism_ui_place(node, element, x, y)`, `prism_ui_set_text_style(node, color, fontSize)` |
| Exit status, a number to print as text | `Int` | `i32` | `prism_rt_exit(status)`, `prism_rt_int_to_string(value)` |

New entries: `prism_rt_long_to_string`, `prism_rt_float_to_string`, `prism_rt_print_float` and `prism_rt_float_remainder`. `Byte.toString()` and `Short.toString()` are written in Prism as `toInt().toString()`.

**Mirrors.** The 11 `#[repr(C)]` mirrors of library structs in `prism-ui` (`ConstraintsMirror`, `PlaceableMirror`, `ParentDataMirror`, `MeasuredChildMirror`, `LinePropertiesMirror`, `AlignmentMirror`, `MeasureScopeMirror`, `MeasurableMirror`, `MeasureResultMirror`, `ElementsMirror`, `ModifierMirror`) and `modifier.rs`'s `PAYLOAD_OFFSETS` and `ELEMENT_SIZE` follow the new layouts: an `Int` field is an `i32`. The existing test that compares `PAYLOAD_OFFSETS` with `prism dump-layout` of the UI module is the check. Inside the UI runtime, layout arithmetic stays in `i64`: positions already pass 2^31 (`text #2 4294967294,0`), and only the values crossing the boundary narrow.

- *Compile time:* none.
- *Run time:* none; arguments are passed in registers either way.
- *Rejected:* keeping every entry point at `i64` and converting in the library (`prism_ui_place(node, element, x.toLong(), y.toLong())` in dozens of places, for a boundary whose natural types are the public API's); a transitional rule mapping `Int` to `I64` in externals only (two meanings of `Int` at one boundary, the one place where widths must be exact).

### D11. The library's 64-bit words are `Long`

They are 64-bit by construction, so they cannot follow `Int` to 32 bits:

| Where | What becomes `Long` |
|---|---|
| `/prism/composer` | the composer, composition and scope parameters and results of every function; `key` and `dataKey`; the node `startNodeGroup` returns. `kind` and `typeTag` stay `Int`. `rememberInt` and `changedInt` keep `Int` values, widened to the word slot. |
| `/prism/compose/runtime` | `Composition.handle`, `RecomposeScope.word`, `Observer.word`, `currentComposer()`, the record of `keepForReaders`, the externals' handles. `key(value: Int, ...)` keeps its `Int`, sign-extended to the data key. |
| `/prism/compose/ui` | `NodeId.word`, `HandlerId.word`, the handles the `prism_ui_*` externals take and return, `Color.argb`. |
| The compose transform | the composer parameter, change words, group keys and restart closures' parameter (`Type::Int` to `Type::Long` in `rewrite.rs` and `restart.rs`); `Rvalue::Bits` on `Long`s. |
| MIR | `Constant::CallerLocation`, the hidden argument of `@TrackCaller` functions. |

`Color.argb` is a `Long` because Compose's own `Color(0xFFD0BCFF)` takes one: a literal over `0x7FFFFFFF` is a `Long` in Kotlin, and the toolkit's 14 named colours and `Unspecified` (`0x1_0000_0000`) are written that way.

This group lands before the flag day, while `Int` is still 64 bits: `Long` is then a second 64-bit type, the entry points' machine signatures do not move, and what changes is types in sources and dumps (51 fixture sources import `/prism/composer`; 13 `composed-mir.snap` files show the words).

- *Compile and run time:* none.
- *Rejected:* 32-bit handles and keys (a generational handle needs both halves, and 32-bit group keys would collide in large apps); an opaque `Composer` type for the protocol (the protocol module is not an application API, and `toolkit-as-compose` decides its final shape).

### D12. The toolkit keeps `Double` and `Int` where Compose has `Float`

`fillMaxWidth`, `fillMaxHeight` and `fillMaxSize` (`fraction: Double`), the two `weight`s (`weight: Double`) and the payloads `FillMax(Bool, Bool, Double)` and `Weight(Double, Bool)` stay `Double`; `Dp.value` and `TextUnit.value` stay `Int`. Compose has `Float` in all of them. `toolkit-as-compose` (packet 16) changes them with the rest of the toolkit's signatures: 27 fixture files call these functions with a number, and moving them now would edit those sources twice.

- *Rejected:* flipping them here, on the grounds that this is the flag day for numbers (the flag is for what `Int` means; a signature change of the toolkit belongs with its overloads).

### D13. Dumps show a number's type only when it is not the default

A typed-tree literal and a MIR constant carry their number type (`Constant::Int(i64)` and `Constant::Float(f64)` become one `Constant::Number` with the value and its type). The dumps print `const 1` for an `Int` and `const 1.5` for a `Double`, as today, so the 137 `mir.snap` and 100 `typed-tree.snap` files do not change for it; a `Long` prints `1L`, a `Float` `1.5f`, and a `Byte` or `Short` `1 as Byte`. A conversion prints `convert <operand> as <type>` in MIR and `builtin convertNumber(<operand>)` with its node's type in the typed tree. The MIR codec gets a new format version, which invalidates cached check entries once.

### D14. Order: everything additive first, one flag day, nothing after it

Each group is one commit with `cargo test --workspace` green.

1. **Reconcile.**
2. **`Type::Float` to `Type::Double`**, `TokenKind::Float` to `Double`, `Literal::Float` to `Double`: renames only.
3. **The new types, additively.** `Long`, `Short`, `Byte` and the 32-bit `Float` exist with literals, conversions, text forms, layouts and code; `Int` is still 64 bits and still traps, and `Long` wraps. The only existing behaviour that changes is `Float` no longer meaning `Double` (10 fixture sources, one scenario).
4. **Mixed operators, bit functions, characters.** 4 fixtures that expected `E4002` for mixed operands now pass.
5. **The library's words become `Long`** (D11): library sources, the compose transform, the 51 protocol fixtures' annotations, 13 composed-MIR snapshots, the compose scenarios.
6. **The flag day**: `Int` is 32 bits and wraps, in one commit: `representation.rs` and `layout.rs`, `binary` in `lower.rs`, the entry points and mirrors of D10, `Constraints.Infinity`, the size limits of D9, the rewritten overflow fixtures, the 13 sources with 64-bit literals, and every snapshot blessed again and read.
7. **Timing**, then **documents and final checks**.

Between 3 and 6 `Int` and `Long` are two 64-bit types; that is a state of the repository, not of a release.

### D15. Timing shapes

Three shapes in `crates/prism-cli/tests/compile_timing.rs`, at 256, 1,024 and 4,096:

- `number-literals`: `n` declarations with expected types (`val a: Long = 1`, `val b: Byte = -128`, `val c = 0xFFFF_FFFF`, `val d = 1.5f`), and calls passing literals to `Long` and `Short` parameters.
- `mixed-arithmetic`: one function with `n` statements mixing the six types under every operator, comparison and conversion (`x = x + i * 2L - s / 1.5f`).
- `literal-chains`: declarations whose initializer is a literal-only chain under an expected `Long`, `n` literals long within the nesting limit (chains of 200), to hold D3's rule 4 to linear time.

All three must grow near-linearly in every stage (×4.6 per ×4 under `PRISM_ASSERT_TIMING=1`).

### D16. The number members live in member modules of their own

Added at the reconciliation. The conversions, the bit functions and the character codes are some fifty declarations, which with their comments would take `library/prism/core/primitives.prism` past the library's 200-line limit (D-013). They go in two new member modules beside it, `/prism/core/conversions` (the conversions, `Int.toChar()` and `Char.code`) and `/prism/core/bits` (the bit functions), listed in both `MEMBER_MODULES` constants (`prism-library` and the type checker's intrinsics, which `library_tests.rs` compares); `toString()` of the four new types stays in `primitives.prism` beside the other scalars'.

- *Compile time:* two more member modules, whose ABIs every check loads from the cache, about 3 µs each on a warm start (the per-unit cost `explicit-file-imports` measured).
- *Rejected:* one `numbers.prism` (over the limit); declarations without comments (the library's files document every declaration).

### D17. As implemented: groups 3 and 4

Recorded with groups 3 and 4, which landed as one commit: the rank table of D5 is the arithmetic of the new types as much as of mixed operands, so splitting it would have meant writing a same-type table first and replacing it in the next commit. What differs from the decisions above:

- **Constants are one variant per number type.** `Constant::Byte(i8)`, `Short(i16)`, `Int(i64)`, `Long(i64)`, `Float(f32)` and `Double(f64)`, as `Bool` and `Char` have theirs, instead of one `Constant::Number` (D13): the same information with no second enum, and every existing `Constant::Int` site unchanged. An `Int`'s value is in `Int`'s range (`prism_ast::wrap_int`).
- **A converted operand is a coercion, a written conversion a call.** The checker wraps the operand of the lower rank in `CoercionKind::Number` (`coerce number` in the dump), the way it wraps a value in `WrapNullable`, rather than building a call of `convertNumber` with a receiver it would have to borrow. A written `n.toLong()` stays the call of the built-in (D4). Both lower to `Rvalue::Convert`. The `typed-tree` delta says so.
- **Scalar built-ins read their receiver in place.** A conversion or bit function's receiver is passed to the intrinsic as a shared borrow, as every intrinsic member's is; MIR lowering reads the borrowed place directly (`lower_scalar_builtin`), so `x.toLong()` takes no borrow and `x` need not live in memory.
- **`Char` arithmetic is on codes.** `c + n` is `Int` arithmetic on `c.code` converted back to a `Char` (two conversions and the operation); `c - d` the difference of the codes. A compound assignment of a `Char` (`c += 1`) is `E4002`, not built in: Kotlin accepts it, and accepting it is additive.
- **Infix calls are method calls marked by their span.** The parser gives `a shl b` the AST of `a.shl(b)` with a callee whose span is the name's alone (`Expr::is_infix_call`), instead of a flag on the call node, which would have touched every pattern over `ExprKind::Call`; the formatter prints such a call infix and `verify.rs` keeps the mark through the span erasure.
- **The six number names are built in.** `struct Long` is `E4010` (`BuiltinNameDeclared`), and so are `Byte`, `Short`, `Int`, `Float` and `Double`: `struct Int` was accepted before, contrary to the requirement's "as for `Int`".
- **`Float` is no longer an alias.** `canonical_type_name` maps only `Bool` to `Boolean`.
- **A member module imports another.** `/prism/core/primitives` imports `/prism/core/conversions` for `Byte.toString()`'s `toInt()`, and library files that convert import it as they import `primitives`.
- **Integer literals and overloads.** An integer literal expression is a deferred argument of an overloaded call (D4 of `overloads`): it accepts a candidate whose parameter is an integer type its value fits (any for an expression of several literals), a type parameter or a type an `Int` or `Long` is given to; among those that accept it, `Int` is preferred, then `Long` (`literal_preference`).

### D18. As implemented: group 5

- **More words than D11's table.** Besides its rows, the access records of field accesses (the result of `prism_rt_access_begin`, a 64-bit word, and its sentinel `-1`) and the creation site a constructor passes to `ObjectAllocate` are `Long`s in MIR: they are addresses or runtime words, which the flag day must not narrow. `Rvalue::Bits` on change words takes `Long` constants (`const 6L`), but its shift counts stay `Int`s, as every shift's count (D7).
- **`key(value)`'s data key** is the `Int` value, sign-extended by the backend where it starts the movable group, so the transform passes it at its own type and `key` keeps `Int`, as D11 says.
- **The protocol's word slots.** `rememberInt` and `changedInt` convert with `toLong()` and `toInt()` around the externals, whose word values are `Long`s; `/prism/composer` imports `/prism/core/conversions` for them.
- **Old scenarios are read, not rewritten.** About twenty requirements of `compose`, and a few of `mir` and `typed-tree`, annotate a composer or a scope as `Int` in their WHEN (`fun Child(k: Int)`). Rather than a MODIFIED block for each, the `compose` delta adds "Scenarios Written Before the Words Were Long", as `standard-library` has "Scenarios Written Before the Library Was Split": the fixtures say `Long`, and the archive can rewrite the texts when it merges. Counted: 22 fixture sources changed, 12 `composed-mir.snap`, 14 `mir.snap`, 1 `elaborated-mir.snap`, 1 `instances-mir.snap`, 2 `typed-tree.snap` and 1 `layout.snap` re-blessed, every changed line an `Int` word becoming a `Long` or a column moved by one.

### D19. As implemented: the flag day

- **What the flip touched.** `INT_MIN`/`INT_MAX` (`prism-ast`) and `INT` (`representation.rs`) became 32 bits; every overflow check and `PanicKind::IntegerOverflow` (code 0, left unused) went; `LONG_NAME` became `Long` and `prism_rt_word_hash` returns `i32`; `prism_rt_exit`, `prism_rt_int_to_string`, the compose runtime's kinds and word tags, and the UI's codes, pixels, font sizes, element indices and app size take `i32`; the backend sign-extends an `Int` index or a data key to a word and reduces a size or a length to an `Int` (`int_to_word`, `word_to_int`); `Constraints.Infinity` is `2147483647`.
- **The mirrors are in Prism's field order.** Generated code places fields by decreasing alignment, so once `Int` fields are 4 bytes the `#[repr(C)]` mirrors whose `Long` field is not first (`MeasureResult`, and `Modifier`, whose `count` now follows its two blocks) were reordered; `ModifierElement` is 32 bytes and its payload offsets are per variant (`PAYLOAD_OFFSETS`). The library tests now compare the mirrors' `size_of` and offsets with `prism dump-layout` instead of written numbers. Inside `prism-ui` layout stays `i64`: a value crossing the boundary is clamped (`narrow`), and `Constraints.Infinity` coming back is the pass's unbounded maximum.
- **A size never wraps in the library.** A padding step added the padding to a child's size, which at `Constraints.Infinity` now wrapped to a negative size; `sizeSum` adds in `Long` and stops at `Constraints.Infinity` (Compose guards the same sums).
- **A test of the entry points.** `crates/prism-codegen/tests/entry_point_tests.rs` reads every `extern "C" fn` of the three runtime crates from their sources and compares each parameter's and result's width with the entry its table records, so a table can no longer say 64 bits for a function that takes 32. With `E6005` comparing the library's externals with the tables, the chain from `external fun` to the Rust function is checked end to end.
- **Size limits** are `MAXIMUM_LENGTH`, the largest `Int`, in `prism-runtime`'s `list.rs`, decided by `grown_capacity` and `concatenation_fits`, which the scenarios' Rust tests call, since raising "out of memory" ends the process.
- **Recount.** 7 overflow fixtures moved to stdout (no `stderr.snap`); 15 sources with a literal over 32 bits rewritten (`recursive-calls` and the million adds to `Long`, one companion-value fixture's `Color.argb` to `Long`); 7 `layout.snap`, 3 `stdout.snap` and 2 `stderr.snap` (allocation sizes of `Int` contents) re-blessed, and no `mir.snap` or `typed-tree.snap`; about fifty Rust test assertions of widths updated (`lowering_tests.rs`, `run_cli_tests.rs`, the layout, representation, externals, word, object and modifier tests). One scenario changed for a reason other than the width: "Entries of closures" captures two `Long`s, since two `Int`s now fit an inline environment, which has no duplicate entry.

### D20. As measured

Release builds on 2026-11-16, before at `304e0ea9` (the commit before the flag day, built in a worktree of its own) and after at the flag day's successors. The machine was never idle: other agents' builds kept six processes at about 65% of a core each, so absolute figures are high and noisy, and before and after were measured back to back under the same load.

- **Compile time at 4,096** (ms, before → after): `many-statements` lower 2.4 → 1.6, clif 8.8 → 3.0; `range-loops` lower 86.8 → 67.8, clif 205.5 → 76.0. The overflow checks were most of the generated code of an arithmetic body; nothing else moved beyond noise. `range-loops`' borrow stage grows ×5.1 per ×4 before as after, which main already has.
- **The three new shapes** under `PRISM_ASSERT_TIMING=1` pass: no stage of `number-literals` or `literal-chains` grows past ×4.6 per ×4; `mixed-arithmetic`'s growth is ×4.1 (borrow, 1,024) and ×5.2 (mir, 4,096) at its worst step, within the average the assertion holds. At 4,096, `number-literals` checks in 2.7 ms and `literal-chains` in 0.7 ms, so D3's rule 4 stays linear.
- **`list_timing`** (a million adds): median 10.2 → 8.1 ms (target 20 ms). The benchmarks whose sums pass 2^31 (`list_adds`, the three borrow benchmarks) accumulate in a `Long`.
- **`run_timing`**: total to `main` cold 13.3 → 12.8 ms (target 15 ms), warm 2.68 → 2.68 ms.
- **`app_frame_timing`**: instructions per frame fell or held in every session (counter click 74,619 → 69,543, toggle 3,819,061 → 3,808,894, typing 6,615,525 → 6,604,623, resize 17,624,248 → 17,528,395; the empty frames 9,832 and 1,491,955 → 1,491,955 within a hundred); allocations unchanged. The records were re-recorded in their own commit, which lists every figure.
- **`word_timing`**: a new pair, `word_int_tags` against its baseline, tags an `Int` into an `Any` and back 100 million times: 0.10 ns a round (best runs 0.03 ns) and no allocation, where a `Long`, or the 64-bit `Int` before, takes a box, as a `Double` does (2.37 ns in the same run).
- **Layout**: a `Todo` of the example app is 56 bytes before and after (its `id: Int` now at 48 in 4 bytes, the rest padding to the alignment of its `String`); a `TodoList` 48.

## Review

A fresh review on 2026-11-16 (the agent workflow's review step), with probes in `.prism` checked against Kotlin 2.1.10 (K2, run offline from the local Maven cache) and the differential generator `crates/prism-cli/tests/number_programs.rs`.

- **R1. A literal-only expression under an expected `Long` was computed in `Long`; Kotlin computes it in `Int`.** D3's rule 4 claimed Kotlin's answer for `val year: Long = 24 * 60 * 60 * 1000 * 365`, but Kotlin 2.1 prints 1471228928: each literal is an `Int`, the product wraps in `Int`, and the result is widened because it is a constant of literals (`val d: Long = 1000000 * 1000000` is -727379968, `f(2147483647 + 1)` for `f(x: Long)` is -2147483648, a default value, a `vararg` element, an `if` or `when` branch and a return alike). Prism printed 31536000000: both languages accepted the program and gave different results, the worst kind of difference. Fix: `infer_literal_expression` types a single literal (or its negation) from the expected type as before, and an expression of several literals as without an expected type, then wraps an `Int` result in a number coercion where a `Long` is expected. Overload resolution follows it (`literal_fits`): such an expression is accepted by the type it has, or by `Long` for an `Int`, so `h(3000000000 + 1)` calls `h(Long)` and `k(1 + 2)` calls `k(Any)` over `k(Byte)`, as in Kotlin (both were wrong: an `E4004` each). Rule 5 (`x == 1 + 2` for a `Long`) uses the same function. The requirement is renamed "Literal-Only Expressions Widen to an Expected Long"; its scenario now runs; "Several literals among overloads" is added; the typed-tree scenario's product is an `Int` under a coercion. *Cost:* one more walk of the expression for its type in overload resolution, linear and only for literal arguments of overloaded calls; nothing elsewhere. The help of a mismatch also stopped doubling the parentheses of an operation (`((n * 2)).toLong()`).
- **R2. The type fingerprint gave `Byte` the tag of a class.** `TypeFingerprints::hash_type` wrote 20 for `Byte`, the tag `hash_class` writes before a class's module and name, so the hash stream of a type holding a `Byte` was not prefix-free against one holding a class: two layouts could in principle share a fingerprint, and so a type id, and pass each other's type tests after a reload. Fix: `Byte`, `Short`, `Long` and `Float` take 24 to 27. *Cost:* none. Fixture: hot-reload's "A word holding an object of a changed type" with an `Int` field becoming a `Long`.
- **R3. A number halfway between two shortest decimals printed the upper one; Java prints the even one.** `-2814685.25f` printed `-2814685.3` where Kotlin prints `-2814685.2`, and `128.001007080078125` printed `...813` for Kotlin's `...812`: Rust's `{:e}`, which `format_float` and `format_double` take their digits from, breaks such a tie upward, Java's `toString` to the even digit. The generator found it once its oracle was checked against Kotlin. Fix: `even_of_a_tie` (`double.rs`) writes the value with one digit more and, only when that digit is a 5, its exact expansion; at an exact midpoint whose two neighbours both read back it takes the even one. The `Double` text predates this packet, so the main `execution` spec's "Double Text Form" gains the rule and a scenario, as the `Float` delta does. *Cost:* one short formatting per printed number, and an exact expansion (at most 800 digits for a `Double`, 150 for a `Float`) for the tenth whose next digit is a 5; no frame record prints a floating-point number.
- **R4. `-(-2147483648)` was an `Int` that wrapped to -2147483648; Kotlin folds each `-` into the literal, making it the `Long` 2147483648.** Rule 3 took only a `-` applied directly to a literal. Both languages accepted `val e = -(-2147483648)` and printed different numbers. Fix: `negated_literal` follows a chain of negations down to a literal, and `infer_negated_literal` types the chain by the value written, every node of it at that type; `val q: Int = -(-2147483648)` is now `E4002`, as in Kotlin. *Cost:* none; the chain is walked once where the negation is inferred. Scenario "A negated negative literal".
- **The generator.** `number_programs.rs` writes programs over the six types (literals of every form and limit, mixed arithmetic, conversions, shifts by counts past the width and negative, bit functions, comparisons, values through `Any` cast back, compared and hashed, `if`, lists, character codes, compound assignment, `++`, `--`, loops over ranges at both ends of `Int`, literals under expected `Byte`, `Short` and `Long`) and an oracle in Rust computes Kotlin's output, or the division by zero that ends the program. The oracle was checked against Kotlin 2.1 itself on 1,500 programs (14,600 lines): it disagreed only where Kotlin's own constant folding prints an empty string for a constant division by zero (twice, a Kotlin bug) and, before R3, on ties. 300 programs run in the suite (about two seconds); two runs of five minutes (`PRISM_FUZZ_SECONDS=300`, seeds from 100,000 and from 900,000) checked 91,881 and 119,974 programs and found nothing beyond R3 (R1 and R4 came from probes, before the generator, which writes no negated literal chains).
- **The note "Scenarios Written Before the Words Were Long" stays.** Rewriting the scenarios it covers is mechanical but not small: about 65 tokens on some 35 lines of seven specs (`compose`'s protocol scenarios and requirement texts, `mir`, `typed-tree`, `standard-library`, `execution`'s session scenarios, `ownership`'s and `code-generation`'s), where each `Int` must be read to tell a word from a program's number, and the fixtures already say `Long`. The note is the cheaper and safer reading until a change touches those requirements.
- **Costs, re-judged.** The frame records (`app_frame_timing`, `PRISM_FRAME_RUNS=1`) after R1 to R4 are within 2 % of those D20 recorded (counter click +0.35 %, toggle +0.85 %, typing +0.99 %, the empty frames and resize within 0.02 %), with the same allocations: no figure moved. D20's two growths past ×4.6 per ×4 were wall clock on a busy machine. `compile_timing`, which now counts each stage's instructions, gives at 256, 1,024 and 4,096: `mixed-arithmetic`'s `mir` 7.1, 27.6 and 111.9 million (×3.9, ×4.05) and `borrow` 31.1, 123.6 and 494.6 (×3.97, ×4.0); `range-loops`' `mir` 23.4, 97.4 and 390.8 (×4.16, ×4.01) and `borrow` 106.3, 425.9 and 1,713.4 (×4.01, ×4.02); `literal-chains` and `number-literals` grow at most ×4.1 in any stage. The ×5.3 and ×5.6 the same run still shows in time are the working set, not the algorithm. Earlier, counted in instructions retired (`/usr/bin/time -l` on a release `prism`, a fresh cache each run), neither is algorithmic: `mixed-arithmetic`'s `prism check` takes 305, 784 and 2,716 million instructions at 1,024, 4,096 and 16,384 statements (×2.6 then ×3.5), its MIR stage (`dump-mir` less `dump-typed-tree`) ×4.15 then ×4.08, its elaborated MIR ×3.98 then ×4.0; `range-loops`' check ×3.3 then ×3.75, its MIR ×4.07 then ×3.99, its elaborated MIR ×4.06 then ×4.03. D20's other wall-clock figures (`lower` and `clif` before and after the flag day, `list_timing`, `run_timing`, `word_timing`) remain unjudged: this machine ran other agents' builds throughout.

## Risks / Trade-offs

- [A program that relied on 64 bits now wraps silently] → the fixtures that print a value over 2^31 are listed (20 `stdout.snap` files, 9 expected to change), `recursive-calls` (20 factorial) and the million-adds sum move to `Long`, and group 6 reads every blessed diff. Benchmarks under `tests/benchmarks/` whose sums pass 2^31 get `Long` accumulators.
- [A mirror or an entry point left at the old width reads garbage] → `E6005` for signatures and the `PAYLOAD_OFFSETS` test for layouts fail the build; group 6 adds a test comparing every mirror's size with `prism dump-layout`.
- [Two 64-bit integer types between groups 3 and 6 hide a mix-up that the flag day reveals] → the flag day is one commit, and `lowering_tests.rs` checks each type's machine type from group 3 on.
- [A surrogate `Char` reaches code that assumes a scalar] → D8 names the three conversion sites; a Rust test builds every `Char` in `0xD800..=0xDFFF` and prints it.
- [`object-headers` and `kotlin-spellings` edit the same requirements] → the reconcile task re-bases every MODIFIED block.
- [Kotlin's rule for literal-only expressions under `Byte` and `Short` differs between its two front ends] → Prism rejects `val b: Byte = 1 + 2`, the stricter reading; accepting it later is additive.

## Migration Plan

D14 is the plan. Rollback is per group: groups 2 to 5 are additive and revert alone; group 6 reverts as one commit.

`docs/decision-log.md` needs no new entry: D-005 and D-007 decide the numbers. Two choices here change what users write and are worth a line there if the orchestrator wants one: a literal-only expression takes its expected type (D3), and a list or string is limited to 2^31 - 1 (D9).

## Open Questions

- Whether `Int.MAX_VALUE` should come before companion objects, as compiler-known constants. Nothing here depends on it.
