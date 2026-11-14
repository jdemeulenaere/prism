# Spec Delta: compose

## ADDED Requirements

### Requirement: Composables Are Spelled @Composable
A function, function type, lambda or getter marked `@Composable` MUST be composable exactly as one marked `compose` is. One flag reaches the type checker, the ABI, the compose transform and every dump, so a file MUST compile to the same code, with the same group keys, and print the same dumps in either spelling. `E4008` MUST name `@Composable`.

#### Scenario: A screen written with Kotlin's annotation
- **WHEN** a program declares `@Composable fun Greeting(name: &State<String>) { println("Hello ${name.value}") }`, `@Composable fun Frame(content: @Composable () -> Unit) { println("frame"); content() }` and `@Composable fun Screen(name: &State<String>) { Frame { Greeting(name) } }`, and `main` composes `Screen` in a composition, writes `"Grace"` to the state holding `"Ada"` and prints what `recompose` returns
- **THEN** stdout is `frame`, `Hello Ada`, `Hello Grace` and `true`, and the exit status is 0 under `--check-allocations`: only `Greeting` runs again

#### Scenario: The two spellings compile alike
- **WHEN** two files differ only in spelling, one written with `@Composable fun`, `@Composable () -> Unit`, `@Composable RowScope.() -> Unit` and `Boolean`, the other with `compose fun`, `compose () -> Unit`, `compose RowScope.() -> Unit` and `Bool`
- **THEN** their ABI hashes are equal, and `prism dump-typed-tree`, `prism dump-mir` and `prism dump-mir --composed` print the same text for both

#### Scenario: A composable called outside a composable context
- **WHEN** `@Composable fun A() { }` and `fun f() { A() }` are checked
- **THEN** the type checker emits `E4008` at `A()`, saying that a composable function is called inside a `@Composable` function or lambda, with help saying to mark the caller `@Composable`

### Requirement: Composable Getters
A `val` extension property's getter MAY be marked `@Composable` (`val Theme.accent: Int @Composable get() = ...`). Its body MUST be a composable context, and a read of the property MUST be a composable call: `E4008` outside a composable context, and inside one a call with a group of its own, as a call of a composable function returning a value.

#### Scenario: A composable getter remembers
- **WHEN** a program declares `struct Theme : Copy { val base: Int }`, `val Theme.accent: Int @Composable get() = remember { println("computed"); base * 2 }`, `@Composable fun Show(theme: Theme, tick: &State<Int>) { val accent = theme.accent; println("$accent ${tick.value}") }`, and `main` composes `Show(Theme(21), tick)`, writes `tick` and recomposes
- **THEN** stdout is `computed`, `42 0`, `42 1` and `true`: the getter's remembered value is kept by the read's group

#### Scenario: A composable getter read outside a composable rejected
- **WHEN** `struct Theme : Copy { val base: Int }`, `val Theme.accent: Int @Composable get() = base` and `fun f(t: Theme): Int = t.accent` are checked
- **THEN** the type checker emits `E4008` at `t.accent`

### Requirement: Lambdas Marked @Composable
A lambda written `@Composable { ... }` MUST be composable whatever is expected of it. With no expected type its type is `@Composable () -> R`, `R` being its body's type; against a composable function type it is checked as an unmarked lambda is; against a function type that is not composable it MUST be a type mismatch, as a composable function value is.

#### Scenario: A lambda marked composable without an expected type
- **WHEN** `@Composable fun Item() { }` and `@Composable fun Screen() { val content = @Composable { Item() }; content() }` are checked
- **THEN** the file typechecks: `content` has the type `@Composable () -> Unit`, and its body may call `Item`

#### Scenario: A lambda marked composable where a plain function is expected
- **WHEN** `fun later(f: () -> Unit) { }` and `fun g() { later(@Composable { }) }` are checked
- **THEN** the type checker emits `E4004`, naming the types `() -> Unit` and `@Composable () -> Unit`
