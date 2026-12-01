# Extension Functions Specification

## Purpose
The extension functions specification defines methods in Prism, which are extension functions only: how they are declared on any type in any file, how a call `value.name(...)` resolves statically through the file's own declarations and its imports, how names resolve inside an extension body, which extension declarations are rejected, and how calls on nullable receivers work. How the receiver is borrowed or moved at the call site is in the `references` and `ownership` specs.

## Requirements

### Requirement: Extension Functions Are the Only Methods
A method MUST be declared as an extension function `fun T.name(...)` on a struct, enum or built-in type, in any file, with the usual visibility modifiers, and MUST be called as `value.name(...)` with the receiver's static type choosing the extension. Its parameters, defaults, named arguments and `compose` flag MUST be checked as for a function. An extension is not a value: reading `value.name` without calling it MUST be rejected with `E4006`.

#### Scenario: Extension on a user type
- **WHEN** `struct User { val name: String }` and `public fun User.greet(): String = "Hi " + name` are declared and `fun f(u: User): String = u.greet()` is checked
- **THEN** the call resolves statically to the extension and has type `String`, and `name` in its body reads `this.name`

#### Scenario: Extension on a built-in type
- **WHEN** a file declares `fun Int.squared(): Int = this * this` and `fun Range.size(): Int = end - start`, and `fun f(): Int = 3.squared() + (0..<5).size()` is checked
- **THEN** the file typechecks successfully, and each call has type `Int`

#### Scenario: Extension on an enum
- **WHEN** `enum Color { Red, Green }` and `fun Color.next(): Color = Color.Green` are declared and `fun f(c: Color): Color = c.next()` is checked
- **THEN** the file typechecks successfully

#### Scenario: Same name on different receivers
- **WHEN** a file declares `struct User { val id: Int }`, `struct Team { val id: Int }`, `fun User.describe(): String = "user"`, `fun Team.describe(): Int = 1` and `fun describe(): Bool = true`, and `fun f(u: User, t: Team) { val a: String = u.describe(); val b: Int = t.describe(); val c: Bool = describe() }`
- **THEN** the file typechecks successfully, each call resolving to its own declaration

#### Scenario: Extension arguments are checked like a function's
- **WHEN** `fun User.greet(greeting: String = "Hi", mark: String = "!"): String` is declared and a body of `fun f(u: User)` runs `u.greet()`, `u.greet(mark = "?")` and `u.greet(1)`
- **THEN** the type checker accepts the first two calls and emits `E4004` for `u.greet(1)`

#### Scenario: Composable extension called outside a composable
- **WHEN** `compose fun User.Avatar()` is declared and `fun f(u: User) { u.Avatar() }` is checked
- **THEN** the type checker emits `E4008`

#### Scenario: An extension is not a value
- **WHEN** `fun User.greet(): String` is declared and `fun f(u: User) { val g = u.greet }` is checked
- **THEN** the type checker emits `E4006`, with help suggesting the call `u.greet()`

### Requirement: Members Take Precedence Over Extensions
A call `value.name(...)` MUST invoke a field `name` of the receiver's struct. Failing that, the built-in `clone()` of a `Clone` receiver or `unbox()` of a `Heap<T>` behind its references. Failing that, a member `name` of its type (`standard-library`, "Intrinsic Extensions Are Members"), such as a scalar's `toString()`, whatever extensions are visible; a member property (`length`, `size`, `indices`) counts as a field. Then a receiver function value `name`, and only then an extension.

#### Scenario: A field wins over an extension
- **WHEN** a file declares `struct Button { val onClick: () -> String }` and `fun Button.onClick(): Int = 1`, and `fun f(b: Button) { val s: String = b.onClick() }`
- **THEN** the type checker emits `E4010` for the extension and nothing for `f`, because the call invokes the field

#### Scenario: A built-in toString wins over an extension
- **WHEN** a file declares `fun Int.toString(): String = "x"` and `fun f(n: Int): String = n.toString()`
- **THEN** the type checker emits `E4010` for the extension and nothing for `f`, whose call is the member `toString()` of `/prism/core`, `prism/core::Int.toString`

#### Scenario: The built-in unbox wins over an extension on the contents
- **WHEN** a file declares `struct Gift { val n: Int }`, `fun Gift.unbox(): Int = n`, `fun f(h: Heap<Gift>): Gift = h.unbox()` and `fun g(h: Heap<Gift>): Int { val r: &Gift = &h; return r.unbox() }`
- **THEN** the file typechecks: the call in `f` is the built-in `unbox()` of the box, and the call in `g` is the extension, on the borrowed contents

### Requirement: Only Visible Fields Count
Wherever a field takes part in resolving a name (a call `value.name(...)`, a property read, a bare name in an extension body), only a field visible in that file MUST count. An extension function or extension property named like a field of its receiver struct MUST be `E4010` only when that field is visible in the extension's file. A hidden field MUST NOT shadow a member, extension or outer binding of its name.

#### Scenario: An extension named like a hidden field
- **WHEN** `bank/account.prism` exports `public struct Account { private val id: Int, val owner: String }` and `public fun open(id: Int): Account = Account(id, "ann")`, and a file importing `/bank/account` and `/prism/core` declares `fun Account.id(): Int = 42` and `fun main() { println(open(7).id()) }`, and runs with `--check-allocations`
- **THEN** the file typechecks and stdout is `42`: the private field `id` is not visible there, so the call resolves to the file's own extension

#### Scenario: An extension named like a visible field is still rejected
- **WHEN** a file declares `struct Account { private val id: Int }` and `fun Account.id(): Int = 1`
- **THEN** the type checker emits `E4010` for the extension, saying that the field `id` always takes precedence in this file

#### Scenario: A hidden field does not shadow an outer name
- **WHEN** `lib/box.prism` exports `public struct Box : Copy { private val size: Int }` and `public fun box(): Box = Box(3)`, and a file importing `/lib/box` declares `val size: Int = 10` and `fun Box.twice(): Int = size * 2`
- **THEN** the file typechecks, and `size` in `twice` reads the file's top-level value

### Requirement: Receiver Function Values Come Before Extensions
A call `value.name(...)` that finds no member MUST, when the innermost local or parameter named `name` has a function type with a receiver whose receiver type is `value`'s type after its `&`, `&mut` and `Heap<T>` layers, call that value with `value` as its receiver (`type-system`, "Calling Function Values With a Receiver"). A local of any other type MUST be skipped, so extensions are found as before.

#### Scenario: A receiver function value wins over an extension
- **WHEN** a file declares `struct Scope : Copy {}`, `fun Scope.render(): Bool = true`, `fun f(s: Scope, render: Scope.() -> Int): Int = s.render()` and `fun g(s: Scope, render: (&Scope) -> Int): Bool = s.render()`
- **THEN** the file typechecks: the call in `f` calls the parameter `render`, and the call in `g` the extension, since a plain function type is not called in method form

### Requirement: The Receiver in Extension Bodies
Inside an extension body, `this` MUST be the receiver, a `val` binding of type `&T` in a `fun`, `&mut T` in a `mut fun` and `T` in a `consuming fun`, in scope in the body and in parameter defaults. A bare name that is not a local or parameter MUST resolve to `this.name` when the receiver's struct has that field, and, when called, to `this.name(...)` when an extension on the receiver type matches, before top-level declarations and imports. `this` elsewhere MUST be `E4001`.

#### Scenario: The type of this in each mode
- **WHEN** `struct User { var name: String }` is declared, and `fun User.me(): &User = this`, `mut fun User.reset() { this.name = "" }`, `fun User.bad() { this.name = "" }` and `consuming fun User.take(): User = this` are checked
- **THEN** the type checker accepts `me`, `reset`, `bad` and `take`: `name` is a `var` field, writable through the shared `this` of `bad` (references, "Var Fields Are Writable Through Any Path"); a `mut fun` call on `this` in `bad` would still be `E4003`, because `this` is a shared borrow there

#### Scenario: Fields through implicit this
- **WHEN** `struct User { var name: String }` is declared, and `mut fun User.rename(n: String) { name = n }`, `fun User.label(name: String): String = name + this.name` and `fun User.clear() { name = "" }` are checked
- **THEN** the type checker accepts `rename` (assigning `this.name`), `label` (where the parameter `name` shadows the field) and `clear`, which assigns the `var` field through its shared `this`

#### Scenario: A receiver field shadows a top-level declaration
- **WHEN** a file declares `val id = "global"`, `struct User { val id: Int }` and `fun User.key(): Int = id`
- **THEN** the file typechecks successfully, because `id` in the body is the field

#### Scenario: A receiver field through implicit this
- **WHEN** `struct User { val name: String, var nick: String }` and `mut fun String.clear()` are declared, and `mut fun User.tidy() { nick.clear() }` and `mut fun User.wipe() { name.clear() }` are checked
- **THEN** the type checker accepts `tidy` and emits `E4003` for `wipe`, naming the field `this.name` rather than a binding `name`

#### Scenario: Calling another extension on the implicit receiver
- **WHEN** `fun User.greet(): String = "Hi"` and `fun User.shout(): String = greet() + "!"` are declared
- **THEN** the file typechecks successfully, and `greet()` calls `this.greet()`

#### Scenario: A default value may read the receiver
- **WHEN** `struct User { val name: String }` and `fun User.greet(to: &String = name): String = "Hi " + to` are declared and `fun f(u: User): String = u.greet()` is checked
- **THEN** the file typechecks successfully

#### Scenario: this outside an extension
- **WHEN** `fun f() { val t = this }` is checked
- **THEN** the type checker emits `E4001`, saying that `this` is only available in an extension function or a lambda with a receiver

### Requirement: The Receiver in Lambdas With a Receiver
Inside a lambda with a receiver, `this` MUST be the lambda's receiver (`type-system`, "Lambdas With a Receiver"), and a bare name MUST resolve through it as through an extension's receiver. `this` outside both an extension body and a lambda with a receiver MUST be `E4001`, saying that `this` is only available in an extension function or a lambda with a receiver.

#### Scenario: Implicit this in a lambda with a receiver
- **WHEN** `struct Builder { var items: List<String> }`, `mut fun Builder.add(s: String) { items.add(s) }` and `fun build(f: mut Builder.() -> Unit): Int { var b = Builder(listOf()); b.f(); return b.items.size }` are declared, and `fun g(): Int = build { add("a"); add("b"); items.add("c") }` is checked
- **THEN** the file typechecks successfully: `add("a")` calls `this.add("a")` with a mutable reborrow of the lambda's receiver, and `items` reads `this.items`

### Requirement: Extension Declarations Are Checked
Two extensions of one file with the same receiver type constructor (`Box` for `Box<Int>` and `Box<T>`), name, context and parameter types MUST be `E4010`. So MUST an extension that could never be called: one named like a field of its receiver struct, `clone` on a `Clone` type, or a member of its receiver type (`toString` on `Int`, `isEmpty` on `List`; `standard-library`). Extensions differing in receiver, context or parameter types, and an extension and a top-level function, MAY share a name.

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

### Requirement: Extension Receiver Types Follow Type Annotations
The receiver type of an extension MUST follow the rules of type annotations (`E4007`, `E4012`, `E4014`).

#### Scenario: Receiver type from an unimported module
- **WHEN** `shop/api` exports `public fun first(): Order`, where `Order` is declared in `shop/models`, and a file that imports only `/shop/api` declares `fun Order.total(): Int = 0`
- **THEN** the type checker emits `E4014` at the receiver type, naming `import /shop/models`

### Requirement: Safe-Navigation Calls
`value?.name(...)` MUST call the extension on the receiver when it is not `null` and give `null` otherwise, with the extension's return type made nullable (never nested). A chain of `?.` field accesses over a place (`t?.lead`) MUST be accepted as such a receiver. A `.` call on a nullable receiver that no fact narrows (`type-system`, "Null Tests Give Facts") MUST be rejected with `E4006`, with help suggesting `?.`. Extensions MUST NOT be declarable on nullable receiver types.

#### Scenario: Safe call on a nullable receiver
- **WHEN** `fun User.greet(): String` and `fun User.age(): Int?` are declared, and `fun f(u: User?): String? = u?.greet()` and `fun g(u: User?): Int? = u?.age()` are checked
- **THEN** both typecheck successfully: `u?.age()` has type `Int?`, not `Int??`

#### Scenario: Plain call on a nullable receiver rejected
- **WHEN** `fun User.greet(): String` is declared and `fun f(u: User?): String = u.greet()` is checked
- **THEN** the type checker emits `E4006`, with help suggesting `u?.greet()`

#### Scenario: Safe call chain over fields
- **WHEN** `struct User { val name: String }`, `struct Team { val lead: User? }` and `fun User.greet(): String` are declared, and `fun f(t: &Team?): String? = t?.lead?.greet()` is checked
- **THEN** the file typechecks successfully, and `t?.lead` is borrowed where it lives rather than reported as moved

#### Scenario: Plain call on a narrowed receiver
- **WHEN** `struct User { val name: String }` and `fun User.greet(): Int = 1` are declared and `fun f(u: User?): Int { if (u == null) return 0; return u.greet() }` and `fun g(u: User?): Int = if (u != null) u.greet() else 0` are checked
- **THEN** both typecheck, the receiver being lent to `greet` as a `User`

### Requirement: Context Parameters
A function declared with a context parameter `context(name: T)` MUST be callable only where the call's context has a candidate of type `T`, and MUST receive that candidate, borrowed shared, as its context. Inside the function's body and defaults, `name` MUST be a `val` of type `&T`, and MUST NOT be an implicit receiver: bare names do not resolve through it.

#### Scenario: A context extension called in its scope
- **WHEN** `struct Modifier : Copy { val fraction: Double }`, `struct RowScope : Copy { val gap: Double }`, `fun row(f: RowScope.() -> Unit) { f(RowScope(4.0)) }`, `context(scope: RowScope) fun Modifier.weight(w: Double): Modifier = Modifier(w + scope.gap)` and `fun use(m: Modifier) {}` are declared, and `fun f() { row { use(Modifier(0.0).weight(1.0)) } }` is checked
- **THEN** the file typechecks successfully, and the call of `weight` receives the lambda's `this` as its context

#### Scenario: A context parameter is not a receiver
- **WHEN** `struct RowScope : Copy { val gap: Int }` is declared and `context(scope: RowScope) fun a(): Int = scope.gap` and `context(scope: RowScope) fun b(): Int = gap` are checked
- **THEN** the type checker accepts `a` and emits `E4001` at `gap` in `b`

#### Scenario: A plain function with a context
- **WHEN** `struct ColumnScope : Copy {}`, `fun column(f: ColumnScope.() -> Unit) { f(ColumnScope()) }` and `context(scope: ColumnScope) fun divider() {}` are declared, and `fun f() { column { divider() } }` and `fun g() { divider() }` are checked
- **THEN** the type checker accepts `f` and emits `E4034` at the call in `g`

### Requirement: A Call's Context Is the Innermost Receiver or the Enclosing Function
The context of a position MUST be the `this` of the innermost lambda with a receiver that encloses it within the current function, through any closures without a receiver; outside every such lambda, it MUST be the enclosing function's extension receiver and its context parameter. A call MUST take the first of these candidates whose type after references is exactly the context parameter's type, the extension receiver before the context parameter, and MUST NOT consult outer lambdas' receivers.

#### Scenario: Contexts from extension bodies and context functions
- **WHEN** `struct Modifier : Copy { val fraction: Double }`, `struct RowScope : Copy {}` and `context(scope: RowScope) fun Modifier.weight(w: Double): Modifier = Modifier(w)` are declared, and `fun RowScope.cell(): Modifier = Modifier(0.0).weight(1.0)` and `context(scope: RowScope) fun Modifier.half(): Modifier = weight(0.5)` are checked
- **THEN** the file typechecks successfully: `cell` passes its receiver as the context, and `half` its context parameter

#### Scenario: Closures without a receiver keep the context
- **WHEN** `struct Modifier : Copy { val fraction: Double }`, `struct RowScope : Copy {}`, `fun row(f: RowScope.() -> Unit) { f(RowScope()) }`, `context(scope: RowScope) fun Modifier.weight(w: Double): Modifier = Modifier(w)` and `fun use(m: Modifier) {}` are declared, and `fun f(xs: &List<Double>) { row { xs.forEach { use(Modifier(0.0).weight(it)) } } }` is checked
- **THEN** the file typechecks successfully, the call taking the row lambda's `this` as its context

#### Scenario: An inner scope hides the outer context
- **WHEN** `struct Modifier : Copy { val fraction: Double }`, `struct RowScope : Copy {}`, `struct BoxScope : Copy {}`, `fun row(f: RowScope.() -> Unit) { f(RowScope()) }`, `fun box(f: BoxScope.() -> Unit) { f(BoxScope()) }`, `context(scope: RowScope) fun Modifier.weight(w: Double): Modifier = Modifier(w)` and `fun use(m: Modifier) {}` are declared, and `fun f() { row { box { use(Modifier(0.0).weight(1.0)) } } }` and `context(scope: RowScope) fun g() { box { use(Modifier(0.0).weight(1.0)) } }` are checked
- **THEN** the type checker emits `E4034` at each call of `weight`, saying that it needs a `RowScope` and that the innermost receiver is a `BoxScope`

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

### Requirement: Extensions Resolve Through the File and Its Imports
A call `value.name(...)` MUST resolve to an extension `name` on the value's type (after `&`, `&mut` and `Heap<T>`) declared in the file or exported by a direct import: the file's own extensions MUST be tried first, and the imports' only when none of the file's own accepts the call. Imported matches of several files with equal parameter types MUST be `E4012` at use, naming their modules. Calling an imported extension MUST NOT need an import of its receiver type's module.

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

### Requirement: Extension Properties Are Read Like Fields
A read `value.name`, without a call, whose receiver's type after its `&`, `&mut` and `Heap<T>` layers has no field `name` MUST read a property: a member property of the type (`standard-library`, "Intrinsic Extensions Are Members"), else an extension property `name` of the file or of a direct import, found by receiver type constructor and name as an extension function is. The file's own MUST shadow imported ones; several imported MUST be `E4012`, and none `E4006`.

#### Scenario: Reading an extension property
- **WHEN** `struct Box : Copy { val w: Int, val h: Int }`, `val Box.area: Int get() = w * h` and `fun main() { val b = Box(2, 3); val r: &Box = &b; val none: Box? = null; println(b.area + r.area); println(none?.area ?: -1) }` run with `--check-allocations`
- **THEN** stdout is `12` then `-1`, and the exit status is 0

#### Scenario: An imported extension property
- **WHEN** `geo/shapes.prism` declares `package geo`, `public struct Box : Copy { val w: Int, val h: Int }` and `public val Box.area: Int get() = w * h`; a file importing `/geo/shapes` declares `fun f(b: Box): Int = b.area`; and a file importing it declares its own `val Box.area: Int get() = 0` and `fun g(b: Box): Int = b.area`
- **THEN** both files typecheck, the read in `f` calling `geo/shapes::Box.area` and the read in `g` the file's own property

#### Scenario: An unknown property
- **WHEN** a file declares `struct Box : Copy { val w: Int }` and `fun f(b: Box): Int = b.area`
- **THEN** the type checker emits `E4006` for `area`

### Requirement: An Extension Property Read Calls Its Getter
A read of an extension property MUST call its getter with a shared borrow of the receiver, as a method with a shared receiver, and have its result as its value; `value?.name` MUST have type `R?`. The getter's type parameters MUST be solved from the receiver's type arguments alone. Assigning a property without a setter MUST be `E4003`, with help naming `set(value)`, and calling it with parentheses MUST call the value read, as for a field.

#### Scenario: A generic extension property
- **WHEN** `struct Pair<T> { val a: T, val b: T }`, `val <T> Pair<T>.first: &T get() = &a` and `fun f(p: &Pair<String>): Int = p.first.length` are checked
- **THEN** the file typechecks, `p.first` having type `&String`, tied to `p` by the elision rules of a getter's shared receiver

#### Scenario: A property's value is the getter's result
- **WHEN** `struct Team { val members: List<String> }`, `val Team.first: String get() = members[0].clone()` and `val Team.names: List<String> get() = members.map { it.clone() }` are declared, with `import /prism/collections`, and `fun main() { val t = Team(listOf("ann", "bo")); val s = t.first; t.names.add("cy"); println(s + t.first); println(listOf(t).map { it.first }.size) }` runs with `--check-allocations`
- **THEN** stdout is `annann` then `1`, and the exit status is 0: each read is a temporary the caller owns, moved or changed without touching `t`

#### Scenario: Assigning an extension property rejected
- **WHEN** `struct Box : Copy { val w: Int }`, `val Box.twice: Int get() = w * 2` and `fun f() { var b = Box(1); b.twice = 4 }` are checked
- **THEN** the type checker emits `E4003` for the assignment, saying that `twice` has no setter

#### Scenario: Calling an extension property
- **WHEN** `struct Box : Copy { val w: Int }`, `val Box.twice: Int get() = w * 2` and `fun f(b: Box): Int = b.twice()` are checked
- **THEN** the type checker emits `E4004`, saying that `Int` cannot be called

### Requirement: Getter Bodies Are Extension Bodies
A getter's body MUST be checked as the body of an extension function with a shared receiver, the property's type parameters and no parameters, returning the property's type. `this`, a bare name reading the receiver's fields, members and extensions, `return`, and the elision rules for borrows a body returns apply as in such a function. A getter is not a composable context, and a reload swaps an edited getter's body at its next read, as a function's.

#### Scenario: A getter with a block body
- **WHEN** `struct Team { val members: List<String> }` and `val Team.label: String get() { if (members.isEmpty()) return "empty"; return members[0].clone() }` are declared and `fun main() { println(Team(listOf("ann", "bo")).label); println(Team(listOf()).label) }` runs with `--check-allocations`
- **THEN** stdout is `ann` then `empty`, and the exit status is 0

#### Scenario: A bare name reads an extension property
- **WHEN** `struct Box : Copy { val w: Int, val h: Int }`, `val Box.area: Int get() = w * h`, `val Box.double: Int get() = area * 2` and `fun Box.triple(): Int = area * 3` are declared and `fun main() { println(Box(2, 3).double); println(Box(2, 3).triple()) }` runs with `--check-allocations`
- **THEN** stdout is `12` then `18`, and the exit status is 0: in an extension or getter body, `area` reads `this.area`

#### Scenario: A getter calling a composable rejected
- **WHEN** `compose fun Leaf() {}`, `struct Box : Copy { val w: Int }` and `val Box.leaf: Int get() { Leaf(); return 1 }` are checked
- **THEN** the type checker emits `E4008` for the call of `Leaf`

#### Scenario: A getter edit reaches the next read
- **WHEN** `struct Box : Copy { val w: Int }`, `val Box.twice: Int get() = w * 2` and `fun main() { var i = 0; while (i < 4) { println(Box(i).twice); i += 1 } }` run under the script `after line 2: edit main.prism main.prism.v2`, where `main.prism.v2` declares the getter `get() = w * 10` and the same `main`
- **THEN** stdout holds `0`, `2`, `20` and `30`, and the exit status is 0: a getter is a function with a slot, swapped at its next call

### Requirement: Extension Property Declarations Are Checked
An extension property MUST be rejected with `E4010` when the file declares another extension property or extension function of the same name on the same receiver type constructor, when it is named like a field of its receiver struct or a variant of its receiver enum, or when it is named like a member of its receiver type (a member of a built-in type, or an intrinsic extension of a library type). An extension property and a top-level function or value MAY share a name.

#### Scenario: A property and a function of one name rejected
- **WHEN** a file declares `struct Box : Copy { val w: Int }`, `val Box.size: Int get() = w` and `fun Box.size(): Int = w`
- **THEN** the type checker emits `E4010` for the second declaration

#### Scenario: A property named like a field rejected
- **WHEN** a file declares `struct Box : Copy { val w: Int }` and `val Box.w: Int get() = 0`
- **THEN** the type checker emits `E4010`, saying that the field `w` always takes precedence

#### Scenario: A property named like a variant rejected
- **WHEN** a file declares `enum Color : Copy { Red, Green }` and `val Color.Red: Int get() = 1`
- **THEN** the type checker emits `E4010`, saying that the variant `Red` always takes precedence

#### Scenario: A property named like a member rejected
- **WHEN** a file declares `val String.length: Int get() = 0` and `val <T> List<T>.indices: Range get() = 0..<1`
- **THEN** the type checker emits `E4010` for each, saying that the member of `/prism/core` always takes precedence

### Requirement: Extension Property Reads Cost a Lookup Each
Checking a read of an extension property MUST cost what checking a method call with no arguments costs, at most two table lookups beyond the field and member tests, with no analysis of the getter's body at the read. Checking a file MUST grow near-linearly with its number of property reads and declarations.

#### Scenario: Many property reads check in linear time
- **WHEN** the `extension-properties` shape of `crates/prism-cli/tests/compile_timing.rs` checks files of 256, 1,024 and 4,096 functions, each reading a generic and a non-generic extension property of user types and a member property of `/prism/core`, with one declaration of each property per file, under `PRISM_ASSERT_TIMING=1`
- **THEN** each stage grows by at most ×4.6 per ×4 in size

### Requirement: Assigning an Extension Property Calls Its Setter
An assignment whose target resolves to a writable extension property (after fields and members) MUST call its setter with a shared borrow of the receiver and the value, checked against the setter's parameter type in a consuming position. As for any assignment, the value MUST be evaluated, and its accesses ended when its type holds no borrow, before the setter runs. A safe-navigation target (`r?.name = v`) MUST stay `E2001`, as for a field.

#### Scenario: A property written through its setter
- **WHEN** `struct Counter { var n: Int }` and `var Counter.count: Int get() = n set(value) { n = value * 10 }` are declared and `fun main() { val c = Counter(0); c.count = 2; println(c.n); c.count += 1; println(c.n) }` runs
- **THEN** stdout is `20` and `210`, one per line

#### Scenario: A reference-typed property replaces its value
- **WHEN** `struct Box<T> { var stored: T }` and `var <T> Box<T>.value: &T get() = &stored set(value) { stored = value }` are declared and `fun main() { val b = Box("a"); b.value = "b" + "c"; println(b.value.length); val n = Box(1); n.value += 4; println(n.value) }` runs with `--check-allocations`
- **THEN** stdout is `2` and `5`, one per line, and the exit status is 0

#### Scenario: A property assigned through a share
- **WHEN** `struct Counter { var n: Int }` and `var Counter.count: Int get() = n set(value) { n = value }` are declared and `fun main() { val a = Rc(Counter(0)); val b = a.clone(); b.count = 4; a.count += 1; println(b.count) }` runs with `--check-allocations`
- **THEN** stdout is `5`, and the exit status is 0

#### Scenario: A setter called while a getter's borrow is held
- **WHEN** the `Box<T>` and `value` above are declared and `fun main() { val b = Box("a"); val held = b.value; b.value = "b"; println(held) }` runs
- **THEN** stderr is `IllegalStateException: field accessed while borrowed` and the location of the write in the setter, and the exit status is 101: the setter would free the string `held` borrows

### Requirement: Compound Assignments of Properties Read Then Write
A compound assignment of a writable extension property MUST evaluate its receiver once, call the getter, copying a `Copy` value out of a reference-typed property, apply the operator, and call the setter with the result. The getter's accesses MUST end before the setter runs when the result holds no borrow.

#### Scenario: A compound assignment through a getter lending a guarded field
- **WHEN** the `Box<T>` and `value` above are declared and `fun main() { val b = Box("a"); b.value += "b"; b.value += b.value; println(b.value) }` runs with `--check-allocations`
- **THEN** stdout is `abab`, and the exit status is 0

#### Scenario: A compound assignment evaluates its receiver once
- **WHEN** `struct Counter { var n: Int }`, `var Counter.count: Int get() = n set(value) { n = value }` and `fun pick(c: &Counter): &Counter { println("pick"); return c }` are declared and `fun main() { val c = Counter(1); pick(c).count += 2; println(c.n) }` runs
- **THEN** stdout is `pick` and `3`, one per line

### Requirement: Setter Bodies Are Extension Bodies
A setter's body MUST be checked as the body of an extension function with a shared receiver, the property's type parameters and one parameter of the setter's type, returning `Unit`; a parameter type written in `set(value: T)` other than that type MUST be `E4002`. A setter is not a composable context, and a reload MUST swap an edited setter's body at its next call, as a function's.

#### Scenario: A setter writes var fields through its shared receiver
- **WHEN** `struct Named { val id: Int, var name: String }`, `var Named.title: String get() = name.clone() set(value) { name = value }` and `var Named.code: Int get() = id set(value) { id = value }` are checked
- **THEN** the type checker accepts `title` and emits `E4003` in the setter of `code`, because `id` is a `val` field

#### Scenario: A setter parameter of another type rejected
- **WHEN** `struct Counter { var n: Int }` and `var Counter.count: Int get() = n set(value: String) { }` are checked
- **THEN** the type checker emits `E4002` for the parameter's type, saying that the setter of `count` takes an `Int`

#### Scenario: A setter edit reaches the next assignment
- **WHEN** `struct Counter { var n: Int }`, `var Counter.count: Int get() = n set(value) { n = value }` and `fun main() { val c = Counter(0); var i = 0; while (i < 4) { c.count = i; println(c.n); i += 1 } }` run under the script `after line 2: edit main.prism main.prism.v2`, where `main.prism.v2` declares the setter `set(value) { n = value * 10 }` and the same `main`
- **THEN** stdout holds `0`, `1`, `20` and `30`, and the exit status is 0: a setter is a function with a slot, swapped at its next call

### Requirement: Every Enclosing Receiver Is Implicit
A bare name that is not a local or a parameter MUST resolve through each enclosing receiver in turn, innermost first: the receivers of the lambdas with a receiver, the extension or the class member around the name. The first receiver at which the name resolves MUST be used, and only then top-level declarations and imports. `this` alone MUST stay the innermost receiver.

#### Scenario: An outer receiver's field and extension
- **WHEN** `struct User { val name: String }`, `struct Scope : Copy {}`, `fun column(f: Scope.() -> Unit) { f(Scope()) }`, `fun show(s: &String) {}` and `fun User.greet(): Int = 1` are declared, and `fun User.card(): Int { var n = 0; column { show(name); n = greet() }; return n }` is checked
- **THEN** the file typechecks: `name` is `this.name` and `greet()` is `this.greet()` of the extension's receiver, which the lambda captures

#### Scenario: Nested scopes see the outer scopes' extensions
- **WHEN** `struct RowScope : Copy {}`, `struct BoxScope : Copy {}`, `fun row(f: RowScope.() -> Unit) { f(RowScope()) }`, `fun box(f: BoxScope.() -> Unit) { f(BoxScope()) }`, `fun RowScope.spacer(): Int = 1`, `fun RowScope.gap(): Int = 3` and `fun BoxScope.spacer(): Int = 2` are declared and `fun main() { row { box { println(spacer()); println(gap()) }; println(spacer()) } }` runs with `--check-allocations`
- **THEN** stdout is `2`, `3` and `1`, one per line: the innermost receiver that has the name wins, and a name only the outer one has is found there

#### Scenario: A class member's properties inside a lambda with a receiver
- **WHEN** `struct Scope : Copy {}`, `fun column(f: Scope.() -> Unit) { f(Scope()) }` and `class Screen(val title: Int) { var shown: Int = 0; fun show() { column { shown = title + 1 } } }` are declared and `fun main() { val s = Screen(4); s.show(); println(s.shown) }` runs with `--check-allocations`
- **THEN** stdout is `5`, and the exit status is 0

### Requirement: Receivers Are Tried Members First, at a Bounded Cost
At each enclosing receiver, a visible member, field or member property of its type MUST be tried before an extension on its type. An outer receiver that a lambda uses this way MUST be a capture of that lambda, by the rules for captures. Resolving a bare name MUST cost at most one member lookup and one extension lookup per enclosing receiver.

#### Scenario: Deep nesting resolves in linear time
- **WHEN** the `compile_timing` shape `nested-receivers` is compiled at depths 16, 32, 64 and 128
- **THEN** no stage of at least 5 ms grows on average faster than x2.5 per doubling of the depth

### Requirement: Class Members Take Precedence Over Extensions
A call `value.name(...)` or a read `value.name` on a value of class type MUST resolve to a visible member of the class that accepts the call; failing that to a member of `Any`; failing that to a receiver function value named `name`; and only then to an extension, the members being the first level of the call's candidates. An extension in the class's own file with the name and parameter types of a member visible there MUST be `E4010`. A member that is not visible MUST NOT take part.

#### Scenario: A member wins over an imported extension
- **WHEN** `lib/todo.prism` declares `public class Todo(val id: Int) { fun label(): Int = id }`, and a file importing it declares `fun Todo.label(): Int = 0` and `fun main() { println(Todo(7).label()) }`, and runs with `--check-allocations`
- **THEN** stdout is `7`: the call is the member, and the extension of another file is accepted and never chosen for a class value

#### Scenario: An extension named like a member of its own file
- **WHEN** a file declares `class Todo(val id: Int) { fun label(): Int = id }` and `fun Todo.label(): Int = 0`
- **THEN** the type checker emits `E4010` for the extension, saying that the member always takes precedence

#### Scenario: An extension of other parameter types is reached
- **WHEN** `class A { fun f(x: Int): String = "member" }` and `fun A.f(x: String): String = "extension"` are declared and `fun main() { println(A().f(1)); println(A().f("s")) }` runs with `--check-allocations`
- **THEN** stdout is `member` and `extension`, one per line, and the exit status is 0

#### Scenario: An extension beside a member of another file
- **WHEN** `lib/base.prism` declares `public class Child(val k: Int)`, `public open class A { open fun f(c: Child, n: Long): String = "member " + c.k.toString() }`, `public interface I { fun g(c: Child, n: Long): String }`, `public interface J : I` and `public class Both : A(), J` overriding `f` and `g` to return `"Both.f "` and `"Both.g "` with `c.k`, and `app/main.prism`, importing it, declares `fun A.f(b: Boolean): String = "extension of A"`, `fun I.g(b: Boolean): String = "extension of I"` and `fun J.g(s: String): String = "extension of J " + s` and a `main` that calls `f(true)` and `f(Child(1), 2L)` through `A`, `g(false)` and `g(Child(3), 4L)` through `I`, and `g("s")` and `g(Child(5), 6L)` through `J`, each on a `Both`, with `--check-allocations`
- **THEN** stdout is `extension of A`, `Both.f 1`, `extension of I`, `Both.g 3`, `extension of J s` and `Both.g 5`, one per line, and the exit status is 0, as Kotlin prints: an extension whose key, its name alone in its file, is a member's is called directly, never through the member's position, and an extension of an interface of another file is accepted

### Requirement: Extensions on a Class Type Receive the Object
An extension function or property whose receiver type is a class MUST receive the object: in its body `this` MUST be a value of the class type, another reference to the object the call was made on. The receiver modes `mut` and `consuming` MUST be rejected on such an extension with `E4044`.

#### Scenario: An extension stores its receiver
- **WHEN** `class Todo(val id: Int)`, `class Box { var kept: Todo? = null }` and `fun Todo.keepIn(box: Box): Todo { box.kept = this; return this }` are declared and `fun main() { val t = Todo(1); val b = Box(); println(t.keepIn(b) == t); println(b.kept == t) }` runs with `--check-allocations`
- **THEN** stdout is `true` and `true`, one per line, and the exit status is 0

#### Scenario: A receiver mode on a class extension
- **WHEN** `class Todo(val id: Int)` and `mut fun Todo.reset() { }` are checked
- **THEN** the type checker emits `E4044`, saying that every reference to an object can change it and that no receiver mode applies

### Requirement: Inherited Members Take Precedence Over Extensions
A member access or call on a value of class or interface type MUST resolve to a visible member of the type, then of its superclasses, nearest first, then of its interfaces, then to a member of `Any`, before any receiver function value or extension is considered. Resolving a member on a type MUST walk its supertypes at most once per name.

#### Scenario: An inherited member wins
- **WHEN** `open class Base { fun size(): Int = 1 }`, `interface Tagged { fun tag(): Int = 2 }`, `class Item : Base(), Tagged`, `fun Item.size(): Int = 10` and `fun Item.tag(): Int = 20` are declared in one file and `fun main() { val i = Item(); println(i.size() + i.tag()) }` is checked
- **THEN** the type checker emits `E4010` for each extension, which a member of `Item` hides and no call can reach

### Requirement: Extensions Apply to Subtypes and Are Chosen by the Static Type
An extension declared for a class or an interface MUST be callable on a value of any subtype, the receiver being converted. Among extensions of one name, the one whose receiver type is the nearest supertype of the receiver's static type MUST be chosen, and the choice MUST NOT depend on the class of the object: an extension is never dispatched.

#### Scenario: The static type chooses
- **WHEN** `open class Shape`, `class Circle : Shape()`, `fun Shape.name(): Int = 1` and `fun Circle.name(): Int = 2` are declared and `fun main() { val c = Circle(); val s: Shape = c; println(c.name()); println(s.name()) }` runs with `--check-allocations`
- **THEN** stdout is `2` and `1`, one per line, and the exit status is 0

#### Scenario: The nearest of several interfaces
- **WHEN** `fun <T> Iterable<T>.kind()`, `fun <T> Collection<T>.kind()` and `fun <T> List<T>.kind()` give `"iterable"`, `"collection"` and `"list"`, `interface Named`, `interface Titled : Named` and `class Book : Titled` are declared with `fun Named.label()` and `fun Titled.label()`, and `main` prints `kind()` of a `listOf`, a `mutableListOf`, an `ArrayList`, a `setOf` and a `List` held as an `Iterable`, then `Book().label()`, with `--check-allocations`
- **THEN** stdout is `list` three times, `collection`, `iterable` and the `Titled` one's text, as Kotlin prints: the nearest supertype that has the extension is chosen however the interfaces are ordered, and an extension of an interface without type parameters applies to the classes that implement it

### Requirement: Members of Supertypes Are Implicit on This
In a member of a class, an interface or an object expression, a bare name that is no local MUST resolve to a member the type inherits as it resolves to one it declares, and before the members of an enclosing receiver.

#### Scenario: A bare inherited name
- **WHEN** `open class Base { var count: Int = 0; fun bump() { count += 1 } }` and `class Sub : Base() { fun twice(): Int { bump(); bump(); return count } }` are declared and `fun main() { println(Sub().twice()) }` runs with `--check-allocations`
- **THEN** stdout is `2`, and the exit status is 0
