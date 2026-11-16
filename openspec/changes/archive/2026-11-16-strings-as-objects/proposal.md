# Proposal: strings-as-objects

## Why

A `String` is the last value every program uses that still follows the single-owner model. It is four words that one binding owns, so a second use of a string is a move: `E5001`, `E4017` or a `.clone()` that allocates, in about a hundred fixture cases and in every port; since `classes` merged, a class's `String` property is the one place where a class still shows the old model (`classes` D7). And it counts Unicode scalar values where Kotlin counts UTF-16 units, so `length`, `s[i]` and `substring(start, pos)` do not mean what ported code assumes. [D-004](../../../docs/decision-log.md) and [D-007](../../../docs/decision-log.md) decided both: strings are immutable shared objects, stored as UTF-8 and observed as Kotlin's UTF-16.

This is the first half of stage 3 of the [memory-model migration](../../../docs/design/memory-model.md). It comes before collections because a list of strings, a map keyed by strings and the Rust bindings ([interop](../../../docs/design/interop.md) §9) all need the string's layout fixed first.

## What Changes

- **A string is one word**: a reference to an immutable object with the standard 16-byte header, then its byte length, its length in UTF-16 units and its UTF-8 bytes, in one allocation. **BREAKING** for layouts and entry points: a `String` was 32 bytes and a `String?` 40; both are 8.
- **Copying a string shares it.** A consuming use of a place of type `String` takes a reference and leaves the place usable, as for a class value. **BREAKING** (programs are accepted that were rejected): `E5001`, `E4017` and `E5005` are no longer reported for a string, nor `E4028` and `E5007` for a string a closure captures; `.clone()` on a string is accepted, redundant, and allocates nothing.
- **Kotlin's semantics. BREAKING**: `length`, `s[i]`, `substring` and the positions `indexOf` returns count UTF-16 units, where they counted Unicode scalar values; a `Char` is one UTF-16 unit, so a character outside the Basic Multilingual Plane is two `Char`s and `'🚀'` is no longer a character literal; a string may hold a lone surrogate. `==` compares units, `compareTo` (so `<` on strings) orders by unit, `hashCode()` is Kotlin's, and `===` on strings is `==`.
- **Literals are static objects** of their code unit, never freed; the empty string and `true`, `false` and `null` are static objects of the runtime. No short string lives in the word, and no hash is cached.
- **Text that is not ASCII carries its index.** A position in ASCII text is a byte offset. Other text longer than 64 units stores, after its bytes, the byte offset of every 64th unit, written when the string is made: strings stay immutable, and nothing is cached.
- **`var` fields and properties of type `String` are no longer guarded.** A write stores the new reference and releases the old one; a read shares; a shared borrow of such a field lends a share taken at that moment. **BREAKING**: the run-time error `field accessed while borrowed` is no longer raised for a string field, and the program gets Kotlin's answer.
- **A class's `String` property** gets all of the above: `val t = todo.title`, `take(todo.title)` and `return title` are accepted where they were `E4017`, a `var` property may be assigned while a callee holds what it read, and the property is one word, null until it is initialized.
- **Strings in a list, a state and an `Any`** are shared out: `take(xs[0])`, `list.add(draft.value)` and `val a: Any = name` are accepted; `a is String` and `a as String` work.
- **Composables keep strings by sharing.** A `String` parameter can be kept and is compared with `==`, the same object first; a string given to a `&String` parameter that is not durable is kept by the calling group as a share, and an equal one keeps its slot, so the callee is skipped where it ran again. `E4037` and the "moved into the composition" `E5001` no longer name a string.
- **`&String` keeps working** and is given a borrow as today; a value read through it is shared out. The library's signatures (`Text(text: &String)`) are not changed here.
- **The runtime**: strings made from UTF-8 and from UTF-16, lent to Rust as `&str` when their bytes are valid UTF-8, one allocation for a template, a concatenation and a `substring`, none when the result is one of the operands; `prism-ui` nodes and `prism-compose` hold shares instead of copies. The descriptor's text entry returns a reference (`OBJECT_LAYOUT_VERSION` 3), and the runtime table gets its string entries (`RUNTIME_TABLE_VERSION` 2).
- **`for (c in s)`** iterates the `Char`s of a string, and **`String + Any?`** appends the text form of its right operand, as in Kotlin.
- **The first string library.** Kotlin's members of `String` are members, in scope everywhere: `compareTo`, `hashCode()` and `toString()` join `length`. Kotlin's `kotlin.text` extensions are twelve small files under `/prism/text/`, imported by file ([D-013](../../../docs/decision-log.md)): `substring`, `take` and `drop`; `indexOf`, `lastIndexOf` and `contains`; `startsWith`, `endsWith` and `regionMatches`; `substringBefore` and `substringAfter`; `trim`; the `isEmpty` and `isBlank` family; `lowercase` and `uppercase`; `replace`; `repeat` and `padStart`; `getOrNull`, `first` and `last`; `toIntOrNull` and `toDoubleOrNull`; `Char.isWhitespace()`. Sixteen entries of the runtime back them; the rest is written in Prism.

Not in scope: collections as objects, maps and sets (the second half of stage 3); what needs them or interfaces (`split`, `lines`, `CharSequence`, `Comparable`, `StringBuilder` and `buildString`, `toCharArray`, the lambda-taking operators on strings); `isNullOrEmpty()` and `orEmpty()` (extensions on a nullable receiver); `Char.isDigit()`, `isLetter()` and the case of a `Char` (Unicode category tables, a decision of their own); `Regex` and `format`; string keys for `remember` and `key` and the toolkit's `String` signatures (stage 4); removing `&String` and `.clone()` from sources (stage 7's codemod); count removal (stage 5).

## Capabilities

### New Capabilities

- `strings`: what a string is and does: Kotlin's UTF-16 semantics over UTF-8 text, `Char` as a unit, positions in bounded time, the size limit, the entries for foreign code, the string library, and how scenarios written for single-owner strings read.

### Modified Capabilities

- `ownership`: a string is shared where another value would move; `clone()` of a string is a share; owning closures share strings.
- `references`: `var` string fields are not guarded and lend a share; template parts; strings given to composables are never rejected.
- `type-system`: `String + Any?` and `+=`; strings convert to `Any` and are tested and cast.
- `execution`: lengths and characters in UTF-16 units; clones; strings freed with their last reference.
- `code-generation`: the representation of `Char` and `String`, literals as static objects, glue, templates, the text entry, variable-size objects.
- `compose`: parameters that can be kept, and kept strings compared with `==`.
- `standard-library`: values crossing an external call.
- `syntax`: character literals hold one unit; surrogate escapes.
- `loops`: `for` over a string.
- `mir`: shares of strings, borrows of `var` string fields, loops over strings.
- `typed-tree`: consumed string places are shares; the iteration kind of a string loop.
- `diagnostics` (catalog rows, edited in place as its changes always are): `E2001` (a character literal of two units, a lone surrogate escape), `E4002` (the iterables of `for`, the operands of `+`), `E4017`, `E5001`, `E5005` and `E4037` (no longer about strings). No new code.

## Impact

Counted on `main` at `5c7681de` (3,378 fixture cases) with that commit's `prism`; `explicit-file-imports` merged since (`2e430ab2`, 3,343 cases), and every counted case is still there.

- **Rejected programs that become accepted**: 97 cases whose every expected error is about a string (78 for `E5001` and `E4017`, of which 55 in `ownership`; 5 for `E5005`; 8 for `E5007`; 3 for `E4028`; 3 for `E4037`), and up to a dozen more to settle when reconciling; 125 by the migration study's wider count, which gave 121. Each keeps its directory and becomes `// expect: ok` with `// run: 0` and its output. None is deleted.
- **Snapshots**: 3 of 17 `layout.snap`, about 74 of 154 `mir.snap`, 20 of 24 `elaborated-mir.snap`, about 48 of 121 `typed-tree.snap` and 4 of 13 `composed-mir.snap` belong to cases with a string. No fixture source holds a character outside the Basic Multilingual Plane, so no `stdout.snap` changes for the unit of `length`; the cases and sessions that count recompositions may show fewer.
- **Rust**: `crates/prism-runtime/src/string.rs` (770 lines and 13 tests, rewritten as a directory of six files), `word.rs`, `output.rs`, `function_value.rs`, `functions.rs`; 67 mentions of `PrismString` in 13 other files of `prism-codegen`, `prism-compose` and `prism-ui`, 24 of them in `lowering_tests.rs`; `prism-object` (the text entry, two flags, four table entries); the lexer's character tokens; `layout.rs`, `representation.rs`, `glue.rs`, `lower.rs`, `equality.rs`, `externals.rs`, `word.rs` and `link.rs` of `prism-codegen`; the 15 sites of `is_class_value()` in the type checker; `access.rs`, `comparison.rs` and `control_flow.rs` of the MIR builder; `stability.rs`, `rewrite.rs` and `restart.rs` of the compose transform.
- **Library**: four declarations in the member file and twelve small text files; one fixture that declares its own `String.compareTo`.
- **Costs** (`design.md`, "Costs in one place"; models in `measurements/`): 8 bytes per holder and a 32- or 48-byte object per short string, against 32 bytes per holder and a 16-byte buffer per owner; a copy is a count pair (0.6 ns) against a move of four words or a clone's allocation; `==` on one object is one comparison (0.4 ns); `s[i]` in text that is not ASCII is 8 to 13 ns sequential and 21 to 35 ns random at any length, against a scan from the start today.
- **Frames**: predicted equal or lighter, not measured; the records of `app_frame_timing` are the exit test of the flip and of the toolkit group.
- **Compile time**: one static object per distinct literal of a unit instead of four stores per evaluation; no string glue per unit, as today; a `String` parameter and result travel in a register. Four `compile_timing` shapes are added (`string-literals`, `string-shares`, `string-members`, `string-fields`).
- **Order**: lands before or after `numeric-tower` and `error-returns`; `design.md` D22 says what the second re-bases. It must not be applied at the same time as either: they edit the runtime's entry points too.
