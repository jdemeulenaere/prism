# Spec Delta: typed-tree

## ADDED Requirements

### Requirement: The Typed Tree Records Hierarchies
A typed file MUST record, for each class it declares or uses, its superclass and the interfaces it implements, and for each interface its super-interfaces and members. A value of interface type MUST have that interface as its type on every node. `prism dump-typed-tree` MUST print a class's supertypes after its name, `class <module>::<Name> : <supertypes>`, an interface as `interface <module>::<Name>` followed by one line per member, and an interface type by its name.

#### Scenario: Dumping a small hierarchy
- **WHEN** `prism dump-typed-tree` runs on `interface Named { fun id(): Int }`, `open class Shape(val sides: Int)` and `class Circle : Shape(0), Named { override fun id(): Int = 1 }`
- **THEN** the dump holds `interface main::Named` with a line for `id(): Int`, `class main::Shape` and `class main::Circle : main::Shape, main::Named`, whose stored properties list is empty: `sides` belongs to `Shape`

### Requirement: Dispatched Calls Are Explicit
A call MUST name how its callee is found: a direct call names a declaration, as today; a call of an open member through a class type MUST be a virtual call naming the class, the member's position in its table and its declaration; a call through an interface type MUST be an interface call naming the interface, the position and the declaration. Reads and writes of open properties MUST be such calls of their accessors. The dump MUST print them `call virtual <path>` and `call interface <path>`.

#### Scenario: The three calls in a dump
- **WHEN** `interface Named { fun id(): Int }`, `open class Shape { open fun area(): Int = 0; open val sides: Int = 0; fun fixed(): Int = 1 }` and `fun f(s: Shape, n: Named): Int = s.area() + s.sides + s.fixed() + n.id()` are declared and `prism dump-typed-tree` runs
- **THEN** the body of `f` holds `call virtual main::Shape.area`, `call virtual main::Shape.sides`, `call main::Shape.fixed` and `call interface main::Named.id`

### Requirement: Conversions Between Class and Interface Types Are Nodes
A value of class type used as a superclass MUST be under an upcast coercion to that class, printed `upcast`; used as an interface or as `Any`, under the box coercion; and a member found in a supertype MUST be accessed on the receiver converted to that supertype. A read narrowed by a type fact MUST be the smart cast node over its place, typed with the narrowed type.

#### Scenario: An inherited property and a narrowed read
- **WHEN** `open class Shape(val sides: Int)`, `class Circle(val r: Int) : Shape(0)` and `fun f(c: Circle, s: Shape): Int = c.sides + (if (s is Circle) s.r else 0)` are declared and `prism dump-typed-tree` runs
- **THEN** `c.sides` is the field `sides` of the dereference of an `upcast` of `c` to `Shape`, and `s.r` the field `r` of the dereference of a `smart cast` of `s` to `Circle`

### Requirement: Overrides Take Their Parameters in the Overridden Member's Form
The body of an override MUST declare its parameters and result with the types of the declaration that introduces the member, and convert where its own types differ: a parameter introduced as a type parameter MUST be a word that the body unboxes into the local of the written type before its first statement, and a result MUST be converted to the introducer's type where the body returns. A call through any type MUST pass arguments in that same form.

#### Scenario: An override of a generic member
- **WHEN** `interface Comparator<T> { fun compare(a: T, b: T): Int }` and `class Ascending : Comparator<Int> { override fun compare(a: Int, b: Int): Int = a - b }` are declared, with `fun f(c: Ascending): Int = c.compare(2, 1)`, and `prism dump-typed-tree` runs
- **THEN** the body `main::Ascending.compare` has two parameters of type `T`, each unboxed to an `Int` local, and a result of type `Int`; and the call in `f` passes `box` coercions of `2` and `1`

### Requirement: Object Expressions Are Classes With Capture Properties
An object expression MUST be recorded as a final class named `<enclosing body's path>#object<index>`, in order of appearance in that body, with its supertypes, its members as bodies, and one hidden `val` property per capture, in capture order, each with the mode of a capture of a closure that owns its captures. The expression MUST be a construction of that class whose arguments are the captured values. The dump MUST print each capture property as `capture <index> <path>: <type>` with its mode.

#### Scenario: Dumping an object expression
- **WHEN** `interface Listener { fun fire(): Int }`, `class Counter { var n: Int = 0 }` and `fun make(c: Counter, step: Int): Listener = object : Listener { override fun fire(): Int { c.n += step; return c.n } }` are declared and `prism dump-typed-tree` runs
- **THEN** the dump holds `class main::make#object0 : main::Listener` with `capture 0 c: Counter shared` and `capture 1 step: Int copied`, the body `main::make#object0.fire`, and in `make` a construction of that class boxed to `Listener`
