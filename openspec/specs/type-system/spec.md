# Type System Specification

## Purpose
The type system defines semantic analysis, lexical symbol resolution, nominal type definitions, bidirectional type checking, and expression/statement validation for Prism programs. Error codes are listed in the [`diagnostics`](../diagnostics/spec.md) spec.

## Requirements

### Requirement: Lexical Scope and Symbol Resolution
The type checker MUST resolve identifiers across nested lexical scopes (local blocks, parameters, file declarations, and imported ABI symbols) and reject unresolved or duplicate symbols. Parameters form a scope level above the function body, so a local declared in the body MAY shadow a parameter.

#### Scenario: Local variable shadowing and resolution
- **WHEN** an expression references an identifier declared in an outer or enclosing block
- **THEN** the identifier resolves to the innermost matching declaration

#### Scenario: Local shadowing a parameter
- **WHEN** `fun f(a: Int): String { val a = "s"; return a }` is checked
- **THEN** the file typechecks successfully, and `a` after the local declaration refers to the `String` local

#### Scenario: Unknown identifier error reporting
- **WHEN** an expression references an undeclared identifier
- **THEN** the type checker emits an unresolved symbol error (`E4001`)

#### Scenario: Duplicate symbol declaration rejected
- **WHEN** a scope declares two variables or parameters with the identical identifier, including two closure parameters with the same name whether or not the closure has an expected type
- **THEN** the type checker rejects the duplicate declaration with `DuplicateSymbol` (`E4010`)

### Requirement: Static Type Inference and Assignment Compatibility
The type checker MUST infer types for unannotated `val` and `var` bindings, enforce strict numeric typing without implicit coercion, and verify assignment compatibility for references, nullable types, and struct fields. `Float` and `Double` are two types, each named as it is written.

#### Scenario: Primitive type inference
- **WHEN** `val x = 42`, `val c = 'a'`, or `val b = true` is declared without an explicit type annotation
- **THEN** the type checker infers `Int`, `Char`, and `Boolean` respectively

#### Scenario: Mismatched type assignment rejected
- **WHEN** a variable declared as `Int` is assigned an expression of type `String`
- **THEN** the type checker rejects the assignment with a type mismatch error (`E4002`)

#### Scenario: Implicit numeric widening prohibited
- **WHEN** a number of one type is given where another is expected (`val x: Float = 1`, `val y: Float = 1 + 2.0`, `val z: Long = n` for `n: Int`)
- **THEN** the type checker rejects it with a type mismatch error (`E4002`), while the mixed operations themselves (`2.0 + 1`, `1 < 2.0`) typecheck ("Arithmetic on Number Types")

#### Scenario: Diagnostics name the floating-point type Double
- **WHEN** `fun f(x: Float, y: Double) { x(1); y(2) }` is checked
- **THEN** the type checker emits `E4004` twice, saying `type 'Float' cannot be called as a function` and `type 'Double' cannot be called as a function`: each type is named as it is written

#### Scenario: Ordering comparison needs Int, Double or Char
- **WHEN** `<`, `<=`, `>` or `>=` compares two numbers, of one type or of two (`1 < 2.0`), or two `Char`s, it has type `Boolean`; when it compares two `Boolean`s (`false < true`), a number with a `Char` (`1 < 'a'`), or any other type, and no `compareTo` operator function of the left operand's type applies (`operators`)
(two `String`s compare by the member `compareTo`, `strings`)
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

### Requirement: Function Signature and Invocation Typechecking
Function calls and closures MUST validate argument count, argument types, default parameter handling, and enforce composable calling context constraints across closure boundaries.

#### Scenario: Call argument type match
- **WHEN** calling `fun add(x: Int, y: Int): Int` with arguments `(1, 2)`
- **THEN** the call expression typechecks successfully with type `Int`

#### Scenario: Arity or argument type mismatch rejected
- **WHEN** calling a function with incorrect number of arguments or incompatible types
- **THEN** the type checker emits a call signature mismatch error (`E4004`)

#### Scenario: Default parameter omission succeeds
- **WHEN** calling a function omitting arguments that have default expressions
- **THEN** the call expression typechecks successfully

#### Scenario: Default parameter values are checked
- **WHEN** a parameter declares a default value (`fun f(a: Int, b: Int = "s")`)
- **THEN** the default is typechecked against the parameter type in a scope holding only the earlier parameters, so a mismatch emits `E4002` and an unknown name emits `E4001`

#### Scenario: Parameter assigned twice in one call rejected
- **WHEN** a call or struct constructor gives the same parameter or field both a positional and a named argument (`f(a = 1, 5)` or `f(5, a = 1)` for `fun f(a: Int, b: Int = 2)`)
- **THEN** the type checker emits `E4004`

#### Scenario: Closure checking against expected function type
- **WHEN** a closure `{ x -> x + 1 }` is passed to a parameter expecting `(Int) -> Int`
- **THEN** the closure parameters and body typecheck against the expected function signature

#### Scenario: Calling composable function outside composable context rejected
- **WHEN** a standard function or non-composable closure attempts to invoke a function declared with the `compose` modifier (`compose fun`)
- **THEN** the type checker rejects the call with an invalid compose context error (`E4008`)

#### Scenario: Calling composable function within composable context succeeds
- **WHEN** a function or closure declared with `compose fun` invokes another `compose fun`
- **THEN** the call expression typechecks successfully

#### Scenario: Exported function missing return type rejected with dedicated code
- **WHEN** a `public` or `package` function declaration with an expression body omits its return type annotation (e.g. `public fun twice(x: Int) = x * 2`) and the type checker checks it
- **THEN** the type checker emits a missing return type error (`E4011`) naming the function, with help suggesting a declared type or a block body, and does NOT report it as a call signature mismatch (`E4004`); `prism check` reports Phase 1's `E3001` for it first (`compilation-and-abi`)

#### Scenario: A block body without a return type returns Unit at every visibility
- **WHEN** a `public`, `package` or private function, extension, `operator` function or `compose fun` with a block body omits its return type (`public fun greet(name: String) { println(name) }`)
- **THEN** the type checker accepts it with return type `Unit`, the same signature as with `: Unit` written, and a call of it has type `Unit` (`val u: Unit = greet("Ada")`)

#### Scenario: A library declaration without a body or return type returns Unit
- **WHEN** a bundled library file declares a `public` intrinsic or a private `external fun` without a return type
- **THEN** its return type is `Unit`, as if it declared `: Unit`

### Requirement: Control Flow Type Unification and Return Validation
Control flow expressions (`if`/`else`, `when`, `try`), `throw`, blocks, and function return statements MUST satisfy type unification and exhaustiveness rules. A `throw` expression MUST have bottom type `Nothing`, which unifies with any expected branch type.

#### Scenario: If-else branch unification
- **WHEN** an `if (cond) e1 else e2` expression is evaluated
- **THEN** the condition must typecheck as `Bool`, and both branches must unify to a common type

#### Scenario: If without else where a value is expected
- **WHEN** `fun f(c: Bool) { val x: Int = if (c) nope }` is checked
- **THEN** the type checker emits `E4001` once, for `nope`, and `E4002` once, because an `if` without `else` has type `Unit`

#### Scenario: Branches join with null into a nullable type
- **WHEN** one branch of an `if`/`else` or `when` has type `T` and another is `null` or has type `T?` (e.g. `val x = if (c) 1 else null`)
- **THEN** the branches join to `T?`

#### Scenario: Diverging expression has bottom type Nothing
- **WHEN** an expression diverges (such as a `return` or `throw` expression) inside an `if` or `when` branch
- **THEN** the diverging branch has bottom type `Nothing`, which unifies with any expected target branch type (e.g. `val x: Int = if (cond) return 0 else 42`)

#### Scenario: Diverging throw unifies with any branch type
- **WHEN** `fun f(c: Boolean): Int = if (c) 42 else throw IllegalStateException("no")` is checked
- **THEN** the `throw` branch has type `Nothing` and the `if` expression has type `Int`

#### Scenario: Subject when expression branch checking
- **WHEN** evaluating `when (subject) { p1 -> e1, p2 -> e2, else -> e3 }`
- **THEN** pattern expressions `p1` and `p2` must match the type of `subject`, and branch results unify to a common type

#### Scenario: Subjectless when expression condition checking
- **WHEN** evaluating `when { c1 -> e1, c2 -> e2, else -> e3 }`
- **THEN** conditions `c1` and `c2` must each evaluate to `Bool`

#### Scenario: Range pattern without a subject rejected
- **WHEN** `fun f(x: Int): Int = when { in 0..<10 -> 1; else -> 2 }` is checked
- **THEN** the type checker emits `E4002`, because without a subject a pattern is a condition, which a range is not

#### Scenario: Non-exhaustive when expression rejected
- **WHEN** a `when` expression is used in value position and fails to cover all possible enum variants or omit an `else` branch
- **THEN** the type checker rejects the expression with a non-exhaustive pattern match error (`E4009`) naming a value no branch covers (see the [`patterns`](../patterns/spec.md) spec, "Uncovered Values Are Named")

#### Scenario: Boolean subject covered by true and false
- **WHEN** a `when` over a `Bool` subject (or a `&Bool`) in value position has a branch for the literal `true` and one for `false`, or a `Bool?` subject has branches for `true`, `false` and `null`, each alone or among several patterns of a branch
- **THEN** it is exhaustive without an `else` branch, as a `when` over an enum naming every variant is, and the typed tree records it as exhaustive; with only one of the literals, or without `null` over a `Bool?`, it still needs `else` (`E4009`)

#### Scenario: Only a variant name covers that variant
- **WHEN** a `when` over an enum has a pattern naming a payload-free variant (`Color.Red`, or bare `Red` when no local binding shadows it), a payload variant alone (`Shape.Circle`), or a constructor pattern whose sub-patterns cover every payload (`Shape.Circle(val r)`, `Shape.Circle(_)`)
- **THEN** the pattern covers that variant, while a constructor pattern with a refutable sub-pattern, such as `Shape.Circle(1)`, covers only the values it matches, and a value that only evaluates to a variant, such as a field `h.Green`, covers nothing

#### Scenario: When statement needs no else branch
- **WHEN** a `when` is used as a statement, either before the last statement of a block or as the last statement of a block whose expected type is `Unit`
- **THEN** it needs no `else` branch, its branches need no common type, and it has type `Unit`

#### Scenario: If statement needs no common type
- **WHEN** an `if`/`else` is used as a statement, as a `when` statement is (`if (items[i].done) items.removeAt(i) else i += 1`, an `else if` chain, or branches whose blocks end in a nested `if` or `when`)
- **THEN** its branches need no common type, each branch's value is dropped where it is discarded, and it has type `Unit`, as in Kotlin

#### Scenario: When over a borrowed enum
- **WHEN** the subject of a `when` has type `&E` or `&mut E` for an enum `E`
- **THEN** its patterns are checked against `E` and its variants count toward exhaustiveness

#### Scenario: Block statement evaluation and Unit typing
- **WHEN** evaluating a block of statements `{ s1; s2 }`
- **THEN** a block without a tail expression (an empty block `{}`, or one ending in a declaration, an assignment or a loop) evaluates to `Unit`, and otherwise the tail expression determines the block type

#### Scenario: Return statement type verification
- **WHEN** a `return expr` statement occurs inside a function declared with return type `T`
- **THEN** `expr` must be compatible with `T`, and returning a value inside a `Unit` function or returning mismatched types emits a return type error (`E4005`)

#### Scenario: Returning a value from a block body without a return type
- **WHEN** a function with a block body and no return type, at any visibility, has `return x` where `x` is not `Unit` (`public fun f(x: Int) { if (x > 0) { return x } }`)
- **THEN** the type checker emits `E4005` (expected `Unit`, found `Int`), with help saying that a block body without a return type returns `Unit` and suggesting the type to declare (`': Int'`); the return type is never inferred from `return` statements

### Requirement: User-Defined Struct and Nominal Type Validation
The type checker MUST validate struct instantiations, field access expressions, and enum variant constructors.

#### Scenario: Struct instantiation and field access
- **WHEN** a struct `Point { val x: Int, val y: Int }` is instantiated and `p.x` is accessed
- **THEN** instantiation verifies all required fields and `p.x` evaluates to `Int`

#### Scenario: Accessing unknown field rejected
- **WHEN** accessing a field not declared on the target struct
- **THEN** the type checker emits an unknown field error (`E4006`)

#### Scenario: Field access through an annotated struct type
- **WHEN** a value's type comes from an annotation naming a declared struct (a parameter `user: User`, a local `val p: Point = ...`, or a struct field `val user: User`) and a field of it is read
- **THEN** the field resolves against the declared struct and the access has the field's declared type, including chained access such as `order.user.name`

#### Scenario: Field access through a borrowed reference
- **WHEN** a parameter is declared `user: &User` or `user: &mut User` and `user.name` is read
- **THEN** the reference is peeled and `user.name` has the declared field type of `User`

#### Scenario: Field assignment through a mutable borrow
- **WHEN** a parameter is declared `user: &mut User` and the body assigns `user.name = n` to a `var` field with a compatible value
- **THEN** the assignment typechecks successfully, while assigning to a `val` field through the same borrow emits `E4003`

#### Scenario: Safe navigation on an annotated nullable struct
- **WHEN** a value is declared with type `User?` and `user?.name` is accessed
- **THEN** the access resolves against `User` and evaluates to the field type made nullable (`String?`)

#### Scenario: Field access on a struct imported from another file
- **WHEN** a file imports a module exporting `public struct User` and declares a parameter `user: User`
- **THEN** `user.name` resolves against the imported struct's ABI field list and typechecks with the exported field type

#### Scenario: Same-named variants in two enums
- **WHEN** two enums visible in one file declare a variant with the same name (`enum A { None }` and `enum B { None }`)
- **THEN** both declarations are accepted, the qualified paths `A.None` and `B.None` resolve, a bare `None` resolves as a `when` pattern over either enum, and a bare `None` elsewhere emits `E4001`

#### Scenario: Type names are not values
- **WHEN** a struct without a companion value, or an enum, is named as a value (`fun f(): User = User`), a field is read from a struct name (`User.name`), or an enum name is called (`A()`)
- **THEN** the type checker emits `E4002`, `E4006` and `E4004` respectively, while a struct constructor call `User(...)` and an enum variant path `A.X` or `A.Y(1)` still typecheck

#### Scenario: Unknown nominal type name stays opaque
- **WHEN** an annotation names a type that is neither a primitive nor a declared or imported struct or enum, nor a public struct or enum of a library module
- **THEN** the annotation is accepted as an opaque nominal type, and accessing a member on a value of that type emits `E4006`; an annotation naming a library module's type without its import is `E4001` (`standard-library`, "Library Names Are Imported")

### Requirement: Infinitely Sized Types Are Rejected
A struct or enum MUST NOT contain itself by value: through its fields or payloads, through nullables, and through other structs and enums, with type arguments substituted, but not through `Heap<T>`, references or function types. Each declaration of the file on such a cycle MUST be reported with `E4023` (`InfinitelySizedType`) at its name, with help suggesting a `Heap<...>` field.

#### Scenario: An enum containing itself
- **WHEN** `enum E { X(E), Y }` is checked
- **THEN** the type checker emits `E4023` at `E`

#### Scenario: A cycle through a nullable and another struct
- **WHEN** `struct A { val b: B? }` and `struct B { val a: A }` are checked
- **THEN** the type checker emits `E4023` at `A` and at `B`

#### Scenario: A cycle through a generic instance
- **WHEN** `struct Box<T>(val v: T)` and `struct A { val b: Box<A> }` are checked
- **THEN** the type checker emits `E4023` at `A`, and not at `Box`

#### Scenario: Heap breaks the cycle
- **WHEN** `enum Expr { Literal(Int), Add(Heap<Expr>, Heap<Expr>) }`, `struct Node { val next: Heap<Node>? }` and `struct Pair<A, B>(val a: A, val b: B)` with `struct Q { val p: Pair<Pair<Int, Int>, Int> }` are checked
- **THEN** the file typechecks

#### Scenario: A cycle across modules
- **WHEN** `a/one.prism` declares `public struct One { val two: Two? }` and imports `/b/two`, which declares `public struct Two { val one: One }` and imports `/a/one`
- **THEN** checking `a/one.prism` reports `E4023` at `One` and checking `b/two.prism` reports it at `Two`, each file seeing the other's definition through its ABI, and `prism check`, which stops at the first file with errors, reports the first of them

### Requirement: Cross-Module Imported Symbol and Visibility Validation
Phase 2 body checking MUST typecheck expressions against symbols exported in Phase 1 `FileAbi` from imported modules and enforce visibility boundaries.

#### Scenario: Accessing exported public function from imported package
- **WHEN** a file imports another module and calls an exported `public` function
- **THEN** the call resolves against the imported `FileAbi` signature and typechecks correctly

#### Scenario: Accessing package-visibility symbol across packages rejected
- **WHEN** a file imports a module from a different package and attempts to access a declaration marked with `package` visibility
- **THEN** the type checker rejects the access with a visibility access violation error (`E4007`)

#### Scenario: Package-visibility type named in an annotation across packages rejected
- **WHEN** a file in another package names a `package struct` or `package enum` in a parameter, return, field, variant payload or variable annotation (e.g. `fun g(s: Secret): Int`)
- **THEN** the type checker emits `E4007` at the annotation

#### Scenario: Accessing package-visibility symbol within same package succeeds
- **WHEN** a file accesses a `package`-visible declaration defined in another file within the identical package directory
- **THEN** the declaration resolves and typechecks successfully

### Requirement: A Field Is Visible Where Its Modifier Allows
A field marked `private` MUST be visible only in its struct's file, a field marked `package` only in files of its struct's package directory, and a field marked `public` or unmarked wherever its struct is visible. A field MUST never be more visible than its struct.

#### Scenario: Unmarked fields keep their meaning
- **WHEN** `shop/models.prism` exports `public struct Order { val price: Int }` and a file importing `/shop/models` declares `fun f(o: &Order): Int = o.price` and `fun g(): Order = Order(3)`
- **THEN** the file typechecks, as before field visibility

#### Scenario: A package field is visible in its package
- **WHEN** `shop/models.prism` declares `package shop` and `public struct Order { package val cost: Int, val price: Int }`, `shop/report.prism` in the same package declares `fun margin(o: &Order): Int = o.price - o.cost`, and `app/main.prism` declares `fun cost(o: &Order): Int = o.cost`, each importing `/shop/models`
- **THEN** `shop/report.prism` typechecks, and `app/main.prism` is rejected with `E4007` at `cost`

### Requirement: Hidden Fields Are Not Accessed
Where a field is not visible, reading, writing or borrowing it, capturing its path, or reading, writing or borrowing it through a bare name in an extension body MUST be `E4007`, through any `&`, `&mut`, `Heap<T>` or `?.`, naming the field, its visibility and its struct's module. When nothing else resolves the name, a hidden field MUST be reported with `E4007`, not `E4006`. Copying, moving, cloning, dropping and comparing whole values MUST be unaffected.

#### Scenario: Reading and writing a private field from another file
- **WHEN** `bank/account.prism` exports `public struct Account { private var balance: Int, val owner: String }`, `public fun open(owner: String): Account = Account(0, owner)` and `public mut fun Account.deposit(n: Int): Unit { balance += n }`, and a file importing `/bank/account` declares `fun f(a: &mut Account): Int { a.balance = 5; return a.balance }` and `fun g(a: &Account): Int = a.owner.length`
- **THEN** the type checker emits `E4007` at each `balance` in `f`, naming the private field `balance` of `bank/account`, and accepts `g`

#### Scenario: A private field in its own file
- **WHEN** a file declares `struct Account { private var balance: Int }`, `mut fun Account.deposit(n: Int) { balance += n }` and `fun main() { var a = Account(1); a.deposit(2); println(a.balance) }`, and runs with `--check-allocations`
- **THEN** stdout is `3`, and the exit status is 0

#### Scenario: Whole values with hidden fields are used freely
- **WHEN** `lib/id.prism` exports `public struct Id : Copy { private val n: Int }` and `public fun id(n: Int): Id = Id(n)`, and a file importing `/lib/id` and `/prism/core` runs `fun main() { val a = id(1); val b = a; println(a == b); println(a == id(2)) }` with `--check-allocations`
- **THEN** stdout is `true` then `false`, and the exit status is 0

### Requirement: Constructing a Struct Needs Every Field Visible
A construction of a struct, positional or named, MUST be rejected with `E4007` where a field it gives, or a field without a default value that it omits, is not visible, naming the first such field. A struct with a `private` field without a default MUST therefore be constructed only in its own file, while a hidden field with a default MAY be omitted anywhere the struct is visible, since its own file's default initializes it.

#### Scenario: A handle cannot be forged
- **WHEN** `lib/handle.prism` exports `public struct Handle : Copy { private val word: Int }` and `public fun make(): Handle = Handle(7)`, and a file importing `/lib/handle` declares `fun forge(): Handle = Handle(7)` and `fun named(): Handle = Handle(word = 7)`
- **THEN** `lib/handle.prism` typechecks, and the type checker emits `E4007` for each construction in the importing file, naming the private field `word`

#### Scenario: A hidden field with a default is omitted
- **WHEN** `lib/model.prism` exports `public struct Model { private val id: Int = 7, public val title: String }`, and a file importing `/lib/model` declares `fun make(): Model = Model(title = "a")` and `fun forge(): Model = Model(id = 1, title = "a")`
- **THEN** `make` typechecks, and the type checker emits `E4007` for `forge`, naming the private field `id`

### Requirement: Parameterless Closures Are Checked as Closures
A closure without parameters, including a trailing lambda or brace argument, MUST be typechecked as a function value, never as an eagerly evaluated block. When checked against an expected function type, its body MUST be checked in that type's composable context. When the expected type is not a function type, the closure MUST be rejected with the mismatch code of the site where it is checked: `E4004` for an argument, `E4005` for a returned value and `E4002` elsewhere.

#### Scenario: Trailing lambda passed to a non-function parameter rejected
- **WHEN** checking `fun takesInt(n: Int) { }` and `fun f() { takesInt { 42 } }`
- **THEN** the type checker reports an argument type mismatch (`E4004`) between `Int` and the closure's function type

#### Scenario: Non-composable trailing lambda inside a compose fun
- **WHEN** checking `compose fun Child() { }`, `fun later(f: () -> Unit) { }` and `compose fun P() { later { Child() } }`
- **THEN** the type checker reports an invalid compose context error (`E4008`) for the call to `Child`

#### Scenario: Parameterless trailing lambda checked against its parameter type
- **WHEN** checking `fun run(body: () -> Int): Int = body()` and `fun f(): Int = run { 1 }`
- **THEN** the closure checks against `() -> Int` and the program typechecks without errors

### Requirement: Trailing Lambdas Bind to the Last Parameter
A trailing lambda MUST be bound to the callee's last parameter, for every callee: declared, extension (the receiver is not a parameter), generic (inferring type arguments as usual), function-typed value, struct constructor (last field) or variant (last payload), unless that parameter is a vararg. The arguments inside the parentheses MUST bind as they would without it, and a parameter they leave unset other than the last MUST take its default or be reported missing (`E4004`).

#### Scenario: Trailing lambda binds to the last parameter
- **WHEN** running `fun Button(label: String = "", onClick: () -> Unit = {}, content: () -> Unit) { print(label); onClick(); content() }` called as `Button(onClick = { println("hi") }) { println("content") }`
- **THEN** `label` takes its default, `onClick` the named closure and `content` the trailing lambda, so the program prints `hi` then `content`

#### Scenario: Trailing lambda binds to the last parameter of every callee
- **WHEN** a trailing lambda is passed to a generic function (`pick(3) { it + 1 }` for `fun <T: Copy> pick(value: T, choose: (T) -> T): T`), an extension (`2.twice { println(it) }` for `fun Int.twice(action: (Int) -> Unit)`), a function-typed value (`f(1) { println("body") }` for `f: (Int, () -> Unit) -> Unit`), a struct constructor (`Handler("h") { println("run") }` for `struct Handler(name: String, run: () -> Unit)`), a variant (`Event.Click(5) { println(it) }` for `enum Event { Click(Int, (Int) -> Unit) }`) or a function whose vararg comes before its last parameter (`on(1, 2) { println("run") }` for `fun on(vararg keys: Int, action: () -> Unit)`)
- **THEN** it binds to the last parameter, field or payload, and the program runs with the lambda in that position

### Requirement: Trailing Lambdas Need a Free Last Parameter
A trailing lambda for a callee whose last parameter is already given an argument, by position or by name, or for a callee without parameters, MUST be rejected with `E4004`, naming that parameter.

#### Scenario: Trailing lambda for a last parameter already given rejected
- **WHEN** checking `fun Button(label: String = "", content: () -> Unit)` called as `Button(content = {}) { }` or `Button("a", {}) { }`, `f(1, {}) { }` for `f: (Int, () -> Unit) -> Unit`, or `Handler(run = {}) { }` for `struct Handler(name: String, run: () -> Unit)`
- **THEN** the type checker reports `E4004`, saying the trailing lambda is passed to the last parameter or field (`'content'`, `parameter 2`, `'run'`), which is already given an argument

#### Scenario: Trailing lambda for a callee without parameters rejected
- **WHEN** checking `fun none() { }` called as `none { }`
- **THEN** the type checker reports `E4004`, saying the function takes no parameters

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

### Requirement: Canonical Nominal Type Identity
Every struct and enum MUST have a canonical identity made of its defining module (the root-relative file path without extension, such as `a/lib`) and its name. Two nominal types MUST be equal only when their identities are equal, regardless of how each type was written or obtained (annotation, constructor call, enum variant, imported signature).

#### Scenario: Same-named structs from different modules stay distinct
- **WHEN** module `a/lib` declares `public struct User { val name: String }` and `public struct Order { val user: User }`, module `b/lib` declares `public struct User { val id: Int }`, and a file importing both evaluates `o.user.id` for `o: Order`
- **THEN** `o.user` has type `a/lib`'s `User` and the type checker emits `E4006` for `id`

#### Scenario: Built-in Range distinct from a user struct named Range
- **WHEN** a file declares `struct Range { val a: Int, val b: String }` and checks `val r: Range = 1..10` inside a function body
- **THEN** the type checker emits `E4002`

#### Scenario: Struct and enum never equal
- **WHEN** a value of an enum type initializes a local annotated with a struct type, or the reverse
- **THEN** the type checker emits `E4002`, even when the two types share a name across different modules

#### Scenario: Annotation and constructor denote the same type
- **WHEN** `val a: User = User("x")` is declared and `a` is passed to `fun read(u: User): String`
- **THEN** the call typechecks successfully

### Requirement: Imported Signatures Keep Their Declared Types
A type in an imported signature MUST denote the same type the exporting file declared. Nominal names resolve in the exporter's context, never the importer's, and nested function, nullable and reference types MUST keep their structure.

#### Scenario: Higher-order parameter type across files
- **WHEN** an imported module declares `public fun hof(f: ((Int) -> Int) -> Int): Int` and the importer calls `hof { k -> k(1) }`
- **THEN** `k` has type `(Int) -> Int` and the call typechecks successfully

#### Scenario: Function type returning a nullable across files
- **WHEN** an imported module declares `public fun pick(f: (Int) -> Int?): Int` and the importer calls `pick { x -> null }`
- **THEN** the closure is checked against `(Int) -> Int?` and the call typechecks successfully

### Requirement: Operators Read Through References
Operator operands (arithmetic, comparison, equality, logical, unary and range bounds), and `if` and subjectless-`when` conditions, MUST be typed after peeling every `&`, `&mut` and `Heap<T>` layer, so a borrowed or boxed value can be read by operators. Positions that expect a value of type `T` (arguments, initializers, returns, assignment values) accept a `&T` or a `Heap<T>` only by copying a `Copy` value out of it, as the `references` spec defines.

#### Scenario: Arithmetic on a borrowed integer
- **WHEN** `fun f(a: &Int): Int = a + 1` is checked
- **THEN** the function typechecks successfully

#### Scenario: Equality between a borrow and a value
- **WHEN** `fun f(a: &Int, b: Int): Bool = a == b` is checked
- **THEN** the function typechecks successfully

#### Scenario: Borrowed boolean as a condition
- **WHEN** `fun f(c: &Bool): Int = if (c) 1 else 2` is checked
- **THEN** the function typechecks successfully

#### Scenario: Borrow passed where a value is expected
- **WHEN** `fun g(s: String): Int` is declared and `fun f(a: &String): Int = g(a)` is checked
- **THEN** the type checker rejects the argument with `E4017`, as a move out of the borrow `a`

#### Scenario: Operators on boxed values
- **WHEN** `fun f(h: Heap<Int>, r: &Heap<Int>, c: Heap<Bool>): Int = if (c && h == r) h + r * 2 else -h` is checked
- **THEN** the function typechecks successfully

### Requirement: Return and Argument Mismatch Codes
A value whose type is incompatible with the return type of its enclosing function or closure MUST be reported as `E4005`. A value incompatible with a parameter type (positional, named or trailing-lambda argument, struct constructor field, or enum payload) MUST be reported as `E4004`. Both codes MUST also apply inside an `if`/`when` branch or block's final expression producing that value.

#### Scenario: Returned value of the wrong type
- **WHEN** `fun f(): Int { return "s" }` or `fun f(): Int = "s"` is checked
- **THEN** the type checker emits `E4005`

#### Scenario: Returning a value from a Unit function
- **WHEN** `fun f() { return 5 }` is checked
- **THEN** the type checker emits `E4005`

#### Scenario: Mismatch inside a returned branch
- **WHEN** `fun f(c: Bool): Int { return if (c) "a" else 1 }` is checked
- **THEN** the type checker emits `E4005` for `"a"`

#### Scenario: Argument of the wrong type
- **WHEN** `fun f(a: Int): Int` is declared and `f("s")`, `f(a = "s")` or the struct constructor `P("s")` for `struct P { val x: Int }` is checked
- **THEN** the type checker emits `E4004`

#### Scenario: Other expectations keep the generic mismatch code
- **WHEN** `val x: Int = "s"` is checked inside a function body, or a default value `b: Int = "s"` is checked
- **THEN** the type checker emits `E4002`

#### Scenario: Type name in return position is not a mismatch
- **WHEN** `struct User { val name: String }` is declared and `fun f(): User = User` is checked
- **THEN** the type checker emits `E4002` stating that `User` is a type, not a value

### Requirement: A Return Inside a Lambda Names the Lambda
A `return` inside a lambda MUST be written with the lambda's label, `return@label`, the label being the name of the function the lambda is written as an argument of (`return@forEach` in `xs.forEach { ... }`, `return@Column` in `Column { ... }`). It leaves that lambda, and its value is checked against the lambda's result. A `return` without a label inside a lambda MUST be rejected with `E4005`, with a help that writes the labelled form: in Kotlin it leaves the enclosing function, which no lambda can do until non-local returns exist, and before this requirement it left the lambda silently. A label that is not the innermost lambda's (an outer lambda's, the enclosing function's, any label outside a lambda) MUST be rejected with `E4005` too, since it also asks for a non-local return. A lambda that is not written as an argument of a named function (`val f = { ... }`) has no label: its result is its last expression. A member of an object expression written inside a lambda is a function of its own, and its `return` takes no label.

#### Scenario: A return without a label inside a lambda
- **WHEN** `fun f(xs: List<Int>) { xs.forEach { if (it > 1) return } }` is checked
- **THEN** the type checker emits `E4005` for the `return`, and its help writes `return@forEach`

#### Scenario: A return without a label in a nested lambda
- **WHEN** `fun f(xs: List<List<Int>>) { xs.forEach { row -> row.forEach { if (it > 1) return } } }` is checked
- **THEN** the type checker emits `E4005`, and its help writes `return@forEach`

#### Scenario: A return without a label in a lambda of a composable
- **WHEN** `@Composable fun Screen(show: Boolean) { Column { if (!show) return; Text("shown") } }` is checked
- **THEN** the type checker emits `E4005`, and its help writes `return@Column`

#### Scenario: A labelled return leaves the lambda
- **WHEN** `fun count(xs: List<Int>): Int { var n = 0; xs.forEach { if (it > 1) return@forEach; n += 1 }; return n }` is called with `listOf(1, 2, 3, 1)`, and `xs.map { if (it > 1) return@map 0; it }` is printed for the same list
- **THEN** the results are `2` and `[1, 0, 0, 1]`: each `return@label` ends one call of the lambda, with its value

#### Scenario: A label that is not the innermost lambda's
- **WHEN** `rows.forEach { row -> row.map { if (it > 1) return@forEach; it } }`, `fun f(xs: List<Int>) { xs.forEach { return@f } }` and `fun g() { return@g }` are checked
- **THEN** the type checker emits `E4005` for each: the first two name something outside the innermost lambda, with a help that writes `return@map` and `return@forEach`, and the third is in no lambda

#### Scenario: A lambda without a label
- **WHEN** `val f = { x: Int -> if (x > 1) return; println(x) }` is checked in a function body
- **THEN** the type checker emits `E4005`, with a help saying that the lambda has no label and that its result is its last expression

#### Scenario: A return in an object expression inside a lambda
- **WHEN** `xs.forEach { val c = object : Comparator<Int> { override fun compare(a: Int, b: Int): Int { return a - b } }; println(c.compare(it, 1)) }` is run
- **THEN** it compiles: the `return` leaves `compare`

### Requirement: Closure Parameter Inference
A closure parameter MUST get its type from the expected function type, or from its own type annotation if the grammar allows one. A closure parameter with neither MUST be rejected with a cannot-infer error (`E4013`) naming the parameter.

#### Scenario: Unannotated closure parameter without an expected type
- **WHEN** a body declares `val g = { x -> x + 1 }`
- **THEN** the type checker emits `E4013` naming the parameter `x`

#### Scenario: Calls through an uninferred closure are not silently accepted
- **WHEN** a body declares `val g = { x -> x + 1 }` followed by `val s: String = g("str")`
- **THEN** the type checker emits `E4013` for `x` and does not accept the program

#### Scenario: Closure against an expected function type still inferred
- **WHEN** a closure `{ x -> x + 1 }` is passed to a parameter of type `(Int) -> Int`
- **THEN** `x` has type `Int` and the closure typechecks successfully

#### Scenario: Closure initializing an annotated value
- **WHEN** a file declares the top-level `val TWICE: (Int) -> Int = { n -> n * 2 }`, or a body declares `val g: (Int) -> Int = { x -> x + 1 }`
- **THEN** the annotation is the closure's expected type, so `n` and `x` have type `Int` and the file typechecks successfully

### Requirement: Order-Independent Inference of Private Declarations
The inferred type of an unannotated private top-level function or variable MUST be the same wherever it is used in the file, regardless of declaration order. A declaration whose inferred type depends on itself MUST be rejected with a cannot-infer error (`E4013`) that asks for an explicit type.

#### Scenario: Use before an inferred function declaration
- **WHEN** `fun g(): String { val s: String = h(); return s }` precedes `fun h() = 42`
- **THEN** the type checker emits `E4002`, exactly as when the declarations are swapped

#### Scenario: Use before an inferred top-level value
- **WHEN** `fun g(): String = top` precedes `val top = 42`
- **THEN** the type checker emits `E4005`

#### Scenario: Recursive inferred function
- **WHEN** `fun fact(n: Int) = if (n < 1) 1 else n * fact(n - 1)` is checked
- **THEN** the type checker emits `E4013` for `fact`

#### Scenario: Errors in an inferred body reported once
- **WHEN** `fun h() = undefinedThing` is used by a function declared before it
- **THEN** the type checker emits `E4001` exactly once

### Requirement: Ambiguous Imported Names Rejected at Use
When two imported modules export the same name and a file uses that name as a value or a type, or calls it with arguments that a function of each accepts with equal parameter types, the type checker MUST reject the use with `E4012`, naming both modules. Importing both modules without using the name MUST be accepted. A top-level declaration of the file with the name of an imported symbol MUST be accepted and tried first.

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

### Requirement: Discarded Block Values
The final expression of a block body whose value is discarded MUST be typechecked, but its type MUST be ignored. A block body's value is discarded when it is the body of a block-bodied function returning `Unit` (declared or implied), or the body of a closure whose expected return type is `Unit`. Expression bodies are never discarded.

#### Scenario: Unit function ending in a non-Unit call
- **WHEN** `fun g(): Int = 1` is declared and `fun f() { g() }` is checked
- **THEN** the function typechecks successfully

#### Scenario: Unit closure ending in a non-Unit expression
- **WHEN** `fun run(f: (Int) -> Unit)` is declared and `run { x -> x + 1 }` is checked
- **THEN** the call typechecks successfully

#### Scenario: Errors in a discarded expression still reported
- **WHEN** `fun f() { undefinedThing }` is checked
- **THEN** the type checker emits `E4001`

#### Scenario: Expression body of a Unit function still checked
- **WHEN** `fun g(): Int = 1` is declared and `fun f(): Unit = g()` is checked
- **THEN** the type checker emits `E4005`

### Requirement: Half-Open Ranges
A half-open range `a..<b` MUST be typed exactly like a closed range `a..b`: both operands are checked as `Int`, and the result has the built-in `Range` type. An `in a..<b` pattern in a `when` MUST be checked like `in a..b`, with both bounds checked against the subject's type.

#### Scenario: Half-open range has the Range type
- **WHEN** `fun f(n: Int) { val r = 0..<n }` is checked
- **THEN** the program typechecks without errors and `r` has the built-in `Range` type

#### Scenario: Non-Int bound rejected
- **WHEN** `fun f() { val r = 0..<"s" }` is checked
- **THEN** the type checker emits `E4002`

#### Scenario: Half-open range pattern
- **WHEN** `fun f(x: Int): String = when (x) { in 0..<10 -> "small", else -> "large" }` is checked
- **THEN** the program typechecks without errors

### Requirement: Compound Assignment Typing
`t op= v` MUST typecheck as `t = t op v` with `t` written once. The target MUST be writable under the rules for `=` (`E4003` otherwise). The operator MUST apply to the target's type and the value's type: built in for two numbers whose operator's result has the target's type, and for a `String` with any text form for `+=` only, else through an operator function (`operators`). Otherwise the type checker MUST report `E4002`, with help naming the operand types the operator accepts.

#### Scenario: Compound assignment of numbers and strings
- **WHEN** a body runs `var n = 1; n += 2; n -= 1; n *= 3; n /= 2; n %= 2`, `var d = 1.5; d += 0.5; d %= 1.0` and `var s = "a"; s += "b"`
- **THEN** the body typechecks successfully

#### Scenario: Compound assignment through fields and references
- **WHEN** `struct Counter { var count: Int }` and `mut fun Counter.bump() { count += 1; this.count *= 2 }` are declared, and `fun f(r: &mut Int, c: &mut Counter, k: &Int) { *r += k; c.count -= 1 }` is checked
- **THEN** the file typechecks successfully, and the value `k` is read through its reference

#### Scenario: Compound assignment to an immutable target rejected
- **WHEN** `struct P { val x: Int; var y: Int }` is declared and a body of `fun f(r: &Int, q: P)` runs `val n = 1; n += 1`, `var p = P(1, 2); p.x += 1`, `q.y += 1` or `*r += 1`
- **THEN** the type checker emits `E4003` for each but `q.y += 1`, as it does for `=`: `y` is a `var` field, writable through any path, the `val` parameter `q` included (references, "Var Fields Are Writable Through Any Path")

#### Scenario: Compound operator not applicable rejected
- **WHEN** a body of `fun f(a: Int?)` runs `var n = 1; n += "a"`, `var s = "a"; s -= "b"`, `var m = a; m += 1`, `var x = 1; x += 1.0` or `var b = true; b += true`
- **THEN** the type checker emits `E4002` for each, with help saying which operand types the operator accepts; `var m: Int? = 1; m += 1` typechecks, `m` being narrowed by its initializer ("Facts About Var Locals")

#### Scenario: Compound assignment does not consume its value
- **WHEN** `fun take(s: String) {}` is declared and `fun f(t: String) { var s = "a"; s += t; take(t) }` is checked
- **THEN** the file passes `prism check`, because `+=` reads `t` in place

#### Scenario: Compound assignment across number types
- **WHEN** a body runs `var l = 0L; l += 1; var d = 0.5; d *= 2; var x = 1f; x -= l`, and another runs `var b: Byte = 1; b += 1` or `var i = 0; i += 1L`
- **THEN** the first typechecks, and the type checker emits `E4002` for `b += 1`, whose sum is an `Int`, and for `i += 1L`, whose sum is a `Long`

#### Scenario: A string takes any text form
- **WHEN** `fun main() { var s = "n="; s += 1; s += 'c'; s += 2.5; println(s) }` runs with `--check-allocations`
- **THEN** it prints `n=1c2.5`, and the exit status is 0

### Requirement: Compound Assignment to a Reference Binding
A compound assignment whose target is a binding of reference type MUST be rejected, because it would re-point the binding to a number or a string: with `E4002` for a `var` binding and `E4003` alone for a `val`, with help suggesting `*r op= v` when the reference is `&mut`, or saying that a shared borrow cannot be written through.

#### Scenario: Compound assignment to a reference binding rejected
- **WHEN** `fun f(r: &mut Int) { r += 1 }` and `fun g(a: Int) { var x = 1; var r: &mut Int = &mut x; r += a }` are checked
- **THEN** the type checker emits `E4003` for `f` and `E4002` for `g`, with help suggesting `*r += 1` and `*r += a`

### Requirement: Output Built-In Arguments
`print` and `println` (`/prism/core`) MUST take one positional argument, `println` also none, with a text form by the rule of template parts ("Built-In Text Forms of Template Parts", "Other Template Parts Call toString"). An argument without one (a nullable, `Unit`, a function value, a type parameter that is not a word, or a struct or enum without a usable `toString()`) MUST be `E4026`, with a template part's help. Another count or a named argument MUST be `E4004`. A call MUST have type `Unit`.

#### Scenario: Printing an unsupported value
- **WHEN** `struct P { val x: Int }` is declared without a `toString()` and `fun f(n: Int?) { println(P(1)); println(n); println({ 1 }) }` is checked
- **THEN** the type checker emits `E4026` for each of the three arguments, the first with help suggesting `fun P.toString(): String` and the second with help suggesting `?:`

#### Scenario: Wrong argument count or form
- **WHEN** `fun f() { print(); println(1, 2); println(value = 1) }` is checked
- **THEN** the type checker emits `E4004` for each of the three calls

### Requirement: Printed Arguments Are Read in Place
The argument of `print` or `println` MUST be read in place through its `&`, `&mut` and `Heap<T>` layers, never moved. A `Copy` scalar (`Int`, `Double`, `Bool`, `Char`) MUST be passed by value, copied out, and a `String` borrowed implicitly, as for a `&String` parameter. Any other type MUST be printed through the `toString()` that `x.toString()` resolves, called with a shared borrow of the argument, its result printed and then dropped.

#### Scenario: Printing scalars and strings
- **WHEN** `fun f(r: &Int, s: String) { print(1); println(2.5); println(true); println('c'); println(r); println(s); println(s); println() }` is checked
- **THEN** the file typechecks, and `s` is not moved by either call

#### Scenario: Printing a value through its toString
- **WHEN** `struct P { val x: Int }` and `fun P.toString(): String = "P(" + x.toString() + ")"` are declared, and `fun f(p: P) { println(p); println(p) }` is checked
- **THEN** the file typechecks, each call borrows `p` for its `toString()` call, and `p` is not moved

#### Scenario: Printing boxed values
- **WHEN** `fun f(h: Heap<Int>, s: Heap<String>) { println(h); println(s); println(s) }` is checked
- **THEN** the file typechecks, and neither `h` nor `s` is moved

### Requirement: String Length
A `String` MUST have a built-in member `length` of type `Int`, read without parentheses through any `&`, `&mut` and `Heap<T>` layers, and `s?.length` on a `String?` MUST have type `Int?`. `length` is not a function: `s.length()` MUST be rejected as calling an `Int` (`E4004`), as a call of a field of type `Int` is.

#### Scenario: Reading the length
- **WHEN** `fun f(a: String, b: &String, c: String?): Int = a.length + b.length + (c?.length ?: 0)` is checked
- **THEN** the file typechecks successfully

#### Scenario: Calling the length
- **WHEN** `fun f(s: String): Int = s.length()` is checked
- **THEN** the type checker emits `E4004`, saying that `Int` cannot be called

### Requirement: String Characters Are Values
`s[i]` on a `String`, read through any `&`, `&mut` and `Heap<T>` layers, MUST take an `Int` index (`E4002` otherwise) and have type `Char`. A string's character MUST be a value, not a place: it is computed from the string, so `s[i] = c` MUST be rejected with `E4003`, with help saying that strings are immutable, and a borrow of `s[i]`, written or implicit, MUST borrow a temporary holding the character.

#### Scenario: Reading a character
- **WHEN** `fun f(s: &String, i: Int): Char = s[i + 1]` is checked
- **THEN** the file typechecks successfully

#### Scenario: Assigning a character rejected
- **WHEN** `fun f() { var s = "ab"; s[0] = 'c' }` is checked
- **THEN** the type checker emits `E4003` at `s[0]`, with help saying that the characters of a string cannot be assigned

#### Scenario: A non-integer index rejected
- **WHEN** `fun f(s: String): Char = s['a']` is checked
- **THEN** the type checker emits `E4002`, expecting `Int`

### Requirement: Scalars Have a Built-In toString
An `Int`, `Double`, `Bool` or `Char`, read through any `&`, `&mut` and `Heap<T>` layers, MUST have the member `toString()` that `/prism/core` declares in Prism (`public fun Int.toString(): String`), called as an extension with a shared receiver. `x?.toString()` on a nullable of one of these MUST have type `String?`. Arguments MUST be `E4004`. On any other type, `toString` MUST be an ordinary name, resolved to a field or an extension like any other member (`E4006` when none exists).

#### Scenario: Converting scalars to strings
- **WHEN** `fun f(n: Int, d: &Double, b: Bool, c: Char, m: Int?): String = n.toString() + d.toString() + b.toString() + c.toString() + (m?.toString() ?: "")` is checked
- **THEN** the file typechecks successfully

#### Scenario: toString takes no arguments
- **WHEN** `fun f(n: Int): String = n.toString(10)` is checked
- **THEN** the type checker emits `E4004` for the argument, `toString()` being declared with no parameter

#### Scenario: toString of a struct is an extension
- **WHEN** `struct Point : Copy { val x: Int, val y: Int }`, `enum Color { Red }`, `fun Point.toString(): String = x.toString() + "," + y.toString()`, `fun f(p: Point): String = p.toString()` and `fun g(c: Color): String = c.toString()` are checked
- **THEN** the type checker accepts `f` and the extension, and emits `E4006` for `toString` on `Color`

#### Scenario: toString through a box
- **WHEN** `fun f(h: Heap<Int>, r: &Heap<Char>): String = h.toString() + r.toString()` is checked
- **THEN** the file typechecks successfully

### Requirement: Heap Construction
A call `Heap(value)` MUST construct a `Heap<T>` holding `value`, where `T` is the call's explicit type argument (`Heap<Int?>(1)`), else the contents' type of the expected `Heap<T>`, else the type of `value`. The argument MUST be checked against `T` in a consuming position. Exactly one positional argument MUST be given, or the call is `E4004`.

#### Scenario: Boxing a value
- **WHEN** `enum Expr { Lit(Int), Add(Heap<Expr>, Heap<Expr>) }` is declared and `fun f(): Expr = Expr.Add(Heap(Expr.Lit(1)), Heap(Expr.Lit(2)))` and `fun g(): Heap<Int> { val h = Heap(1); return h }` are checked
- **THEN** both typecheck, and `h` has type `Heap<Int>`

#### Scenario: The expected type gives the contents' type
- **WHEN** `fun f(): Heap<Int?> = Heap(1)` and `fun g(): Heap<Int?> = Heap<Int?>(null)` are checked
- **THEN** both typecheck, the `1` being converted to `Int?` before it is boxed

#### Scenario: The boxed value is consumed
- **WHEN** `struct User { val name: String }` is declared and `fun f(u: User): Heap<String> = Heap(u.name)` and `fun g(u: User): Heap<User> = Heap(u)` are checked
- **THEN** the type checker emits `E4017` for `u.name` and accepts `g`

#### Scenario: Wrong arguments of Heap rejected
- **WHEN** `fun f() { val a = Heap(); val b = Heap(1, 2); val c = Heap(value = 1); val d = Heap<Int>("x") }` is checked
- **THEN** the type checker emits `E4004` for each call, the last for `"x"`, an argument that does not fit `Int`

#### Scenario: Borrows in the type argument rejected
- **WHEN** `fun f(a: Int) { val h = Heap<&Int>(&a) }` is checked
- **THEN** the type checker emits `E4022`

### Requirement: The Name Heap Is Built In
`Heap` in call position MUST name the built-in constructor whatever is in scope. A top-level function, struct, enum or `val` named `Heap` MUST be rejected with `E4010`, and `Heap` named without a call MUST be rejected with `E4001`.

#### Scenario: A declaration named Heap rejected
- **WHEN** a file declares `struct Heap(val x: Int)` or `fun Heap(x: Int): Int = x`
- **THEN** the type checker emits `E4010`, saying that the declaration would hide the built-in `Heap`

#### Scenario: Heap is not a value
- **WHEN** `fun f() { val make = Heap }` is checked
- **THEN** the type checker emits `E4001` for `Heap`

### Requirement: Heap Types Are Invariant
`Heap<U>` MUST be assignable to `Heap<T>` only when `U` and `T` are the same type, because a box cannot change the representation of its contents. A mismatch MUST be reported like any other, with help saying that the contents can be converted when the box is built.

#### Scenario: A box is not a box of a nullable
- **WHEN** `fun g(h: Heap<Int?>) {}` is declared and `fun f(h: Heap<Int>) { g(h) }` and `fun k(h: Heap<Int>): Heap<Int?> = h` are checked
- **THEN** the type checker emits `E4004` for `f` and `E4005` for `k`, each with help suggesting that the box be built as a `Heap<Int?>`

#### Scenario: Branches of different boxes have no join
- **WHEN** `fun f(c: Bool) { val h = if (c) Heap(1) else Heap(null) }` and `fun g(c: Bool): Heap<Int?> = if (c) Heap(1) else Heap(null)` are checked
- **THEN** the type checker emits `E4002` for `f`, and accepts `g`, whose branches are each built as a `Heap<Int?>`

### Requirement: String Templates Have Type String
A string template MUST have type `String`, and each of its parts MUST be checked as an expression with no expected type, in the scope where the template appears: a name part resolves as the identifier would (a local, a parameter, a top-level value, a field of the receiver through implicit `this` in an extension body, or `this`).

#### Scenario: Templates are strings
- **WHEN** `fun f(n: Int): String = "n = $n"` and `fun g(n: Int): Int = "n = $n"` are checked
- **THEN** the type checker accepts `f` and emits `E4005` for `g`, which returns a `String` where an `Int` is declared

#### Scenario: Names resolve as in code
- **WHEN** `struct User { val name: String }`, `fun User.toString(): String = "user $name"` and `fun User.label(prefix: String): String = "$prefix: $this (${name.length})"` are checked
- **THEN** the file typechecks successfully: `$name` reads the receiver's field, and `$this` inserts the receiver through its `toString()` extension

### Requirement: Built-In Text Forms of Template Parts
A template part MUST be read through any `&`, `&mut` and `Heap<T>` layers. A `String` part MUST be inserted as it is, and an `Int`, `Double`, `Bool` or `Char` part as the text its built-in `toString()` gives. A part of type `Nothing` MUST be accepted. A template MUST NOT consume or mutate any of its parts.

#### Scenario: Parts of every built-in text type
- **WHEN** `fun f(n: Int, d: &Double, b: Bool, c: Char, s: &String, t: String, h: Heap<Int>): String = "$n $d $b $c $s $t $h ${s.length} ${n > 0}"` is checked
- **THEN** the file typechecks successfully

#### Scenario: A part is not moved
- **WHEN** `fun f(s: String): String { val t = "$s!"; return s + t }` is checked
- **THEN** the file typechecks successfully, since the template does not move `s`

### Requirement: Other Template Parts Call toString
A part of any other non-nullable type MUST be inserted as the result of `toString()` on it, resolved exactly as the method call `part.toString()` would be: a field, then an extension of the file or of a direct import, with the precedence and import rules of method calls. That member MUST be callable without arguments and return `String`, and an extension MUST take a shared receiver: a `mut fun` or `consuming fun` `toString()` is never called implicitly.

#### Scenario: A toString extension gives a text form
- **WHEN** `struct Point : Copy { val x: Int, val y: Int }`, `enum Color { Red, Green }`, `fun Point.toString(): String = "($x, $y)"`, `fun Color.toString(): String = when (this) { Color.Red -> "red"; Color.Green -> "green" }` and `fun f(p: &Point, c: Color): String = "$p is $c"` are checked
- **THEN** the file typechecks successfully
- **WHEN** `lib/geo.prism` declares `public struct Point(val x: Int, val y: Int)` and `public fun Point.toString(): String = "($x, $y)"`, and a file importing `/lib/geo` declares `fun f(p: Point): String = "at $p"`
- **THEN** the importing file typechecks successfully, calling the imported extension

### Requirement: Function Values Convert Only Without Changing Representation
A function value MUST convert to another function type only when parameters and result are equal or convert by `&mut T` to `&T` (also inside a nullable or function type), compose flags are equal, and each parameter's `escaping` flag is equal or set only in the target; otherwise its site's mismatch code (`E4002`, `E4004`, `E4005`) MUST be reported, with help suggesting a calling closure. A named function or variant constructor MAY convert its non-function parameters and result through any step.

#### Scenario: Converting a function value through a nullable parameter
- **WHEN** `fun show(n: Int?) {}` and `fun each(f: (Int) -> Unit) { f(1) }` are declared, and a body runs `val g: (Int?) -> Unit = show; each(g)`
- **THEN** the type checker emits `E4004` at `g` in `each(g)`, with help suggesting `{ x -> g(x) }`

#### Scenario: Converting a function value to a nullable result
- **WHEN** a body runs `val k = { 2 }; val m: () -> Int? = k`
- **THEN** the type checker emits `E4002` at `k` in the second declaration

#### Scenario: Branches joining function values of different representations
- **WHEN** `fun show(n: Int?) {}` and `fun count(n: Int) {}` are declared, and a body runs `val g: (Int?) -> Unit = show; val h = if (c) g else count` for a `Bool` `c`
- **THEN** the type checker emits `E4002` at `g`, since the branches join to `(Int) -> Unit`

#### Scenario: Named functions and closure literals still convert
- **WHEN** `fun show(n: Int?) {}`, `fun each(f: (Int) -> Unit) { f(1) }` and `fun pick(f: () -> Int?): Int? = f()` are declared, and a body runs `each(show)`, `val h: (Int) -> Unit = show` and `pick { 1 }`
- **THEN** the file passes `prism check`

#### Scenario: A named function's function-typed parameter converts as a value
- **WHEN** `fun each(f: (Int) -> Unit) { f(1) }` and `fun all(g: ((Int?) -> Unit) -> Unit) {}` are declared, and a body runs `all(each)`
- **THEN** the type checker emits `E4004` at `each`, because its parameter of type `(Int) -> Unit` would have to receive a `(Int?) -> Unit`

#### Scenario: A mutable reference parameter accepts a shared one
- **WHEN** `fun read(r: &Int): Int = r` is declared, and a body runs `val f: (&Int) -> Int = read; val g: (&mut Int) -> Int = f`
- **THEN** the file passes `prism check`

#### Scenario: A function value lent to a reference parameter
- **WHEN** `fun call(f: &(() -> Int)): Int = f()` is declared, and a body runs `val g: () -> Int = { 4 }; call(g); call(&g); call { 5 }`
- **THEN** the file passes `prism check`: lending a function value converts nothing

### Requirement: Escaping Parameters Are Part of Function Types
Whether each parameter of a function or function type is `escaping` MUST be part of its type, rendered `(escaping () -> Unit) -> Unit`. A function type whose parameter is unmarked MUST be assignable to one that is equal except that the parameter is `escaping`, in parameter position contravariantly as usual, and that step MUST keep the value's representation. The reverse MUST be a type mismatch.

#### Scenario: Unmarked parameters convert to escaping ones
- **WHEN** `fun runNow(f: () -> Unit) { f() }`, `fun keepIt(f: escaping () -> Unit) {}`, `fun register(r: (escaping () -> Unit) -> Unit) {}` and `fun now(r: (() -> Unit) -> Unit) {}` are declared, and `fun f() { register(runNow); register(keepIt); now(runNow); val g: (() -> Unit) -> Unit = runNow; register(g) }` and `fun h() { now(keepIt) }` are checked
- **THEN** the type checker accepts `f`, and emits `E4004` for `h`, saying that `(escaping () -> Unit) -> Unit` is not assignable to `(() -> Unit) -> Unit`

#### Scenario: A closure's parameters take the expected flags
- **WHEN** `fun keepIt(f: escaping () -> Unit) {}`, `fun register(r: (escaping () -> Unit) -> Unit) {}` and `fun now(r: (() -> Unit) -> Unit) {}` are declared, and `fun f() { register { g -> keepIt(g) } }` and `fun h() { now { g -> keepIt(g) } }` are checked
- **THEN** `f` passes `prism check`, because the closure's parameter `g` is `escaping`, and the borrow checker emits `E5007` for `h`, saying that the parameter `g` cannot escape

#### Scenario: Escaping types in diagnostics and dumps
- **WHEN** `fun keepIt(f: escaping () -> Unit): Int = 1` is declared and `fun h(): String = keepIt` is checked
- **THEN** the type checker emits `E4005`, naming the type `(escaping () -> Unit) -> Int`, and `prism dump-typed-tree` on a file declaring only `keepIt` shows its parameter `f` as escaping

### Requirement: Implicit Closure Parameter
A closure without a parameter header, checked against a function type with exactly one parameter, MUST have one parameter named `it`, bound as a `val` in the closure's scope with that parameter's type and `escaping` flag, as if written `{ it -> ... }`. Whether a closure has `it` MUST depend only on its header and its expected type, never on its body.

#### Scenario: it takes the expected parameter type
- **WHEN** `fun apply(f: (Int) -> Int): Int = f(1)` is declared and a body runs `val a = apply { it + 1 }` and `val g: (String) -> Int = { it.length }`
- **THEN** the file typechecks successfully, `it` having type `Int` in the first closure and `String` in the second

#### Scenario: it in a generic higher-order call
- **WHEN** `fun <T, R> map(x: T, f: (T) -> R): R = f(x)` is declared and a body runs `val n: Int = map(2) { it * 3 }` and `val s: String = map(2) { it.toString() }`
- **THEN** the file typechecks successfully: `T` is inferred as `Int` from the first argument before the closure is checked, and `R` from the closure's body

#### Scenario: it is a reference for a borrowed parameter
- **WHEN** `fun each(xs: &List<String>, f: (&String) -> Unit) { for (x in xs) f(x) }` and `fun count(s: &String): Int = s.length` are declared, and a body runs `var total = 0; each(listOf("a", "bc")) { total += it.length; total += count(it) }`
- **THEN** the file typechecks successfully, `it` having type `&String`, read through it by `.length` and passed on by `count(it)`

#### Scenario: it where a nullable function type is expected
- **WHEN** `fun apply(f: ((Int) -> Int)?, x: Int): Int { val fallback: (Int) -> Int = { -it }; val g = f ?: fallback; return g(x) }` is declared and `main` runs `val f: ((Int) -> Int)? = { it + 1 }`, `println(apply(f, 1))`, `println(apply({ x -> x * 2 }, 2))` and `println(apply({ it * 10 }, 4))`
- **THEN** the file typechecks successfully, each closure being checked against `(Int) -> Int` and then made nullable, and it prints `2`, `4` and `40`

#### Scenario: Unused it is accepted
- **WHEN** `fun each(f: (Int) -> Unit) { f(1) }` is declared and a body runs `each { println("x") }`
- **THEN** the file typechecks successfully

### Requirement: Closures Without an Implicit Parameter
A closure with a header, including the empty header `{ -> }`, a closure whose expected function type has no parameters, and a closure with no expected function type MUST have no implicit `it`. A use of `it` that no enclosing scope binds MUST be rejected with `E4001`, with help saying why the innermost closure has no `it`, or, outside any closure, which closures have one.

#### Scenario: it in a closure expecting no parameters rejected
- **WHEN** `fun run(f: () -> Int): Int = f()` is declared and `fun f(): Int = run { it }` is checked
- **THEN** the type checker emits `E4001` at `it`, with help saying that the closure's type `() -> Int` has no parameters, so it has no `it`

#### Scenario: it in a closure without an expected type rejected
- **WHEN** a body runs `val f = { it + 1 }`
- **THEN** the type checker emits `E4001` at `it`, with help saying that only a closure passed where a function of one parameter is expected has an implicit `it`

#### Scenario: it in a closure with a header rejected
- **WHEN** `fun apply(f: (Int) -> Int): Int = f(1)` is declared and `fun f(): Int = apply { x -> it + x }` and `fun g(): Int = apply { -> 1 }` are checked
- **THEN** the type checker emits `E4001` at `it` in `f`, with help saying that the closure declares its parameter `x`, and `E4004` for the closure of `g`, which declares zero parameters where one is expected

#### Scenario: it outside a closure rejected
- **WHEN** `fun f(): Int = it` is checked
- **THEN** the type checker emits `E4001` at `it`, with help saying that `it` names the parameter of a closure that expects one

### Requirement: Implicit Parameters Shadow Outer Names
The implicit `it` MUST shadow every outer binding of `it`: a variable, a parameter, and the `it` of an enclosing closure. A closure without an implicit `it` MUST see the `it` of the enclosing scope, as any other name.

#### Scenario: Nested closures each have their own it
- **WHEN** `fun apply(f: (Int) -> Int): Int = f(1)` and `fun show(f: (String) -> Int): Int = f("ab")` are declared and `fun f(): Int = apply { it + show { it.length } }` is checked
- **THEN** the file typechecks successfully: the outer `it` is an `Int`, the inner one a `String`

#### Scenario: A closure without it sees the enclosing it
- **WHEN** `fun apply(f: (Int) -> Int): Int = f(1)` and `fun run(f: () -> Int): Int = f()` are declared and `fun f(): Int = apply { run { it + 1 } }` and `fun g(it: String): Int = apply { it + 1 }` are checked
- **THEN** both typecheck successfully: in `f` the inner `it` is the outer closure's `Int`, and in `g` the closure's `Int` `it` shadows the `String` parameter

### Requirement: Header-Less Closures Expecting Several Parameters
A closure without a header checked against a function type with two or more parameters MUST be rejected with `E4004`, naming the expected parameter types, with help writing a header that declares them and saying that only a closure expecting one parameter has an implicit `it`.

#### Scenario: Header-less closure for two parameters rejected
- **WHEN** `fun pairs(f: (Int, String) -> Unit) { f(1, "a") }` is declared and a body runs `pairs { println(it) }`
- **THEN** the type checker emits `E4004` at the closure, saying that it expected 2 parameters of types `Int` and `String` but declares none, with help suggesting `{ a, b -> ... }`

### Requirement: Function Types With a Receiver
A function type with a receiver `T.(A) -> R` MUST be a function type whose first parameter is the receiver, of type `&T`, followed by the written parameters; with `mut`, the receiver's parameter MUST be `&mut T`. Whether a function type has a receiver MUST be part of its identity and of how it is rendered (`ColumnScope.(Int) -> Unit`, `mut Builder.() -> Unit`, `compose ColumnScope.() -> Unit`), and its `compose` and `escaping` flags MUST behave as for any function type.

#### Scenario: Receiver function types in diagnostics
- **WHEN** `struct ColumnScope : Copy {}` and `fun Column(content: ColumnScope.(Int) -> Unit) {}` are declared and `fun f(): String = Column` is checked
- **THEN** the type checker emits `E4005`, naming the type `(ColumnScope.(Int) -> Unit) -> Unit`

#### Scenario: Composable receiver function types keep their compose flag
- **WHEN** `struct ColumnScope : Copy {}`, `compose fun Item() {}`, `compose fun Column(content: compose ColumnScope.() -> Unit) { content(ColumnScope()) }`, `compose fun Screen() { Column { Item() } }` and `fun later(f: ColumnScope.() -> Unit) {}` are declared, and `compose fun P(content: compose ColumnScope.() -> Unit) { later(content) }` is checked
- **THEN** `Screen` typechecks, the lambda being checked in a composable context, and the type checker emits `E4004` at `content` in `later(content)`, because the compose flags differ

### Requirement: Receiver and Plain Function Types Convert in Place
A function value of a receiver function type MUST convert to the plain function type with the same parameters (`T.(A) -> R` to `(&T, A) -> R`, `mut T.(A) -> R` to `(&mut T, A) -> R`) and back, in place, under the other rules of "Function Values Convert Only Without Changing Representation": a shared receiver's type MAY become a mutable receiver's, and a mutable receiver's MUST NOT become a shared one's.

#### Scenario: Converting between receiver and plain function types
- **WHEN** `struct Scope : Copy {}`, `fun header(s: &Scope) {}`, `fun column(content: Scope.() -> Unit) { content(Scope()) }` and `fun plain(f: (&Scope) -> Unit) { f(Scope()) }` are declared, and a body runs `val h: (&Scope) -> Unit = header`, `column(h)`, `val c: Scope.() -> Unit = { }`, `plain(c)`, `val d: Scope.() -> Unit = { }`, `val m: mut Scope.() -> Unit = d` and `val p: (&mut Scope) -> Unit = m`
- **THEN** the file passes `prism check`

#### Scenario: A mutable receiver does not become a shared one
- **WHEN** `struct Builder { var size: Int }` and `fun read(f: Builder.() -> Unit) {}` are declared and a body runs `val m: mut Builder.() -> Unit = { size += 1 }; read(m)`
- **THEN** the type checker emits `E4004` at `m` in `read(m)`

### Requirement: Lambdas With a Receiver
A closure checked against a function type with a receiver MUST bind `this`, as a `val` of the receiver's parameter type, in its own scope before its parameters. Its header MUST declare the other parameters only, and a closure without a header MUST have the implicit `it` exactly when there is one other parameter. A closure with no expected type, or checked against a function type without a receiver, MUST have no receiver of its own.

#### Scenario: this in a lambda with a receiver
- **WHEN** `struct Scope : Copy { val depth: Int }` and `fun nest(f: Scope.(String) -> Int): Int = f(Scope(1), "ab")` are declared and a body runs `val a = nest { this.depth + it.length }` and `val b = nest { s -> depth + s.length }`
- **THEN** the file typechecks successfully: `this` has type `&Scope`, `it` and `s` have type `String`, and `depth` reads `this.depth`

#### Scenario: Receiver lambdas from every expected type
- **WHEN** `struct Scope : Copy { val depth: Int }`, `struct Section { val content: Scope.() -> Int }` and `fun <T> with(receiver: &T, block: T.() -> Int): Int = block(receiver)` are declared, and a body runs `val f: Scope.() -> Int = { depth }`, `val g: (Scope.() -> Int)? = { depth + 1 }`, `val s = Section { depth * 2 }` and `val n = with(Scope(3)) { depth }`
- **THEN** the file typechecks successfully, each closure having a receiver of type `&Scope`, the last one after `T` is inferred as `Scope` from the first argument

#### Scenario: A mutable receiver may be written through
- **WHEN** `struct Builder { var size: Int }` is declared and a body runs `val f: mut Builder.() -> Unit = { size += 1 }` and `val g: Builder.() -> Unit = { size += 1 }`
- **THEN** the type checker accepts both: `size` is a `var` field, writable through `g`'s shared `this` as through `f`'s mutable one; a `mut fun Builder.grow()` call in `g` would be `E4003`, because its `this` is a shared borrow

#### Scenario: A closure against a plain function type has no receiver
- **WHEN** `struct Scope : Copy { val depth: Int }` and `fun plain(f: (&Scope) -> Int): Int = f(Scope(1))` are declared and `fun f(): Int = plain { depth }` and `fun g(): Int = plain { this.depth }` are checked
- **THEN** the type checker emits `E4001` at `depth` in `f` and at `this` in `g`, saying that `this` is only available in an extension function or a lambda with a receiver

#### Scenario: The receiver is no implicit it
- **WHEN** `struct Scope : Copy { val depth: Int }` and `fun none(f: Scope.() -> Int): Int = f(Scope(1))` are declared and `fun g(): Int = none { it.depth }` is checked
- **THEN** the type checker emits `E4001` at `it`, with help saying that the closure's type `Scope.() -> Int` has no parameters besides its receiver, so it has no implicit `it`

#### Scenario: Parameter counts exclude the receiver
- **WHEN** `struct Scope : Copy {}` and `fun pair(f: Scope.(Int, Int) -> Int): Int = f(Scope(), 1, 2)` are declared and a body runs `pair { a, b -> a + b }` and `pair { it }`
- **THEN** the type checker accepts the first closure and emits `E4004` for the second, saying that it expected 2 parameters of types `Int` and `Int` but declares none

### Requirement: Calling Function Values With a Receiver
A value `f` of a receiver function type MUST be callable as `f(r, a)`, with the receiver as the first argument, as `r.f(a)`, and as `f(a)` when the innermost `this` has the receiver's type, which is then passed as the receiver. A call `f(a)` with one argument fewer than its parameters and no innermost `this` of the receiver's type MUST be rejected with `E4004`, saying that `f` takes a receiver of that type and how to pass one.

#### Scenario: Three ways to call a receiver function value
- **WHEN** `struct Scope : Copy { val depth: Int }` is declared and `fun a(f: Scope.(Int) -> Int): Int = f(Scope(1), 2)`, `fun b(f: Scope.(Int) -> Int): Int { val s = Scope(1); return s.f(2) }` and `fun Scope.c(f: Scope.(Int) -> Int): Int = f(2)` are checked
- **THEN** the file typechecks successfully, each call passing a `Scope` as the receiver of `f`

#### Scenario: A receiver function value called without a receiver
- **WHEN** `struct Scope : Copy {}` and `struct Other : Copy {}` are declared and `fun a(f: Scope.() -> Int): Int = f()` and `fun Other.b(f: Scope.() -> Int): Int = f()` are checked
- **THEN** the type checker emits `E4004` for each call, saying that `f` takes a receiver of type `Scope`, passed as `f(scope)` or `scope.f()`

### Requirement: Default Values Are Not Composable Contexts
A parameter's default value MUST be checked outside any composable context, also for a parameter of a composable, since its generator runs in the caller before the call. A composable call in a default value MUST be rejected with `E4008`, with a note that default values are not composable.

#### Scenario: A composable call in a default value rejected
- **WHEN** `compose fun Size(): Int = 4` and `compose fun Box(width: Int = Size()) { }` are checked
- **THEN** the type checker reports `E4008` for the call of `Size`, noting that default values are not composable

#### Scenario: A constant default of a composable
- **WHEN** `compose fun Box(width: Int = 4) { }` and `compose fun Screen() { Box() }` are checked
- **THEN** the file typechecks

### Requirement: Mutable State Handles Convert to Read-Only Ones
A borrow of a struct whose field is annotated `@Embedded` (standard-library, "Embedded Fields") MUST convert to a borrow of that field where the field's type is expected, and an argument of the struct's type MUST be borrowed implicitly for such a parameter: so `&MutableState<T>` converts to `&State<T>`, its embedded field, by no rule naming either. It MUST NOT apply by value, nor from the field's type back to the struct, nor from `MutableState<A>` to `State<B>` for another `B`.

#### Scenario: Passing a mutable handle as a read-only one
- **WHEN** `fun show(s: &State<Int>): Int = s.value` and `fun main() { val m = mutableStateOf(7); println(show(m)) }` run
- **THEN** stdout is `7`

#### Scenario: Type arguments inferred through the conversion
- **WHEN** `fun <T : Copy> get(s: &State<T>): T = s.value` and `fun main() { println(get(mutableStateOf(5))) }` run
- **THEN** stdout is `5`: the `MutableState<Int>` argument, borrowed as a temporary, solves `T` as `Int`

#### Scenario: A read-only handle does not become mutable
- **WHEN** `fun f(s: &State<Int>): &MutableState<Int> = s` is checked
- **THEN** the type checker emits `E4005`

### Requirement: Lookups on a Mutable Handle Fall Back to State
A member or extension looked up on a receiver whose struct has an `@Embedded` field, and not found for that struct, MUST be looked up for the field's type, with the receiver converted to a borrow of the field, so the members and extensions of `State<T>` apply to `MutableState<T>`.

#### Scenario: Reading through a mutable handle
- **WHEN** `fun <T> State<T>.describe(): String = "state"` and `fun main() { val m = mutableStateOf(2); println(m.value + 1); println(m.describe()) }` run
- **THEN** stdout is `3` and `state`

### Requirement: A Struct May Have a Companion Value
A top-level `val` MAY have the name of a struct declared in the same file, as that struct's companion value. The name MUST then mean the struct in a type position and the struct's constructor as the callee of a call. Anywhere else in a value position, as a receiver or before `.field` included, it MUST mean the value.

#### Scenario: A companion value and its struct
- **WHEN** a file declares `struct Color : Copy { val argb: Long }`, `struct Colors : Copy { val Red: Color }`, `val Color: Colors = Colors(Red = Color(0xFFFF0000))` and `fun pick(c: Color): Long = c.argb`, and `fun main() { println(pick(Color.Red)); println(pick(Color(7))) }` runs
- **THEN** it prints `4294901760` and `7`: `Color` is the struct in `c: Color`, the constructor in `Color(7)`, and the value in `Color.Red`

#### Scenario: An extension called on a companion value
- **WHEN** a file declares `struct Gap : Copy { val size: Int }`, `struct Gaps : Copy { val None: Gap }`, `val Gap: Gaps = Gaps(Gap(0))` and `fun Gaps.of(size: Int): Gap = Gap(size)`, and `fun main() { println(Gap.of(8).size) }` runs
- **THEN** it prints `8`

### Requirement: Only a Same-File Struct and Value Share a Name
Every other pair of top-level declarations with one name MUST still be rejected with `E4010`: two `val`s, a `val` and an enum or a function, and a `val` and a struct that are not declared in the same file, an imported one included. An extension is a member of its receiver type, not a top-level name, so a `val` may share its name, as before.

#### Scenario: A value named like an imported struct
- **WHEN** a file imports a module exporting `public struct User` and declares `val User: Int = 1`
- **THEN** the type checker emits `E4010` for `User`

#### Scenario: A value named like an enum
- **WHEN** a file declares `enum Mode { On, Off }` and `val Mode: Int = 1`
- **THEN** the type checker emits `E4010` for `Mode`

### Requirement: Importing a Struct With Its Companion Value
Importing a module MUST bring a public struct and its public companion value under their shared name, each meaning what it means in its own file.

#### Scenario: Using an imported companion value
- **WHEN** `lib/shape.prism` declares `public struct Size : Copy { val w: Int }`, `public struct Sizes : Copy { val Zero: Size }` and `public val Size: Sizes = Sizes(Size(0))`, and `app/main.prism` imports `/lib/shape` and declares `fun main() { val s: Size = Size.Zero; println(s.w + Size(2).w) }`
- **THEN** `prism run app/main.prism` prints `2`

### Requirement: Constructions Omit Fields With Defaults
A struct construction MUST bind its arguments to fields as a call binds arguments to parameters: positional arguments in field order, then named ones, then a trailing lambda to the last field. A field left unset MUST take its default value, and one without a default MUST be reported missing (`E4004`).

#### Scenario: Omitting defaulted fields
- **WHEN** `struct Todo { val id: Int, val title: String, var done: Bool = false }` and `struct Model { val count: Int = 0, val step: Int = 1 }` are declared and a body runs `Todo(1, "a")`, `Todo(id = 2, title = "b", done = true)`, `Model()` and `Model(step = 5)`
- **THEN** every construction typechecks, and `Todo(1)` is rejected with `E4004` naming `title`

### Requirement: Field Defaults Are Checked Like Parameter Defaults
A field's default MUST be typechecked against the field's type in a scope holding only the struct's type parameters and the earlier fields, read as shared borrows: a mismatch MUST emit `E4002`, and a later field, `this` or an unknown name `E4001`. A default MUST NOT move an earlier field (`E4017`), nor let a closure it returns own one (`E4028`), and MUST NOT be a composable context (`E4008`).

#### Scenario: A default reading an earlier field
- **WHEN** `struct Range2 { val start: Int, val end: Int = start + 10 }` and `struct Label { val text: String, val size: Int = text.length }` are declared
- **THEN** both typecheck

#### Scenario: Invalid defaults rejected
- **WHEN** `struct A { val n: Int = "s" }`, `struct B { val a: Int = b, val b: Int = 0 }`, `struct C { val s: String, val t: String = s }`, `struct D { val n: Int = remember { 0 } }` and `struct F { val s: String, val f: () -> Int = { s.length } }` are checked, with `/prism/compose/runtime` imported for `D`
- **THEN** the type checker emits `E4002` for `A`, `E4001` for `B`, `E4017` for `C`, `E4008` for `D`, noting that default values are not composable, and `E4028` for `F`, noting that a default only borrows the earlier fields

### Requirement: Rc Construction
A call `Rc(value)` MUST construct an `Rc<T>` holding `value`, where `T` is the call's explicit type argument, else the contents' type of the expected `Rc<T>` (or `Rc<T>?`), else the type of `value`. The argument MUST be checked against `T` in a consuming position, and exactly one positional argument MUST be given (`E4004`). The type argument MUST hold no borrow (`E4022`).

#### Scenario: Sharing a value
- **WHEN** `struct Todo { val id: Int, var done: Bool }` is declared and `fun f(): Rc<Todo> = Rc(Todo(1, false))` and `fun g(): Rc<Int?> = Rc(1)` are checked
- **THEN** both typecheck, the `1` being converted to `Int?` before it is shared

#### Scenario: Wrong arguments of Rc rejected
- **WHEN** `fun f(a: Int) { val x = Rc(); val y = Rc(1, 2); val z = Rc<&Int>(&a) }` is checked
- **THEN** the type checker emits `E4004` for the first two calls and `E4022` for the third

### Requirement: The Name Rc Is Built In
`Rc` MUST be a built-in type name in scope everywhere, and in call position MUST name the built-in constructor whatever is in scope. A top-level function, struct, enum or `val`, or a type parameter, named `Rc` MUST be rejected with `E4010`, and `Rc` named without a call with `E4001`.

#### Scenario: A declaration named Rc rejected
- **WHEN** a file declares `struct Rc { val x: Int }`
- **THEN** the type checker emits `E4010`, saying that the declaration would hide the built-in `Rc`

#### Scenario: Rc named without a call rejected
- **WHEN** `fun f() { val g = Rc }` is checked
- **THEN** the type checker emits `E4001` for `Rc`, with help saying that the share constructor can only be called

### Requirement: Rc Types Are Invariant
`Rc<U>` MUST be assignable to `Rc<T>` only when `U` and `T` are the same type, as for `Heap<T>`. A mismatch MUST be reported like any other, with help saying that the contents can be converted when the share is built.

#### Scenario: Rc types are invariant
- **WHEN** `fun f(r: Rc<Int>): Rc<Int?> = r` is checked
- **THEN** the type checker emits `E4005`, with help suggesting that the share be built as an `Rc<Int?>`

### Requirement: Composable Callbacks Are Function References
A callback parameter of a composable MUST be a shared reference to a function type (`onClick: &() -> Unit`), nullable or not: a `Copy` value called, copied, forwarded and captured like any reference. A closure, function name, variant constructor or owned function value given to one MUST be checked against the referent's function type and kept by the composition. A by-value function parameter MUST be an owned value used during the call.

#### Scenario: A callback forwarded and shared
- **WHEN** `compose fun Button(onClick: &() -> Unit) { }` and `compose fun Row(onRemove: &() -> Unit, content: compose () -> Unit) { content(); Button(onClick = onRemove) }` are declared and `compose fun Item(onRemove: &() -> Unit) { Row(onRemove) { Button(onClick = onRemove); Button(onClick = { onRemove(); onRemove() }) } }` is checked
- **THEN** the file typechecks: `onRemove` is copied into each argument and each capture

#### Scenario: A function name given as a callback
- **WHEN** `fun hello() { println("hello") }` and `compose fun Button(onClick: &() -> Unit) { onClick() }` are declared and `fun main() { val c = composition { Button(onClick = hello) } }` runs with `--check-allocations`
- **THEN** stdout is `hello`, and the exit status is 0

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
- **WHEN** `struct V : Copy { val x: Int }` and `operator fun V.plus(k: Int): V = V(x + k)` are declared and a body of `fun f(a: Int?)` runs `var s = "a"; s++`, `var b = true; b--`, `var m = a; m++` or `var v = V(1); v++`
- **THEN** the type checker emits `E4002` for each, saying that `++` and `--` apply to `Int` and `Double`; `plus` is not called

### Requirement: An Increment Used for Its Value Reads a Variable
When the value of an increment is used, its target MUST be a variable, a field path from one, or an element of one, whose indices are then evaluated once: the target is read and written in two steps. A computed target, as in `make().count++`, MUST be `E4003`, with help saying to hold the target in a local first. An increment whose value is discarded MUST take any target `+=` takes.

#### Scenario: The value of an increment of a computed target rejected
- **WHEN** `struct Counter { var count: Int }` and `fun make(): Counter = Counter(0)` are declared and `fun f(): Int = make().count++` and `fun g() { make().count++ }` are checked
- **THEN** the type checker emits `E4003` for `f`, with help saying to hold `make()` in a local, and accepts `g`

### Requirement: Any Is a Built-In Type
`Any` MUST be a built-in type name in scope in every file, the type of a value of any type that has a word form, and `Any?` its nullable. A top-level function, struct, enum or `val`, or a type parameter, named `Any` MUST be rejected with `E4010`. An `Any` MUST have no fields, and no members but `clone()` and those the library's member file `prism/core/primitives.prism` declares for it (`standard-library`).

#### Scenario: Any names a built-in type
- **WHEN** a file without imports declares `struct Slot { val value: Any, var next: Any? }` and `fun pick(a: Any, b: Any?): Any? = b ?: a.clone()`
- **THEN** the file typechecks

#### Scenario: A declaration named Any rejected
- **WHEN** a file declares `struct Any { val x: Int }`, or `fun <Any> f(x: Any) {}`
- **THEN** the type checker emits `E4010`, saying that the declaration would hide the built-in `Any`

### Requirement: Values With a Word Form Convert to Any
`Boolean`, `Char`, every number type, `String` and `Rc<T>` MUST be assignable to `Any`, and they, their nullables and `Any` to `Any?`, wherever a value is checked against an expected type. No other conversion involving `Any` is implicit: an `Any` MUST NOT be assignable to any other type, nor an `Any?` to `Any`, and generic types stay invariant (`List<Double>` is not a `List<Any>`).

#### Scenario: Scalars and shares given for Any
- **WHEN** `struct Todo { val id: Int }` and `fun show(x: Any) {}` are declared and `fun f(t: Rc<Todo>, n: Int?, s: String): Any? { val a: Any = true; val b: Any = 'c'; val c: Any = 1.5; val d: Any = 7; show(t); val e: Any? = n; val g: Any = Rc(s); return a }` is checked
- **THEN** the file typechecks: `Rc(s)` is an `Rc<String>`, given for an `Any`

#### Scenario: A word is not its type without a cast
- **WHEN** `fun f(x: Any): Double = x`, `fun g(x: Any?): Any = x` and `fun h(xs: List<Double>): List<Any> = xs` are checked
- **THEN** the type checker emits `E4005` for each of the three

#### Scenario: Branches join to Any when one of them is one
- **WHEN** `fun f(c: Boolean, x: Any): Any = if (c) x else 1.5` and `fun g(c: Boolean, x: Any?) { val y = if (c) 'a' else x }` are checked
- **THEN** both typecheck, the binding `y` has the type `Any?`, and the branches `1.5` and `'a'` are converted

#### Scenario: A string given for Any
- **WHEN** `fun show(x: Any): String = x.toString()` is declared and `fun main() { val s = 12.toString(); val a: Any = s; val b: Any? = "lit"; println(show(s) + a.toString() + s); println(a == b) }` runs with `--check-allocations`
- **THEN** it prints `121212` and `false`, and the exit status is 0: `s` is shared into each word and stays usable

### Requirement: Types Without a Word Form Do Not Convert to Any
A struct, an enum, a `List<T>`, a `Heap<T>`, a function type, `Unit`, a reference or a type parameter that is not a word MUST NOT be assignable to `Any` or `Any?`: the mismatch code of its site (`E4002`, `E4004`, `E4005`) MUST be reported, with help saying that a value of the type is not an object yet and can be shared with `Rc(...)`, or, for a reference or a type parameter, that it has no such form.

#### Scenario: A string given for Any rejected
- **WHEN** `struct P { val x: Int }` and `fun show(x: Any) {}` are declared and `fun f(s: String, p: P) { val a: Any = s; show(p) }` is checked
- **THEN** the type checker accepts `val a: Any = s`, a string being an object, and emits `E4004` at `p`, with help saying that a `P` is not an object yet and suggesting `Rc(p)`

#### Scenario: A type parameter given for Any rejected
- **WHEN** `fun <T> f(x: T): Any = x` is checked
- **THEN** the type checker emits `E4005`, with help saying that a `T` is not known to have a word form, and no suggestion of `Rc(...)`

#### Scenario: A class's type parameter given for Any
- **WHEN** `class Box<T>(val value: T) { fun word(): Any? = value }` and `fun <T : Any?> g(x: T): Any? = x` are checked
- **THEN** the file typechecks: both type parameters are words

### Requirement: A Share That May Hold Borrows Has No Word Form
An `Rc<T>` whose contents may carry loans (a function value, a keeper, or a nullable, a `Heap<T>` or a share of one) MUST NOT convert to `Any` or `Any?`, nor be the type of a test or cast: an `Any` holds no borrow, and its type would hide the loans from the borrow checker. The conversion MUST be rejected with the mismatch code of its site, with help saying that the share may hold borrows.

#### Scenario: A share of a function value given for Any rejected
- **WHEN** `fun f(n: &Int) { val k = Rc({ n + 1 }); val a: Any = k }` is checked
- **THEN** the type checker emits `E4002` at `k`, with help saying that an `Rc<() -> Int>` may hold borrows, which an `Any` cannot hold

### Requirement: The Rule on Borrows Holds in Adapters, and Type Arguments Hold None
The conversions that a named function's adapter makes of its parameters and result MUST follow the rule on shares that may hold borrows, like a conversion written out. A share of a type parameter (`Rc<T>`) MUST have a word form in a generic body and in each of its instances, whatever the type argument: a type argument holds no borrow (`generics`). A function value or a keeper MUST get help saying that it may hold borrows, without a suggestion to share it.

#### Scenario: A named function converting a share of a function value rejected
- **WHEN** `fun make(): Rc<() -> Int> { val n = 1; return Rc({ n + 1 }) }`, `fun number(): Double = 1.5`, `fun eat(x: Any?) {}`, `fun call(f: () -> Any): Any = f()` and `fun give(f: (Rc<() -> Int>) -> Unit) {}` are declared and `fun main() { val a = call(make); give(eat); val b = call(number) }` is checked
- **THEN** the type checker emits `E4004` at `make` and at `eat`, and accepts `call(number)`, whose adapter converts the `Double`

#### Scenario: A share of a type argument is a word in its instance
- **WHEN** `struct Todo { val title: String }`, `fun <T> hide(x: T): Any = Rc(x)`, `fun <T> holds(x: &Any): Boolean = x is Rc<T>` and `fun <T> reveal(x: Any): Rc<T>? = x as? Rc<T>` are declared and a `main` runs `val t = Rc(Todo("captured")); val a = hide({ t.title.length })`, prints `holds<() -> Int>(&a)` and `holds<Int>(&a)`, and calls the function value of `reveal<() -> Int>(a)`, with `--check-allocations`
- **THEN** it prints `true`, `false` and `8`, and exits with status 0: the closure given for `T` owns the share it captured, and the `Todo` is dropped once

#### Scenario: A function value given for Any gets no suggestion to share it
- **WHEN** `fun take(x: Any) {}` and `fun f(g: () -> Unit, x: Any) { take(g); val v = x is () -> Unit }` are checked
- **THEN** the type checker emits `E4004` at `g` and `E4039` at the tested type, each with help saying that a `() -> Unit` may hold borrows, and neither names `Rc`

### Requirement: Values Are Copied Out of References on Their Way to Any
A `Copy` value with a word form reached through references or a `Heap<T>` MUST convert to `Any` and `Any?` as it converts to its own type: it is copied out, then converted, so the word holds the value and no borrow. A word or a share reached through a reference is not `Copy`: given for an `Any`, it MUST be rejected with `E4017`, with help naming `.clone()`.

#### Scenario: A number behind a reference given for Any
- **WHEN** `fun show(x: Any?) {}` is declared and `fun f(n: &Double, h: Heap<Int>, c: &Char?, s: Rc<Double>) { val a: Any = n; val b: Any? = h; show(c); show(s) }` is checked
- **THEN** the file typechecks: each number or character is copied out and converted, and the share `s` is given as it is

#### Scenario: A borrowed word given for Any rejected
- **WHEN** `struct Todo { val id: Int }` and `fun show(x: Any) {}` are declared and `fun f(r: &Any, t: &Rc<Todo>) { show(r); show(t) }` is checked
- **THEN** the type checker emits `E4017` twice, each with help suggesting `.clone()`

### Requirement: Function Values Do Not Convert Through Any
A function value MUST NOT convert to a function type whose parameters or result differ from its own by a conversion to `Any`: the conversion would change its representation, so its site's mismatch code MUST be reported, with help suggesting a calling closure, as for every such conversion. A named function MAY be given, since its adapter converts.

#### Scenario: A function value over words where one over characters is expected
- **WHEN** `fun describe(x: Any): Boolean = true` and `fun each(f: (Char) -> Any) {}` are declared, and a body runs `each(describe)` and then `val g: (Any) -> Boolean = describe; each(g)`
- **THEN** the first call typechecks, and the type checker emits `E4004` at `g` in the second, with help suggesting `{ x -> g(x) }`

### Requirement: Type Tests Have Type Boolean
`e is T` and `e !is T` MUST have the type `Boolean`. `e` MUST be an `Any`, a value of a class or interface type or of a type parameter that is a word, the nullable of one, or a shared reference to one, and is read in place, never moved. `T` MUST be `Boolean`, `Char`, a number type, `String`, an `Rc` type, a class or interface (arguments `*` or implied by `e`'s type) or `Any`, or the nullable of one, for which `null` passes. What a test proves is in "Type Tests Give Facts".

#### Scenario: Type tests typecheck
- **WHEN** `struct Todo { val id: Int }` is declared and `fun f(x: Any, y: &Any?): Boolean = x is Double || x !is Rc<Todo> || y is Char? || y is Any` is checked
- **THEN** the file typechecks, and `x` is still usable after the tests

#### Scenario: A test does not change the operand's type
- **WHEN** `fun f(x: Any): Double = if (x is Double) x else 0.0` and `fun g(x: Any): Double { val t = x is Double; return x }` are checked
- **THEN** `f` typechecks, `x` being a `Double` in the branch the test guards, and the type checker emits `E4005` at `x` in `g`: outside such a branch it is still an `Any`

#### Scenario: Tests between classes and interfaces
- **WHEN** `interface Named`, `open class Shape`, `class Circle : Shape(), Named` and `class Other` are declared and `fun f(s: Shape, n: Named?, c: Circle): Boolean = s is Circle || s is Named || n is Shape || n !is Named? || c is Shape || s is Other` is checked
- **THEN** the file typechecks: `c is Shape` is always true and `s is Other` always false, and neither is an error

#### Scenario: Testing and casting a string
- **WHEN** `fun text(x: &Any): String = if (x is String) x as String else "other"` is declared and `fun main() { val a: Any = "abc"; val n: Any = 7; println(text(a).length); println(text(n)); println((n as? String) == null); println(a as String) }` runs with `--check-allocations`
- **THEN** it prints `3`, `other`, `true` and `abc`, and the exit status is 0

#### Scenario: Tests of generic types
- **WHEN** `interface Source<out T> { fun next(): T }`, `open class Cell<T>(val value: T) : Source<T> { override fun next(): T = value }` and `class IntCell(v: Int) : Cell<Int>(v)` are declared and `fun f(x: Any, s: Source<Int>): Int = if (x is Cell<*> && s is Cell<Int>) s.value else if (s is IntCell) s.value + 1 else 0` and `fun main() { println(f(Cell(1), Cell(4))); println(f(2, IntCell(5))) }` run with `--check-allocations`
- **THEN** stdout is `4` and `6`, one per line: `s is Cell<Int>` is accepted, since `Source<Int>` implies `Cell`'s argument, and narrows `s` to `Cell<Int>`

### Requirement: Casts Convert a Word to a Type With a Word Form
`e as T` MUST have the type `T` and `e as? T` the type `T?`. When `e` is assignable to `T`, `e as T` MUST be that conversion and nothing more, and `e as? T` that conversion as a `T?`. Otherwise `e` MUST be an operand a type test accepts, and `T` a type that a type test accepts. Whether the cast succeeds is decided when the program runs (`execution`).

#### Scenario: Casts typecheck
- **WHEN** `struct Todo { val id: Int }` is declared and `fun f(x: Any, y: Any?, r: &Any): Double { val c: Char? = y as Char?; val t: Rc<Todo>? = y as? Rc<Todo>; val up: Any? = 1.5 as Any?; val b: Boolean = r as Boolean; return x as Double }` is checked
- **THEN** the file typechecks, and `1.5 as Any?` is the conversion of `1.5` to `Any?`

#### Scenario: A safe cast to a nullable type has that type
- **WHEN** `fun f(x: Any?): Double? = x as? Double?` is checked
- **THEN** the file typechecks: the cast has the type `Double?`, not a nullable of it

#### Scenario: A safe cast that cannot fail
- **WHEN** `struct Todo { val title: String }` is declared and a `main` runs `val a: Any? = 1.5 as? Any; val t = Rc(Todo("t")); val b: Any? = t.clone() as? Any; val c: Rc<Todo>? = t as? Rc<Todo>; val d: Char? = 'c' as? Char` and prints `a == 1.5`, `b != null`, `c != null` and `d ?: 'z'`, with `--check-allocations`
- **THEN** it prints `true`, `true`, `true` and `c`, and exits with status 0: each safe cast is the conversion of its operand, as a nullable

#### Scenario: Casts down a hierarchy and to an interface
- **WHEN** `interface Named`, `open class Shape` and `class Circle(val r: Int) : Shape(), Named` are declared and `fun f(s: Shape, n: Named, a: Any): Int { val c: Circle = s as Circle; val d: Circle? = n as? Circle; val e: Named = a as Named; val up: Shape = c as Shape; return c.r }` is checked
- **THEN** the file typechecks, and `c as Shape` is the conversion of `c` to `Shape`

### Requirement: Tests and Casts That Cannot Be Checked Are Rejected
A test, or a cast that is not a plain conversion, MUST be `InvalidTypeTest` (`E4039`) when its operand is not one a type test accepts, or when its type has no word form or is a type parameter; and a test MUST be when its type's arguments are neither `*` nor implied by its operand's type. The help MUST say which, for a type without a word form that its values are not objects yet, and for arguments to write `*`.

#### Scenario: An operand that is not a word rejected
- **WHEN** `fun f(n: Int, s: String) { val a = n is Int; val b = s as? Char; val c = n as Double }` is checked
- **THEN** the type checker emits `E4039` three times, each naming the operand's type and saying that only an `Any`, an object or the nullable of one is tested or cast

#### Scenario: A type without a word form rejected
- **WHEN** `struct P { val x: Int }` is declared and `fun f(x: Any) { val a = x is Heap<Int>; val b = x as? P; val c = x as List<Any> }` and `fun <T> g(x: Any): Boolean = x is T` are checked
- **THEN** the type checker emits `E4039` four times, the first three with help saying that the type's values are not objects yet, and the fourth saying that a type parameter cannot be tested

#### Scenario: A test of an erased argument rejected, a cast of one accepted
- **WHEN** `class Box<T>(val value: T)` is declared and `fun f(x: Any): Boolean = x is Box<Int>` and `fun g(x: Any): Int = (x as Box<Int>).value` are checked
- **THEN** the type checker emits `E4039` in `f`, saying that the argument `Int` cannot be checked and suggesting `Box<*>`, and accepts `g`

### Requirement: Words Compare With Equality
`==` and `!=` MUST accept two operands of type `Any` or `Any?`, and an operand of one of these with one of a type that converts to it, which is converted. Ordering operators MUST NOT apply to an `Any` (`E4002`).

#### Scenario: Comparing words
- **WHEN** `fun f(x: Any, y: Any?): Boolean = x == y || x == 1.5 || 'c' != y || y == null` is checked, and then `fun g(x: Any, y: Any): Boolean = x < y`
- **THEN** the first typechecks, `1.5` and `'c'` being converted to words, and the second is rejected with `E4002`

#### Scenario: A nullable compared with a value of its payload's supertype
- **WHEN** `enum class Tone { Low, Mid }`, `open class Base` and `class Sub : Base()` are declared and a `main` prints `a == b`, `b != a`, `s == sa`, `i == ia` and `sub == base` for `val a: Tone? = Tone.Mid`, `val b: Any = Tone.Mid`, `val s: String? = "x"`, `val sa: Any = "x"`, `val i: Int? = 3`, `val ia: Any = 3`, and `sub: Sub?` and `base: Base` holding one object, run with `--check-allocations`
- **THEN** stdout is `true`, `false`, `true`, `true` and `true`: one operand is a nullable, the other a value of its payload's supertype, and both are compared at that supertype's nullable, as Kotlin compares them

### Requirement: Stable Paths
A fact MUST attach only to a stable path: `this`, a parameter, a `val` local, a top-level `val`, a `var` local ("Facts About Var Locals"), or `a.p` where `a` is a stable path and `p` a `val` field, read through references (to non-`Copy` values), boxes and shares. A `var` field, a property with a getter, a delegated local or class property, a list element, a call's result, and a binding of a reference or box of a nullable MUST NOT be narrowed.

#### Scenario: Parameters and val locals
- **WHEN** `struct User { val name: String }`, `fun User.greet(): Int = 1`, `fun find(): User? = null`, `fun f(u: User?): Int { if (u == null) return 0; return u.name.length + u.greet() }` and `fun g(): Int { val u = find(); if (u == null) return 0; return u.name.length }` are checked
- **THEN** the file typechecks, `u` having type `User` after each `if`

#### Scenario: A val field of a stable path
- **WHEN** `struct Profile { val bio: String? }`, `struct User { val profile: Profile?, val nick: String? }` and `fun f(u: &User): Int { if (u.nick == null || u.profile == null || u.profile.bio == null) return 0; return u.nick.length + u.profile.bio.length }` are checked
- **THEN** the file typechecks: `u.nick`, `u.profile` and `u.profile.bio` are narrowed through the reference `u`

#### Scenario: A top-level value
- **WHEN** a file declares `val MOTTO: String? = null` and `fun f(): Int = if (MOTTO != null) MOTTO.length else 0`
- **THEN** the file typechecks

#### Scenario: A var field is not narrowed
- **WHEN** `struct User { var nick: String? }` and `fun f(u: &User): Int { if (u.nick != null) { return u.nick.length }; return 0 }` are checked
- **THEN** the type checker emits `E4006` for `u.nick.length`, with help saying that `nick` is a `var` property and suggesting to read it into a `val` first

#### Scenario: A getter, an element and a call are not narrowed
- **WHEN** `struct User { val names: List<String?> }`, `val User.first: String? get() = null` and `fun pick(): String? = null` are declared and a body of `fun f(u: &User): Int` runs `if (u.first != null) { return u.first.length }`, `if (u.names[0] != null) { return u.names[0].length }` or `if (pick() != null) { return pick().length }`
- **THEN** the type checker emits `E4006` for each `length`

#### Scenario: A reference to a nullable is not narrowed
- **WHEN** `fun f(r: &String?): Int { if (r != null) { return r.length }; return 0 }` is checked
- **THEN** the type checker emits `E4006` for `r.length`, while `fun g(r: &String?): Int { val s = r ?: return 0; return s.length }` typechecks

#### Scenario: A delegated local or class property is not narrowed
- **WHEN** `val s: String? by lazy { "hi" }` is declared locally or in a class and `if (s != null) { println(s.length) }` is checked
- **THEN** the type checker emits `E4006` for `s.length`, with help saying that a delegated property is not smart cast and suggesting binding it to a `val`

### Requirement: No Stable Path Through a Reference to a Copy Value
A path MUST NOT be stable past a reference (`&T`, `&mut T`) to a value of a `Copy` type: what such a reference reaches may be a `var` field, which has no guard and which any code holding its struct may write between a test and a use. The diagnostic's help MUST say so and suggest reading the value into a `val`. A box, a share and the variable of a `for` loop over a list are not such references, and a `Copy` value held by a binding itself is stable.

#### Scenario: A reference to a Copy value is not narrowed
- **WHEN** `struct Node : Copy { val n: Int? }`, `fun take(n: Int): Int = n`, `fun f(r: &Node): Int { if (r.n != null) { return take(r.n) }; return 0 }` and `fun Node.g(): Int { if (n != null) { return take(n) }; return 0 }` are checked
- **THEN** the type checker emits `E4004` for `r.n` and for `n`, each with help saying that the reference is to a value of the `Copy` type `Node`, which may change between the test and the use

#### Scenario: A Copy value read into a val is narrowed
- **WHEN** `struct Node : Copy { val n: Int? }`, `struct Holder { var node: Node }`, `fun g(r: &Node, h: &Holder): Int { val n = r.n; if (n != null) { h.node = Node(null); return n + 1 }; return 0 }`, `fun own(node: Node): Int = if (node.n != null) node.n + 1 else 0`, `fun sum(xs: &List<Node>): Int { var total = 0; for (x in xs) { if (x.n != null) { total += x.n } }; return total }` and a `main` that prints `g(h.node, h)` for `val h = Holder(Node(41))`, `own(Node(1))` and `sum(listOf(Node(1), Node(null), Node(2)))` run with `--check-allocations`
- **THEN** it prints `42`, `2` and `3` and exits with status 0: the loop's variable refers to an element, which nothing writes during the loop

### Requirement: A Smart Cast Holds Where Its Place Is Read
A place is read where it is used: the target of an assignment or a compound assignment after the assigned value, an indexed list after its index, the subject of a `when` again by each branch. A smart cast in such a place MUST be `E4040` when its binding is assigned between where the place is written and where it is read, with the assignment as a related location.

#### Scenario: An assignment whose value assigns the binding of its target
- **WHEN** `struct P { var count: Int }`, `struct U { val p: Heap<P>? }`, `fun wipe(u: &mut U?): Int { *u = null; return 7 }` and `fun f(a: U?) { var u = a; if (u != null && u.p != null) { u.p.count = wipe(&mut u) } }` are checked
- **THEN** the type checker emits `E4040` at `u.p`, saying that `u` is assigned before it is read here, with `&mut u` as a related location and help saying to move the assignment to a statement before this one

#### Scenario: A compound assignment whose value assigns its target
- **WHEN** `fun clear(n: &mut Int?): Int { *n = null; return 1 }` and `fun f(a: Int?): Int { var n = a; if (n == null) return 0; n += clear(&mut n); return n }` are checked
- **THEN** the type checker emits `E4040` at the target `n`

#### Scenario: An index that assigns its list
- **WHEN** `fun wipe(xs: &mut List<Int>?): Int { *xs = null; return 0 }` and `fun f(a: List<Int>?): Int { var xs = a; if (xs == null) return 0; return xs[wipe(&mut xs)] }` are checked
- **THEN** the type checker emits `E4040` at `xs`

#### Scenario: A guard that assigns a narrowed subject
- **WHEN** `enum Shape { Dot, Named(String) }`, `fun wipe(s: &mut Shape?): Boolean { *s = null; return false }` and `fun f(a: Shape?): Int { var s = a; if (s == null) return 0; return when (s) { Shape.Dot if wipe(&mut s) -> 0; Shape.Dot -> 2; Shape.Named(val t) -> 3 } }` are checked
- **THEN** the type checker emits `E4040` at the subject `s`, once

### Requirement: Facts Narrow Only Where the Narrowed Type Is Needed
A place whose declared type is the type expected of it, the left operand of `?:`, the receiver of `?.`, an operand of `==` or `!=` that holds no pointer, and the subject of a `when` with an `else` branch and no binding at the top of a branch MUST be read at the declared type, so that no fact is needed and none can be impossible. A safe call's result is nullable whatever is known of its receiver.

#### Scenario: Nullable uses of a local that a loop assigns
- **WHEN** `fun show(n: Int?) {}`, `fun next(): Int? = null`, `fun Int.twice(): Int = this * 2`, `fun f(): Int { var n: Int? = 1; var sum = 0; var last: Int? = null; var i = 0; while (i < 3) { show(n); if (n == 1) { sum += 10 }; sum += n ?: 100; sum += n?.twice() ?: 1000; when (n) { 1 -> sum += 5; else -> sum += 7 }; last = n; n = next(); i += 1 }; return sum + (last ?: 1) }` and a `main` that prints `f()` run with `--check-allocations`
- **THEN** it typechecks, although the initializer made `n` non-null before the loop that assigns it, and prints `2233`

#### Scenario: Nullable uses of a local that a lambda assigns
- **WHEN** `fun show(s: &String?) {}`, `fun take(n: Int?) {}`, `fun run(f: () -> Unit) { f() }` and `fun f(): Int { var s: String? = "a"; var n: Int? = 1; run { s = null; n = null }; show(s); take(n); val m: Int? = n; return (s ?: "none").length + (n ?: 7) + (m ?: 0) }` are checked
- **THEN** the file typechecks

#### Scenario: A safe call on a narrowed receiver is nullable
- **WHEN** `fun f(s: String?): Int { if (s == null) return 0; val a = s?.length; return a + 1 }` is checked
- **THEN** the type checker emits `E4002` for `a + 1`, with help saying that `a` may be null, as Kotlin does

#### Scenario: A fact handed on by an assignment
- **WHEN** `fun f(a: Int?): Int { if (a == null) return 0; val b: Int? = a; var c: Int? = null; c = a; return b + c }` is checked, and `fun run(f: () -> Unit) { f() }` with `fun g(a: Int?): Int { var x = a; if (x == null) return 0; val b: Int? = x; run { x = null }; return b + 1 }`
- **THEN** the first typechecks, `b` and `c` being non-null as `a` is, and the second reports `E4040` at `x` in the declaration of `b`: a lambda assigns `x`, whose fact `b` was given

#### Scenario: A fact from before a loop is not handed on
- **WHEN** `fun f(a: Int?): Int { var x = a; if (x == null) return 0; var n = 0; while (n < 3) { val b: Int? = x; n += b + 1 }; return n }` is checked
- **THEN** the type checker emits `E4002` for `b + 1`, with help saying that `b` may be null: the rest of the loop may assign `x`

### Requirement: Null Tests Give Facts
`p != null` MUST make the stable path `p` non-null where it is true, and `p == null` where it is false, with `null` on either side. `!c` MUST swap what `c` gives. `a && b` MUST give, when true, what both give, `b` being checked under what `a` gives when true; `a || b` MUST give, when false, what both give when false, `b` being checked under what `a` gives when false.

#### Scenario: The branches of an if
- **WHEN** `fun f(s: String?): Int = if (s != null) s.length else 0`, `fun g(s: String?): Int = if (s == null) 0 else s.length` and `fun h(s: String?): Int = if (null != s) s.length else 0` are checked
- **THEN** each typechecks

#### Scenario: Conjunction and disjunction
- **WHEN** `fun f(a: String?, b: String?): Int = if (a != null && b != null) a.length + b.length else 0`, `fun g(a: String?): Boolean = a != null && a.length > 0` and `fun h(a: String?): Boolean = a == null || a.length == 0` are checked
- **THEN** each typechecks, the right operand of `&&` seeing `a` non-null and that of `||` seeing it non-null too

#### Scenario: Negation
- **WHEN** `fun f(a: String?): Int = if (!(a == null)) a.length else 0` is checked
- **THEN** the file typechecks

#### Scenario: A type parameter's nullable tested against null
- **WHEN** `fun <T : Any> orFirst(value: T?, fallback: T): T { if (value != null) return value; return fallback }`, a loop that adds each element of a `List<T?>` but those `== null` to a `MutableList<T>`, and `fun <T : Any> describe(value: T?): String = if (null != value) "some $value" else "none"` are run
- **THEN** each typechecks and prints what Kotlin prints: the test narrows the `T?`, which it compares as its word, to `T`

#### Scenario: A fact of one branch does not hold in the other
- **WHEN** `fun f(a: String?): Int = if (a != null) 0 else a.length` or `fun g(a: String?, b: String?): Int = if (a != null || b != null) a.length else 0` is checked
- **THEN** the type checker emits `E4006` for `a.length` in each

### Requirement: A Tested Chain Narrows Its Receivers
A test against `null` of a safe navigation `a?.p` or `a?.f(…)` MUST give, where the chain's value is non-null, the non-null fact to every stable receiver of the chain, and to the chain's own path when it is stable.

#### Scenario: A tested safe navigation
- **WHEN** `struct Profile { val bio: String? }`, `struct User { val profile: Profile? }` and `fun f(u: User?): Int { if (u?.profile?.bio != null) { return u.profile.bio.length }; return 0 }` are checked
- **THEN** the file typechecks: `u`, `u.profile` and `u.profile.bio` are non-null in the branch

### Requirement: A Narrowed Path Has Its Non-Null Type
Where a fact makes a stable path of type `T?` non-null, a read of it MUST have type `T`: its members and extensions are used with `.`, it is passed, returned and compared as a `T`, and a `when` over it needs no `null` branch. The place an assignment replaces and the operand of `&mut` MUST keep the declared type ("A Test Against Null Reads the Declared Type" lists the other reads that do).

#### Scenario: Uses of a narrowed value
- **WHEN** `enum Shape { Dot, Line(Int) }`, `fun size(s: &String): Int = s.length` and `fun f(s: String?, p: Shape?): String { if (s == null || p == null) return ""; val n = size(s) + when (p) { Shape.Dot -> 0; Shape.Line(val k) -> k }; return s }` are checked
- **THEN** the file typechecks, `s` being lent to `size` as a `&String` and returned as a `String`

#### Scenario: Assigning a narrowed local
- **WHEN** `fun f(a: String?): Int { var s = a; if (s != null) { s = null; return 1 }; return 0 }` is checked
- **THEN** the file typechecks: the assignment target `s` has its declared type `String?`

#### Scenario: A compound assignment of a narrowed number
- **WHEN** `fun f(a: Int?): Int { var n = a; if (n == null) return 0; n += 1; return n }` is checked
- **THEN** the file typechecks, `n += 1` reading `n` as an `Int`

### Requirement: A Test Against Null Reads the Declared Type
The operand of `== null` and `!= null`, and the subject of a `when` with a `null` pattern, MUST be read at its declared type whatever is known of it, so that testing a path again is not an error. A place lent to a parameter of type `&T?` or `&mut T?` MUST be lent at its declared type, since references are invariant.

#### Scenario: A path tested again
- **WHEN** `fun f(s: String?): Int { if (s == null) return 0; if (s != null) { return s.length }; return when (s) { null -> 1; else -> s.length } }` is checked
- **THEN** the file typechecks: the second test and the `when` read `s` as a `String?`

#### Scenario: A narrowed place lent as a nullable
- **WHEN** `fun show(s: &String?) {}` and `fun f(s: String?) { if (s == null) return; show(s) }` are checked
- **THEN** the file typechecks, `show` being lent the place `s` itself, of type `String?`

### Requirement: Facts Hold Where Every Path Agrees
After an `if`, a fact MUST hold only if it holds at the end of every branch that reaches the code after it, a missing `else` being an empty branch that sees what the condition gives when false. A branch that exits (`return`, `throw`, `break`, `continue`, a call returning `Nothing`) MUST NOT count. A fact a branch learned MUST NOT hold in its sibling branch.

#### Scenario: A guard clause
- **WHEN** `fun f(s: String?): Int { if (s == null) return 0; return s.length }` and `fun g(s: String?): Int { if (s == null) { println(0); return 0 }; return s.length }` are checked with `import /prism/core`
- **THEN** both typecheck: the branch that exits is a block whose last statement is the `return`

#### Scenario: The other branch exits
- **WHEN** `fun f(a: String?, b: String?): Int { if (a != null) { if (b == null) return 1 } else { return 0 }; return a.length + b.length }` is checked
- **THEN** the file typechecks: the facts the first branch ends with hold after the `if`

#### Scenario: Both branches learn the fact
- **WHEN** `fun f(a: String?, c: Boolean): Int { if (c) { if (a == null) return 0 } else { if (a == null) return 1 }; return a.length }` is checked
- **THEN** the file typechecks

#### Scenario: Only one branch learns the fact
- **WHEN** `fun f(a: String?, c: Boolean): Int { if (c) { if (a == null) return 0 }; return a.length }` is checked
- **THEN** the type checker emits `E4006` for `a.length`

#### Scenario: A call that never returns
- **WHEN** a file importing `/prism/system` declares `fun f(s: String?): Int { if (s == null) { exitProcess(1) }; return s.length }`
- **THEN** the file typechecks

#### Scenario: Smart cast after guard throwing
- **WHEN** `fun f(s: String?): Int { if (s == null) throw IllegalArgumentException("null"); return s.length }` is checked
- **THEN** the file typechecks, with `s` narrowed to `String` after the guard

### Requirement: Operands That Exit Give Facts
`p ?: e` MUST make the stable path `p`, and each stable receiver of a chain `p`, non-null after the expression when `e` exits (`return`, `throw`, `break`, `continue`, or `Nothing`). `c || e` MUST leave what `c` gives when true, and `c && e` what it gives when false, when `e` exits. The right operand of `&&`, `||` and `?:` and the arguments of a `?.` call MUST be checked under the facts their evaluation implies, and what they learn MUST NOT hold after them otherwise.

#### Scenario: Elvis with a return
- **WHEN** `struct User { val nick: String? }` and `fun f(u: User?): Int { val n = u?.nick?.length ?: return 0; return n + u.nick.length }` are checked
- **THEN** the file typechecks, `n` being an `Int` and `u` and `u.nick` non-null after the declaration

#### Scenario: Disjunction with a return
- **WHEN** `fun f(s: String?): Int { s != null || return 0; return s.length }` is checked
- **THEN** the file typechecks

#### Scenario: The arguments of a safe call
- **WHEN** `fun String.at(n: Int): Int = n` and `fun f(s: String?): Int? = s?.at(s.length)` are checked
- **THEN** the file typechecks, the argument reading `s` as a `String`

#### Scenario: Elvis with a throw
- **WHEN** `fun f(s: String?): Int { val t = s ?: throw IllegalArgumentException("missing"); return t.length + s.length }` is checked
- **THEN** the file typechecks, `t` is a `String`, and `s` is non-null after the declaration

### Requirement: Facts About Var Locals
A fact about a path that starts at a `var` local MUST end at the next assignment of that local that can reach the use, and not at one in a branch the use is not after. An assignment or a declaration with a written nullable type whose value is non-null MUST make the local non-null. After a join, such a fact MUST hold when it holds at the end of every branch that reaches it.

#### Scenario: From the test to the next assignment
- **WHEN** `fun next(): String? = null` and `fun f(): Int { var s = next(); if (s == null) return 0; val n = s.length; s = next(); return n + s.length }` are checked
- **THEN** the type checker emits `E4006` for the second `s.length` only

#### Scenario: An assignment in a sibling branch
- **WHEN** `fun f(a: String?, c: Boolean): Int { var s = a; if (s == null) return 0; if (c) { s = null } else { return s.length }; return 0 }` is checked
- **THEN** the file typechecks: the `else` branch does not see the other branch's assignment

#### Scenario: An assignment in a branch that exits
- **WHEN** `fun f(a: String?, c: Boolean): Int { var s = a; if (s == null) return 0; if (c) { s = null; return 1 }; return s.length }` is checked
- **THEN** the file typechecks

#### Scenario: An assignment in a branch that continues
- **WHEN** `fun f(a: String?, c: Boolean): Int { var s = a; if (s == null) return 0; if (c) { s = null }; return s.length }` is checked
- **THEN** the type checker emits `E4006` for `s.length`

#### Scenario: A non-null value assigned
- **WHEN** `fun f(c: Boolean): Int { var s: String? = null; if (c) { s = "a" } else { s = "b" }; val t: String? = "c"; return s.length + t.length }` is checked
- **THEN** the file typechecks

#### Scenario: Reassigned in one branch, kept in the other
- **WHEN** `fun cut(s: &String): String = "x"` and `fun f(a: String?, c: Boolean): Int { var s = a; if (s == null) return 0; if (c) { s = cut(s) }; return s.length }` are checked
- **THEN** the file typechecks: `s` is non-null at the end of both branches

### Requirement: Writes Through a Local End Its Facts
While references exist, a write through a local (`*r = v`), a mutable borrow of it or of what it refers to (`&mut x`, the receiver of a `mut fun`, a `&mut` binding passed to a call) MUST end the facts of every path that starts at the local, as an assignment does. A shared borrow, a read and a write to a `var` field MUST NOT end any.

#### Scenario: A mutable borrow ends the facts
- **WHEN** `struct User { val nick: String? }`, `fun reset(u: &mut User) {}` and `fun f(u: &mut User): Int { if (u.nick == null) return 0; reset(u); return u.nick.length }` are checked
- **THEN** the type checker emits `E4006` for `u.nick.length`, with help saying that `u.nick` may be null here

#### Scenario: A shared borrow keeps them
- **WHEN** with that `User`, `fun show(u: &User) {}` and `fun f(u: &mut User): Int { if (u.nick == null) return 0; show(u); return u.nick.length }` are checked
- **THEN** the file typechecks

#### Scenario: A write through the local
- **WHEN** with that `User`, `fun f(u: &mut User, v: User): Int { if (u.nick == null) return 0; *u = v; return u.nick.length }` is checked
- **THEN** the type checker emits `E4006` for `u.nick.length`

### Requirement: Loops and Facts
Inside a loop, a read that a fact from before the loop narrows MUST be `SmartCastImpossible` (`E4040`) when the loop assigns the fact's local, naming the assignment. What a `while` condition gives when true MUST hold in its body, and what it gives when false after a `while` that no `break` leaves. Facts learned in a loop body MUST NOT hold after the loop.

#### Scenario: A loop that assigns the local
- **WHEN** `fun next(): String? = null` and `fun f(a: String?): Int { var s = a; if (s == null) return 0; var n = 0; while (n < 3) { n += s.length; s = next() }; return n }` are checked
- **THEN** the type checker emits `E4040` at `s.length`, saying that `s` is assigned by this loop, with the assignment as a related location

#### Scenario: A loop that only reads
- **WHEN** `fun f(a: String?): Int { var s = a; if (s == null) return 0; var n = 0; while (n < 3) { n += s.length }; return n }` is checked
- **THEN** the file typechecks

#### Scenario: A while condition
- **WHEN** `fun next(s: &String): String? = null` and `fun f(a: String?): Int { var s = a; var n = 0; while (s != null) { n += s.length; s = next(s) }; return n }` are checked
- **THEN** the file typechecks, `s` being a `String` in the body up to its assignment

#### Scenario: After a while without break
- **WHEN** `fun next(): String? = "a"` and `fun f(): Int { var s: String? = null; while (s == null) { s = next() }; return s.length }` are checked, and the same body with `if (false) break` in the loop
- **THEN** the first typechecks and the second reports `E4006` for `s.length`

### Requirement: Lambdas and Facts
A local that a lambda assigns MUST never be narrowed: a read of it that a fact narrowed is `E4040`, wherever the lambda is. Inside a lambda, a fact from outside MUST hold only when its path starts at a `val` that is not a mutable reference; a test inside the lambda gives facts as anywhere. Facts learned inside a lambda MUST NOT hold outside it.

#### Scenario: A lambda that assigns the local
- **WHEN** `fun run(f: () -> Unit) { f() }` and `fun f(a: String?): Int { var s = a; if (s == null) return 0; val n = s.length; run { s = null }; return n }` are checked
- **THEN** the type checker emits `E4040` at `s.length`, saying that `s` is assigned in a lambda, with the assignment as a related location and help suggesting a `val` copy

#### Scenario: A val is narrowed inside a lambda
- **WHEN** with that `run`, `fun f(s: String?): Int { if (s == null) return 0; var n = 0; run { n = s.length }; return n }` is checked
- **THEN** the file typechecks

#### Scenario: A var is tested again inside a lambda
- **WHEN** with that `run`, `fun f(a: String?): Int { var s = a; if (s == null) return 0; var n = 0; run { n = s.length }; run { if (s != null) { n = s.length } }; return n }` is checked
- **THEN** the type checker emits `E4006` for the first `s.length` only

#### Scenario: A fact learned in a lambda stays there
- **WHEN** with that `run`, `fun f(s: String?): Int { run { if (s == null) return@run }; return s.length }` is checked
- **THEN** the type checker emits `E4006` for `s.length`

### Requirement: Functions Annotated With Facts
A call of a function annotated `@Asserts` (`standard-library`) MUST, once it has returned, give what its first argument gives when true when that parameter is a `Boolean`, and make its first argument non-null when the parameter is a nullable or a reference to one. A call of a function annotated `@TrueForNull` MUST give, when false, that its first argument is non-null. A call whose later arguments may assign MUST say nothing of a first argument that is a value.

#### Scenario: Asserting a condition and a value
- **WHEN** a library test module `/prism/test` declares `@Asserts public fun require(value: Boolean): Unit {}` and `@Asserts public fun <T> requireNotNull(value: &T?): Unit {}`, and a workspace file importing it declares `fun f(a: String?, b: String?): Int { require(a != null); requireNotNull(b); return a.length + b.length }`
- **THEN** the file typechecks

#### Scenario: A later argument that assigns
- **WHEN** a library test module declares `@Asserts public fun requireValue(value: Int?, other: Int): Unit {}`, and a workspace file declares `fun clear(n: &mut Int?): Int { *n = null; return 0 }`, `fun take(n: Int): Int = n` and `fun f(a: Int?): Int { var n = a; requireValue(n, clear(&mut n)); return take(n) }`
- **THEN** the type checker emits `E4004` for `n` in `take(n)`: `n` was read for the first argument before the second assigned it, while `requireValue(n, k)` with a parameter `k` leaves `n` non-null

#### Scenario: A test that is true for null
- **WHEN** that module declares `@TrueForNull public fun isNullOrEmpty(value: &String?): Boolean = true`, and a workspace file declares `fun f(s: String?): Int = if (isNullOrEmpty(s)) 0 else s.length` and `fun g(s: String?): Int = if (!isNullOrEmpty(s)) s.length else 0`
- **THEN** both typecheck, while `if (isNullOrEmpty(s)) s.length else 0` reports `E4006`

### Requirement: A Nullable That Is Not Narrowed Says Why
When a value of type `T?` is used where a `T` is needed, the diagnostic (`E4006`, `E4002`, `E4004`, `E4005` or `E4026`) MUST carry help: for a stable path, that it may be null here, with the test to write; for a `var` field, a delegated property or local, or a property with a getter, that it is not smart cast and why, suggesting a `val`; for any other expression, to bind it to a `val` and test it. No such help MUST mention a payload, a move or a borrow.

#### Scenario: Help for a stable path
- **WHEN** `struct User { val name: String }` and `fun f(u: User?): Int = u.name.length` are checked
- **THEN** the type checker emits `E4006` with help saying that `u` may be null here and suggesting `if (u != null)` or `?.`

#### Scenario: Help for an argument
- **WHEN** `fun take(s: String): Int = 1` and `fun f(s: String?): Int = take(s)` are checked
- **THEN** the type checker emits `E4004` with the same help for `s`

### Requirement: Smart Casts Cost Linear Compile Time
Tracking facts MUST cost a constant number of steps per test, assignment, branch and read, with a near-constant factor, and a join the facts of its smaller branch, plus one step per fact about an assigned local that outlives a join. A body that tests no value against `null` MUST cost one comparison per place it reads. No step MUST copy the facts of a body, nor grow with nesting depth for a fact that no assignment ends.

#### Scenario: Many paths
- **WHEN** a test of `compile_timing` checks the shape `smart-cast-paths` at 256, 1,024 and 4,096 paths
- **THEN** the `type` stage grows near-linearly with the number of paths

#### Scenario: Deep nesting
- **WHEN** a test of `compile_timing` checks the shape `smart-cast-nesting` at depths 30, 60 and 120
- **THEN** every stage of at least 5 ms grows at most x2.5 per doubling of the depth, as the other shapes of `LINEAR_DEPTH` do

#### Scenario: Assigned locals
- **WHEN** a test of `compile_timing` checks the shape `smart-cast-assignments` at 256, 1,024 and 4,096 locals
- **THEN** the `type` stage grows near-linearly with the number of locals

#### Scenario: The pass agrees with copied maps
- **WHEN** a test of the type checker checks generated bodies with the pass and with a reference that copies every fact at every branch
- **THEN** the two narrow the same reads and report the same `E4040`s

### Requirement: Internal Visibility
A declaration or field marked `internal` MUST be visible in every file of its root that imports its file, whatever their packages: the workspace for a workspace file, the bundled library for a library file. A use from the other root MUST be `E4007`. It MUST be exported as a `public` one is: in the ABI and its hash, with its types written (`E3001`).

#### Scenario: An internal declaration across packages of a workspace
- **WHEN** `lib/ids.prism` declares `package lib` and `internal fun next(): Int = 1`, and `app/main.prism` declares `package app`, `import /lib/ids` and `fun f(): Int = next()`
- **THEN** the file typechecks

#### Scenario: The library's internal declarations are hidden from programs
- **WHEN** a file declares `import /prism/compose/ui/node` and `fun f(n: NodeId) {}`
- **THEN** the type checker emits `E4007` at `NodeId`, saying that it is internal to the library

#### Scenario: An internal declaration needs its types written
- **WHEN** a file declares `internal fun twice(n: Int) = n * 2`
- **THEN** ABI extraction fails with `E3001`, naming the function and its visibility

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

#### Scenario: An inner call's error stays its own
- **WHEN** `fun inner(a: Int): Double = 1.0`, `fun area(r: Double): Double = r` and `fun area(w: Double, h: Double): Double = w` are declared and a `main` that runs `area(inner())` is checked
- **THEN** the type checker emits one `E4004`, at `inner()`, saying that the function expected 1 argument and found 0, with no list of the overloads of `area`, whose first accepts the call

### Requirement: The Most Specific Candidate Wins
Among the candidates that accept a call, the one whose parameter types are each the other's, assignable to them, or met by a type parameter of the other MUST be chosen, an integer literal expression preferring `Int`, then `Long`: a single literal is accepted by an integer type its value fits, and an expression of several literals by the type it has ("Literal-Only Expressions Widen to an Expected Long") or by `Long` for an `Int`. Ties MUST be broken, in order, by a candidate that is not generic, by the fewest parameters left to their defaults, and by having no `vararg`.

#### Scenario: A subtype before its supertype
- **WHEN** `fun show(x: Int): Int = 1`, `fun show(x: Int?): Int = 2`, `fun pass(n: Int?): Int = show(n)` and a `main` that prints `show(1)`, `pass(3)` and `show(null)` run
- **THEN** it prints `1`, `2` and `2`

#### Scenario: A class before its superclass
- **WHEN** `open class Animal`, `class Dog : Animal()`, `fun f(x: Animal): String = "animal"`, `fun f(x: Dog): String = "dog"`, `fun f(x: Any): String = "any"` and `class Keeper { fun feed(x: Animal): String = "animal"; fun feed(x: Dog): String = "dog" }` are declared and a `main` with `val d: Animal = Dog()` prints `f(Dog())`, `f(d)`, `f(1)`, `Keeper().feed(Dog())` and `Keeper().feed(d)` with `--check-allocations`
- **THEN** it prints `dog`, `animal`, `any`, `dog` and `animal`, one per line, as Kotlin does: a class is assignable to its superclass, so the parameter of the class is the more specific

#### Scenario: A function that is not generic first
- **WHEN** `fun <T> pick(x: &T): Int = 1`, `fun pick(x: &String): Int = 2` and a `main` that prints `pick("a")` and `pick(7)` run
- **THEN** it prints `2` and `1`

#### Scenario: An integer literal among overloads
- **WHEN** `fun f(x: Long): Int = 1`, `fun f(x: Int): Int = 2`, `fun g(x: Long): Int = 3`, `fun g(x: String): Int = 4`, `fun h(x: Int): Int = 5`, `fun h(x: Long): Int = 6` and a `main` that prints `f(1)`, `g(1)`, `g(2 * 3)`, `h(3000000000)` and `f(1L)` run
- **THEN** it prints `2`, `3`, `3`, `6` and `1`

#### Scenario: Several literals among overloads
- **WHEN** `fun h(x: Int): Int = 1`, `fun h(x: Long): Int = 2`, `fun k(x: Byte): Int = 3`, `fun k(x: Any): Int = 4`, `fun s(x: Short): Int = 5`, `fun s(x: Long): Int = 6` and a `main` that prints `h(1 + 2)`, `h(3000000000 + 1)`, `k(1 + 2)`, `k(3)` and `s(1 + 2)` run
- **THEN** it prints `1`, `2`, `4`, `3` and `6`

### Requirement: Every Written Argument Counts for the Most Specific Candidate
The most-specific rule MUST compare the parameter of every written argument: that of `null` by its type, and that of a lambda by the parameter types its function type gives the lambda, more specific when they accept the other's, its result being left to "Lambdas Are Checked After the Choice". When no candidate is most specific and some are not generic, the most specific of those MUST be chosen, whatever the generic ones take.

#### Scenario: The parameters of lambdas and of null count
- **WHEN** `fun top(x: Any?): Int = 1`, `fun top(x: Int?): Int = 2`, `fun wide(x: Int, g: (Any) -> Int): Int = g(x)`, `fun wide(x: Int?, g: (Int) -> Int): Int = 2` and a `main` that prints `top(null)` and `wide(1) { 5 }` run in a file importing `/prism/core`
- **THEN** it prints `2` and `5`, as in Kotlin: `Int?` is more specific than `Any?`, and a function taking any value than one taking an `Int`

#### Scenario: A lambda or a null does not hide an ambiguity
- **WHEN** `fun on(x: Int, f: (Int) -> Int): Int = f(x)` and `fun on(x: Int?, f: (&String) -> Int): Int = 2` are declared and `fun f(): Int = on(1) { 3 }` is checked; and when `fun pad(a: Int, b: Int?): Int = 1` and `fun pad(a: Int?, b: String?): Int = 2` are declared and `fun g(): Int = pad(1, null)` is checked
- **THEN** the type checker emits `E4041` for each call, listing both functions: the first of each pair is more specific for its first argument only

#### Scenario: A plain function before a generic one that is more specific elsewhere
- **WHEN** a file importing `/prism/core` and `/prism/collections` declares `struct Box<T> { val v: T }`, `fun <T> deep(a: Box<List<T>>, n: Int): Int = 1`, `fun deep(a: Box<List<Int>>, n: Int?): Int = 2` and a `main` that prints `deep(Box(listOf(1)), 1)` and `deep(Box(listOf("a")), 1)`
- **THEN** it prints `2` and `1`: neither function is most specific for the first call, and the one that is not generic is chosen, as in Kotlin

### Requirement: Each Argument Is Checked Once
Each argument expression MUST be checked once, whatever the number of candidates: against the parameter type that the candidates left (those of the call's shape that accept the arguments before it) agree on; otherwise alone, with no expected type, then fitted to the chosen parameter; a lambda, `null` and an integer literal expression after the choice. An error inside an argument MUST be reported once. An argument checked alone that needs its expected type MUST be `E4013`, with help saying what to write.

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
The candidates of a call MUST be the functions of its name that the file declares and that the files it imports give it, in two groups: the file's own, then its imports', a file imported under two spellings counting once. The first group holding a candidate that accepts the call's shape and argument types MUST give the call its candidates; the other MUST NOT be consulted. A local of function type MUST hide every function of its name.

#### Scenario: The file's own overload is preferred
- **WHEN** `a/lib` exports `public fun describe(x: Int?): Int = 1`, and a file importing it declares `fun describe(x: Int?): Int = 2` and `fun f(): Int = describe(1)`
- **THEN** the call resolves to the file's own function, with no `E4012`

#### Scenario: A file imported under two spellings is one candidate
- **WHEN** `a/lib.prism` declares `package a`, `public fun helper(x: Int): Int = x + 1`, `public struct P { val x: Int }` and `public fun P.twice(): Int = x * 2`, and `a/main.prism` declares `package a`, `import /a/lib`, `import /prism/core`, `import lib` and a `main` that prints `helper(1)` and `P(2).twice()`
- **THEN** it prints `2` and `4`, with no `E4012`: the two imports name one file, which the file imports once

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

### Requirement: The Number Types
`Byte`, `Short`, `Int`, `Long`, `Float` and `Double` MUST be six distinct built-in types, in scope in every file, whose names no declaration may take (`E4010`). A value of one MUST NOT be accepted where another is expected (`E4002`, `E4004` at an argument), and the diagnostic MUST carry help naming the conversion to write (`n.toLong()`).

#### Scenario: Six distinct number types
- **WHEN** `fun f(a: Byte, b: Short, c: Int, d: Long, e: Float, g: Double) {}` is checked, and a file declares `struct Long { val n: Int }`
- **THEN** the first typechecks, and the second is rejected with `E4010`

#### Scenario: No implicit conversion between number types
- **WHEN** `fun wide(l: Long) {}` and `fun f(n: Int, x: Float) { val l: Long = n; val d: Double = x; wide(n); val m: Long = n * 2 }` are checked
- **THEN** the type checker emits `E4002` for each declaration and `E4004` for the call, with help naming `n.toLong()`, `x.toDouble()`, `n.toLong()` and `(n * 2).toLong()`

### Requirement: The Number Types Are Scalars
Wherever these specifications give a rule for the scalars `Int` and `Double` (being `Copy`, `toString()`, the text form of a template part or of a printed argument, equality, a value passed by copy, a `const val`, `++` and `--`), the rule MUST hold for `Byte`, `Short`, `Long` and `Float` too.

#### Scenario: Every number type has the scalars' members
- **WHEN** `fun f(a: Byte, b: Short, c: Long, d: Float): String { val copy = c; println(a); println(d); return "$a $b $c $d" + a.toString() + b.toString() + c.toString() + d.toString() + (c == copy).toString() }` is checked
- **THEN** the file typechecks, and `c` is still usable after `copy` is made

### Requirement: Integer Literals Take the Expected Integer Type
An integer literal without a suffix MUST have the expected type when that is `Byte`, `Short`, `Int` or `Long`, also under `?`, and its value fits; otherwise `Int` when it fits 32 bits, else `Long`. A `-` applied to the literal, directly or through other `-`s, MUST be part of the value that is checked and typed, as Kotlin folds it into the literal. A literal ending in `L` MUST be a `Long`.

#### Scenario: Literals typed by their value
- **WHEN** `fun f() { val a = 2147483647; val b = 2147483648; val c = 0xFFFFFFFF; val d = -2147483648; val e = 1L }` is checked
- **THEN** `a` and `d` have type `Int`, and `b`, `c` and `e` have type `Long`

#### Scenario: Literals typed by what is expected
- **WHEN** `fun wide(l: Long) {}` and `fun f() { val a: Long = 1; val b: Byte = -128; val c: Short = 32767; val d: Long? = 0; wide(5) }` are checked
- **THEN** the file typechecks

#### Scenario: A negated negative literal
- **WHEN** a program prints `-(-2147483648)` and declares `val b: Byte = -(-(-128))` and prints it, under `--check-allocations`
- **THEN** it prints `2147483648`, a `Long`, and `-128`

#### Scenario: A literal that does not fit its expected type
- **WHEN** `fun f() { val a: Byte = 128; val b: Int = 2147483648; val c: Int = 0xFFFFFFFF; val d: Short = 1L }` is checked
- **THEN** the type checker emits `E4002` for each declaration

### Requirement: Literal-Only Expressions Widen to an Expected Long
An expression made only of unsuffixed integer literals, parentheses, unary `-` and `+`, and binary `+`, `-`, `*`, `/` and `%`, other than a single literal or its negation, MUST be typed as without an expected type: each literal on its own, each operation by "Arithmetic on Number Types". Where a `Long` is expected, an `Int` result MUST then be widened to a `Long`, as in Kotlin, which computes it in `Int`. No operator MUST pass an expected type to a literal operand.

#### Scenario: Arithmetic of literals under an expected Long
- **WHEN** a program declares `val year: Long = 24 * 60 * 60 * 1000 * 365`, `val big: Long = 3000000000 * 2 + 1` and `val small = 24 * 60 * 60 * 1000 * 365` and prints the three, and `fun wide(l: Long): Long = l` printing `wide(2147483647 + 1)`, under `--check-allocations`
- **THEN** it prints `1471228928`, `6000000001`, `1471228928` and `-2147483648`: the `Int` products wrap before they are widened, and a literal over 32 bits makes a `Long` product

#### Scenario: The expected type stops at a name or a bit function
- **WHEN** `fun f(n: Int) { val a: Long = n + 1; val b: Long = 1 shl 40 }` is checked
- **THEN** the type checker emits `E4002` for each: `n + 1` and `1 shl 40` are `Int`s

#### Scenario: Literals under an expected Byte
- **WHEN** `fun f() { val b: Byte = 1 + 2 }` is checked
- **THEN** the type checker emits `E4002`: `1 + 2` is an `Int`

### Requirement: Floating-Point Literals
A literal with a fraction or an exponent MUST be a `Double`, and a literal ending in `f` or `F` a `Float`, whatever type is expected: neither MUST adapt to the other, and an integer literal MUST NOT be accepted where a `Float` or a `Double` is expected.

#### Scenario: Floating-point literals do not adapt
- **WHEN** `fun f() { val a = 1.5; val b = 1.5f; val c = 1f }` and `fun g() { val d: Float = 1.5; val e: Double = 1.5f; val h: Double = 1; val k: Float = 1 }` are checked
- **THEN** `a` is a `Double` and `b` and `c` are `Float`s, and the type checker emits `E4002` for each declaration of `g`

### Requirement: Arithmetic on Number Types
`+`, `-`, `*`, `/` and `%` MUST apply to any two numbers. `Byte`, `Short` and `Int` rank as `Int`, below `Long`, then `Float`, then `Double`; the result MUST have the higher rank of the two operands, the other operand being converted to it. Unary `-` and `+` MUST give the operand's rank.

#### Scenario: Results of mixed arithmetic
- **WHEN** `fun f(b: Byte, s: Short, i: Int, l: Long, x: Float, d: Double) { val a: Int = b + b; val c: Int = s * i; val e: Long = i + l; val g: Float = l * x; val h: Double = i / d; val k: Double = x - d; val m: Int = -b; val n: Long = -l }` is checked
- **THEN** the file typechecks

#### Scenario: A mixed result given to the narrower type
- **WHEN** `fun f(i: Int, l: Long, x: Float) { val a: Int = i + l; val b: Long = l * x }` is checked
- **THEN** the type checker emits `E4002` for each declaration

#### Scenario: Numbers do not mix with other types
- **WHEN** `fun f(i: Int) { val a = i + "a"; val b = i + true; val c = i * 'c' }` is checked
- **THEN** the type checker emits `E4002` for each

### Requirement: Numbers Are Ordered Across Types and Equal Within One
`<`, `<=`, `>` and `>=` MUST accept any two numbers, compared at the higher rank of "Arithmetic on Number Types". `==` and `!=` MUST need both operands of one number type (`E4002` otherwise), where an unsuffixed integer literal takes the other operand's integer type when its value fits; the literal of a `when` branch takes its subject's type likewise.

#### Scenario: Ordering across number types
- **WHEN** `fun f(i: Int, l: Long, d: Double, b: Byte): Boolean = i < l && l <= d && b > 1.5f && 1 < 2.0` is checked
- **THEN** the file typechecks

#### Scenario: Equality needs one number type
- **WHEN** `fun f(i: Int, l: Long): Boolean = i == l`, `fun g(l: Long): Boolean = l == 0 && 0 != l` and `fun h(l: Long): Int = when (l) { 0 -> 1, else -> 2 }` are checked
- **THEN** the type checker emits `E4002` for `f`, saying that `==` cannot be applied to `Int` and `Long`, and accepts `g` and `h`

### Requirement: Number Conversions Are Members
Every integer type MUST have `toByte()`, `toShort()`, `toInt()`, `toLong()`, `toFloat()` and `toDouble()`, and `Float` and `Double` MUST have `toInt()`, `toLong()`, `toFloat()` and `toDouble()`: without parameters, returning the named type, read through `&`, `&mut` and `Heap<T>` layers, and needing no import. `toByte()` and `toShort()` on a `Float` or a `Double` MUST be `E4006`.

#### Scenario: Converting between number types
- **WHEN** `fun f(i: Int, l: Long, d: Double, x: Float, b: Byte): Long = i.toLong() + l.toInt() + d.toLong() + x.toInt() + b.toShort() + i.toInt()` and `fun g(r: &Long): Float = r.toFloat()` are checked
- **THEN** the file typechecks

#### Scenario: No narrowing conversion of a floating-point number
- **WHEN** `fun f(d: Double): Byte = d.toByte()` is checked
- **THEN** the type checker emits `E4006` for `toByte`, with help naming `d.toInt().toByte()`

### Requirement: Bit Functions
`Int` and `Long` MUST have `shl`, `shr` and `ushr`, taking an `Int` count, `and`, `or` and `xor`, taking the receiver's type, and `inv()`, each returning the receiver's type; `Boolean` MUST have `and`, `or` and `xor`. A call written infix MUST be checked as the method call it stands for. On `Byte`, `Short`, `Float` and `Double` these MUST be `E4006`.

#### Scenario: Bit functions on Int, Long and Bool
- **WHEN** `fun f(i: Int, l: Long, p: Boolean, q: Boolean): Long = (i shl 2 or 1).toLong() + (l ushr i) + l.inv() + (l and 0xFF) + (if (p xor q) 1 else 0)` is checked
- **THEN** the file typechecks

#### Scenario: A shift count is an Int
- **WHEN** `fun f(i: Int, l: Long) { val a = i shl l; val b = i and l }` is checked
- **THEN** the type checker emits `E4004` for each argument, naming the expected `Int`

#### Scenario: No bit functions on the small or floating-point types
- **WHEN** `fun f(b: Byte, d: Double) { val a = b shl 1; val c = d and d }` is checked
- **THEN** the type checker emits `E4006` for `shl` and for `and`

### Requirement: Characters Convert Through Their Code
`Char` MUST have the property `code`, an `Int`, and `Int` MUST have `toChar()`. `Char + Int` and `Char - Int` MUST have type `Char`, and `Char - Char` type `Int`. No other arithmetic MUST mix a `Char` with a number, and a `Char` MUST NOT be accepted as a number (`E4002`).

#### Scenario: Character codes and arithmetic
- **WHEN** `fun digit(c: Char): Int = c - '0'`, `fun next(c: Char): Char = c + 1` and `fun shift(c: Char): Char = (c.code + 1).toChar()` are checked
- **THEN** the file typechecks

#### Scenario: A number plus a character rejected
- **WHEN** `fun f(c: Char) { val a = 1 + c; val b = c * 2; val d: Int = c }` is checked
- **THEN** the type checker emits `E4002` for each declaration

### Requirement: Sizes and Indices Are Ints
The index of `xs[i]` and of `s[i]`, the indices `insert` and `removeAt` take, and the bounds of a range MUST be `Int`s: a value of another number type MUST be rejected (`E4002`, `E4004` at an argument) with help naming `toInt()`. `size`, `length`, `indexOf` and the variable of a `for` over a range MUST have type `Int`.

#### Scenario: A Long index rejected
- **WHEN** `fun f(xs: &List<Int>, l: Long): Int = xs[l]` and `fun g(l: Long) { for (i in 0L..<l) {} }` are checked
- **THEN** the type checker emits `E4002` for the index, with help naming `l.toInt()`, and `E4002` for each bound of the range

### Requirement: Classes and Interfaces Are Subtypes of Their Supertypes
A value of a class type MUST be assignable to each class it extends and each interface it implements, directly or through others, with the arguments its supertypes are given substituted and compared by their variance; an interface's to each interface it extends; both to `Any`, their nullables to the nullables. The conversion MUST keep the object, and nothing MUST convert the other way without a cast. Two branches of class types MUST join to their nearest common superclass, or `Any`.

#### Scenario: Up, never down
- **WHEN** `interface Named`, `open class Shape : Named`, `class Circle : Shape()` and `class Square : Shape()` are declared and `fun a(c: Circle): Shape = c`, `fun b(c: Circle?): Named? = c`, `fun d(c: Circle): Any = c`, `fun e(s: Shape): Circle = s` and `fun f(n: Named): Shape = n` are checked
- **THEN** `a`, `b` and `d` typecheck, and the type checker emits `E4005` in `e` and in `f`, each with help suggesting `as`

#### Scenario: The join of two branches
- **WHEN** with those declarations and `class Other`, `fun g(flag: Boolean): Shape { val s = if (flag) Circle() else Square(); return s }` and `fun h(flag: Boolean): Shape { val s = if (flag) Circle() else Other(); return s }` are checked
- **THEN** `g` typechecks, `s` having the type `Shape`, and the type checker emits `E4005` in `h`, where `s` is an `Any`

#### Scenario: Supertypes with arguments
- **WHEN** `interface Source<T> { fun next(): T }`, `open class Cell<T>(val value: T) : Source<T> { override fun next(): T = value }` and `class Ints : Cell<Int>(1)` are declared and `fun a(i: Ints): Source<Int> = i`, `fun b(c: Cell<Long>): Source<Long> = c` and `fun c(i: Ints): Source<Any> = i` are checked
- **THEN** `a` and `b` typecheck, and the type checker emits `E4005` in `c`: `Source`'s parameter is invariant

### Requirement: Type Tests Give Facts
`p is T` MUST give the stable path `p` the fact that it is a `T` where the test is true, and `p !is T` where it is false; `p as T` MUST give it to the code that runs after the cast. A fact of a type that is not nullable MUST also be the fact that `p` is not `null`. Type facts MUST follow every rule null facts follow: where they hold, what ends them, loops, lambdas and `var` locals.

#### Scenario: Narrowing through an if, a return and a cast
- **WHEN** `open class Shape`, `class Circle(val r: Int) : Shape()` and `class Square(val side: Int) : Shape()` are declared and `fun a(s: Shape): Int = if (s is Circle) s.r else 0`, `fun b(s: Shape?): Int { if (s !is Square) return 0; return s.side }`, `fun c(x: Any): Int { x as Circle; return x.r }` and `fun d(s: Shape, t: Shape): Int = if (s is Circle && t is Square) s.r + t.side else 0` are checked
- **THEN** every function typechecks

#### Scenario: A fact ends where a null fact would
- **WHEN** with those declarations `fun e(shapes: List<Shape>): Int { var s = shapes[0]; if (s is Circle) { s = shapes[1]; return s.r }; return 0 }` is checked
- **THEN** the type checker emits `E4006` for `r`: the assignment ended the fact

### Requirement: A Narrowed Path Has the Type It Was Tested For
A read of a path with type facts MUST have the known type that is a subtype of its declared type and of every other known type; failing one, the type tested last. A narrowed read to a class or interface type MUST be the same object, untested; one to a scalar type the value the word holds. A member the narrowed type lacks MUST be looked up in the other known types, last tested first, then in the declared type, and accessed on the path read as that type, as Kotlin's intersection types do.

#### Scenario: Narrowing a word to an object and to a number
- **WHEN** `interface Named { fun id(): Int }` and `class Todo(val n: Int) : Named { override fun id(): Int = n }` are declared and `fun show(x: Any?): Int = if (x is Todo) x.n else if (x is Named) x.id() else if (x is Int) x + 1 else if (x is Double) x.toInt() else 0` and `fun main() { println(show(Todo(4))); println(show(41)); println(show(2.5)); println(show(null)) }` run with `--check-allocations`
- **THEN** stdout is `4`, `42`, `2` and `0`, one per line, and the exit status is 0

#### Scenario: Two unrelated facts
- **WHEN** `interface Named { fun id(): Int }`, `open class Shape { fun area(): Int = 1 }`, `class Square : Shape(), Named { override fun id(): Int = 5 }` and `fun f(x: Any): Int = if (x is Shape && x is Named) x.id() + x.area() else 0` and `fun main() { println(f(Square())) }` run with `--check-allocations`
- **THEN** stdout is `6`, and the exit status is 0: `area` is found in `Shape`, the other type known of `x`

#### Scenario: A member of the declared type after a test
- **WHEN** `interface Named { fun name(): String }`, `open class Shape { fun area(): Int = 1 }`, `class Sq : Shape(), Named { override fun name(): String = "sq" }` and `fun h(x: Shape): Int = if (x is Named) x.area() + x.name().length else 0` are declared and `fun main() { println(h(Sq())) }` runs with `--check-allocations`
- **THEN** stdout is `3`, and the exit status is 0

#### Scenario: A property of the declared type written after a test
- **WHEN** `interface Named { fun id(): Int }`, `class Child(val k: Int)`, `open class Shape { var count: Int = 4; var child: Child = Child(0) }`, `class Sq : Shape(), Named { override fun id(): Int = 5 }` and `fun f(x: Shape): Int { if (x is Named) { x.count += 1; x.child = Child(x.child.k + x.count); return x.count + x.child.k + x.id() }; return 0 }` are declared and `fun main() { println(f(Sq())); println(f(Shape())) }` runs with `--check-allocations`
- **THEN** stdout is `15` and `0`, one per line, and the exit status is 0: a property of the declared type is written through the narrowed path as it is read

### Requirement: Type Facts Meet at Joins
Where two paths of control join, a path MUST keep a type fact both sides hold; a type one side holds and a supertype of it the other holds MUST be kept as the supertype; any other type fact MUST end.

#### Scenario: Two subclasses meet as their superclass
- **WHEN** `open class Shape { fun area(): Int = 1 }`, `open class Round : Shape()`, `class Circle : Round()` and `fun f(x: Any, flag: Boolean): Int { if (flag) { if (x !is Circle) return 0 } else { if (x !is Round) return 0 }; return x.area() }` are checked
- **THEN** the function typechecks: after the `if`, `x` is a `Round`

### Requirement: Open Properties Are Not Narrowed
A `val` property MUST be a step of a stable path only when it is final and has its default getter: a property that is `open`, an override that a subclass may override again, and a property of an interface MUST NOT be narrowed, by a null fact or a type fact, and the help MUST say that a subclass may give the property a getter.

#### Scenario: A final and an open property
- **WHEN** `open class Shape`, `class Circle(val r: Int) : Shape()`, `open class Holder(val fixed: Shape) { open val loose: Shape = fixed }` and `fun f(h: Holder): Int { if (h.fixed is Circle) { return h.fixed.r }; if (h.loose is Circle) { return h.loose.r }; return 0 }` are checked
- **THEN** the type checker accepts `h.fixed.r` and emits `E4006` for `h.loose.r`, with help saying that `loose` is open and suggesting to read it into a `val` first

### Requirement: String Concatenation Accepts Any Text Form
`a + b` with a `String` left operand MUST accept a right operand of any type that has a text form as a template part does ("Built-In Text Forms of Template Parts", "Other Template Parts Call toString"), and MUST have type `String`: the text of `a` followed by the text form of `b`. A right operand without a text form MUST be `E4026`, with a template part's help. A `String` right operand of a left operand of another type MUST stay `E4002`.

#### Scenario: A string plus a number, a character and a value with toString
- **WHEN** `struct P { val x: Int }` and `fun P.toString(): String = "P($x)"` are declared and `fun main() { val p = P(2); println("n = " + 3 + '!' + 1.5 + true + p) }` runs with `--check-allocations`
- **THEN** it prints `n = 3!1.5trueP(2)`, and the exit status is 0

#### Scenario: Operands that do not concatenate
- **WHEN** `fun log() {}`, `fun f(): String = "a" + log()` and `fun g(): String = 1 + "a"` are checked
- **THEN** the type checker emits `E4026` for `log()` in `f`, and `E4002` in `g`; `"a" + n` with `n: Int?` is accepted and gives `anull` for null, as a template part does

### Requirement: A Value of a Type Parameter That Is a Word
A value of a type parameter that is a word (a class's or interface's, or a function's that `generics` makes one) MUST be assignable to `Any?`, and to `Any` when its bound is not nullable. It MUST accept `==`, `!=`, `===`, `hashCode()`, `toString()`, a template, `print`, `println`, `?:`, `!!` and type tests, as a word does; `null` MUST print `null`.

#### Scenario: Comparing, printing and testing the value of a box
- **WHEN** `class Box<T>(val value: T) { fun same(other: T): Boolean = value == other; fun text(): String = "<$value>"; fun isNumber(): Boolean = value is Int; fun orZero(): Any = value ?: 0 }` is declared and `fun main() { val b = Box(3); println(b.same(3)); println(b.text()); println(b.isNumber()); val n: Box<Int?> = Box(null); println(n.text()); println(n.orZero()); println(Box("s").same("s")) }` runs with `--check-allocations`
- **THEN** stdout is `true`, `<3>`, `true`, `<null>`, `0` and `true`, one per line, and the exit status is 0

### Requirement: A Lambda Prefers a Function Type to a fun interface
When the candidates of a call that remain after the choice by types and by a lambda's result differ only in that one gives a lambda argument a function type and another a `fun interface` whose function has the same parameter types, the call MUST choose the function type, as Kotlin does. Before that, for the most specific candidate, a `fun interface` parameter MUST take a lambda as its function's type does, so that another argument decides first.

#### Scenario: A function type and a fun interface
- **WHEN** `fun interface F { fun f(x: Int): Int }`, `fun g(f: F): String = "F"` and `fun g(f: (Int) -> Int): String = "fn"` are declared and `fun main() { println(g { it }); println(g(F { it })) }` runs with `--check-allocations`
- **THEN** stdout is `fn` and `F`, one per line, and the exit status is 0

#### Scenario: Another argument decides before the lambda
- **WHEN** `fun interface F { fun f(x: Int): Int }`, `fun interface G<T> { fun g(x: T): T }`, `fun pick(f: F, n: Int): String = "F"`, `fun pick(f: (Int) -> Int, n: Long): String = "fn"`, `fun take(f: G<Int>, n: Int): String = "G"` and `fun take(f: (Int) -> Int, n: Long): String = "fn"` are declared and `fun main() { println(pick({ it }, 1)); println(pick({ it }, 2L)); println(take({ it }, 1)); println(take({ x: Int -> x }, 2L)) }` runs with `--check-allocations`
- **THEN** stdout is `F`, `fn`, `G` and `fn`, one per line, and the exit status is 0, as Kotlin 2.1.10 prints: the literal `1` makes the `fun interface` candidate the more specific

### Requirement: Members of a Type Come With Its Module's Import
A file MUST be able to receive and pass along a value of a nominal type whose module it does not import. Reading or writing its fields, matching on its variants, constructing it or naming its type MUST be `E4014`, naming the type, its module and the import to add. The type checker MUST read only the ABIs of the file's direct imports. A type the file may not name (`package` of another package, `internal` of the other root) MUST hide its fields and variants (`E4006`) even when imported.

#### Scenario: Field access on a type from an unimported module
- **WHEN** `shop/api` exports `public fun first(): Order`, where `Order` is declared in `shop/models`, and a file that imports only `/shop/api` evaluates `first().price`
- **THEN** the type checker emits `E4014` naming `Order`, `shop/models` and `import /shop/models`

#### Scenario: Passing the value along without touching its members
- **WHEN** the same file declares `fun keep(): Unit { send(first()) }`, where `send(o: Order)` is also exported by `shop/api`
- **THEN** the file typechecks successfully

#### Scenario: Importing the defining module
- **WHEN** the file also imports `/shop/models` and evaluates `first().price`
- **THEN** the access typechecks with the declared type of `price`

#### Scenario: Naming an unimported type in an annotation
- **WHEN** a file that imports only `/shop/api` declares `fun total(o: Order): Int = o.price`, or uses `Order` in any other annotation (a local, a return type, a struct field)
- **THEN** the type checker emits `E4014` at the annotation, naming `Order`, `shop/models` and `import /shop/models`, and reports no further error for uses of `o`

#### Scenario: A field of a type the file cannot see
- **WHEN** `shop/api.prism` declares `package struct Receipt { val total: Int }` and `public fun last(): Receipt = Receipt(1)`, and a file of another package that imports `/shop/api` evaluates `last().total`
- **THEN** the type checker emits `E4006` for `total`, while a file of the package `shop` that imports `/shop/api` reads the field

#### Scenario: A class's members need its file's import
- **WHEN** `lib/todo.prism` exports `public class Todo(val id: Int) { var done: Boolean = false; fun label(): Int = id * 2 }`, `lib/make.prism` imports it and exports `public fun make(): Todo = Todo(7)` and `public fun show(t: Todo): Int = t.label()`, and a file importing only `/lib/make` and `/prism/core` holds `val t = make()`, prints `show(t)`, then reads `t.id`, calls `t.label()`, writes `t.done = true` and constructs `Todo(1)`
- **THEN** the type checker emits `E4014` for the read, the call, the write and the construction, each naming `lib/todo` with the help `add 'import /lib/todo'`, and none for holding the object and passing it on; with `import /lib/todo` the file runs

### Requirement: Inherited Members Come With the Subtype's Import
A member a class or interface inherits MUST be usable wherever the type's own members are: importing the file that declares a type gives the members it inherits, called on the supertype that declares them, as does importing the declaring file. Naming a supertype not imported, using a member on a value whose static type's file and declaring file are both not imported, and calling an extension of a file not imported stay errors. A `for` loop finds its protocol on any type it is given.

#### Scenario: An inherited member comes with its type's import
- **WHEN** `lib/base.prism` exports `public open class Base { public fun base(): Int = 1 }` and `public interface Named { public fun named(): Int = 2 }`, `lib/model.prism` imports it and exports `public class Model : Base(), Named { public fun own(): Int = 3 }`, and a file importing only `/lib/model` and `/prism/core` calls `own()`, `base()` and `named()` on a `Model()`
- **THEN** the file runs and prints `3`, `1` and `2`, as it does when it imports `/lib/base` too; with `val b: Base = Model()` it emits `E4014` at `Base` naming `lib/base`; with `asNamed(m).named()`, where `lib/model` exports `public fun asNamed(m: Model): Named = m`, it emits `E4014` naming `Named` at the call; with `m.twice()`, where `lib/base` declares `public fun Base.twice(): Int = base() * 2`, it emits `E4006`: an extension comes with its own file's import

#### Scenario: A map's members with the map's import
- **WHEN** a file imports `/prism/collections/map_of`, `/prism/core` and `/prism/core/pair` only, and runs `val ages = mutableMapOf("a" to 1); println(ages.size); println(ages["a"] ?: 0); for (k in ages.keys) println(k)`, then `println(ages.keys.size)`
- **THEN** every line runs and prints `1`, `1`, `a` and `1`: the collection interfaces are member files, whose members every file has without an import (D-021), and the loop's protocol needs none either

### Requirement: A Nullable Template Part Prints Null
A template part of a nullable type `T?` (`null` included) whose `T` has a text form MUST be accepted and give `null` when it is null and the text form of its value otherwise, as Kotlin's templates do: `part?.toString() ?: "null"`, an object read as its word, whose `toString()` gives `null` for the null word. A `T?` whose `T` has no text form MUST be `E4026` as `T` is.

#### Scenario: A nullable part prints null
- **WHEN** `fun f(name: String?, n: Int?): String = "Hello $name, ${n}"`, `fun g(name: String?): String = "Hello ${name ?: "guest"}"` and `fun main() { println(f(null, null)); println(f("Ada", 3)); println(g(null)) }` run, and with `fun f(n: Int?): String = "n = $n"` and `fun g(a: Int?, b: Int): String = "${if (b > 0) a else null}"`
- **THEN** they print `Hello null, null`, `Hello Ada, 3` and `Hello guest`, then `n = null`, `n = 1`, `2`, `null` and `null` for `f(null)`, `f(1)`, `g(2, 1)`, `g(2, 0)` and `g(null, 1)`, as Kotlin 2.1 does

### Requirement: Parts Without a Text Form Are E4026
A template part MUST be rejected with `E4026` at the part (the name of a name part, the expression of an expression part) when it is `Unit`, a function value or a type parameter that is not a word, or a nullable of one, or when it has no `toString()` member usable by "Other Template Parts Call toString". The diagnostic MUST name the type and the reason.

#### Scenario: Unit and function parts rejected
- **WHEN** `fun log() {}`, `fun f(): String = "${log()}"`, `fun g(h: () -> Int): String = "$h"` and `fun <T> k(t: T): String = "$t"` are checked
- **THEN** the type checker emits `E4026` in each of `f`, `g` and `k`

### Requirement: E4026 Names the Fix
An `E4026` diagnostic MUST carry help naming a fix: for a struct or enum without `toString()`, the extension to declare (`fun User.toString(): String`) and, when a name part is followed by text that starts with `.` and an identifier, the braced member (`${u.name}`); for a `mut fun` or `consuming fun` `toString()`, the explicit call (`${c.toString()}`).

#### Scenario: A struct without toString rejected
- **WHEN** `struct User { val name: String }` and `fun f(u: User): String = "user $u.name"` are checked
- **THEN** the type checker emits `E4026` at `u`, saying that `User` has no text form, with help suggesting `fun User.toString(): String` and `${u.name}`

#### Scenario: An unusable toString rejected
- **WHEN** `struct Point : Copy { val x: Int }`, `struct Counter { var n: Int }`, `fun Point.toString(): Int = x`, `mut fun Counter.toString(): String { n += 1; return "c" }`, `fun f(p: Point): String = "$p"` and `fun g(c: Counter): String = "$c"` are checked
- **THEN** the type checker emits `E4026` in `f`, saying that `toString()` of `Point` returns `Int`, and `E4026` in `g`, with help suggesting `${c.toString()}`

### Requirement: Throw Operand Must Be a Throwable
`throw e` MUST have type `Nothing`. Its operand `e` MUST be a non-null subtype of `/prism/core/exceptions::Throwable`; any other type (including `Throwable?`, scalars, `String`, `Any`, or unrelated classes) MUST be `E4050` (`NotAThrowable`). Code after `throw` MUST be treated as unreachable.

#### Scenario: Non-Throwable operand rejected
- **WHEN** `fun main() { throw "boom" }` or `fun main() { throw 1 }` is checked
- **THEN** the type checker emits `E4050` at the `throw` operand

#### Scenario: Nullable Throwable operand rejected
- **WHEN** `fun f(e: Throwable?) { throw e }` is checked with `import /prism/core/exceptions`
- **THEN** the type checker emits `E4050` because `e` is nullable

### Requirement: Try Expression Typing and Catch Parameters
Each `catch (e: T)` parameter type `T` MUST be a non-null subtype of `Throwable` (`E4050` otherwise) and MUST bind `e: T` as an immutable `val` in its block. A `try` expression MUST join the types of its block and its `catch` clauses (ignoring `finally`), or have type `Unit` in statement position.

#### Scenario: Try joins body and catch types
- **WHEN** `val x = try { 1 } catch (e: Exception) { null }` is checked
- **THEN** `x` has type `Int?`

#### Scenario: Catch parameter must be a Throwable
- **WHEN** `fun main() { try { } catch (e: String) { } }` is checked
- **THEN** the type checker emits `E4050` at `String`

### Requirement: Delegated Declaration Typing
A delegated declaration MUST resolve `operator fun getValue(thisRef, property)` (and `setValue(thisRef, property, value)` for `var`) once at `by`, passing `null` or `this` as `thisRef` and `KProperty<*>` as `property`. Missing, unmarked or incompatible operators MUST be `E4002` at `by` naming the operator and signature. An omitted type MUST be inferred from `getValue`'s return type; a written type MUST accept `getValue`'s result and fit `setValue`'s `value`.

#### Scenario: Generic delegate and result conversion
- **WHEN** a generic delegate `class Box<T>(var v: T)` defines `getValue`/`setValue`, and `val a: Any by Box(1)`, `val b: Int? by Box(1)` and `var c: Int? by Box<Int?>(1)` are checked and run
- **THEN** `a` coerces `Int` to `Any`, `b` coerces `Int` to `Int?`, and `c` accepts `null`, while `val bad: String by Box(1)` is rejected with `E4002`

#### Scenario: Missing setValue on delegated var rejected
- **WHEN** `var x by lazy { 1 }` is checked
- **THEN** the type checker emits `E4002` at `by` naming `setValue` and the signature it looked for

### Requirement: Lambdas Capture the Hidden Delegate
A lambda reading or writing a delegated local MUST capture the hidden delegate binding by value or share rather than creating a mutable cell or rejecting the capture with `E4028`, so that enclosing code and multiple lambdas share the delegate even when kept past the local's scope.

#### Scenario: Two lambdas and an escaping lambda share a delegated local
- **WHEN** `fun make(): Pair<() -> Unit, () -> Int> { var n by mutableStateOf(0); val inc = { n += 1 }; val read = { n }; inc(); return inc to read }` runs under `--check-allocations`
- **THEN** calling the returned `inc` then `read` prints `2`, with zero leaks
