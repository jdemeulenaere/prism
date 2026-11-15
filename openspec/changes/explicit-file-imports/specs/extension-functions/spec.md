## MODIFIED Requirements

### Requirement: Extensions Resolve Through the File and Its Imports
A call `value.name(...)` MUST resolve to an extension `name` on the value's type after `&`, `&mut` and `Heap<T>` layers, declared in the file or exported by a direct import, a library file's included (`standard-library`, "Library Names Are Imported"): the file's own extensions MUST be tried first, and the imports' only when none of the file's own accepts the call (type-system, "The First Level That Accepts a Call Wins"). Imported matches from several files with equal parameter types MUST be `E4012` at use, naming their modules, and none `E4006`. Calling an imported extension MUST NOT need an import of its receiver type's module.

#### Scenario: Extension declared in another package
- **WHEN** `models` exports `public struct User { val name: String }`, package `ui` imports `/models` and declares `public fun User.shout(): String`, and `app` imports `/models` and `/ui` and calls `u.shout()` for `u: User`
- **THEN** the declaration and the call typecheck successfully, while the same call in a file that imports only `/models` reports `E4006`

#### Scenario: Calling an imported extension without importing the receiver's module
- **WHEN** `ui` also exports `public fun first(): User`, and a file that imports only `/ui` declares `fun f(): String = first().shout()`
- **THEN** the file typechecks successfully, without `E4014`, while reading `first().name` in that file reports `E4014`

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

#### Scenario: An extension of another file of the package
- **WHEN** `shop/models.prism` declares `package shop` and `package struct Order { val price: Int }`, `shop/text.prism` declares `package shop`, `import models` and `package fun Order.label(): String = "order"`, and `shop/main.prism`, of the same package, calls `Order(1).label()` after `import models` alone, then after `import models` and `import text`
- **THEN** the first is rejected with `E4006` for `label`, and the second typechecks: an extension of a file of the same directory is imported like any other

#### Scenario: Importing a type does not import its extensions
- **WHEN** a file declares `import /prism/compose/ui/dp`, `import /prism/compose/ui/modifier` and `fun f(): Modifier = Modifier.padding(4.dp)`
- **THEN** the type checker emits `E4006` for `padding`, with help naming `import /prism/compose/layout/padding`: the file of a type brings the extensions it declares, and no other file's

#### Scenario: Library extensions are imported
- **WHEN** a file declaring `import /prism/collections/any` declares `fun f(xs: &List<Int>): Bool = xs.any { x -> x > 2 }`, and the same declaration is checked in a file without imports
- **THEN** the first typechecks, the call resolving to the extension `any` of `/prism/collections/any`, and the second is rejected with `E4006` for `any`, with help naming `import /prism/collections/any`

#### Scenario: An imported overload the file's own does not cover
- **WHEN** `models` exports `public struct User { val name: String }`, `a/lib` imports it and exports `public fun User.tag(n: Int): Int = n`, and a file importing both declares its own `fun User.tag(): Int = 0` and `fun f(u: User): Int = u.tag() + u.tag(2)`
- **THEN** the file typechecks, the first call resolving to the file's own extension and the second to `a/lib`'s

### Requirement: Extension Receiver Types Follow Type Annotations
The receiver type of an extension MUST follow the rules of type annotations (`E4007`, `E4012`, `E4014`).

#### Scenario: Receiver type from an unimported module
- **WHEN** `shop/api` exports `public fun first(): Order`, where `Order` is declared in `shop/models`, and a file that imports only `/shop/api` declares `fun Order.total(): Int = 0`
- **THEN** the type checker emits `E4014` at the receiver type, naming `import /shop/models`

### Requirement: Context Extensions Resolve Layer by Layer
At each layer (the file's own extensions, then the imports') that declares an extension of the call's receiver and name, the context MUST be chosen by the rule of "Extensions Differing Only by Context", and the first layer that has no extension for the call's context MUST be `E4034`, naming the contexts it declares. Several imports giving a matching extension of equal parameter types MUST be `E4012`.

#### Scenario: The file's own extension shadows an imported context extension
- **WHEN** `layout/scope.prism` exports `public struct Modifier : Copy { val fraction: Double }`, `public struct RowScope : Copy {}`, `public fun row(f: RowScope.() -> Unit): Unit { f(RowScope()) }` and `context(scope: RowScope) public fun Modifier.weight(w: Double): Modifier = Modifier(w)`, and a file importing `/layout/scope` declares `fun Modifier.weight(w: Double): Bool = true` and `fun f() { row { val b: Bool = Modifier(0.0).weight(1.0) } }`
- **THEN** the file typechecks successfully, the call resolving to the file's own extension

#### Scenario: Missing context names the declared contexts
- **WHEN** `struct Modifier : Copy { val fraction: Double }`, `struct RowScope : Copy {}`, `struct ColumnScope : Copy {}`, `context(scope: RowScope) fun Modifier.weight(w: Double): Modifier = Modifier(w)` and `context(scope: ColumnScope) fun Modifier.weight(w: Double): Modifier = Modifier(w)` are declared and `fun f(): Modifier = Modifier(0.0).weight(1.0)` is checked
- **THEN** the type checker emits `E4034` at the call, saying that `weight` is declared for the contexts `RowScope` and `ColumnScope` and that this position has no receiver

#### Scenario: Ambiguous imported context extensions
- **WHEN** `ui/scope.prism` exports `public struct Modifier : Copy { val fraction: Double }`, `public struct RowScope : Copy {}`, `public struct ColumnScope : Copy {}` and `public fun row(f: RowScope.() -> Unit): Unit { f(RowScope()) }`, `a/lib` and `b/lib` each import `/ui/scope` and export `context(scope: RowScope) public fun Modifier.weight(w: Double): Modifier = Modifier(w)`, and a file importing `/ui/scope`, `/a/lib` and `/b/lib` declares `fun f() { row { val m = Modifier(0.0).weight(1.0) } }`
- **THEN** the type checker emits `E4012` naming `a/lib` and `b/lib`, and the file typechecks successfully when `b/lib`'s extension is declared for the context `ColumnScope` instead
