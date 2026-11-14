# Spec Delta: type-system

## MODIFIED Requirements

### Requirement: Static Type Inference and Assignment Compatibility
The type checker MUST infer types for unannotated `val` and `var` bindings, enforce strict numeric typing without implicit coercion, and verify assignment compatibility for references, nullable types, and struct fields. The floating-point type is `Double`, which a type annotation MAY also write `Float`; every diagnostic, dump and ABI MUST name it `Double`.

#### Scenario: Primitive type inference
- **WHEN** `val x = 42`, `val c = 'a'`, or `val b = true` is declared without an explicit type annotation
- **THEN** the type checker infers `Int`, `Char`, and `Boolean` respectively

#### Scenario: Mismatched type assignment rejected
- **WHEN** a variable declared as `Int` is assigned an expression of type `String`
- **THEN** the type checker rejects the assignment with a type mismatch error (`E4002`)

#### Scenario: Implicit numeric widening prohibited
- **WHEN** an arithmetic operation mixes numeric types (e.g. `val x: Double = 1 + 2.0`)
- **THEN** the type checker rejects the operation with a type mismatch error (`E4002`)

#### Scenario: Diagnostics name the floating-point type Double
- **WHEN** `fun f(x: Float, y: Double) { x(1); y(2) }` is checked
- **THEN** the type checker emits `E4004` twice, each saying `type 'Double' cannot be called as a function`: the alias `Float` is the same type, and no message calls it `Float`

#### Scenario: Ordering comparison needs Int, Double or Char
- **WHEN** `<`, `<=`, `>` or `>=` compares two `Int`s, two `Double`s or two `Char`s, it has type `Bool`; when it compares two `Bool`s (`false < true`), two `String`s, values of different types (`1 < 2.0`), or any other type, and no `compareTo` operator function of the left operand's type applies (`operators`)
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

### Requirement: Composable Function Types Keep Their Compose Flag
A function type written with `@Composable` or with the `compose` prefix MUST denote a composable function type wherever it is used, the same type in both spellings, and one written without either MUST denote a non-composable one. A closure checked against a composable function type MUST be checked in a composable context, and composable and non-composable function types MUST NOT be assignable to each other.

#### Scenario: Composable content lambda may call composables
- **WHEN** checking `compose fun Item() { }`, `compose fun Column(content: compose () -> Unit) { content() }` and `compose fun Screen() { Column { Item() } }`
- **THEN** the program typechecks without errors

#### Scenario: Composable function type is not a plain function type
- **WHEN** checking `fun later(f: () -> Unit) { }` and `compose fun P(content: compose () -> Unit) { later(content) }`
- **THEN** the type checker reports an argument type mismatch (`E4004`) because the compose flags differ, naming the argument's type `@Composable () -> Unit`

#### Scenario: The two spellings name one type
- **WHEN** checking `@Composable fun Item() { }`, `@Composable fun Column(content: @Composable () -> Unit) { content() }`, `compose fun Row(content: compose () -> Unit) { Column(content) }` and `@Composable fun Screen() { Row { Item() } }`
- **THEN** the program typechecks without errors: a `compose () -> Unit` is passed where a `@Composable () -> Unit` is expected

## ADDED Requirements

### Requirement: Boolean Names the Boolean Type
The boolean type MUST be named `Boolean`, as in Kotlin, and `Bool` MUST name the same type. Every diagnostic, dump and ABI text MUST print it `Boolean`, whichever name the source wrote. `Boolean` MUST be reserved as the other built-in type names are: a type parameter named `Boolean` is `E4010`.

#### Scenario: Boolean and Bool are one type
- **WHEN** `fun f(a: Boolean): Bool = a`, `fun g(xs: &List<Boolean>): &List<Bool> = xs` and `fun h(): Boolean { val b: Bool = true; return !b }` are checked
- **THEN** the file typechecks without errors

#### Scenario: Diagnostics name the boolean type Boolean
- **WHEN** `fun f(x: Bool, y: Boolean) { x(1); y(2) }` is checked
- **THEN** the type checker emits `E4004` twice, each saying `type 'Boolean' cannot be called as a function`: no message calls the type `Bool`

#### Scenario: Boolean as a type parameter name rejected
- **WHEN** `fun <Boolean> f(x: Int): Int = x` is checked
- **THEN** the type checker emits `E4010`, saying that the type parameter would hide the built-in type `Boolean`

### Requirement: Const Values Hold Constant Expressions
A `const val` MUST have the type `Int`, `Double`, `Boolean`, `Char` or `String`, and its initializer MUST be a constant expression: a literal other than `null`, a string template whose parts are constant expressions, the name of a `const val` of the file or of an import, or `-`, `!`, an arithmetic, comparison, equality or logical operator applied to constant expressions. Anything else MUST be rejected with `E4038`. In every other respect a `const val` MUST be a top-level `val`.

#### Scenario: Constant initializers
- **WHEN** `private const val Me = "You"`, `const val MaxNameLength = 30`, `const val Half = MaxNameLength / 2 - 1`, `const val Wide = Half > 10 && !false`, `const val Label = "$Me: $MaxNameLength"` and `const val Initial: Char = 'a'` are checked
- **THEN** the file typechecks, with the types `String`, `Int`, `Int`, `Boolean`, `String` and `Char`

#### Scenario: A constant of another file
- **WHEN** `app/config.prism` declares `public const val Limit: Int = 30` and `public val Loaded: Int = 1`, and `app/main.prism` imports `/app/config` and declares `const val Twice = Limit * 2` and `const val Wrong = Loaded + 1`
- **THEN** `prism check app/main.prism` accepts `Twice` and reports `E4038` for `Wrong`, saying that `Loaded` is not a `const val`

#### Scenario: An initializer that is not constant rejected
- **WHEN** `fun compute(): Int = 1`, `val plain = 1`, `const val A = compute()`, `const val B = plain`, `const val C = "abc".length` and `const val D = if (true) 1 else 2` are checked
- **THEN** the type checker emits `E4038` for each of the four constants, at the part of its initializer that is not constant

#### Scenario: A constant of another type rejected
- **WHEN** `struct P : Copy { val x: Int }`, `const val A: Int? = 1`, `const val B = P(1)` and `const val C: List<Int> = listOf()` are checked
- **THEN** the type checker emits `E4038` for each of the three, naming the types a constant may have

### Requirement: Increment and Decrement Typing
`x++`, `++x`, `x--` and `--x` MUST change their target by one, as `x += 1` and `x -= 1` do and under every rule of compound assignment (a writable target, evaluated once, written through a setter or a `set` operator where it has one), for a target of type `Int`, and by `1.0` for `Double`. Any other target type MUST be `E4002`, with help naming the two types. The expression MUST have the target's type: a postfix one is the target's value before the change, a prefix one its value after.

#### Scenario: Increments typecheck
- **WHEN** `struct Counter { var count: Int }` is declared and a body of `fun f(c: &Counter, xs: &mut List<Int>, i: Int)` runs `var n = 0; n++; ++n; n--; --n`, `var d = 1.5; d++; --d`, `c.count++` and `xs[i]--`
- **THEN** the body typechecks without errors

#### Scenario: An increment has its target's type
- **WHEN** `struct Counter { var count: Int }`, `fun next(c: &Counter): Int = c.count++`, `fun f(): Double { var d = 0.5; return ++d }` and `fun g(xs: &mut List<Int>, i: Int): Int = --xs[i]` are checked
- **THEN** the file typechecks without errors

#### Scenario: Increment of an immutable target rejected
- **WHEN** `struct P { val x: Int }` is declared and a body of `fun f(p: P)` runs `val n = 1; n++` or `p.x--`
- **THEN** the type checker emits `E4003` for each, as it does for `n += 1` and `p.x -= 1`

#### Scenario: Increment of another type rejected
- **WHEN** `struct V : Copy { val x: Int }` and `operator fun V.plus(k: Int): V = V(x + k)` are declared and a body runs `var s = "a"; s++`, `var b = true; b--`, `var m: Int? = 1; m++` or `var v = V(1); v++`
- **THEN** the type checker emits `E4002` for each, saying that `++` and `--` apply to `Int` and `Double`; `plus` is not called

### Requirement: An Increment Used for Its Value Reads a Variable
When the value of an increment is used, its target MUST be a variable, a field path from one, or an element of one, whose indices are then evaluated once: the target is read and written in two steps. A computed target, as in `make().count++`, MUST be `E4003`, with help saying to hold the target in a local first. An increment whose value is discarded MUST take any target `+=` takes.

#### Scenario: The value of an increment of a computed target rejected
- **WHEN** `struct Counter { var count: Int }` and `fun make(): Counter = Counter(0)` are declared and `fun f(): Int = make().count++` and `fun g() { make().count++ }` are checked
- **THEN** the type checker emits `E4003` for `f`, with help saying to hold `make()` in a local, and accepts `g`
