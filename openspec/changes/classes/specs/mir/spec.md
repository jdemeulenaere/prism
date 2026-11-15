# Spec Delta: mir

## ADDED Requirements

### Requirement: A Class Value Is a Share of Its Contents in MIR
In MIR a value of class type MUST have the type of a share of the class's contents, a struct with the class's identity whose fields are its stored properties, a checked property's field being the nullable of its type. `prism dump-mir` MUST print a class type as `Rc<Name>`. Every MIR rule for a share (places through a dereference, drops, storage, the validator's) MUST apply to it unchanged, so the borrow checker and the compose transform need no rule for classes.

#### Scenario: A member's locals
- **WHEN** `class Todo(val id: Int, var title: String)` is declared and `prism dump-mir` runs on `fun f(t: Todo): Int = t.id`
- **THEN** the argument local is `_1 t: Rc<Todo>`, the return place is assigned `copy (*_1).id`, and `_1` is dropped before the return

### Requirement: Sharing a Class Value Is One Statement
A share node MUST lower to one assignment of a share rvalue over the shared place, printed `share <place>`, which gives another reference to the object the place refers to and leaves the place initialized. It MUST end no block and call nothing. The borrow checker MUST treat it as a read of the place.

#### Scenario: Two shares in one block
- **WHEN** `class Todo(val id: Int)` and `fun take(a: Todo, b: Todo): Int = a.id + b.id` are declared and `prism dump-mir` runs on `fun f(t: Todo): Int = take(t, t)`
- **THEN** two temporaries of type `Rc<Todo>` are assigned `share _1` in the block that calls `take`, both are moved to the call, and no `clone` call and no move of `_1` appears

### Requirement: Constructor Bodies Allocate Their Object
A constructor's body MUST start with a call of the built-in that makes an object of its class, printed `call builtin object(<Class>)`, or `call builtin object(<Class>, zeroed)` unless the initialization pass proved that nothing reads a property or uses `this` before every property is written. The constructor MUST return `this` by moving it out of its local, the one move of a class value from a place, which no program writes. A construction MUST be a call of the constructor's function.

#### Scenario: A constructor that lets this out
- **WHEN** `prism dump-mir` runs on `class Node(val id: Int, r: Registry) { init { r.add(this) }; val name: String = "n" }`, with `class Registry { var count: Int = 0; fun add(n: Node) { count += 1 } }`
- **THEN** the body starts with `call builtin object(Node, zeroed)`, and the argument of `add` is a `share` of `this`

### Requirement: Initializing Writes Drop Nothing
A write the initialization pass marked as initializing MUST be an assignment that drops nothing; every other write of a property MUST be an ordinary assignment, which drops the replaced value after the write. A checked property MUST be written as its value wrapped in its nullable.

#### Scenario: A constructor without early uses
- **WHEN** `prism dump-mir` runs on `class Todo(val id: Int, var title: String) { var done: Boolean = false }`
- **THEN** the body `main::Todo` assigns its `this` local from `call builtin object(Todo)`, then assigns `(*this).id`, `(*this).title` with the wrapped parameter moved in, and `(*this).done`, with no drop of a replaced value, and assigns the return place `move` of `this`

### Requirement: Checked Property Reads Test Their Storage
A read of a checked property that the typed tree marks as checked MUST lower to a test of the property's nullable storage, a branch to a block that calls the runtime's uninitialized-property error with the property's name, the class's name and the read's location and never returns, and, on the other branch, the place of the payload. A read not marked as checked MUST be the payload's place with no test. A property that is not checked MUST be read as its field.

#### Scenario: A checked read and a proved read
- **WHEN** `prism dump-mir` runs on `class Label(val text: String) { val size: Int = text.length; fun again(): Int = text.length }`
- **THEN** the constructor reads the length through the payload of `(*this).text` with no branch, and `main::Label.again` branches on `(*_1).text` being `null` to a block that raises the error for `text` before it reads the payload

### Requirement: Paths Through Var Properties Read a Temporary Share
Where the typed tree holds a temporary share for a path through a `var` property, list element or top-level value of class type, MIR MUST assign a temporary `share` of that place and build the rest of the path on the temporary, which MUST be dropped where the statement's temporaries are, or with the block of a `val` that binds a borrow of the path.

#### Scenario: A borrow through a var property
- **WHEN** `class Todo(var title: String)`, `class Holder(var current: Todo)` and `fun show(s: &String) {}` are declared and `prism dump-mir` runs on `fun f(h: Holder) { show(h.current.title) }`
- **THEN** a temporary is assigned `share (*_1).current`, the argument borrows the payload of the temporary's `title`, and the temporary is dropped after the call
