# Proposal: numeric-tower

## Why

[D-005](../../../docs/decision-log.md) and [D-007](../../../docs/decision-log.md) give Prism Kotlin's numbers: this is packet 3 of [`docs/design/surface.md`](../../../docs/design/surface.md) §8. Today `Int` is 64 bits and ends the program on overflow, `Float` is a second name of `Double`, there is no `Long`, `Short` or `Byte`, mixing an `Int` with a `Double` is an error, and there are no bit operations. A port of Kotlin code therefore changes every hash function (`31 * h + c` relies on wrapping), every `Long` identifier and timestamp, every `0.5f`, every `x shl 2` and every `n * 1.5`.

The width of `Int` is the one flip of the surface that cannot be additive: it changes layouts, entry-point signatures and what programs print. It lands in stage 1, before stage 2 adds some 200 fixtures, so that those are written once.

## What Changes

- **Six number types**: `Byte` (8 bits), `Short` (16), `Int` (32), `Long` (64), `Float` (binary32) and `Double` (binary64). **BREAKING**: `Int` was 64 bits, and `Float` was an alias of `Double`.
- **Integer arithmetic wraps.** `+`, `-`, `*` and unary `-` keep the low bits, as in Kotlin; the smallest value divided by `-1` is itself. **BREAKING**: the runtime error `integer overflow` no longer exists. `/` and `%` by zero stay today's located runtime error `division by zero`, for every integer type; it is the error that becomes Kotlin's `ArithmeticException` (`/ by zero`) when the error mechanism lands.
- **Kotlin's literals**: an integer literal is an `Int`, a `Long` when it does not fit an `Int`, or the expected integer type when it fits that; `L` marks a `Long` and `f` or `F` a `Float`; a decimal is a `Double`. Hexadecimal, binary and `_` are unchanged. An expression made only of integer literals takes the expected type as its literals do (`val day: Long = 24 * 60 * 60 * 1000`).
- **No implicit conversion**, as today, and the conversions to ask for one: `toByte()`, `toShort()`, `toInt()`, `toLong()`, `toFloat()`, `toDouble()` on every number type (not `toByte()` and `toShort()` on `Float` and `Double`), `Int.toChar()` and `Char.code`.
- **Mixed operands through Kotlin's overloaded operators**: `Int + Long` is a `Long`, `Int * Double` a `Double`, `Byte + Byte` an `Int`; ordering operators compare any two numbers. **BREAKING**: `1 + 2.0` and `1 < 2.0` were errors. `==` still needs one type on both sides.
- **Bit functions**, infix and as calls: `shl`, `shr`, `ushr`, `and`, `or`, `xor` and `inv()` on `Int` and `Long`, and `and`, `or`, `xor` on `Boolean`.
- **Characters**: `Char.code`, `Int.toChar()`, `Char + Int`, `Char - Int` and `Char - Char`.
- **Sizes and indices are Kotlin's `Int`**: `size`, `length`, indices, ranges and `for` over a range stay `Int`, now 32 bits. A list or a string that would pass 2,147,483,647 elements or bytes raises `out of memory`.
- **The library's 64-bit words are `Long`**: composers, compositions, scopes, group keys, change words, observation records, node and handler ids and `Color.argb`. **BREAKING** for code written against `/prism/composer` (`fun Child(k: Int)` becomes `k: Long`).
- **Entry points of the runtimes**: an `external fun` passes an `Int` as 32 bits and a `Long` as 64, so each Rust entry point takes the width of what it means (ids and keys 64 bits, pixels, codes and counts 32), and the `#[repr(C)]` mirrors of library structs follow the new layouts.
- **The existing overflow scenarios keep their names and assert wrapping** at 32 bits; the one in a library helper is replaced by a division by zero in a library module.

Not in scope: unsigned types; `Int.MAX_VALUE` and the other companion constants (with companion objects, packet 8); `LongRange`, `CharRange` and progressions, `kotlin.math`, `String + Any?` and string-to-number conversions (`stdlib-core`); `Char` as a UTF-16 unit (stage 3); the toolkit's `Float` parameters and `Dp` over a `Float` (`toolkit-as-compose`); `infix fun` declarations and `inc`/`dec` operator functions (packet 13).

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `syntax`: literal suffixes, the largest literal, infix calls of the bit functions.
- `type-system`: the six number types, literal typing, mixed arithmetic and comparison, conversions, bit functions, character codes, compound assignment across number types.
- `execution`: wrapping arithmetic at each width, division by zero, conversions, `Float` arithmetic and text form, bit operations, the size limit of lists and strings, runtime errors located in library code.
- `code-generation`: scalar representations, the layouts and signatures that hold an `Int`, externals passing `Int` as 32 bits, composer and change words.
- `collections`: `sumOf` wraps.
- `loops`: the largest `Int` a range ends at.
- `standard-library`: the number members of the core module, the composer word's type.
- `compose`: the protocol's words are `Long`.
- `mir`: number constants with their types, conversions and bit operations as rvalues, composer arguments as `Long`.
- `typed-tree`: literals with their number type, conversions of mixed operands.
- `ui`: `Color.argb` as a `Long`, `Constraints.Infinity`, the out-of-range scenarios.
- `diagnostics` (catalog rows, edited in place as its changes always are): `E2001` (suffixes, the largest literal), `E4002` (number mismatches name the conversion). No new code.

## Impact

What the flip invalidates, counted on 2026-11-14 over 2,786 fixture cases:

- 7 fixtures expecting `integer overflow` on stderr, and 13 fixture sources holding a literal over 32 bits (the 7 included); 1 library literal (`Constraints.Infinity`).
- 15 `layout.snap` files, of which those holding an `Int` field change; at most 20 `stdout.snap` files printing a value over 2^31, of which 9 are expected to change (the other 11 print 64-bit group keys).
- 10 fixture sources that write `Float` for `Double`; 4 fixtures expecting `E4002` for mixed operands that are now accepted.
- 51 fixture sources importing `/prism/composer`, of which those that annotate a composer or scope as `Int`; 13 `composed-mir.snap` files showing composer and change words.
- 71 of the 105 entry points of `prism-runtime`, `prism-compose` and `prism-ui` take or return a 64-bit integer; those whose parameter is a pixel, a code or a count become 32 bits. 11 `#[repr(C)]` mirrors in `prism-ui`, and the payload offsets of `ModifierElement`.
- Rust tests that assert 64-bit integers in IR or run compiled code with `i64` arguments: `lowering_tests.rs` (46 mentions), `run_cli_tests.rs` (21), `prism-compose`'s `tests.rs` (43), `prism-ui`'s `test_support.rs` (26).

Code: `crates/prism-lexer` (suffixes), `crates/prism-ast` and `crates/prism-parser` (literal kinds, infix calls), `crates/prism-typed-tree` (types, conversions), `crates/prism-typechecker` (literals, the operator table, the catalog), `crates/prism-mir` (constants, conversions, bit operators), `crates/prism-compose-transform` (words as `Long`), `crates/prism-codegen` (representations, layouts, lowering), `crates/prism-runtime`, `crates/prism-compose` and `crates/prism-ui` (entry points, mirrors, text of `Float`), `library/` (members, words, `Color`).

Compile time: a literal is typed in constant time from its expected type, an operator by one table lookup; a literal-only expression is tested once at its root. Wrapping removes the overflow branch of every `+`, `-` and `*`, so the `lower` and `clif` stages get cheaper. Three `compile_timing` shapes are added.

It must not be applied at the same time as `packages-and-imports`: both edit every library file.
