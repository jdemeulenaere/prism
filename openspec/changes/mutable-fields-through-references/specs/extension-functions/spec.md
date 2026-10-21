## MODIFIED Requirements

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

