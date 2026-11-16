## ADDED Requirements

### Requirement: The Number Types
`Byte`, `Short`, `Int`, `Long`, `Float` and `Double` MUST be six distinct built-in types, in scope in every file, whose names no declaration may take (`E4010`). A value of one MUST NOT be accepted where another is expected (`E4002`, `E4004` at an argument), and the diagnostic MUST carry help naming the conversion to write (`n.toLong()`).

#### Scenario: Six distinct number types
- **WHEN** `fun f(a: Byte, b: Short, c: Int, d: Long, e: Float, g: Double) {}` is checked, and a file declares `struct Long { val n: Int }`
- **THEN** the first typechecks, and the second is rejected with `E4010`

#### Scenario: No implicit conversion between number types
- **WHEN** `fun wide(l: Long) {}` and `fun f(n: Int, x: Float) { val l: Long = n; val d: Double = x; wide(n); val m: Long = n * 2 }` are checked
- **THEN** the type checker emits `E4002` for each declaration and `E4004` for the call, with help naming `n.toLong()`, `x.toDouble()`, `n.toLong()` and `(n * 2).toLong()`

### Requirement: The Number Types Are Scalars
Wherever these specifications give a rule for the scalars `Int` and `Double` (being `Copy`, `toString()`, the text form of a template part or of a printed argument, equality, a value passed by copy, a `const val`, `++` and `--`), the rule MUST hold for `Byte`, `Short`, `Long` and `Float` too.

#### Scenario: Every number type has the scalars' members
- **WHEN** `fun f(a: Byte, b: Short, c: Long, d: Float): String { val copy = c; println(a); println(d); return "$a $b $c $d" + a.toString() + b.toString() + c.toString() + d.toString() + (c == copy).toString() }` is checked
- **THEN** the file typechecks, and `c` is still usable after `copy` is made

### Requirement: Integer Literals Take the Expected Integer Type
An integer literal without a suffix MUST have the expected type when that is `Byte`, `Short`, `Int` or `Long`, also under `?`, and its value fits; otherwise `Int` when it fits 32 bits, else `Long`. A `-` applied to the literal, directly or through other `-`s, MUST be part of the value that is checked and typed, as Kotlin folds it into the literal. A literal ending in `L` MUST be a `Long`.

#### Scenario: Literals typed by their value
- **WHEN** `fun f() { val a = 2147483647; val b = 2147483648; val c = 0xFFFFFFFF; val d = -2147483648; val e = 1L }` is checked
- **THEN** `a` and `d` have type `Int`, and `b`, `c` and `e` have type `Long`

#### Scenario: Literals typed by what is expected
- **WHEN** `fun wide(l: Long) {}` and `fun f() { val a: Long = 1; val b: Byte = -128; val c: Short = 32767; val d: Long? = 0; wide(5) }` are checked
- **THEN** the file typechecks

#### Scenario: A negated negative literal
- **WHEN** a program prints `-(-2147483648)` and declares `val b: Byte = -(-(-128))` and prints it, under `--check-allocations`
- **THEN** it prints `2147483648`, a `Long`, and `-128`

#### Scenario: A literal that does not fit its expected type
- **WHEN** `fun f() { val a: Byte = 128; val b: Int = 2147483648; val c: Int = 0xFFFFFFFF; val d: Short = 1L }` is checked
- **THEN** the type checker emits `E4002` for each declaration

### Requirement: Literal-Only Expressions Widen to an Expected Long
An expression made only of unsuffixed integer literals, parentheses, unary `-` and `+`, and binary `+`, `-`, `*`, `/` and `%`, other than a single literal or its negation, MUST be typed as without an expected type: each literal on its own, each operation by "Arithmetic on Number Types". Where a `Long` is expected, an `Int` result MUST then be widened to a `Long`, as in Kotlin, which computes it in `Int`. No operator MUST pass an expected type to a literal operand.

#### Scenario: Arithmetic of literals under an expected Long
- **WHEN** a program declares `val year: Long = 24 * 60 * 60 * 1000 * 365`, `val big: Long = 3000000000 * 2 + 1` and `val small = 24 * 60 * 60 * 1000 * 365` and prints the three, and `fun wide(l: Long): Long = l` printing `wide(2147483647 + 1)`, under `--check-allocations`
- **THEN** it prints `1471228928`, `6000000001`, `1471228928` and `-2147483648`: the `Int` products wrap before they are widened, and a literal over 32 bits makes a `Long` product

#### Scenario: The expected type stops at a name or a bit function
- **WHEN** `fun f(n: Int) { val a: Long = n + 1; val b: Long = 1 shl 40 }` is checked
- **THEN** the type checker emits `E4002` for each: `n + 1` and `1 shl 40` are `Int`s

#### Scenario: Literals under an expected Byte
- **WHEN** `fun f() { val b: Byte = 1 + 2 }` is checked
- **THEN** the type checker emits `E4002`: `1 + 2` is an `Int`

### Requirement: Floating-Point Literals
A literal with a fraction or an exponent MUST be a `Double`, and a literal ending in `f` or `F` a `Float`, whatever type is expected: neither MUST adapt to the other, and an integer literal MUST NOT be accepted where a `Float` or a `Double` is expected.

#### Scenario: Floating-point literals do not adapt
- **WHEN** `fun f() { val a = 1.5; val b = 1.5f; val c = 1f }` and `fun g() { val d: Float = 1.5; val e: Double = 1.5f; val h: Double = 1; val k: Float = 1 }` are checked
- **THEN** `a` is a `Double` and `b` and `c` are `Float`s, and the type checker emits `E4002` for each declaration of `g`

### Requirement: Arithmetic on Number Types
`+`, `-`, `*`, `/` and `%` MUST apply to any two numbers. `Byte`, `Short` and `Int` rank as `Int`, below `Long`, then `Float`, then `Double`; the result MUST have the higher rank of the two operands, the other operand being converted to it. Unary `-` and `+` MUST give the operand's rank.

#### Scenario: Results of mixed arithmetic
- **WHEN** `fun f(b: Byte, s: Short, i: Int, l: Long, x: Float, d: Double) { val a: Int = b + b; val c: Int = s * i; val e: Long = i + l; val g: Float = l * x; val h: Double = i / d; val k: Double = x - d; val m: Int = -b; val n: Long = -l }` is checked
- **THEN** the file typechecks

#### Scenario: A mixed result given to the narrower type
- **WHEN** `fun f(i: Int, l: Long, x: Float) { val a: Int = i + l; val b: Long = l * x }` is checked
- **THEN** the type checker emits `E4002` for each declaration

#### Scenario: Numbers do not mix with other types
- **WHEN** `fun f(i: Int) { val a = i + "a"; val b = i + true; val c = i * 'c' }` is checked
- **THEN** the type checker emits `E4002` for each

### Requirement: Numbers Are Ordered Across Types and Equal Within One
`<`, `<=`, `>` and `>=` MUST accept any two numbers, compared at the higher rank of "Arithmetic on Number Types". `==` and `!=` MUST need both operands of one number type (`E4002` otherwise), where an unsuffixed integer literal takes the other operand's integer type when its value fits; the literal of a `when` branch takes its subject's type likewise.

#### Scenario: Ordering across number types
- **WHEN** `fun f(i: Int, l: Long, d: Double, b: Byte): Boolean = i < l && l <= d && b > 1.5f && 1 < 2.0` is checked
- **THEN** the file typechecks

#### Scenario: Equality needs one number type
- **WHEN** `fun f(i: Int, l: Long): Boolean = i == l`, `fun g(l: Long): Boolean = l == 0 && 0 != l` and `fun h(l: Long): Int = when (l) { 0 -> 1, else -> 2 }` are checked
- **THEN** the type checker emits `E4002` for `f`, saying that `==` cannot be applied to `Int` and `Long`, and accepts `g` and `h`

### Requirement: Number Conversions Are Members
Every integer type MUST have `toByte()`, `toShort()`, `toInt()`, `toLong()`, `toFloat()` and `toDouble()`, and `Float` and `Double` MUST have `toInt()`, `toLong()`, `toFloat()` and `toDouble()`: without parameters, returning the named type, read through `&`, `&mut` and `Heap<T>` layers, and needing no import. `toByte()` and `toShort()` on a `Float` or a `Double` MUST be `E4006`.

#### Scenario: Converting between number types
- **WHEN** `fun f(i: Int, l: Long, d: Double, x: Float, b: Byte): Long = i.toLong() + l.toInt() + d.toLong() + x.toInt() + b.toShort() + i.toInt()` and `fun g(r: &Long): Float = r.toFloat()` are checked
- **THEN** the file typechecks

#### Scenario: No narrowing conversion of a floating-point number
- **WHEN** `fun f(d: Double): Byte = d.toByte()` is checked
- **THEN** the type checker emits `E4006` for `toByte`, with help naming `d.toInt().toByte()`

### Requirement: Bit Functions
`Int` and `Long` MUST have `shl`, `shr` and `ushr`, taking an `Int` count, `and`, `or` and `xor`, taking the receiver's type, and `inv()`, each returning the receiver's type; `Boolean` MUST have `and`, `or` and `xor`. A call written infix MUST be checked as the method call it stands for. On `Byte`, `Short`, `Float` and `Double` these MUST be `E4006`.

#### Scenario: Bit functions on Int, Long and Bool
- **WHEN** `fun f(i: Int, l: Long, p: Boolean, q: Boolean): Long = (i shl 2 or 1).toLong() + (l ushr i) + l.inv() + (l and 0xFF) + (if (p xor q) 1 else 0)` is checked
- **THEN** the file typechecks

#### Scenario: A shift count is an Int
- **WHEN** `fun f(i: Int, l: Long) { val a = i shl l; val b = i and l }` is checked
- **THEN** the type checker emits `E4004` for each argument, naming the expected `Int`

#### Scenario: No bit functions on the small or floating-point types
- **WHEN** `fun f(b: Byte, d: Double) { val a = b shl 1; val c = d and d }` is checked
- **THEN** the type checker emits `E4006` for `shl` and for `and`

### Requirement: Characters Convert Through Their Code
`Char` MUST have the property `code`, an `Int`, and `Int` MUST have `toChar()`. `Char + Int` and `Char - Int` MUST have type `Char`, and `Char - Char` type `Int`. No other arithmetic MUST mix a `Char` with a number, and a `Char` MUST NOT be accepted as a number (`E4002`).

#### Scenario: Character codes and arithmetic
- **WHEN** `fun digit(c: Char): Int = c - '0'`, `fun next(c: Char): Char = c + 1` and `fun shift(c: Char): Char = (c.code + 1).toChar()` are checked
- **THEN** the file typechecks

#### Scenario: A number plus a character rejected
- **WHEN** `fun f(c: Char) { val a = 1 + c; val b = c * 2; val d: Int = c }` is checked
- **THEN** the type checker emits `E4002` for each declaration

### Requirement: Sizes and Indices Are Ints
The index of `xs[i]` and of `s[i]`, the indices `insert` and `removeAt` take, and the bounds of a range MUST be `Int`s: a value of another number type MUST be rejected (`E4002`, `E4004` at an argument) with help naming `toInt()`. `size`, `length`, `indexOf` and the variable of a `for` over a range MUST have type `Int`.

#### Scenario: A Long index rejected
- **WHEN** `fun f(xs: &List<Int>, l: Long): Int = xs[l]` and `fun g(l: Long) { for (i in 0L..<l) {} }` are checked
- **THEN** the type checker emits `E4002` for the index, with help naming `l.toInt()`, and `E4002` for each bound of the range

## MODIFIED Requirements

### Requirement: Static Type Inference and Assignment Compatibility
The type checker MUST infer types for unannotated `val` and `var` bindings, enforce strict numeric typing without implicit coercion, and verify assignment compatibility for references, nullable types, and struct fields. `Float` and `Double` are two types, each named as it is written.

#### Scenario: Primitive type inference
- **WHEN** `val x = 42`, `val c = 'a'`, or `val b = true` is declared without an explicit type annotation
- **THEN** the type checker infers `Int`, `Char`, and `Boolean` respectively

#### Scenario: Mismatched type assignment rejected
- **WHEN** a variable declared as `Int` is assigned an expression of type `String`
- **THEN** the type checker rejects the assignment with a type mismatch error (`E4002`)

#### Scenario: Implicit numeric widening prohibited
- **WHEN** a number of one type is given where another is expected (`val x: Float = 1`, `val y: Float = 1 + 2.0`, `val z: Long = n` for `n: Int`)
- **THEN** the type checker rejects it with a type mismatch error (`E4002`), while the mixed operations themselves (`2.0 + 1`, `1 < 2.0`) typecheck ("Arithmetic on Number Types")

#### Scenario: Diagnostics name the floating-point type Double
- **WHEN** `fun f(x: Float, y: Double) { x(1); y(2) }` is checked
- **THEN** the type checker emits `E4004` twice, saying `type 'Float' cannot be called as a function` and `type 'Double' cannot be called as a function`: each type is named as it is written

#### Scenario: Ordering comparison needs Int, Double or Char
- **WHEN** `<`, `<=`, `>` or `>=` compares two numbers, of one type or of two (`1 < 2.0`), or two `Char`s, it has type `Boolean`; when it compares two `Boolean`s (`false < true`), two `String`s, a number with a `Char` (`1 < 'a'`), or any other type, and no `compareTo` operator function of the left operand's type applies (`operators`)
- **THEN** the type checker rejects it with `E4002` through `OperatorMismatch`, whose message names the operator and both operand types (`operator '<' cannot be applied to 'Boolean' and 'Boolean'`) and whose help names the accepted types, rather than a mismatch between two identical types

#### Scenario: Reassignment to immutable val rejected
- **WHEN** code attempts to reassign to a variable declared with `val`
- **THEN** the type checker emits an immutability violation error (`E4003`)

#### Scenario: Struct field mutability validation
- **WHEN** code attempts to assign to a struct field declared with `val`, through any path, or assigns a `var` field of a value held by a `val` binding or reached through a shared `&` borrow
- **THEN** the type checker emits an immutability violation error (`E4003`) for the `val` field, and accepts the `var` field (references, "Var Fields Are Writable Through Any Path")

#### Scenario: Mutability of nested field places
- **WHEN** code assigns to a field path such as `o.user.name = "x"` or takes `&mut o.user.name`
- **THEN** the last field must be `var`, whatever the root and the hops before it (a `val` field, a shared `&` borrow, a list element or a box), and the type checker emits `E4003` when it is a `val` field; replacing the root itself (`*r = v`) still needs every reference layer to be `&mut`

#### Scenario: Reference and borrow compatibility
- **WHEN** passing an argument to a parameter expecting `&T` or `&mut T`
- **THEN** a `&T` parameter accepts a matching borrow (with `&mut T` coercible to `&T`) or a `T`, which is borrowed implicitly; a `&mut T` parameter requires a `&mut` borrow, written explicitly unless the argument already is one; and taking `&mut` on an immutable `val` binding is rejected

#### Scenario: Borrowed constructor values match annotated references
- **WHEN** a value built by a constructor (`val u = User("a")` or `val c = Color.Red`) is borrowed and passed to a parameter `&User`, `&mut User` or `&Color`
- **THEN** the borrow matches: `&T` accepts `&U` and `&mut T` accepts `&mut U` only when `U` and `T` are the same type, since a reference cannot change the representation of the value it points at

#### Scenario: Error types absorb borrows and safe navigation
- **WHEN** the operand of `&`, `&mut` or a safe navigation `?.` already has an error
- **THEN** the result has the error type, and no follow-on mismatch such as `found '&mut <error>'` is reported

#### Scenario: Nullable type compatibility
- **WHEN** `null` is assigned to a variable of type `T?`
- **THEN** the assignment succeeds; whereas assigning `null` to non-nullable `T` emits `E4002`

#### Scenario: Safe navigation and Elvis operator evaluation
- **WHEN** accessing a field via safe navigation `opt?.field` on `T?` or coalescing via `opt ?: default`
- **THEN** `opt?.field` evaluates to `FieldType?` and `opt ?: default` evaluates to `T` when `default` is of type `T`

#### Scenario: Elvis right side is always checked
- **WHEN** `left ?: right` is evaluated and `left` is not nullable
- **THEN** `right` is still typechecked (an unresolved name emits `E4001`, an incompatible type emits `E4002`), and the expression has the type of `left`

#### Scenario: Nullable types never nest
- **WHEN** a safe navigation reads a nullable field through a nullable value (`b?.a` where `a: A?`), so the chain `b?.a?.name` continues
- **THEN** the result is `A?`, not `A??`, and the chain resolves `name` against `A` to give `String?`

#### Scenario: Indexing expression evaluation
- **WHEN** indexing into a `List` or a `String`, `target[index]`
- **THEN** `index` must evaluate to `Int` and the expression produces the element type (or emits `E4002` if incompatible); indexing any other type calls its `get` operator function, whose parameters type the indices (`operators`)

### Requirement: Compound Assignment Typing
`t op= v` MUST typecheck as `t = t op v` with `t` written once. The target MUST be writable under the rules for `=` (`E4003` otherwise). The operator MUST apply to the target's type and the value's type: built in for two numbers whose operator's result has the target's type, and for `String` with `String` for `+=` only, else through an operator function (`operators`). Otherwise the type checker MUST report `E4002`, with help naming the operand types the operator accepts.

#### Scenario: Compound assignment of numbers and strings
- **WHEN** a body runs `var n = 1; n += 2; n -= 1; n *= 3; n /= 2; n %= 2`, `var d = 1.5; d += 0.5; d %= 1.0` and `var s = "a"; s += "b"`
- **THEN** the body typechecks successfully

#### Scenario: Compound assignment through fields and references
- **WHEN** `struct Counter { var count: Int }` and `mut fun Counter.bump() { count += 1; this.count *= 2 }` are declared, and `fun f(r: &mut Int, c: &mut Counter, k: &Int) { *r += k; c.count -= 1 }` is checked
- **THEN** the file typechecks successfully, and the value `k` is read through its reference

#### Scenario: Compound assignment to an immutable target rejected
- **WHEN** `struct P { val x: Int; var y: Int }` is declared and a body of `fun f(r: &Int, q: P)` runs `val n = 1; n += 1`, `var p = P(1, 2); p.x += 1`, `q.y += 1` or `*r += 1`
- **THEN** the type checker emits `E4003` for each but `q.y += 1`, as it does for `=`: `y` is a `var` field, writable through any path, the `val` parameter `q` included (references, "Var Fields Are Writable Through Any Path")

#### Scenario: Compound operator not applicable rejected
- **WHEN** a body of `fun f(a: Int?)` runs `var n = 1; n += "a"`, `var s = "a"; s -= "b"`, `var m = a; m += 1`, `var x = 1; x += 1.0` or `var b = true; b += true`
- **THEN** the type checker emits `E4002` for each, with help saying which operand types the operator accepts; `var m: Int? = 1; m += 1` typechecks, `m` being narrowed by its initializer ("Facts About Var Locals")

#### Scenario: Compound assignment does not consume its value
- **WHEN** `fun take(s: String) {}` is declared and `fun f(t: String) { var s = "a"; s += t; take(t) }` is checked
- **THEN** the file passes `prism check`, because `+=` reads `t` in place

#### Scenario: Compound assignment across number types
- **WHEN** a body runs `var l = 0L; l += 1; var d = 0.5; d *= 2; var x = 1f; x -= l`, and another runs `var b: Byte = 1; b += 1` or `var i = 0; i += 1L`
- **THEN** the first typechecks, and the type checker emits `E4002` for `b += 1`, whose sum is an `Int`, and for `i += 1L`, whose sum is a `Long`

### Requirement: The Most Specific Candidate Wins
Among the candidates that accept a call, the one whose parameter types are each the other's, assignable to them, or met by a type parameter of the other MUST be chosen, an integer literal expression preferring `Int`, then `Long`: a single literal is accepted by an integer type its value fits, and an expression of several literals by the type it has ("Literal-Only Expressions Widen to an Expected Long") or by `Long` for an `Int`. Ties MUST be broken, in order, by a candidate that is not generic, by the fewest parameters left to their defaults, and by having no `vararg`.

#### Scenario: A subtype before its supertype
- **WHEN** `fun show(x: Int): Int = 1`, `fun show(x: Int?): Int = 2`, `fun pass(n: Int?): Int = show(n)` and a `main` that prints `show(1)`, `pass(3)` and `show(null)` run
- **THEN** it prints `1`, `2` and `2`

#### Scenario: A function that is not generic first
- **WHEN** `fun <T> pick(x: &T): Int = 1`, `fun pick(x: &String): Int = 2` and a `main` that prints `pick("a")` and `pick(7)` run
- **THEN** it prints `2` and `1`

#### Scenario: An integer literal among overloads
- **WHEN** `fun f(x: Long): Int = 1`, `fun f(x: Int): Int = 2`, `fun g(x: Long): Int = 3`, `fun g(x: String): Int = 4`, `fun h(x: Int): Int = 5`, `fun h(x: Long): Int = 6` and a `main` that prints `f(1)`, `g(1)`, `g(2 * 3)`, `h(3000000000)` and `f(1L)` run
- **THEN** it prints `2`, `3`, `3`, `6` and `1`

#### Scenario: Several literals among overloads
- **WHEN** `fun h(x: Int): Int = 1`, `fun h(x: Long): Int = 2`, `fun k(x: Byte): Int = 3`, `fun k(x: Any): Int = 4`, `fun s(x: Short): Int = 5`, `fun s(x: Long): Int = 6` and a `main` that prints `h(1 + 2)`, `h(3000000000 + 1)`, `k(1 + 2)`, `k(3)` and `s(1 + 2)` run
- **THEN** it prints `1`, `2`, `4`, `3` and `6`

### Requirement: Each Argument Is Checked Once
Each argument expression MUST be checked once, whatever the number of candidates: against the parameter type that the candidates left (those of the call's shape that accept the arguments before it) agree on; otherwise alone, with no expected type, then fitted to the chosen parameter; a lambda, `null` and an integer literal expression after the choice. An error inside an argument MUST be reported once. An argument checked alone that needs its expected type MUST be `E4013`, with help saying what to write.

#### Scenario: An error in an argument is reported once
- **WHEN** `fun log(x: Int, tag: String): Int = 1` and `fun log(x: Double, tag: String): Int = 2` are declared and `fun f(): Int = log(1, missing)` is checked
- **THEN** the type checker emits `E4001` for `missing` exactly once, and no other error

#### Scenario: An agreed parameter gives its expected type
- **WHEN** `enum Option<T> { Some(T), None }`, `fun put(o: Option<Int>, at: Int): Int = 1` and `fun put(o: Option<Int>, at: String): Int = 2` are declared and `fun f(): Int = put(Option.None, 1) + put(Option.None, "a")` is checked
- **THEN** the file typechecks: both candidates give the first argument the type `Option<Int>`, against which it is checked

#### Scenario: An argument alone needs its type written
- **WHEN** with that `Option`, `fun take(o: Option<Int>): Int = 1` and `fun take(n: Int): Int = 2` are declared and `fun f(): Int = take(Option.None)` and `fun g(): Int = take(Option.Some(1)) + take(2)` are checked
- **THEN** the type checker emits `E4013` for `Option.None` in `f`, with help saying that the overloads of `take` give this argument no single type and suggesting a typed `val`, and accepts `g`

#### Scenario: Arguments are checked the same number of times
- **WHEN** a test of the type checker checks one call with four arguments against one function, and against that function among sixteen overloads
- **THEN** the checker builds the same expression nodes for the arguments in both, each argument expression having been checked once

### Requirement: A Struct May Have a Companion Value
A top-level `val` MAY have the name of a struct declared in the same file, as that struct's companion value. The name MUST then mean the struct in a type position and the struct's constructor as the callee of a call. Anywhere else in a value position, as a receiver or before `.field` included, it MUST mean the value.

#### Scenario: A companion value and its struct
- **WHEN** a file declares `struct Color : Copy { val argb: Long }`, `struct Colors : Copy { val Red: Color }`, `val Color: Colors = Colors(Red = Color(0xFFFF0000))` and `fun pick(c: Color): Long = c.argb`, and `fun main() { println(pick(Color.Red)); println(pick(Color(7))) }` runs
- **THEN** it prints `4294901760` and `7`: `Color` is the struct in `c: Color`, the constructor in `Color(7)`, and the value in `Color.Red`

#### Scenario: An extension called on a companion value
- **WHEN** a file declares `struct Gap : Copy { val size: Int }`, `struct Gaps : Copy { val None: Gap }`, `val Gap: Gaps = Gaps(Gap(0))` and `fun Gaps.of(size: Int): Gap = Gap(size)`, and `fun main() { println(Gap.of(8).size) }` runs
- **THEN** it prints `8`
