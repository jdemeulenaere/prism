# Spec Delta: syntax

## MODIFIED Requirements

### Requirement: First-Class Compose UI Keyword
The grammar MUST recognize a composable function declaration in two spellings that parse to the same declaration: Kotlin's annotation, `@Composable fun`, written among the declaration's annotations, and the `compose` modifier (`compose fun`). A declaration carrying both, or `@Composable` twice, MUST be rejected with `E2001`.

#### Scenario: Composable function declaration
- **WHEN** a function is declared with `compose fun CounterView()`
- **THEN** the compiler parses it as a composable UI function eligible for slot-table transformation

#### Scenario: Composable function declared by its annotation
- **WHEN** parsing `@Composable\nfun CounterScreen() { }`, `@Composable private fun Row(count: Int) { }` and `@OptIn(ExperimentalMaterial3Api::class)\n@Composable\nfun FeedScreen() { }`
- **THEN** each parses as the composable function that `compose fun` declares, with its visibility as written, and keeps its annotations in the order written

#### Scenario: Both composable spellings on one declaration rejected
- **WHEN** parsing `@Composable compose fun A() { }` or `@Composable @Composable fun B() { }`
- **THEN** the parser reports `E2001`, saying that `@Composable` and `compose` mean the same and that one of them is written once

### Requirement: Function Type Syntax
The type grammar MUST accept function types `(A, B) -> R`, including the zero-parameter form `() -> R`, optionally prefixed by `compose` to mark a composable function type. A function type MAY name a receiver before its parameter list, `T.(A, B) -> R`, and `mut` before the receiver marks it mutable, `mut T.(A) -> R`; `compose` comes before `mut`. `()` alone is the unit type, a single parenthesized type without an arrow is that type, and `->` is right-associative.

#### Scenario: Parameterless function type
- **WHEN** parsing `fun f(onClick: () -> Unit) { }`
- **THEN** the parameter type is a non-composable function type with no parameters returning `Unit`

#### Scenario: Composable function type
- **WHEN** parsing `fun Column(content: compose () -> Unit) { }` and `fun Row(item: compose (Int) -> Unit) { }`
- **THEN** each parameter type is a composable function type, and the exported ABI type string starts with `@Composable `, the spelling every type is printed in (`type-system`)

#### Scenario: Higher-order function type
- **WHEN** parsing `fun f(g: (Int) -> (Int) -> Int) { }`
- **THEN** the parameter type is a function from `Int` to a function from `Int` to `Int`

#### Scenario: Nullable function type needs parentheses
- **WHEN** parsing `fun f(a: (() -> Unit)?, b: () -> Unit?) { }`
- **THEN** `a` is a nullable function type, and `b` is a function type returning `Unit?`

#### Scenario: Function types with a receiver
- **WHEN** parsing `fun Column(content: compose ColumnScope.() -> Unit) { }`, `fun build(f: mut Builder.(String) -> Unit) { }`, `fun later(f: escaping compose mut Builder.() -> Unit) { }` and `fun g(h: Scope.() -> Scope.() -> Int) { }`
- **THEN** `content` is a composable function type with the shared receiver `ColumnScope` and no other parameters, `f` of `build` a function type with the mutable receiver `Builder` and one `String` parameter, `f` of `later` an escaping composable function type with the mutable receiver `Builder`, and `h` a function type with the receiver `Scope` returning a function type with the receiver `Scope`

### Requirement: Annotations
An annotation MUST be one token: `@` directly followed by a name, or by a use-site target, `:` and a name (`@file:JvmName`), then optionally an argument list in parentheses directly after the name, kept as written. Annotations MAY stand before a top-level declaration (before `context(...)`, the visibility and every modifier), a struct field, a parameter, a type, an expression, a local `val` or `var`, and a property's `get` or `set`. Which names exist is the rule of `standard-library`.

#### Scenario: Annotations before declarations
- **WHEN** parsing `@Keeper\npublic struct C { private val handle: Int }`, `@DrivesComposition public fun f(): Unit {}` and `@ExplicitGroupsComposable\npublic compose fun S(): Unit {}`
- **THEN** each parses as its declaration carrying the annotation named `Keeper`, `DrivesComposition` and `ExplicitGroupsComposable`, with its visibility and modifiers as written

#### Scenario: Annotations with arguments
- **WHEN** parsing `@OptIn(ExperimentalMaterial3Api::class)\nfun a() { }`, `@Suppress("UNUSED_PARAMETER", "unused") fun b(x: Int) { }`, `@Deprecated("Use c", ReplaceWith("c()")) fun old() { }` and `@Preview(showBackground = true, widthDp = 320)\nfun p() { }`
- **THEN** each declaration carries its annotation, whose arguments are the text between its parentheses, exactly as written

#### Scenario: An argument list directly follows the name
- **WHEN** parsing `fun f(content: @Composable () -> Unit) { }` and `@Suppress ("x") fun g() { }`
- **THEN** the first is the annotation `@Composable` before the function type `() -> Unit`, and the second is `E2001` at the `(`, which no declaration starts with

#### Scenario: Annotations on parameters, types, expressions and locals
- **WHEN** parsing `fun f(@Suppress("UNUSED_PARAMETER") x: Int, y: @Suppress("x") Int) { @Suppress("UNUSED_VARIABLE") val z = @Suppress("x") y + 1; g(@Suppress("x") z) }`
- **THEN** the parameter `x`, the type of `y`, the local `z`, the operand `y` (not the sum) and the argument `z` each carry their annotation

#### Scenario: Annotations on accessors
- **WHEN** parsing `val Int.twice: Int @Suppress("x") get() = this * 2` and `var Counter.count: Int\n    @Deprecated("old") get() = n\n    @Suppress("x") set(value) { n = value }`
- **THEN** each getter and setter carries its annotation

#### Scenario: Use-site targets
- **WHEN** parsing `@get:JvmName("twice") val Int.twice: Int get() = this * 2` and `struct S(@field:JvmField val n: Int)`
- **THEN** the annotations are named `JvmName` and `JvmField`, with the targets `get` and `field`

#### Scenario: File annotations
- **WHEN** parsing a file that starts with `@file:Suppress("unused")\n@file:JvmName("Utils")\npackage demo` and then declares `fun f() { }`
- **THEN** the file carries the two annotations, in order, and the function none

#### Scenario: Annotations nested in arguments to any depth
- **WHEN** lexing `@A(@B(1), 2) x`, and checking a file whose first declaration carries `@Suppress(@Suppress(... "x" ...))`, 100,000 annotations nested in one another's arguments
- **THEN** the first is the annotation `@A` with the arguments `@B(1), 2` and then `x`, and the second is one annotation that the file checks with: an annotation inside an argument list is part of the list's text, read without a level of the stack per annotation

### Requirement: Malformed Annotations Are Rejected
These MUST be rejected with `E2001`: an `@` not directly followed by a name; an argument list left open; a `@file:` annotation anywhere but at the start of the file; an annotation where none may stand. For one of the library's annotations (`standard-library`), so MUST arguments, a use-site target, and any place but before a top-level declaration or a struct field. For `@Composable`, so MUST arguments, a use-site target, and any place where it marks nothing ("Composable Annotation Placement").

#### Scenario: Malformed annotations rejected
- **WHEN** parsing `@ Keeper struct A(val n: Int)`, `@1 fun f() {}`, `@Keeper(1) struct B(val n: Int)` and `fun g() { @Keeper val x = 1 }`
- **THEN** the parser reports `E2001` for each: an annotation is `@` followed by a name, and `@Keeper` takes no arguments and stands before a top-level declaration

#### Scenario: Malformed arguments and file annotations rejected
- **WHEN** parsing `@Suppress("x" fun f() { }`, a file `package demo\n@file:Suppress("x")\nfun g() { }`, and `fun h() { val x = 1 @Suppress("x") }`
- **THEN** the parser reports `E2001` for each: the argument list is not closed, a `@file:` annotation comes first in its file, and an annotation annotates what follows it, here nothing

#### Scenario: An error inside an argument list is reported where it is
- **WHEN** parsing `@Suppress(\n    "unused",\n    "open\n)\nfun f() { }`, whose second string is not closed
- **THEN** the parser reports `E2001` at the opening quote of that string, with the message of an unterminated string, and not at the annotation two lines above

## REMOVED Requirements

### Requirement: No Increment or Decrement Operators
**Reason**: `++` and `--` are operators now, as in Kotlin ("Increment and Decrement Operators"). The scenario "Double minus needs a space" moves there; "Increment and decrement rejected" goes.
**Migration**: None for programs: source that was rejected is accepted. The fixtures of "Increment and decrement rejected" are replaced by those of "Increment and decrement parse".

## ADDED Requirements

### Requirement: Composable Annotation Placement
`@Composable` MUST mark what follows it as composable, as the `compose` modifier or prefix does, in four places: before a function declaration; before a function type, its receiver included, or a parenthesized nullable function type (`@Composable (() -> Unit)?`), after `escaping`; before a lambda; and before a `val` extension property's `get`. Anywhere else, with arguments, or together with `compose`, it MUST be rejected with `E2001`.

#### Scenario: Composable function types by annotation
- **WHEN** parsing `fun Column(content: @Composable ColumnScope.() -> Unit) { }`, `fun Button(onClick: () -> Unit, content: @Composable RowScope.() -> Unit) { }`, `fun Field(label: @Composable (() -> Unit)? = null) { }`, `fun later(f: escaping @Composable () -> Unit) { }` and `fun slot(s: (@Composable () -> Unit)?) { }`
- **THEN** each of these parameter types is the composable function type the `compose` prefix gives, with its receiver, and nullable where written

#### Scenario: Composable lambdas and getters by annotation
- **WHEN** parsing `val content = @Composable { Item() }` in a function body and `val Theme.accent: Int\n    @Composable get() = base`
- **THEN** the lambda and the getter are marked composable

#### Scenario: Misplaced composable annotation rejected
- **WHEN** parsing `@Composable struct A(val n: Int)`, `@Composable val x = 1`, `fun f(@Composable x: Int) { }`, `fun g(x: @Composable Int) { }`, `fun h(x: @Composable compose () -> Unit) { }`, `@Composable("x") fun i() { }`, `fun j() { val n = @Composable 1 }` and `var Counter.count: Int @Composable get() = n set(value) { n = value }`
- **THEN** the parser reports `E2001` for each, saying what `@Composable` marks

### Requirement: Increment and Decrement Operators
`++` and `--` MUST be single tokens and expressions, prefix (`++x`) or postfix (`x++`), whose operand is one that `=` accepts as a target: a variable, a `.` field access or an index expression. Any other operand MUST be rejected with `E2001`. A postfix operator MUST be on its operand's line: after a newline, `++` or `--` starts a prefix expression. A double negation or the subtraction of a negation MUST be written with a space or parentheses.

#### Scenario: Increment and decrement parse
- **WHEN** parsing the statements `x++`, `x--`, `++x`, `--x`, `u.count++`, `xs[i]--` and `++this.n`, the argument of `f(id++)`, and the unbraced bodies of `while (c) pos++` and `if (c) n++ else n--`
- **THEN** each is an increment or a decrement of its operand, prefix or postfix as written

#### Scenario: Postfix binds tighter than prefix and binary operators
- **WHEN** parsing `-x++`, `a + b++` and `!done && n-- > 0`
- **THEN** the operators apply to `x`, `b` and `n` alone

#### Scenario: A newline before an increment starts a prefix expression
- **WHEN** parsing `fun f() {\nvar x = 0\nvar y = 0\nx\n++y\n}`
- **THEN** the body holds the statement `x` and then the prefix increment of `y`

#### Scenario: Invalid increment operand rejected
- **WHEN** parsing `1++`, `g()++`, `(a + b)--`, `++1`, `a?.b++` or `x++ ++`
- **THEN** the parser reports `E2001` at the operand, as it does for an invalid target of `=`

#### Scenario: Double minus needs a space
- **WHEN** parsing `fun f(a: Int, b: Int): Int = a--b`, `fun g(a: Int, b: Int): Int = a - -b` and `fun h(x: Int): Int = -(-x)`
- **THEN** the parser reports `E2001` in `f`, where `a--` is a decrement that `b` cannot follow, and accepts `g` and `h`

### Requirement: Const Value Declarations
A top-level `val` MAY be marked `const`, written after its visibility and directly before `val` (`private const val Me = "You"`). `const` MUST be a contextual modifier, a name everywhere else, and MUST be rejected with `E2001` before anything but a top-level `val` that is no extension property. What a constant may hold is the rule of `type-system`.

#### Scenario: Const values parse
- **WHEN** parsing `private const val Me = "You"`, `const val MaxNameLength = 30` and `public const val Ratio: Double = 1.5`
- **THEN** each parses as a top-level `val` marked constant, with its visibility, type and initializer as written

#### Scenario: const as an identifier
- **WHEN** parsing `fun const(const: Int): Int = const`, `fun f() { val const = 1; g(const = const) }` and `x.const()`
- **THEN** each `const` parses as a function, parameter, variable, argument or member name, not as a modifier

#### Scenario: const on another declaration rejected
- **WHEN** parsing `const fun f() { }`, `const struct S(val n: Int)`, `const val Int.twice: Int get() = this * 2`, `const private val A = 1` or `fun g() { const val x = 1 }`
- **THEN** the parser reports `E2001` for each
