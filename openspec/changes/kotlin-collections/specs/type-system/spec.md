## MODIFIED Requirements

### Requirement: String Concatenation Accepts Any Text Form
`a + b` with a `String` left operand MUST accept a right operand of any type that has a text form as a template part does ("Built-In Text Forms of Template Parts", "Other Template Parts Call toString"), and MUST have type `String`: the text of `a` followed by the text form of `b`. A right operand without a text form MUST be `E4026`, with a template part's help. A `String` right operand of a left operand of another type MUST stay `E4002`.

#### Scenario: A string plus a number, a character and a value with toString
- **WHEN** `struct P { val x: Int }` and `fun P.toString(): String = "P($x)"` are declared and `fun main() { val p = P(2); println("n = " + 3 + '!' + 1.5 + true + p) }` runs with `--check-allocations`
- **THEN** it prints `n = 3!1.5trueP(2)`, and the exit status is 0

#### Scenario: Operands that do not concatenate
- **WHEN** `fun log() {}`, `fun f(): String = "a" + log()` and `fun g(): String = 1 + "a"` are checked
- **THEN** the type checker emits `E4026` for `log()` in `f`, and `E4002` in `g`; `"a" + n` with `n: Int?` is accepted and gives `anull` for null, as a template part does

## ADDED Requirements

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
- **WHEN** a file imports `/prism/collections/map_of`, `/prism/collections/maps`, `/prism/core` and `/prism/core/pair` only, and runs `val ages = mutableMapOf("a" to 1); println(ages.size); println(ages["a"] ?: 0); for (k in ages.keys) println(k)`, then `println(ages.keys.size)`
- **THEN** the loop runs (a `for` loop's protocol needs no import) and the last line emits `E4014` naming `MutableSet` and `prism/collections/set`, whose own file gives `size` to a value of that type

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

## REMOVED Requirements

### Requirement: Members of a Type Require Importing Its Module
**Reason**: Replaced by "Members of a Type Come With Its Module's Import" (owner's decision 6 of `kotlin-collections`): the members a type inherits come with the import of the type's file, so the scenario "An inherited member needs its supertype's import" is replaced by "An inherited member comes with its type's import"; the other scenarios are kept unchanged.
**Migration**: Delete the import lines of supertypes' files that a file needed only for inherited members.

### Requirement: Parts Without a Text Form Are Rejected
**Reason**: Replaced by "A Nullable Template Part Prints Null" and "Parts Without a Text Form Are E4026" (owner's decision 7 of `kotlin-collections`): a nullable part prints `null`, as in Kotlin; the scenario "A nullable part rejected" becomes "A nullable part prints null", "Unit and function parts rejected" is kept.
**Migration**: None: a `?:` fallback written for the old rule still gives its text.

### Requirement: Text Form Diagnostics Name the Fix
**Reason**: Replaced by "E4026 Names the Fix", without the help for a nullable part, which is no longer an error; its scenario "Nullable help gives a fallback" becomes a form of "A nullable part prints null".
**Migration**: None.
