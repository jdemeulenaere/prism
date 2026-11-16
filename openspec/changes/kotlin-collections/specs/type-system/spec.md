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

## REMOVED Requirements

### Requirement: Members of a Type Require Importing Its Module
**Reason**: Replaced by "Members of a Type Come With Its Module's Import" (owner's decision 6 of `kotlin-collections`): the members a type inherits come with the import of the type's file, so the scenario "An inherited member needs its supertype's import" is replaced by "An inherited member comes with its type's import"; the other scenarios are kept unchanged.
**Migration**: Delete the import lines of supertypes' files that a file needed only for inherited members.
