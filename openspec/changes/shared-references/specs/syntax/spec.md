## MODIFIED Requirements

### Requirement: Extension Function Declarations
A function declaration MAY name a receiver type before its name, `fun T.name(...)`, which declares an extension function on `T`. The receiver MUST be a single type name, optionally with type arguments (`fun <T> Box<T>.get()`, `fun Box<Int>.sum()`). A receiver that is one of the function's own type parameters, a `Heap<...>` or `Rc<...>` receiver, a `?`, a `&` or `&mut`, or a parenthesized or function type MUST be rejected with `E2001`, with a message saying what receivers may be.

#### Scenario: Extension declarations
- **WHEN** parsing `fun User.greet(): String = "Hi " + name`, `public fun Int.squared(): Int = this * this` and `public compose fun User.Avatar(): Unit { }`
- **THEN** each parses as a function named `greet`, `squared` or `Avatar` with the receiver type `User`, `Int` or `User` and the shared receiver mode

#### Scenario: Receivers with type arguments
- **WHEN** parsing `fun <T> Box<T>.get(): &T = &v` and `fun Box<Int>.sum(): Int = v`
- **THEN** each parses as an extension whose receiver type is `Box<T>` or `Box<Int>`

#### Scenario: Receiver with type arguments rejected
- **WHEN** parsing `fun Heap<User>.size(): Int = 0`
- **THEN** the parser reports `E2001`, saying that calls look through `Heap`, so the extension is declared on its contents (`fun User.size()`)

#### Scenario: Type-parameter receiver rejected
- **WHEN** parsing `fun <T> T.also(): T = this`
- **THEN** the parser reports `E2001`, saying that a bare type parameter cannot be a receiver

#### Scenario: Nullable or borrowed receiver rejected
- **WHEN** parsing `fun User?.greet(): String = "x"`, `fun &User.greet(): String = "x"` or `fun &mut User.rename() { }`
- **THEN** the parser reports `E2001`; for `User?` the message says to declare the extension on `User` and call it with `?.`, and for `&` it says that the receiver mode (`fun`, `mut fun`, `consuming fun`) decides how the receiver is borrowed

#### Scenario: Qualified receiver rejected
- **WHEN** parsing `fun models.User.greet(): String = "x"`
- **THEN** the parser reports `E2001`, since type names are not qualified

#### Scenario: A share is no receiver
- **WHEN** a file declares `struct Todo { val n: Int }` and `fun Rc<Todo>.twice(): Int = n * 2`
- **THEN** the parser emits `E2001`, saying that calls look through `Rc`, so the extension is declared on its contents

### Requirement: Receivers of Function Types
The receiver of a function type MUST be a single type name, optionally with type arguments, and MAY be a type parameter in scope. A nullable, `&` or `&mut`, parenthesized, function, `Heap<...>` or `Rc<...>` receiver MUST be rejected with `E2001`, with the message an extension receiver of that form gets, and `consuming` before a receiver MUST be rejected with `E2001`, saying that a function type's receiver is shared or `mut`.

#### Scenario: Receiver forms
- **WHEN** parsing `fun <T> with(receiver: &T, block: T.() -> Unit) { }`, `fun f(a: List<Int>.(Int) -> Bool) { }` and `fun g(h: (ColumnScope.() -> Unit)?) { }`
- **THEN** the receivers are the type parameter `T` and `List<Int>`, and `h` is a nullable function type whose receiver is `ColumnScope`

#### Scenario: Unsupported receivers rejected
- **WHEN** parsing `fun f(a: User?.() -> Unit) { }`, `fun g(a: &User.() -> Unit) { }`, `fun h(a: Heap<User>.() -> Unit) { }` or `fun k(a: consuming User.() -> Unit) { }`
- **THEN** the parser reports `E2001` for each

### Requirement: Extension Property Declarations Are Restricted
An extension property without `intrinsic` MUST have a getter, MUST NOT have an initializer, and MUST NOT be `var`. `compose` or a receiver mode before it, a type parameter not occurring in its receiver type, and a `Heap<...>`, `Rc<...>` or type-parameter receiver (as for functions) MUST be rejected. Each violation MUST be `E2001`. The message for an initializer suggests `get() =`, and the one for a missing getter says that an extension property has no stored value.

#### Scenario: Extension properties without a getter rejected
- **WHEN** parsing `val String.twice: Int` followed by a newline and `fun f() {}`, `val Int.half: Int = 2`, `var Int.twice: Int get() = 2`, `compose val Int.x: Int get() = 1`, and `val <T, R> List<T>.other: Int get() = 0`
- **THEN** the parser reports `E2001` for each, the second with help suggesting `get() = 2` and the last saying that `R` does not occur in the receiver type

#### Scenario: Property receivers follow extension receivers
- **WHEN** parsing `val Heap<User>.size: Int get() = 0` and `val <T> T.me: Int get() = 1`
- **THEN** the parser reports `E2001` for each, the first saying that reads look through `Heap`, so the property is declared on its contents, and the second that a bare type parameter cannot be a receiver
