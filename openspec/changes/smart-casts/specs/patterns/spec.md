# Spec Delta: patterns

## MODIFIED Requirements

### Requirement: Nullable Subjects Match Patterns of Their Payload
For a subject of type `T?`, `null` MUST match `null`, and a constructor pattern, a variant name or a literal of `T` MUST match a non-null subject whose payload matches it, so `null` together with patterns covering `T` covers `T?`. For a subject of type `(&T)?` or `(&mut T)?`, they MUST match the payload's referent, binding with the mode of that borrow ("Binding Modes Follow the Subject's Type"). A binding binds the whole `T?`, except as "A Binding After a Null Branch Binds the Payload" says.

#### Scenario: Nullable enum subject
- **WHEN** `enum Shape { Circle(Double), Square(Double) }` is declared and `fun f(s: Shape?): Double = when (s) { null -> 0.0; Shape.Circle(val r) -> r; Shape.Square(val d) -> d }` is checked
- **THEN** the file typechecks and is exhaustive

#### Scenario: Variant names over a nullable enum
- **WHEN** `enum Color { Red, Green }` is declared and `fun f(c: Color?): Int = when (c) { null -> 0; Red -> 1; Color.Green -> 2 }` is checked
- **THEN** the file typechecks and is exhaustive

#### Scenario: A nullable borrow subject
- **WHEN** `struct Tree { var value: Int, var left: Heap<Tree>? }` and `enum Color { Red, Blue(Int) }` are declared and `fun depth(t: (&Tree)?): Int = when (t) { null -> 0; Tree(_, val l) -> 1 + depth(l) }`, `fun bump(t: (&mut Tree)?) { when (t) { null -> {}; Tree(val v, val l) -> { *v += 1; bump(l) } } }` and `fun code(c: (&Color)?): Int = when (c) { null -> 0; Red -> 1; Color.Blue(val n) -> n }` are run
- **THEN** each typechecks and is exhaustive, `l` having type `&Heap<Tree>?` in `depth` and `&mut Heap<Tree>?` in `bump`, and the program runs, reading and writing the trees through the borrows

#### Scenario: Nullable payload
- **WHEN** `enum Slot { Of(Int?) }` is declared and `fun f(s: Slot): Int = when (s) { Slot.Of(null) -> 0; Slot.Of(1) -> 1; Slot.Of(val n) -> 2 }` is checked
- **THEN** the file typechecks and is exhaustive, `n` having type `Int?`

## ADDED Requirements

### Requirement: A Binding After a Null Branch Binds the Payload
In a `when` over a subject of type `T?`, a binding at the top of a branch (`val v ->`, `var v ->`) that follows an unguarded branch whose only pattern is `null` MUST bind the payload, with type `T` and the mode the subject gives a `T`, and MUST cover every non-null value. A binding nested in another pattern MUST keep binding its part as it is.

#### Scenario: A binding after null
- **WHEN** `fun find(): String? = null` and `fun f(): Int = when (find()) { null -> 0; val s -> s.length }` are checked
- **THEN** the file typechecks and is exhaustive, `s` having type `String`

#### Scenario: A binding before null, or after a guarded null
- **WHEN** with that `find`, `fun g(): Int = when (find()) { val s -> s.length }` or `fun h(c: Boolean): Int = when (find()) { null if c -> 0; val s -> s.length }` is checked
- **THEN** the type checker emits `E4006` for `s.length` in each, `s` having type `String?`

#### Scenario: A nested binding keeps its part
- **WHEN** `enum Slot { Of(Int?) }` is declared and `fun f(s: Slot): Int = when (s) { Slot.Of(null) -> 0; Slot.Of(val n) -> n + 1 }` is checked
- **THEN** the type checker emits `E4002` for `n + 1`, `n` having type `Int?`

### Requirement: When Branches Give Facts
In a `when` whose subject is a stable path of type `T?` (`type-system`, "Stable Paths"), a branch after an unguarded `null` branch MUST see the subject non-null, and a branch whose patterns all match only non-null values (constructor and variant patterns, literals other than `null`, ranges) MUST see it non-null in its guard and body. A guard's facts MUST hold in its branch's body. The branch conditions of a `when` without a subject MUST give facts as an `if` chain does.

#### Scenario: The subject after a null branch
- **WHEN** `fun f(s: String?): Int = when (s) { null -> 0; else -> s.length }` and `fun g(s: String?): Int = when (s) { null -> 0; "a" -> 1; else -> s.length }` are checked
- **THEN** both typecheck, `s` being a `String` in the branches after `null`

#### Scenario: A pattern that matches only non-null values
- **WHEN** `enum Shape { Dot, Line(Int) }`, `fun name(s: &Shape): Int = 1` and `fun f(s: Shape?): Int = when (s) { Shape.Line(val n) -> n + name(s); Shape.Dot -> name(s); null -> 0 }` are checked
- **THEN** the file typechecks, `s` being a `Shape` in the first two branches

#### Scenario: A guard's facts
- **WHEN** `fun f(n: Int, s: String?): Int = when (n) { 0 if s != null -> s.length; else -> 0 }` is checked
- **THEN** the file typechecks

#### Scenario: A when without a subject
- **WHEN** `fun f(a: String?, b: String?): Int = when { a == null -> 0; b == null -> a.length; else -> a.length + b.length }` is checked
- **THEN** the file typechecks: each branch sees what the conditions before it give when false

#### Scenario: A when that leaves a fact
- **WHEN** `fun f(s: String?): Int { when (s) { null -> return 0; else -> {} }; return s.length }` is checked
- **THEN** the file typechecks

### Requirement: Guards and Later Patterns Are Checked as Operands
A guard MUST be checked as the right operand of `&&` is, and each pattern or condition of a branch after its first as the right operand of `||` is, a condition seeing what those before it give when false: what they assign MUST be seen by the branches that follow, and what they learn MUST hold nowhere else. A branch MUST learn of its subject only what held where the subject was read, since the branches may test a copy of it.

#### Scenario: A guard that assigns
- **WHEN** `fun clear(s: &mut String?): Boolean { *s = null; return false }` and `fun f(a: String?, x: Int): Int { var s = a; if (s == null) return 0; return when (x) { 5 if clear(&mut s) -> 0; else -> s.length } }` are checked
- **THEN** the type checker emits `E4006` for `s.length`: the guard may have run before the branch after it

#### Scenario: A guard that assigns the subject
- **WHEN** `fun clear(n: &mut Int?): Boolean { *n = null; return false }`, `fun take(n: Int): Int = n` and `fun f(a: Int?): Int { var n = a; return when (n) { 5 if clear(&mut n) -> 0; null -> -1; else -> take(n) } }` are checked
- **THEN** the type checker emits `E4004` for `n` in `take(n)`: the branches tested the value `n` held before the guard ran

#### Scenario: A pattern after the first
- **WHEN** `fun take(n: Int): Int = n` and `fun f(n: Int?, x: Int): Int = when (x) { 1, (n ?: return 0) -> take(n); else -> 1 }` are checked
- **THEN** the type checker emits `E4004` for `n` in `take(n)`: the second pattern is not evaluated when the first matches

#### Scenario: A condition after the first
- **WHEN** `fun f(s: String?): Int = when { s == null, s.length == 0 -> 0; else -> s.length }` and a `main` that prints `f(null)`, `f("")` and `f("abc")` run with `--check-allocations`, and `fun g(s: String?, c: Boolean): Int = when { c, (s != null || return 0) -> s.length; else -> 1 }` is checked
- **THEN** the first prints `0`, `0` and `3`, the second condition seeing `s` non-null, and the second reports `E4006` for `s.length`

### Requirement: A When May Declare Its Subject
`when (val x = e)` MUST evaluate `e` once into a `val` local `x`, whose written type, if any, `e` is checked against, and match the branches against `x`. `x` MUST be visible in the patterns' guards and in the branch bodies and nowhere after the `when`, and it is a stable path that the branches narrow. `e` is in a consuming position, as a local's initializer is.

#### Scenario: A declared subject is narrowed
- **WHEN** `fun find(): String? = null` and `fun f(): Int = when (val s = find()) { null -> 0; else -> s.length }` are checked
- **THEN** the file typechecks and is exhaustive

#### Scenario: A declared subject is scoped to its when
- **WHEN** with that `find`, `fun f(): Int { val n = when (val s = find()) { null -> 0; else -> 1 }; return s.length }` is checked
- **THEN** the type checker emits `E4001` for `s`

#### Scenario: A declared subject with a type
- **WHEN** `fun f(): Int = when (val n: Int? = 1) { null -> 0; else -> n + 1 }` and `fun g(): Int = when (val n: Int = "a") { else -> n }` are checked
- **THEN** the first typechecks and the second reports `E4002` for `"a"`
