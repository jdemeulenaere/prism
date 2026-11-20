## ADDED Requirements

### Requirement: A Loop Over a State List Calls the Member Its Descriptor Names
A loop's `iterationForm` MUST give `0` for an `ArrayList`, by its class id at its display depth, and otherwise, for a word that is a reference, `1` when its descriptor's iteration entry is not null and `2` when it is, each in line, without a call. A loop's `iterationList` MUST load the descriptor's iteration entry and the code from that slot, take one more share of the object, as a member's receiver is passed, and call the code indirectly with the object, as a virtual call does: an error the member raises unwinds through the loop's body like any call's, and the share of the `ArrayList` it gives is the loop's to release. The class's tables fingerprint MUST cover the entry, so that a reload that adds, removes or moves the annotation changes the class's tables (hot-reload, "A Reload That Changes a Class's Tables Runs main Again").

#### Scenario: A loop over a state list makes no iterator
- **WHEN** the todo app's typing frame runs, whose `TodoScreen` loops over the state list `list.items` with a `for`
- **THEN** the frame allocates 3 objects, as before state lists were classes, and `app_frame_timing` reads that count: the loop makes no `StateListIterator`

## MODIFIED Requirements

### Requirement: The Object Layout Is a Crate of Its Own
The object header, the count word's constants, the type descriptor, the creation-site record, the runtime table and the word's constants and type ids MUST be `#[repr(C)]` types and constants of one crate, `prism-object`, that depends on nothing and exports the layout's version number, which MUST change whenever one of them changes incompatibly. Generated code, the runtime crates and foreign libraries MUST take the layout from that crate alone.

#### Scenario: The layout crate's types
- **WHEN** a Rust test of `prism-object` reads the sizes and field offsets of its types, its version constants and its own `Cargo.toml`
- **THEN** the header is 16 bytes with the count word at 0 and the descriptor's address at 8, the descriptor is 128 bytes with the offsets of "Type Descriptors Describe a Type to the Runtime", the layout version is 5 and the table version is 2, and the manifest lists no dependency

### Requirement: Type Descriptors Describe a Type to the Runtime
A type descriptor MUST be static read-only data of 128 bytes aligned to 8, laid out as `prism-object`'s `TypeDescriptor`: the type's size at offset 0, its alignment at 8 and a flags word at 12; its drop, trace, equality, hash and text entries at 16, 24, 32, 40 and 48, each null when absent; its directory word at 56, 0 for a type without tables; its name's address and length at 64 and 72; its 256-bit type fingerprint at 80; a 32-bit tag word at 112, 0 unless its values are narrow immediates; and its iteration entry at 120, the address of the function-table slot of the member annotated `@IterationList` of a class that declares one (standard-library, "Library Annotations"), null for every other type.

#### Scenario: The record matches the runtime's
- **WHEN** a Rust test lowers a file declaring `struct Todo { val title: String }` and `fun make(): Rc<Todo> = Rc(Todo("a"))`, and reads the data `main#type(main::Todo)` as `prism-object`'s `TypeDescriptor`
- **THEN** the data is 128 bytes, with the size 32, the alignment 8, the flags 1, the name `main::Todo`, the fingerprint of `main::Todo`, a drop entry that is `main#drop(main::Todo)`, an equality entry that is `main#equals(main::Todo)`, null trace, hash and text words, a directory word of 0, a tag word of 0 and a null iteration entry

### Requirement: A Class's Tables Sit at Fixed Offsets Around Its Descriptor
A class that is not abstract MUST have, in the unit that declares it, one data object holding its descriptor at the address `D` that its objects' headers hold, and around it: at `D + 128` its depth and its table's length, 32 bits each; at `D + 136` a display of eight ids, the class's ancestors from the outermost at index 0 to the class itself at its depth, zero beyond; from `D + 200` its class table; and before `D` its interface directory. An abstract class and an interface MUST have none.

#### Scenario: The record of a subclass
- **WHEN** a Rust test lowers a file declaring `interface Named { fun id(): Int }`, `open class Shape { open fun area(): Int = 0 }` and `class Circle : Shape(), Named { override fun area(): Int = 3; override fun id(): Int = 1 }`, and reads `main#type(main::Circle)` as `prism-object`'s tables record
- **THEN** its depth is 1 and its table length 4; its display holds the ids of `main::Shape` and `main::Circle` and six zeros; its table holds the slots of the defaults of `equals`, `hashCode` and `toString` and of `main::Circle.area`; and the entry of `main::Named` in its directory names a table holding the slot of `main::Circle.id`

### Requirement: Virtual Calls Load Their Slot From the Object's Table
A virtual call MUST load the descriptor from the receiver's header, the slot address from the class table at the member's position, the code from the slot, and call it indirectly with the receiver as its first argument. It MUST test nothing and call nothing else. A call of a final member, of a member of a final class and a `super` call MUST stay calls through a slot that is a constant of the code.

#### Scenario: A virtual call in the IR dump
- **WHEN** `open class Shape { open fun area(): Int = 0; fun fixed(): Int = 1 }` and `fun f(s: Shape): Int = s.area() + s.fixed()` are declared and `prism dump-clif main.prism` runs
- **THEN** the call of `area` in `f` is a load of the 8 bytes before the receiver's address, a load at offset 224 of that address, a load through the result and an indirect call; and the call of `fixed` loads its code from the slot of `main::Shape.fixed`

### Requirement: Class and Interface Tests Compare Ids
A test or cast to a class at a depth below 8 MUST compare the id at that index of the display of the operand's descriptor with the class's id; an operand that is a word MUST first be tested for 0, for bit 0 and for a zero directory word. A test to a class at depth 8 or more MUST call the runtime with the word, the id and the depth. A test to an interface MUST be the directory probe of an interface call. A passing cast MUST give the operand's word.

#### Scenario: Tests in the IR dump
- **WHEN** `interface Named`, `open class Shape`, `class Circle : Shape(), Named` and `fun f(s: Shape, a: Any?): Boolean = s is Circle || a is Shape || a is Named` are declared and `prism dump-clif main.prism` runs
- **THEN** the test of `s` is two loads and one comparison with the id of `main::Circle`, at offset 144 of the descriptor; the tests of `a` first compare the word with 0 and test its bit 0; and no test calls the runtime

#### Scenario: A class deeper than the display
- **WHEN** a chain of ten classes `C0` to `C9`, each extending the one before, is declared and `fun main() { val a: Any = C9(); println(a is C8); println(a is C9); val b: Any = C7(); println(b is C8); println((a as C0) === a) }` runs with `--check-allocations`
- **THEN** stdout is `true`, `true`, `false` and `true`, one per line, and the exit status is 0

### Requirement: Equality of Class Values Tests the Equality Entry
`==` on two values of class types MUST compile to a comparison of the two words when the static class is final, or private to its file, and no class at or above it, nor one below it in the file, overrides `equals`. Otherwise it MUST load the left object's descriptor and its equality entry, compare the words when the entry is null, and else call position 0 of the object's table with the right operand as a word. Null operands MUST be decided before either.

#### Scenario: Equality in the IR dump
- **WHEN** `class Leaf(val id: Int)`, `public open class Node(val id: Int)` and `fun f(a: Leaf, b: Leaf, c: Node, d: Node): Boolean = a == b || c == d` are declared and `prism dump-clif main.prism` runs
- **THEN** `a == b` is one comparison of two words, and `c == d` loads the word at offset 32 of the descriptor of `c`, compares `c` and `d` on the path where it is null, and calls through offset 200 on the other

### Requirement: Caller-Tracking Functions Take Their Call's Location
A call of a function annotated `@TrackCaller`, or of a member that tracks its caller (standard-library, "Library Annotations"), MUST pass the location of the call as a hidden last argument, and inside such a function every located run-time error (an external's error, a field access conflict) and every call of another function or member that tracks its caller MUST use that location instead of its own. A call through a class or an interface table MUST pass it as the last argument of the indirect call, a register argument where the platform's convention gives one: no store to memory, and nothing more for a call of a member that does not track its caller.

#### Scenario: A state written during composition is located at the program's write
- **WHEN** `fun reset(s: MutableState<Int>) { s.value = 0 }` and `compose fun Bad(s: MutableState<Int>) { reset(s) }` are declared in `app/main.prism`, `s.value = 0` starting at line 7, column 35, and `fun main() { val s = mutableStateOf(1); val c = composition { Bad(s) } }` runs
- **THEN** stderr is exactly `panic: state written during composition` and `  at app/main.prism:7:35`, each followed by a newline, and the exit status is 101: the write is a call of `MutableState.value#set` through the interface's table, which passes its location to `SnapshotMutableStateImpl`'s setter
