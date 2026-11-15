# Spec Delta: typed-tree

## ADDED Requirements

### Requirement: The Typed Tree Records Classes
The typed tree MUST record each class its file declares or uses: its identity and its stored properties in declaration order, each with its name, mutability, declared type and whether it is stored in checked form (`classes`, "A Property Read Before Its Initialization"). A class type MUST be a type of its own in every node, printed as the class's name.

#### Scenario: A class type in a node
- **WHEN** `class Todo(val id: Int)` is declared and `prism dump-typed-tree` runs on `fun f(t: Todo?): Todo = t ?: Todo(0)`
- **THEN** the parameter local prints as `t: Todo?` and the function's result type as `Todo`, never as a share of a struct


### Requirement: Classes Are Dumped With Their Stored Properties
`prism dump-typed-tree` MUST print a class as `class <module>::<Name>` followed by one line per stored property, `property <index> val|var <name>: <type>`, with `checked` after a checked one, and no line for a computed property.

#### Scenario: Dumping a class
- **WHEN** `prism dump-typed-tree` runs on `class Todo(val id: Int, var title: String) { var done: Boolean = false; val next: Todo? = null; val label: Int get() = id }`
- **THEN** the dump holds `class main::Todo`, `property 0 val id: Int`, `property 1 var title: String checked`, `property 2 var done: Boolean` and `property 3 val next: Todo?`, and no property line for `label`

### Requirement: Shared Class Values Are Explicit
A consumed place of class type MUST be a share node over the place, of the class type, where a consumed place of another type is a move or a copy. A consumed temporary of class type MUST stay unwrapped. `prism dump-typed-tree` MUST print the node as `share`.

#### Scenario: A local consumed twice
- **WHEN** `class Todo(val id: Int)` and `fun take(t: Todo): Int = t.id` are declared and `prism dump-typed-tree` runs on `fun f(t: Todo): Int = take(t) + take(Todo(2))`
- **THEN** the first argument is a `share` of the local `t`, the second is the constructor call itself, and the dump holds no `move` of `t`

### Requirement: Property Accesses Are Fields of the Object
A read or write of a property with a default accessor MUST be a field node, by the property's index, over a dereference of the class value. A read of a checked property MUST be marked as checked unless the initialization pass proved it. A read of a property with a written getter MUST be a call of the getter, and an assignment to one with a written setter a call of the setter, each with the object as its first argument.

#### Scenario: Checked, proved and computed reads
- **WHEN** `prism dump-typed-tree` runs on `class Label(val text: String) { val size: Int = text.length; val twice: Int get() = size * 2; fun show(): Int = text.length + twice }`
- **THEN** the read of `text` in the initializer of `size` is a field of `this` without a check, the read of `text` in `show` is a checked field, and `twice` in `show` is a call of `main::Label.twice` with `this` shared as its argument

### Requirement: Paths Through Var Properties Hold a Temporary Share
A path that continues through a `var` property, a list element or a top-level value of class type MUST be a temporary holding a share of that value, on which the rest of the path is built (`references`, "Reading a Var Property of Class Type Holds No Access"). A path through a `val` property MUST be built in place.

#### Scenario: A path through a var property
- **WHEN** `class Todo(var title: String)` and `class Holder(var current: Todo, val first: Todo)` are declared and `prism dump-typed-tree` runs on `fun f(h: Holder): Int = h.current.title.length + h.first.title.length`
- **THEN** `h.current.title` reads `title` from a temporary holding a `share` of the field `current`, and `h.first.title` reads it through the field `first` in place

### Requirement: Constructors, Members and Accessors Are Bodies
Each constructor, member function, written getter and written setter of a class MUST be a body of the typed file, with the declaration path that names it: the constructor's is the class's own name, a member's has the class as its receiver, and a setter's is its property's with `#set`. A member's and an accessor's first parameter MUST be `this`, of the class type. A construction MUST be a call of the constructor.

#### Scenario: The bodies of a class
- **WHEN** `prism dump-typed-tree` runs on `class Counter(val step: Int) { var count: Int = 0; init { count = step }; fun inc() { count += step } }` and `fun make(): Counter = Counter(2)`
- **THEN** the dump holds the bodies `fun main::Counter(step: Int): Counter`, whose block creates the object, initializes `step` from its parameter and `count` with `0`, then assigns `count` in the `init` block and ends with `this`, and `fun main::Counter.inc(this: Counter)`, and `make` is a call of `main::Counter`

### Requirement: A Constructor's Body Follows Construction Order
A primary constructor's body MUST hold, in order: the creation of the object, bound to `this`; one write per constructor property; the property initializers as writes and the `init` blocks, in declaration order; and `this` as its result. A write the initialization pass proved to be a property's first MUST be marked as initializing.

#### Scenario: Initializing writes are marked
- **WHEN** `prism dump-typed-tree` runs on `class A(val x: Int) { var y: Int = 0; init { y = x; if (x > 0) { y = 2 } } }`
- **THEN** the writes of `x` and of `y` with `0` are marked as initializing, and the two assignments in the `init` block are not

