# Spec Delta: type-system

## MODIFIED Requirements

### Requirement: Ambiguous Imported Names Rejected at Use
When two imports of one level ("Top-Level Names Resolve by Level") give the same name from different files and a file uses that name as a value or a type, or calls it with arguments that a function of each accepts with equal parameter types, the type checker MUST reject the use with `E4012`, naming both files. Importing both without using the name MUST be accepted. A top-level declaration of the file with the name of a star-imported or path-imported symbol MUST be accepted and tried first.

#### Scenario: Using a name exported by two imports
- **WHEN** `a/lib` exports `public fun helper(x: Int): Int`, `b/lib` exports `public fun helper(x: String): Int`, and a file importing both calls `helper("s")`; and when `b/lib` exports `public fun helper(x: Int): Int` instead and the file calls `helper(1)`
- **THEN** the first call resolves to `b/lib`'s `helper`, the only one that accepts a `String`, and for the second the type checker emits `E4012` naming `a/lib` and `b/lib`, and no other error for the call

#### Scenario: Unused colliding names accepted
- **WHEN** the same two modules are imported and `helper` is never referenced
- **THEN** the file typechecks successfully

#### Scenario: Ambiguous type name in an annotation
- **WHEN** both imported modules export `public struct User` and the file declares `fun f(u: User): Int`
- **THEN** the type checker emits `E4012` for the annotation

#### Scenario: Local declaration colliding with an import
- **WHEN** a file imports `a/lib`, which exports `public fun helper(x: Int): Int`, declares its own `fun helper(x: String): Int`, and calls `helper("s")` and `helper(1)`
- **THEN** the file typechecks successfully: the first call resolves to the local `helper`, and the second, which the local one does not accept, to `a/lib`'s

#### Scenario: Local declaration resolving an ambiguity
- **WHEN** a file imports both `a/lib` and `b/lib`, which each export `helper`, declares its own `helper`, and uses it
- **THEN** the use resolves to the local declaration and no `E4012` is reported

## ADDED Requirements

### Requirement: Functions Overload on Their Parameter Types
A file MAY declare several functions of one name when their parameter types differ: in number, or in the type of a parameter as written, a `vararg` parameter differing from a list. Parameter names, defaults, return types and a plain function's context MUST NOT tell two functions apart: such a pair MUST be `E4010`, showing both signatures. A function MUST NOT share its name with a `val` or an enum of its file.

#### Scenario: Overloads by type and by count
- **WHEN** `struct Shape { val side: Double }`, `fun area(r: Double): Double = r * r`, `fun area(s: &Shape): Double = s.side * s.side`, `fun area(w: Double, h: Double): Double = w * h` and `fun f(s: Shape): Double = area(2.0) + area(s) + area(2.0, 3.0)` are checked
- **THEN** the file typechecks, each call resolving to the function its arguments fit, `s` being lent to the second

#### Scenario: Equal parameter types rejected
- **WHEN** a file declares `fun size(x: Int): Int = x` together with `fun size(x: Int): String = "a"`, with `fun size(n: Int): Int = n`, or with `fun size(x: Int = 0): Int = x`
- **THEN** the type checker emits `E4010` for the second declaration in each, showing `size(Int)` twice

#### Scenario: A vararg beside a list
- **WHEN** `fun sum(vararg xs: Int): Int = xs.size`, `fun sum(xs: &List<Int>): Int = xs.size` and `fun f(ys: &List<Int>): Int = sum(1, 2) + sum(ys) + sum(*listOf(3))` are checked in a file importing `/prism/collections`
- **THEN** the file typechecks: elements and the spread go to the first, the list to the second

#### Scenario: A function named like a value
- **WHEN** a file declares `val limit = 3` and `fun limit(x: Int): Int = x`
- **THEN** the type checker emits `E4010` for the second declaration

### Requirement: A Struct's Constructor Is an Overload of Its Name
A function MAY share its name with a struct of its file: a call of the name MUST choose among the struct's constructor, whose parameters are its fields with their defaults, and those functions. A function whose parameter types are the fields' types, or that other files see when the struct is private, MUST be `E4010`. The name in a type position and as a companion value MUST mean what it means without the functions.

#### Scenario: A constructor among functions
- **WHEN** `struct Color : Copy { val value: Int }`, `fun Color(red: Int, green: Int, blue: Int): Color = Color(red * 65536 + green * 256 + blue)` and `fun f(): Int = Color(255).value + Color(1, 2, 3).value` are checked
- **THEN** the file typechecks, the call with one argument building the struct, also inside the function, and the call with three calling it

#### Scenario: A function with the constructor's parameter types
- **WHEN** with that struct, a file declares `fun Color(code: Int): Color = Color(code)`, or declares `public fun Color(red: Int, green: Int, blue: Int): Int = red` beside the private struct
- **THEN** the type checker emits `E4010` for the function in each, and no other error

### Requirement: Calls Choose by Shape, Then by Types
A call of an overloaded name MUST keep the candidates that accept its shape (the number of positional arguments, each argument name, a trailing lambda for a last parameter of function type, every parameter without a default filled, the number of type arguments), then those whose parameter types accept its arguments as any call accepts an argument. When none is left the call MUST be `E4004`, listing up to four candidates with what each refuses.

#### Scenario: Names and defaults choose
- **WHEN** `fun pad(all: Int): Int = 1`, `fun pad(horizontal: Int = 0, vertical: Int = 0): Int = 2`, `fun pad(start: Int = 0, top: Int = 0, end: Int = 0, bottom: Int = 0): Int = 3` and a `main` that prints `pad(8)`, `pad(8, 4)`, `pad(horizontal = 8)`, `pad(top = 4)`, `pad(1, 2, 3, 4)` and `pad()` run
- **THEN** it prints `1`, `2`, `2`, `3`, `3` and `2`

#### Scenario: No candidate accepts the call
- **WHEN** `fun area(r: Double): Double = r` and `fun area(w: Double, h: Double): Double = w` are declared and `fun f(): Double = area("x")` and `fun g(): Double = area(1.0, 2.0, 3.0)` are checked
- **THEN** the type checker emits `E4004` for each, listing `area(Double)` and `area(Double, Double)`: for `f`, that the first refuses a `String` and the second needs two arguments

#### Scenario: A name declared once keeps its messages
- **WHEN** `fun area(r: Double): Double = r` is declared alone and `fun f(): Double = area("x")` is checked
- **THEN** the type checker emits the `E4004` it emits today, `expected 'Double', found 'String'`, with no list of candidates

### Requirement: The Most Specific Candidate Wins
Among the candidates that accept a call, the one whose parameter types are each the other's, assignable to them, or met by a type parameter of the other MUST be chosen, an integer literal preferring `Int`. Ties MUST be broken, in order, by a candidate that is not generic, by the fewest parameters left to their defaults, and by having no `vararg`.

#### Scenario: A subtype before its supertype
- **WHEN** `fun show(x: Int): Int = 1`, `fun show(x: Int?): Int = 2`, `fun pass(n: Int?): Int = show(n)` and a `main` that prints `show(1)`, `pass(3)` and `show(null)` run
- **THEN** it prints `1`, `2` and `2`

#### Scenario: A function that is not generic first
- **WHEN** `fun <T> pick(x: &T): Int = 1`, `fun pick(x: &String): Int = 2` and a `main` that prints `pick("a")` and `pick(7)` run
- **THEN** it prints `2` and `1`

### Requirement: Each Argument Is Checked Once
Each argument expression MUST be checked once, whatever the number of candidates: against the parameter type that the candidates left (those of the call's shape that accept the arguments before it) agree on; otherwise alone, with no expected type, then fitted to the chosen parameter; a lambda and `null` after the choice. An error inside an argument MUST be reported once. An argument checked alone that needs its expected type MUST be `E4013`, with help saying what to write.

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

### Requirement: Lambdas Are Checked After the Choice
A lambda argument MUST take part in the choice only by its shape: its number of parameters and the types it writes for them. It MUST be checked once, against the chosen candidate's parameter. When several candidates remain and all give the lambda the same parameter types, it MUST be checked once with those types, and its result type MUST choose among them.

#### Scenario: A lambda checked against the chosen overload
- **WHEN** `fun each(n: Int, body: (Int) -> Int): Int = body(n)`, `fun each(s: &String, body: (&String) -> Int): Int = body(s)` and `fun f(): Int = each(3) { i -> i + 1 } + each("ab") { s -> s.length }` are checked
- **THEN** the file typechecks, `i` being an `Int` and `s` a `&String`

#### Scenario: The lambda's result chooses
- **WHEN** `fun twice(f: () -> Int): Int = f() * 2`, `fun twice(f: () -> Double): Double = f() * 2.0` and `fun g(): Double { val a: Int = twice { 1 }; return twice { 1.5 } }` are checked
- **THEN** the file typechecks, the first call resolving to the `Int` overload and the second to the `Double` one

#### Scenario: Written parameter types choose
- **WHEN** `fun on(f: (Int) -> Int): Int = f(1)`, `fun on(f: (&String) -> Int): Int = f("ab")` and `fun g(): Int = on { n: Int -> n + 1 } + on { s: &String -> s.length }` are checked
- **THEN** the file typechecks

### Requirement: Ambiguous Calls Are Rejected
A call that several candidates accept and none is most specific for, or whose candidates give a lambda different parameter types that it does not write, MUST be `AmbiguousOverload` (`E4041`), listing up to four of the candidates left, with help naming what to write: a named argument, a type argument, or the lambda's parameter types.

#### Scenario: No candidate is most specific
- **WHEN** `fun mix(a: Int, b: Int?): Int = 1` and `fun mix(a: Int?, b: Int): Int = 2` are declared and `fun f(): Int = mix(1, 2)` and `fun g(): Int = mix(1, null) + mix(a = null, b = 2)` are checked
- **THEN** the type checker emits `E4041` for `mix(1, 2)`, listing `mix(Int, Int?)` and `mix(Int?, Int)`, and accepts `g`

#### Scenario: A lambda whose parameter types differ
- **WHEN** `fun on(f: (Int) -> Int): Int = f(1)` and `fun on(f: (&String) -> Int): Int = f("ab")` are declared and `fun g(): Int = on { x -> 1 }` is checked
- **THEN** the type checker emits `E4041`, with help suggesting `{ x: Int -> … }`

### Requirement: The First Level That Accepts a Call Wins
The candidates of a call MUST be grouped by the level that declares them, in the order names resolve (package imports of the name, the file, its package's other files, star and path imports, default imports), a declaration that several levels give counting once, at the first. The first group holding a candidate that accepts the call's shape and argument types MUST give the call its candidates; later groups MUST NOT be consulted. A local of function type MUST hide every function of its name.

#### Scenario: The file's own overload is preferred
- **WHEN** `a/lib` exports `public fun describe(x: Int?): Int = 1`, and a file importing it declares `fun describe(x: Int?): Int = 2` and `fun f(): Int = describe(1)`
- **THEN** the call resolves to the file's own function, with no `E4012`

#### Scenario: A declaration reached at two levels is one candidate
- **WHEN** a file declares `import /prism/collections`, so that `listOf` reaches it by that import and as a default import, `enum Option<T> { Some(T), None }`, and a `main` that declares `val xs: List<Option<Int>> = listOf(Option.None, Option.Some(1))` and prints `xs.size` and `listOf("a", "bc").map { s -> s.length }.size`
- **THEN** it prints `2` and `2`: each call has one candidate, so the first argument takes its type from the expected type as for a name declared once

#### Scenario: A local function value hides the overloads
- **WHEN** `fun twice(x: Int): Int = x * 2` and `fun twice(x: Double): Double = x` are declared and `fun f(twice: (String) -> Int): Int = twice("a")` is checked
- **THEN** the file typechecks, the call calling the parameter

### Requirement: An Overloaded Name as a Value
A name that several functions share, read as a value, MUST be the function whose type is the expected function type or converts to it in place. With no expected function type, or when none or several of the functions fit it, the read MUST be `E4041`, with help saying to write the function type.

#### Scenario: The expected type selects the function
- **WHEN** `fun twice(x: Int): Int = x * 2` and `fun twice(x: Double): Double = x * 2.0` are declared and `fun f(): Int { val g: (Int) -> Int = twice; return g(2) }` and `fun h() { val k = twice }` are checked
- **THEN** `f` typechecks, `g` being the first function, and the type checker emits `E4041` for `twice` in `h`

### Requirement: Lambda Parameter Types
A lambda parameter MAY write its type (`{ x: Int -> x + 1 }`). With an expected function type, a written type MUST be the expected parameter's type, or it is `E4002` at the type. A lambda whose parameters all write their types MUST have a function type with no expected type, its result type being its body's.

#### Scenario: Typed parameters with and without an expected type
- **WHEN** `fun apply(f: (Int) -> Int): Int = f(1)` is declared and `fun a(): Int = apply { x: Int -> x + 1 }`, `fun b(): Int { val f = { x: Int, y: Int -> x + y }; return f(1, 2) }` and `fun c(): Int = apply { x: String -> 1 }` are checked
- **THEN** `a` and `b` typecheck, `f` having type `(Int, Int) -> Int`, and the type checker emits `E4002` at `String` in `c`

### Requirement: Overloads Are Inferred on Demand
An overload with an expression body and no return type MUST be chosen by its written parameter types and have its return type inferred when it is first used, whatever the order of the declarations.

#### Scenario: Use before inferred overloads
- **WHEN** `fun g(): Int = size(1) + size("ab")` precedes `fun size(n: Int) = n` and `fun size(s: &String) = s.length`
- **THEN** the file typechecks, exactly as when `g` is declared last

### Requirement: Overload Resolution Costs Its Candidates
A call of a name declared once MUST cost what it costs without overloading. A call of a name with `k` candidates MUST cost `k` tests of its shape and, for each argument the candidates disagree on, `k` type tests, besides one check of each argument; no step MUST check an argument or a lambda body once per candidate.

#### Scenario: Many calls of an overloaded name
- **WHEN** a test of `compile_timing` checks the shape `overload-sets`, one name with 16 overloads, at 256, 1,024 and 4,096 calls
- **THEN** the `type` stage grows near-linearly with the number of calls

#### Scenario: Overloaded calls nested in lambdas
- **WHEN** a test of `compile_timing` checks the shape `overload-lambdas` at 256, 1,024 and 4,096 calls, each lambda body holding another overloaded call
- **THEN** the `type` stage grows near-linearly with the number of calls

#### Scenario: Wider overload sets
- **WHEN** a test of `compile_timing` checks the shape `overload-widths`, 1,024 calls of a name with 16, 64 and 256 overloads
- **THEN** the `type` stage grows no faster than the number of overloads
