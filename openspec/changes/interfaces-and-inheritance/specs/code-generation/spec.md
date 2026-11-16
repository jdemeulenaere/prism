# Spec Delta: code-generation

## ADDED Requirements

### Requirement: Classes and Interfaces Have Ids Derived From Their Names
The id of a class or an interface MUST be the first eight bytes of its type fingerprint, which covers its module and name and no type argument, read as a little-endian 64-bit number. It MUST be a constant of every unit that mentions the type, and the same in every unit, every process and every reload.

#### Scenario: One id in two units
- **WHEN** a Rust test lowers `lib/shape.prism`, declaring `public open class Shape` and `public interface Named`, and `app/main.prism`, which tests `x is Shape` and `x is Named`
- **THEN** the constants compared in `app/main`'s code are the ids in the display and the directory of the classes `lib/shape` and its subclasses define, and they equal the first eight bytes of the fingerprints of `lib/shape::Shape` and `lib/shape::Named`

### Requirement: Ids Are Claimed When a Unit Is Linked
A unit's artifact MUST list the id and the fingerprint of each class it declares and of each class or interface whose id its code or tables hold. When a unit is defined, fresh or from the cache, the linker MUST claim each in the runtime's registry, and MUST fail the link, naming both types, when an id is zero or already belongs to another fingerprint.

#### Scenario: Two types forged to collide
- **WHEN** a Rust test links two artifacts whose claims give one id two different fingerprints, named `a::First` and `b::Second`
- **THEN** linking fails with a backend error that names `a::First` and `b::Second` and says that one of them must be renamed, and no code of the second unit runs

### Requirement: A Class's Tables Sit at Fixed Offsets Around Its Descriptor
A class that is not abstract MUST have, in the unit that declares it, one data object holding its descriptor at the address `D` that its objects' headers hold, and around it: at `D + 120` its depth and its table's length, 32 bits each; at `D + 128` a display of eight ids, the class's ancestors from the outermost at index 0 to the class itself at its depth, zero beyond; from `D + 192` its class table; and before `D` its interface directory. An abstract class and an interface MUST have none.

#### Scenario: The record of a subclass
- **WHEN** a Rust test lowers a file declaring `interface Named { fun id(): Int }`, `open class Shape { open fun area(): Int = 0 }` and `class Circle : Shape(), Named { override fun area(): Int = 3; override fun id(): Int = 1 }`, and reads `main#type(main::Circle)` as `prism-object`'s tables record
- **THEN** its depth is 1 and its table length 4; its display holds the ids of `main::Shape` and `main::Circle` and six zeros; its table holds the slots of the defaults of `equals`, `hashCode` and `toString` and of `main::Circle.area`; and the entry of `main::Named` in its directory names a table holding the slot of `main::Circle.id`

### Requirement: The Class Table Holds Slot Addresses at Canonical Positions
A class table MUST hold, per position, the address of the function-table slot of the function that implements the member for that class, as a relocation to the slot's symbol, so that a repointed slot is followed by every object. Positions 0, 1 and 2 MUST be `equals`, `hashCode` and `toString`; then the superclass's positions; then the members the class introduces, sorted by name and written parameter types. A final class MUST introduce none.

#### Scenario: Positions do not follow declaration order
- **WHEN** a Rust test lowers `open class A { open fun zeta(): Int = 1; open fun alpha(): Int = 2 }` and `open class B : A() { open fun beta(): Int = 3; override fun zeta(): Int = 4 }` and reads both tables
- **THEN** the table of `A` holds, from position 3, the slots of `main::A.alpha` and `main::A.zeta`, and the table of `B` the slots of `main::A.alpha`, `main::B.zeta` and `main::B.beta`

### Requirement: The Interface Directory Is Probed Once
The word at offset 56 of a descriptor MUST be 0 for a type without tables and otherwise hold bit 7, a shift in bits 0 to 5 and a mask from bit 8. A class's directory MUST have `mask + 1` entries of an id and a table address, entry `j` at `D - 16 * (j + 1)`, and MUST hold each interface the class implements, inherited ones included, at entry `(id >> shift) & mask`, the others being zero. An interface's table MUST hold one slot address per member, sorted like a class table's.

#### Scenario: A directory of several interfaces
- **WHEN** a Rust test lowers a class that implements seven interfaces, three of them through the others, and reads its directory word and entries
- **THEN** the directory has a power of two of entries, at most 32; each of the seven ids is found at the entry its shift and mask give; and every other entry is zero

### Requirement: Virtual Calls Load Their Slot From the Object's Table
A virtual call MUST load the descriptor from the receiver's header, the slot address from the class table at the member's position, the code from the slot, and call it indirectly with the receiver as its first argument. It MUST test nothing and call nothing else. A call of a final member, of a member of a final class and a `super` call MUST stay calls through a slot that is a constant of the code.

#### Scenario: A virtual call in the IR dump
- **WHEN** `open class Shape { open fun area(): Int = 0; fun fixed(): Int = 1 }` and `fun f(s: Shape): Int = s.area() + s.fixed()` are declared and `prism dump-clif main.prism` runs
- **THEN** the call of `area` in `f` is a load of the 8 bytes before the receiver's address, a load at offset 216 of that address, a load through the result and an indirect call; and the call of `fixed` loads its code from the slot of `main::Shape.fixed`

### Requirement: Interface Calls Check the Receiver and Probe the Directory
An interface call MUST, in this order: take the descriptor from the header of the receiver word, or from the runtime's registry in a cold block when bit 0 of the word is set; fail when the directory word is 0; compute the entry from the interface's id and the directory word; fail when the entry's id is not the interface's; then load the table from the entry, the slot from the table at the member's position and the code from the slot. Failing MUST raise the failed cast from a cold block.

#### Scenario: An interface call in the IR dump
- **WHEN** `interface Named { fun id(): Int }` and `fun f(n: Named): Int = n.id()` are declared and `prism dump-clif main.prism` runs
- **THEN** `f` tests bit 0 of `n`, loads the 8 bytes before its address, loads and tests the word at offset 56, compares the two words of the directory entry it computes with the id of `main::Named`, and calls indirectly through two more loads; `prism_rt_class_cast_failed` and `prism_rt_word_descriptor` are called only from cold blocks

#### Scenario: A word that is no object of the interface
- **WHEN** `interface Named { fun id(): Int }`, `interface Box<T> { fun get(): T }`, `class Todo` and `class Wrong : Box<Named> { override fun get(): Named = make() }` are declared, where a library test helper `make` returns a `Todo` through a conversion that is not checked, and `fun main() { val b: Box<Named> = Wrong(); println(b.get().id()) }` runs
- **THEN** stderr is `panic: class cast: main::Todo cannot be cast to main::Named`, located at the call of `id`, and the exit status is 101: no function of `Todo` is called

### Requirement: Class and Interface Tests Compare Ids
A test or cast to a class at a depth below 8 MUST compare the id at that index of the display of the operand's descriptor with the class's id; an operand that is a word MUST first be tested for 0, for bit 0 and for a zero directory word. A test to a class at depth 8 or more MUST call the runtime with the word, the id and the depth. A test to an interface MUST be the directory probe of an interface call. A passing cast MUST give the operand's word.

#### Scenario: Tests in the IR dump
- **WHEN** `interface Named`, `open class Shape`, `class Circle : Shape(), Named` and `fun f(s: Shape, a: Any?): Boolean = s is Circle || a is Shape || a is Named` are declared and `prism dump-clif main.prism` runs
- **THEN** the test of `s` is two loads and one comparison with the id of `main::Circle`, at offset 136 of the descriptor; the tests of `a` first compare the word with 0 and test its bit 0; and no test calls the runtime

#### Scenario: A class deeper than the display
- **WHEN** a chain of ten classes `C0` to `C9`, each extending the one before, is declared and `fun main() { val a: Any = C9(); println(a is C8); println(a is C9); val b: Any = C7(); println(b is C8); println((a as C0) === a) }` runs with `--check-allocations`
- **THEN** stdout is `true`, `true`, `false` and `true`, one per line, and the exit status is 0

### Requirement: Overrides of Any's Members Fill the Descriptor's Entries
A class whose table holds, at position 0, 1 or 2, a function other than the default MUST have the matching equality, hash or text entry: glue of its unit, one function per entry and unit, that loads that position from the object's own table and calls it. With the equality entry it MUST set bit 2 of its flags, and the runtime's equality of two words MUST then call the left object's entry with the right word, whatever it holds. A class without an override MUST keep null entries.

#### Scenario: Entries of a class with and without overrides
- **WHEN** a Rust test lowers `class Plain(val x: Int)`, `open class Point(val x: Int) { override fun equals(other: Any?): Boolean = other is Point && other.x == x; override fun hashCode(): Int = x }` and `class Named : Point(0) { override fun toString(): String = "n" }`, and reads the three descriptors
- **THEN** `Plain` has null equality, hash and text entries and flags `9`; `Point` has the unit's equality and hash glue, a null text entry and bit 2 set; `Named` has all three entries and bit 2 set; and the unit defines each glue function once

### Requirement: Equality of Class Values Tests the Equality Entry
`==` on two values of class types MUST compile to a comparison of the two words when the static class is final, or private to its file, and no class at or above it, nor one below it in the file, overrides `equals`. Otherwise it MUST load the left object's descriptor and its equality entry, compare the words when the entry is null, and else call position 0 of the object's table with the right operand as a word. Null operands MUST be decided before either.

#### Scenario: Equality in the IR dump
- **WHEN** `class Leaf(val id: Int)`, `public open class Node(val id: Int)` and `fun f(a: Leaf, b: Leaf, c: Node, d: Node): Boolean = a == b || c == d` are declared and `prism dump-clif main.prism` runs
- **THEN** `a == b` is one comparison of two words, and `c == d` loads the word at offset 32 of the descriptor of `c`, compares `c` and `d` on the path where it is null, and calls through offset 192 on the other

### Requirement: Functions Take Their Parameters in the Introducing Declaration's Form
A function that implements an overridable member MUST take its parameters and return its result in the form the declaration that introduces the member gives them: a raw scalar, a reference for a class type, a word for a type parameter, an interface or `Any`. When a member implements declarations of two supertypes whose forms differ, the class that joins them MUST get a thunk with its own slot, `<class>.<member>#as(<supertype>)`, that converts and calls the member, in the other supertype's table.

#### Scenario: A thunk between a class and a generic interface
- **WHEN** a Rust test lowers `interface Comparator<T> { fun compare(a: T, b: T): Int }`, `open class IntOrder { open fun compare(a: Int, b: Int): Int = a - b }` and `class Both : IntOrder(), Comparator<Int>`
- **THEN** `main::IntOrder.compare` takes the receiver and two 64-bit integers; the unit defines `main::Both.compare#as(main::Comparator)`, which takes the receiver and two words, untags them and calls through the class table of the receiver; and the table of `Both` for `Comparator` holds the thunk's slot

### Requirement: A Subclass Reaches Its Own Part Through a Base Cell
The contents of an object of a subclass MUST be its superclass's contents followed, at the next multiple of 8, by the stored properties the subclass declares. A unit MUST reach such a property at a constant offset when it declares the superclass, and otherwise at the offset in a 4-byte cell of its data, `<unit>#base(<superclass>)`, zero in the artifact, plus a constant. Nothing else of a unit MUST depend on the size or the private properties of another unit's class.

#### Scenario: A private property added to another unit's superclass
- **WHEN** `lib/base.prism` declares `public open class Base(val id: Int)`, `app/main.prism` imports it and declares `class Sub(val extra: Int) : Base(1)` and `fun main() { val s = Sub(7); println(s.id + s.extra) }`, both units are compiled, `private val pad: String = "x"` is added as the first member of `Base`, and both are compiled again
- **THEN** the two artifacts of `app/main` are identical and list the cell `app/main#base(lib/base::Base)`, and the program linked from either pair prints `8`

### Requirement: The Linker Sizes Subclasses and Fills Base Cells
A unit's artifact MUST list, for each class it declares, its superclass and the size of its own part, and the class's descriptor among the descriptors to size. When units are defined, the linker MUST resolve each class's base from its superclass's layout, down every hierarchy whatever the order of the units, write each base cell and each listed descriptor's size, add the base to the offsets other units' cells get, and refuse to link a class whose superclass no unit declares.

#### Scenario: Three levels in three units
- **WHEN** `a.prism` declares `public open class A(val a: Int)`, `b.prism` `public open class B(val b: Int) : A(1)` and `c.prism` `class C(val c: Int) : B(2)` with `fun main() { val x = C(3); println(x.a * 100 + x.b * 10 + x.c) }`, each importing the one before, and the program runs with `--check-allocations` with the units defined in each of the six orders by a Rust test
- **THEN** every order prints `123` and exits with status 0, and the size in the descriptor of `C` is 24

### Requirement: Drop and Trace Glue Cross a Hierarchy Through Slots
The drop and trace glue of a class with a superclass MUST handle the superclass's contents first, by its glue when the unit declares the superclass, and otherwise by calling the functions `<superclass>#drop` and `<superclass>#trace` through their function-table slots, which the unit of every `open` or `abstract` class that is not private MUST define; then the class's own part. Bit 0 of the flags of a class whose superclass another unit declares MUST be clear.

#### Scenario: A subclass of another unit's class releases everything
- **WHEN** `lib/base.prism` declares `public open class Base(name: String) { private val label: String = name + "!" }`, and `app/main.prism`, importing it, declares `class Sub(val tag: String) : Base("b" + "c")` and `fun main() { val s = Sub("x" + "y"); println(s.tag.length) }`, which runs with `--check-allocations`
- **THEN** stdout is `2`, the exit status is 0, and no leak is reported: the string `Base` holds is freed by `lib/base`'s code

### Requirement: Open Classes Have Initializer Functions
Each constructor of an `open` or `abstract` class MUST have an initializer function with a slot, named `<constructor symbol>#init`, and the constructor of an open class MUST allocate and call it. A constructor of a class with a superclass MUST call the superclass's initializer through its slot. An abstract class MUST have no allocating constructor.

#### Scenario: The symbols of a hierarchy
- **WHEN** a unit `main` declaring `abstract class Screen(val id: Int)`, `open class Home : Screen(1)` and `class Start : Home()` is compiled
- **THEN** it defines the functions `main::Screen#init`, `main::Home`, `main::Home#init` and `main::Start`, each with a slot, and no function `main::Screen` or `main::Start#init`

### Requirement: Object Expressions Are Classes of Their Unit
An object expression MUST compile to a class of its file's unit named `<enclosing symbol>#object<index>`: its descriptor and tables `<unit>#type(<that name>)`, its members and constructor functions with slots named from it. Evaluating the expression MUST be one call of its constructor with the captured values.

#### Scenario: The symbols of an object expression
- **WHEN** `interface Listener { fun fire(): Int }` and `fun make(k: Int): Listener = object : Listener { override fun fire(): Int = k }` are declared in a unit `main` and compiled
- **THEN** the unit defines the functions `main::make#object0` and `main::main.make#object0.fire` (a member's symbol, its class named with its module) and the data `main#type(main::make#object0)`, and `make` calls the first with `k`

### Requirement: Layout Dump Prints Tables
`prism dump-layout` MUST print, for each class the dumped file declares that is not abstract, its depth and display by class names, its class table as one line per position with the member's key and the symbol that fills it, and its directory as one block per interface with the same lines, in id order.

#### Scenario: Dumping the tables of a class
- **WHEN** `prism dump-layout` runs on a file declaring `interface Named { fun id(): Int }`, `open class Shape { open fun area(): Int = 0 }` and `class Circle : Shape(), Named { override fun id(): Int = 1 }`
- **THEN** under `tables of main::Circle` it prints the display `main::Shape, main::Circle`, the positions `0 equals(Any?)`, `1 hashCode()`, `2 toString()` with the defaults' symbols and `3 area() -> main::Shape.area`, and under `as main::Named` the position `0 id() -> main::Circle.id`

## MODIFIED Requirements

### Requirement: Type Descriptors Describe a Type to the Runtime
A type descriptor MUST be static read-only data of 120 bytes aligned to 8, laid out as `prism-object`'s `TypeDescriptor`: the type's size at offset 0, its alignment at 8 and a flags word at 12; its drop, trace, equality, hash and text entries at 16, 24, 32, 40 and 48, each null when absent; its directory word at 56, 0 for a type without tables; its name's address and length at 64 and 72; its 256-bit type fingerprint at 80; and a 32-bit tag word at 112, 0 unless its values are narrow immediates.

#### Scenario: The record matches the runtime's
- **WHEN** a Rust test lowers a file declaring `struct Todo { val title: String }` and `fun make(): Rc<Todo> = Rc(Todo("a"))`, and reads the data `main#type(main::Todo)` as `prism-object`'s `TypeDescriptor`
- **THEN** the data is 120 bytes, with the size 32, the alignment 8, the flags 1, the name `main::Todo`, the fingerprint of `main::Todo`, a drop entry that is `main#drop(main::Todo)`, an equality entry that is `main#equals(main::Todo)`, null trace, hash and text words, a directory word of 0, and a tag word of 0

## REMOVED Requirements

### Requirement: Class Descriptors Match by Fingerprint
**Reason**: A test or cast to a class compares an id in the display of the object's own descriptor ("Class and Interface Tests Compare Ids"), so a unit that tests for another unit's class defines no descriptor of it, and two class descriptors are never matched.
**Migration**: The scenario "A cast to another unit's class" holds unchanged and moves to `execution`, "Casts Across Units and Hierarchies". `prism_rt_word_is` and descriptor matching remain for `Rc<T>` and boxes.
