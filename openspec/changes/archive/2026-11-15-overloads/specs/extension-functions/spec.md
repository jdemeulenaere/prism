# Spec Delta: extension-functions

## MODIFIED Requirements

### Requirement: Extension Declarations Are Checked
Two extensions in one file with the same receiver type constructor (`Box` for `Box<Int>` and `Box<T>`), name, context and parameter types MUST be rejected with `E4010`. So MUST an extension that could never be called: one named like a field of its receiver struct, `clone` on a `Clone` type, or a member of its receiver type (`toString` on `Int`, `isEmpty` on `List`; `standard-library`). Extensions on different receivers, with different contexts or parameter types, and an extension and a top-level function, MAY share a name.

#### Scenario: Duplicate extension rejected
- **WHEN** a file declares `fun User.greet(): String = "a"` and `fun User.greet(): Int = 1`, or `fun Box<Int>.size(): Int = 1` and `fun <T> Box<T>.size(): Int = 2` for a `struct Box<T>(val v: T)`
- **THEN** the type checker emits `E4010` for the second declaration of each pair

#### Scenario: Extension shadowed by a field rejected
- **WHEN** a file declares `struct User { val name: String }` and `fun User.name(): String = "x"`
- **THEN** the type checker emits `E4010`, saying that the field `name` always takes precedence

#### Scenario: Extension named clone on a Clone type rejected
- **WHEN** a file declares `struct User : Clone { val name: String }`, `fun User.clone(): User = User("x")` and `fun String.clone(): String = "x"`
- **THEN** the type checker emits `E4010` for each, saying that the built-in `clone()` always takes precedence

#### Scenario: Extensions named like built-in members rejected
- **WHEN** a file declares `fun Int.toString(): String = "x"`, `fun Char.toString(): String = "c"`, `fun String.length(): Int = 0` and `fun <T> List<T>.isEmpty(): Bool = true`
- **THEN** the type checker emits `E4010` for each, saying that the member of `/prism/core` always takes precedence

#### Scenario: Use before an inferred extension declaration
- **WHEN** `fun g(u: User): String { val s: String = u.size(); return s }` precedes `fun User.size() = 42`
- **THEN** the type checker emits `E4002`, exactly as when the declarations are swapped

#### Scenario: Extensions overloaded on their parameters
- **WHEN** `struct User { val name: String }`, `fun User.greet(): Int = 1`, `fun User.greet(times: Int): Int = times` and `fun User.greet(to: &User): Int = 3` are declared and `fun f(u: User, v: User): Int = u.greet() + u.greet(2) + u.greet(v)` is checked
- **THEN** the file typechecks, each call resolving to the extension its arguments fit

### Requirement: Extensions Differing Only by Context
Extensions of one receiver type constructor and name MAY coexist when their contexts differ, one of them possibly without a context. A call MUST resolve among those whose context matches a candidate of the call's context, else among those without a context. Two such extensions of one file with the same context (both none, or the same type) and parameter types MUST be `E4010`, and so MUST two top-level functions of one name and parameter types, whatever their contexts.

#### Scenario: The context chooses the extension
- **WHEN** `struct Modifier : Copy { val fraction: Double }`, `struct RowScope : Copy {}`, `struct ColumnScope : Copy {}`, `fun row(f: RowScope.() -> Unit) { f(RowScope()) }`, `fun column(f: ColumnScope.() -> Unit) { f(ColumnScope()) }`, `context(scope: RowScope) fun Modifier.weight(w: Double): Modifier = Modifier(w)`, `context(scope: ColumnScope) fun Modifier.weight(w: Double): Bool = true` and `fun use(m: Modifier) {}` are declared, and `fun f() { row { use(Modifier(0.0).weight(1.0)) }; column { val b: Bool = Modifier(0.0).weight(1.0) } }` is checked
- **THEN** the file typechecks successfully, the call in the row resolving to `RowScope`'s extension and the call in the column to `ColumnScope`'s

#### Scenario: An extension without a context is the fallback
- **WHEN** `struct Modifier : Copy { val fraction: Double }`, `struct RowScope : Copy {}`, `fun row(f: RowScope.() -> Unit) { f(RowScope()) }`, `context(scope: RowScope) fun Modifier.tag(): Int = 1` and `fun Modifier.tag(): Bool = true` are declared, and `fun f(m: Modifier) { row { val a: Int = m.tag() }; val b: Bool = m.tag() }` is checked
- **THEN** the file typechecks successfully

#### Scenario: Duplicate contexts rejected
- **WHEN** a file declares `struct Modifier : Copy {}`, `struct RowScope : Copy {}`, `context(scope: RowScope) fun Modifier.weight(): Int = 1`, `context(s: RowScope) fun Modifier.weight(): Int = 2`, `context(scope: RowScope) fun divider() {}` and `fun divider() {}`
- **THEN** the type checker emits `E4010` for the second `weight` and for the second `divider`

### Requirement: Context Extensions Resolve Layer by Layer
At each layer (the levels of type-system's "Top-Level Names Resolve by Level", the file's own extensions before its package's) that declares an extension of the call's receiver and name, the context MUST be chosen by the rule of "Extensions Differing Only by Context", and the first layer that has no extension for the call's context MUST be `E4034`, naming the contexts it declares. Several files of one layer giving a matching extension of one receiver, name, context and parameter types MUST be `E4012`.

#### Scenario: The file's own extension shadows an imported context extension
- **WHEN** `layout/scope.prism` exports `public struct Modifier : Copy { val fraction: Double }`, `public struct RowScope : Copy {}`, `public fun row(f: RowScope.() -> Unit): Unit { f(RowScope()) }` and `context(scope: RowScope) public fun Modifier.weight(w: Double): Modifier = Modifier(w)`, and a file importing `/layout/scope` declares `fun Modifier.weight(w: Double): Bool = true` and `fun f() { row { val b: Bool = Modifier(0.0).weight(1.0) } }`
- **THEN** the file typechecks successfully, the call resolving to the file's own extension

#### Scenario: Missing context names the declared contexts
- **WHEN** `struct Modifier : Copy { val fraction: Double }`, `struct RowScope : Copy {}`, `struct ColumnScope : Copy {}`, `context(scope: RowScope) fun Modifier.weight(w: Double): Modifier = Modifier(w)` and `context(scope: ColumnScope) fun Modifier.weight(w: Double): Modifier = Modifier(w)` are declared and `fun f(): Modifier = Modifier(0.0).weight(1.0)` is checked
- **THEN** the type checker emits `E4034` at the call, saying that `weight` is declared for the contexts `RowScope` and `ColumnScope` and that this position has no receiver

#### Scenario: Ambiguous imported context extensions
- **WHEN** `ui/scope.prism` exports `public struct Modifier : Copy { val fraction: Double }`, `public struct RowScope : Copy {}`, `public struct ColumnScope : Copy {}` and `public fun row(f: RowScope.() -> Unit): Unit { f(RowScope()) }`, `a/lib` and `b/lib` each import `/ui/scope` and export `context(scope: RowScope) public fun Modifier.weight(w: Double): Modifier = Modifier(w)`, and a file importing `/ui/scope`, `/a/lib` and `/b/lib` declares `fun f() { row { val m = Modifier(0.0).weight(1.0) } }`
- **THEN** the type checker emits `E4012` naming `a/lib` and `b/lib`, and the file typechecks successfully when `b/lib`'s extension is declared for the context `ColumnScope` instead

### Requirement: Extensions Resolve Through the File and Its Imports
A call `value.name(...)` MUST resolve to an extension `name` on the value's type after `&`, `&mut` and `Heap<T>` layers, in the first level of type-system's "Top-Level Names Resolve by Level" that has one accepting the call, the file's own before its package's. Several matches of one level from different files with equal parameter types MUST be `E4012` at use, naming the files, and none `E4006`. Calling an extension MUST NOT need its receiver type in scope, and that type in scope MUST NOT bring its extensions.

#### Scenario: Extension declared in another package
- **WHEN** `models` exports `public struct User { val name: String }`, package `ui` imports `/models` and declares `public fun User.shout(): String`, and `app` imports `/models` and `/ui` and calls `u.shout()` for `u: User`
- **THEN** the declaration and the call typecheck successfully, while the same call in a file that imports only `/models` reports `E4006`

#### Scenario: Calling an imported extension without importing the receiver's module
- **WHEN** `ui` also exports `public fun first(): User`, and a file that imports only `/ui` declares `fun f(): String = first().shout()`
- **THEN** the file typechecks successfully, and so does reading `first().name` in that file: neither needs `User` in scope

#### Scenario: Ambiguous imported extension
- **WHEN** `a/lib` and `b/lib` each import `/models` and export `public fun User.tag(): String`, and a file importing `/models`, `/a/lib` and `/b/lib` calls `u.tag()`
- **THEN** the type checker emits `E4012` naming `a/lib` and `b/lib`, and the file typechecks successfully when `tag` is never called or when `b/lib`'s extension is declared on another receiver type instead

#### Scenario: Own extension shadows an imported one
- **WHEN** a file imports `/models` and `/a/lib`, declares its own `fun User.tag(): Int`, and runs `val t: Int = u.tag()`
- **THEN** the file typechecks successfully, the call resolving to the file's own extension

#### Scenario: Package extension across packages rejected
- **WHEN** `ui` declares `package fun User.internal(): Int` and a file in another package that imports `/ui` calls `u.internal()`
- **THEN** the type checker emits `E4007`

#### Scenario: Private extension invisible to importers
- **WHEN** `ui` declares `fun User.secret(): Int` without a visibility modifier and a file that imports `/ui` calls `u.secret()`
- **THEN** the type checker emits `E4006`

#### Scenario: Unknown method
- **WHEN** `struct User { val name: String }` is declared and `fun f(u: User) { u.fly() }` is checked
- **THEN** the type checker emits `E4006` naming `fly` and `User`

#### Scenario: Library extensions are imported
- **WHEN** a file without imports declares `fun f(xs: &List<Int>): Bool = xs.any { x -> x > 2 }` and `fun g(n: Int): Int = n.dp.value`, and the same file then declares `import androidx.compose.ui.unit.dp`
- **THEN** `f` typechecks in both, the call resolving to the extension `any` of the default import `kotlin.collections`, and `g` is rejected with `E4006` for `dp` in the first, with help naming `import androidx.compose.ui.unit.dp`, and typechecks in the second

#### Scenario: An extension of another file of the package
- **WHEN** `shop/models.prism` declares `package shop`, `public struct Order { val price: Int }` and `package fun Order.total(): Int = price`, and `shop/api.prism` declares `package shop` and `public fun cost(o: &Order): Int = o.total()`, with no import
- **THEN** both files typecheck

#### Scenario: Importing a type does not import its extensions
- **WHEN** a file declares `import androidx.compose.runtime.MutableState` and `fun f(s: &MutableState<Int>): Int = s.value`, and the same file then declares `import androidx.compose.runtime.*` instead
- **THEN** the first is rejected with `E4006` for `value`, with help naming `import androidx.compose.runtime.value`, and the second typechecks

#### Scenario: An imported overload the file's own does not cover
- **WHEN** `models` exports `public struct User { val name: String }`, `a/lib` imports it and exports `public fun User.tag(n: Int): Int = n`, and a file importing both declares its own `fun User.tag(): Int = 0` and `fun f(u: User): Int = u.tag() + u.tag(2)`
- **THEN** the file typechecks, the first call resolving to the file's own extension and the second to `a/lib`'s
