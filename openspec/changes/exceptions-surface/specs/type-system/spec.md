## MODIFIED Requirements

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

## ADDED Requirements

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
