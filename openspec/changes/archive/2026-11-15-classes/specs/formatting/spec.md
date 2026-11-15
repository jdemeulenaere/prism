# Spec Delta: formatting

## ADDED Requirements

### Requirement: Class Headers Are Printed
The formatter MUST print a class as its annotations on their own lines, then its visibility, `class`, its name, the primary constructor's visibility and `constructor` when written, and the constructor's parameter list, broken by the rules for parameter lists, each parameter with its visibility and `val` or `var` as written. A class without members MUST print no braces unless empty braces were written.

#### Scenario: A header with a trailing comma stays broken
- **WHEN** formatting a class whose constructor parameters are written one per line with a trailing comma
- **THEN** each parameter stays on its own line, indented one level, with the `)` and the ` {` of the body on the line after the last

#### Scenario: A class without a body
- **WHEN** formatting `class  Point( val x:Int,val y:Int )` and `class Marker {}`
- **THEN** the results are `class Point(val x: Int, val y: Int)` and `class Marker {}`

### Requirement: Class Bodies Are Printed
A class body MUST be ` {`, one member per line indented one level, and `}` on its own line, with the blank lines written between members kept, at most one. A member written on the class's line MUST move to its own line.

#### Scenario: A header and its members formatted
- **WHEN** formatting `class  Todo( val id:Int,var title :String , initialDone:Boolean=false ){ var done:Boolean=initialDone ; fun toggle( ){ done=!done } }`
- **THEN** the result is `class Todo(val id: Int, var title: String, initialDone: Boolean = false) {`, then `    var done: Boolean = initialDone`, `    fun toggle() {`, `        done = !done`, `    }` and `}`, each on its own line

### Requirement: Member Properties Are Printed
The formatter MUST print a member property as its visibility, `val` or `var`, its name, its type when written, and ` = ` and its initializer when written; then its accessors as extension property accessors are printed, except that an accessor after an initializer MUST start the next line, indented one level, and a default setter with a visibility MUST print as that visibility and `set`.

#### Scenario: Accessors formatted
- **WHEN** formatting a class body holding `var filter:Int=0` followed on the next line by `private   set`, and `val left :Int get( )=total-done`, and `var name:String=""` followed on the next lines by `get( )=field` and `set( value ){ field=value }`
- **THEN** the members become `var filter: Int = 0` with `    private set` on the next line, `val left: Int get() = total - done`, and `var name: String = ""` with `    get() = field` and `    set(value) {`, `        field = value`, `    }` on the next lines

### Requirement: Init Blocks, Constructors and Nested Classes Are Printed
The formatter MUST print an initializer block as `init` and its block; a secondary constructor as its visibility, `constructor`, its parameter list, ` : this(` its arguments `)` when it delegates, and its block when it has one; a member function as a top-level function; and a nested class as a class. Formatting a class MUST preserve its meaning and be idempotent.

#### Scenario: Init blocks and constructors formatted
- **WHEN** formatting a class body holding `init{ total=1 }` and `constructor( n:Int ):this( n,n ){ println( n ) }`
- **THEN** the members become `init {`, `    total = 1`, `}` and `constructor(n: Int) : this(n, n) {`, `    println(n)`, `}`, each line indented with its member

#### Scenario: The Kotlin originals of the model classes are fixed points
- **WHEN** formatting the classes `TodoItem` and `TodoViewModel` of `docs/design/studies/user-code-samples/todo.kt`, with what this version does not parse (`: ViewModel()`, `by`, the `enum class`) removed
- **THEN** the formatter changes nothing
