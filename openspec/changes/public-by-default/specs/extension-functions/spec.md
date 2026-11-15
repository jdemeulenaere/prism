## MODIFIED Requirements

### Requirement: Extensions Resolve Through the File and Its Imports
A call `value.name(...)` MUST resolve to an extension `name` on the value's type after `&`, `&mut` and `Heap<T>` layers, in the first level of type-system's "Top-Level Names Resolve by Level" that has one. Several matches of one level from different files MUST be `E4012` at use, naming the files, and none `E4006`. Calling an extension MUST NOT need its receiver type in scope, and that type in scope MUST NOT bring its extensions.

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
- **WHEN** `ui` declares `private fun User.secret(): Int` and a file that imports `/ui` calls `u.secret()`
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

#### Scenario: An unmarked extension is visible to importers
- **WHEN** `ui` declares `fun User.badge(): Int = 1` without a visibility modifier, and a file of another package that imports `/models` and `/ui` declares `fun f(u: &User): Int = u.badge()`
- **THEN** the file typechecks, the call resolving to `ui::User.badge`
