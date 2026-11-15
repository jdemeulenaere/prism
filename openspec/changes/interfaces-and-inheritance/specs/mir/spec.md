# Spec Delta: mir

## ADDED Requirements

### Requirement: An Interface Value Is a Word in MIR
In MIR a value of interface type, and in a body compiled once a value whose type is a type parameter, MUST have the type `Any`: every MIR rule for a word applies to it unchanged, and the borrow checker and the compose transform need no rule for interfaces. A share rvalue MUST be accepted over a place of type `Any` that the typed tree shares, and MUST then retain the word.

#### Scenario: A function over an interface
- **WHEN** `interface Named { fun id(): Int }` and `fun keep(n: Named): Named = n` are declared and `prism dump-mir` runs
- **THEN** the argument local is `_1 n: Any`, the return place is assigned `share _1`, and `_1` is dropped before the return

### Requirement: Virtual and Interface Calls Are Callees
A call terminator MUST be able to name a virtual callee (a class, a table position and the member's declaration path) and an interface callee (an interface, a position and the path); the receiver MUST be the first argument. `prism dump-mir` MUST print them `call virtual <path>[<position>](...)` and `call interface <path>[<position>](...)`. The validator MUST reject a virtual call whose receiver is not a share of the class's contents or of a subclass's.

#### Scenario: Calls in a MIR dump
- **WHEN** `interface Named { fun id(): Int }`, `open class Shape { open fun area(): Int = 0 }` and `fun f(s: Shape, n: Named): Int = s.area() + n.id()` are declared and `prism dump-mir` runs
- **THEN** the body of `f` holds `call virtual main::Shape.area[3](` with a share of `_1`, and `call interface main::Named.id[0](` with a share of `_2`

### Requirement: Upcasts Change the Type and Nothing Else
An upcast coercion MUST lower to one assignment of an upcast rvalue, printed `upcast <operand>`, whose result has the type of a share of the superclass's contents and the operand's bits. A read narrowed to a class or an interface MUST lower to its place at the narrowed type with no statement, and one narrowed to a scalar to the checked unbox of the word.

#### Scenario: An upcast in a MIR dump
- **WHEN** `open class Shape`, `class Circle : Shape()` and `fun f(c: Circle): Shape = c` are declared and `prism dump-mir` runs
- **THEN** the return place is assigned `upcast` of a share of `_1`, and its type is `Rc<Shape>`

### Requirement: Tests and Casts Name Classes and Interfaces
The type test, unbox and unbox-or-null rvalues MUST accept a class and an interface as their target, and an operand that is a share of a class's contents as well as a word. The dump MUST print the target as the class's share type, or the interface's name after `interface`.

#### Scenario: Tests in a MIR dump
- **WHEN** `interface Named`, `open class Shape`, `class Circle : Shape(), Named` and `fun f(s: Shape, a: Any): Boolean = s is Circle && a is Named` are declared and `prism dump-mir` runs
- **THEN** the body holds `is _1 Rc<Circle>` and `is _2 interface main::Named`

### Requirement: Initializers of Open Classes Are Bodies
A constructor of an `open` or `abstract` class MUST have an initializer body, `<constructor path>#init`, that takes the object and the constructor's parameters and performs the class's construction steps on it, its superclass's initializer first; the constructor body of an open class MUST allocate and call it, and a subclass's construction MUST call its superclass's. An object of a class with a superclass MUST be allocated zeroed.

#### Scenario: Construction of a subclass in a MIR dump
- **WHEN** `open class Shape(val sides: Int)` and `class Square(val side: Int) : Shape(4)` are declared and `prism dump-mir` runs
- **THEN** it holds the bodies `main::Shape`, `main::Shape#init` and `main::Square`; `main::Shape` assigns `object(Shape)` and calls `main::Shape#init` with it; and `main::Square` assigns `object(Square, zeroed)` and calls `main::Shape#init` with the object and `4` before it writes `side`
