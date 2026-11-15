# Spec Delta: code-generation

## ADDED Requirements

### Requirement: A Class Has a Descriptor Flagged as a Class
A unit that declares a class MUST define one type descriptor for it, `<unit>#type(<module>::<Class>)`, describing the class's contents: their size and alignment, their drop and trace entries when they need one, no equality, hash or text entry, the class's qualified name and type fingerprint. Bit 3 of its flags MUST be set, marking a class, and bit 0 exactly when no stored property can hold a class value, a share, a word or a function value.

#### Scenario: The descriptor of a class
- **WHEN** a unit declaring `class Todo(val id: Int, var title: String) { var next: Todo? = null }` and `class Leaf(val id: Int)` is compiled
- **THEN** it defines `main#type(main::Todo)` with a drop entry, a trace entry, null equality, hash and text words, the name `main::Todo` and flags `8`, and `main#type(main::Leaf)` with no entry and flags `9`

### Requirement: Class Descriptors Match by Fingerprint
A unit that tests or casts to a class another unit declares MUST define a descriptor of that class with the same name, fingerprint and class flag, size and alignment 0 and no entry, which no object points at. Two descriptors flagged as classes MUST match when their fingerprints are equal, whatever their sizes.

#### Scenario: A cast to another unit's class
- **WHEN** `lib/todo.prism` declares `public class Todo(val id: Int)` and `public fun make(): Any = Todo(5)`, and `app/main.prism`, importing it, declares `fun main() { val a = make(); println(a is Todo); println((a as Todo).id) }` and runs with `--check-allocations`
- **THEN** stdout is `true` and `5`: the object's descriptor, of `lib/todo`, matches the one `app/main` defines for the test by its fingerprint

### Requirement: Objects of a Class Are Made by the Object Entry Point
The built-in that makes an object of a class MUST call the runtime's object allocation with the address of the unit's descriptor of the class and of a creation site, and its zeroed form MUST give contents whose every byte is zero. The site MUST be the location the constructor received from its caller, the construction expression, as a body annotated `@TrackCaller` passes the one it received. Generated code MUST write no header.

#### Scenario: The creation site of an object
- **WHEN** `class Node { var next: Node? = null }` is declared and `fun main() { val a = Node(); a.next = a }` runs with `--check-allocations`
- **THEN** the leak report lists `main::Node` created at the line and column of `Node()` in `main`, not at a position in the class

### Requirement: Constructors, Members and Accessors Have Symbols and Slots
Each body of a class MUST be a function of its unit with a slot in the function table, named from its declaration path alone: the constructor of class `C` of module `m` is `m::C`, and that of a nested class `m::C.Inner`; a member function or written getter `name` has the symbol of an extension `name` on `C`, `m::m.C.name`, the receiver written as the ABI writes it, and a written setter `m::m.C.name#set`. Default generators, closures and slots MUST derive from these as from any function's.

#### Scenario: The symbols of a class
- **WHEN** a unit `main` declaring `class Counter(val step: Int = 1) { var count: Int = 0; val twice: Int get() = count * 2; fun inc(by: Int = step) { count += by }; class Mark(val at: Int) }` is compiled
- **THEN** it defines the functions `main::Counter`, `main::Counter#default(step)`, `main::main.Counter.twice`, `main::main.Counter.inc`, `main::main.Counter.inc#default(by)` and `main::Counter.Mark`, each with a slot

### Requirement: Sharing and Releasing a Class Value
A share rvalue MUST compile to a load of the reference and the addition of one reference to the count word of its object, in place, with no call. Dropping a class value MUST be the release of a share (`prism_rt_object_release`), which destroys the object through its header's descriptor when the last reference goes. Comparing two class values MUST compare the two words, with no call and no glue.

#### Scenario: A share allocates and calls nothing
- **WHEN** `class Todo(val id: Int)` is declared and a function that shares its parameter into ten locals and compares two of them is compiled and run under the allocation counter
- **THEN** it allocates nothing, and its code holds no call other than the releases of the locals

### Requirement: A Property of Another Unit's Class Is Reached Through an Offset Cell
A unit MUST read and write a stored property of a class it declares at an offset that is a constant of its code. For a stored property with default accessors of a class another unit declares, it MUST compute the address from the object's reference and a 4-byte cell of its own data, `<unit>#offset(<module>::<Class>.<property>)`, one per property it uses, whose value is zero in the unit's artifact.

#### Scenario: A property with a written getter is a call
- **WHEN** `lib/todo.prism` declares `public class Todo(val id: Int) { val label: Int get() = id * 2 }` and `app/main.prism` reads `t.label`
- **THEN** the unit of `app/main` calls the slot of `lib/todo::Todo.label` and declares no cell for `label`

### Requirement: The Linker Fills Offset Cells From Class Layouts
A unit's artifact MUST list its cells, and the artifact of a unit that declares a class MUST list the class's layout: the offset of each stored property that is not private, by name, and the class's layout fingerprint. When a unit is defined, fresh or from the cache, the linker MUST fill each cell from the layout listed by the unit that declares the class, and MUST refuse to link a cell whose property no layout lists.

#### Scenario: One artifact linked against two layouts
- **WHEN** the artifact of `app/main`, which reads `t.id` and writes `t.done` on a `Todo` of `lib/todo` and prints them, is compiled once and linked first with the artifact of `lib/todo` declaring `class Todo(val id: Int) { var done: Boolean = false }`, and then, in a fresh program, with the artifact of `lib/todo` after `private val pad: String = "x"` became `Todo`'s first member
- **THEN** both programs print the same lines, and the cells of `app/main` hold different values in the two


### Requirement: No Unit's Code Depends on Another Unit's Layout
Apart from the values its offset cells are filled with, no part of a unit's code or data MUST depend on the layout of a class another unit declares: not the size of an object, not the position of a property, not whether a private property exists.

#### Scenario: A dependent's artifact does not change with a private property
- **WHEN** `lib/todo.prism` declares `public class Todo(val id: Int) { var done: Boolean = false }`, `app/main.prism` reads `t.id` and writes `t.done` on a `Todo`, both units are compiled, `private val pad: String = "x"` is added as `Todo`'s first member and both are compiled again
- **THEN** the two artifacts of `app/main` are identical, they list the cells `app/main#offset(lib/todo::Todo.id)` and `app/main#offset(lib/todo::Todo.done)`, the layouts listed by the two artifacts of `lib/todo` give `id` and `done` different offsets, and the program linked from either pair prints the same

### Requirement: Class Types Have Nominal Fingerprints
The type fingerprint of a class MUST cover its module and its name, and nothing of its properties or members, so that it is the same in every unit and does not change when the class's body does. The layout fingerprint of a class, listed with its layout, MUST cover its stored properties in storage order, each with its name, its mutability, its offset and the fingerprint of its storage type (`hot-reload`, "A Class's Layout Fingerprint Covers Names and Mutability").

#### Scenario: A class's fingerprint across an edit of its body
- **WHEN** the type fingerprint of `main::Todo` is computed for `class Todo(val id: Int)` and for `class Todo(val id: Int) { private var done: Boolean = false; fun toggle() { done = !done } }`
- **THEN** the two type fingerprints are equal, and the two layout fingerprints differ

### Requirement: Layouts of Class Values
A value of class type MUST be one machine word, a reference that is never zero, and its nullable the same word with zero for `null`. `prism dump-layout` MUST print a class type as one word of 8 bytes and, for a class the dumped file declares, its contents under `contents of <module>::<Class>`, with each stored property's offset and storage type.

#### Scenario: Dumping the layout of a class
- **WHEN** `prism dump-layout` runs on a file declaring `class Todo(val id: Int, var title: String)` and a function taking a `Todo?`
- **THEN** it prints `Todo` and `Todo?` as 8 bytes, and `contents of main::Todo` with `id: Int` and `title: String?`, 48 bytes in all
