## ADDED Requirements

### Requirement: Objects Have a Sixteen-Byte Header
The allocation of a share MUST be an object: its contents preceded by a 16-byte header, the count word at the contents' address minus 16 and the address of a type descriptor of the contents' type at minus 8. The allocation MUST be aligned to the larger of 16 and the contents' alignment, so that a reference is a non-zero multiple of 16, and hold nothing else but padding before the header. The descriptor word MUST NOT change while the object lives.

#### Scenario: The header of a new object
- **WHEN** a Rust test compiles `fun make(): Rc<Int> = Rc(7)`, calls it and reads the 16 bytes before the address it returns
- **THEN** the address is a multiple of 16, the count word is 65536, and the other word points at a descriptor with the name `Int`, the size 8 and the alignment 8

### Requirement: The Count Word Holds a Count and Flags
An object's count word MUST hold the number of references to it in bits 16 to 62, so that one reference is 65536, and flags in bits 0 to 7. Taking a reference MUST add 65536 and giving one up MUST subtract it, and neither MUST change a flag; the object is destroyed when the count reaches zero. While an object's drop entry runs, its count word MUST hold a count of one and bit 3.

#### Scenario: Counting leaves the flags alone
- **WHEN** a Rust test of the runtime allocates an object, sets bits 1 and 4 to 7 of its count word, retains it twice and releases it twice
- **THEN** the count word is 65536 plus those five bits, and the object is still live

#### Scenario: The count word while an object is destroyed
- **WHEN** a Rust test of the runtime releases the only reference to an object whose drop entry records the count word of its own object
- **THEN** the entry records 65544: a count of one and bit 3

### Requirement: Reserved Bits of the Count Word
The flags of a count word MUST be: bit 0, a static object; bit 1, a weak reference to the object exists; bit 2, the object is immutable and shared between threads; bit 3, the object is being destroyed; bits 4 to 7, the cycle collector's marks. Bits 8 to 15 and bit 63 MUST be zero. Until weak references, shared objects and the collector exist, generated code and the runtime MUST leave bits 1, 2 and 4 to 7 zero.

#### Scenario: Sharing sets no flag
- **WHEN** a Rust test compiles `fun make(): Rc<Int> = Rc(7)` and `fun both(a: &Rc<Int>): Rc<Int> = a.clone()`, calls `make`, calls `both` on its result and reads the object's count word
- **THEN** it is 131072: a count of two and no flag

### Requirement: Static Objects Are Never Freed
An object whose count word has bit 0 set MUST be static data, never destroyed and never freed. Its count MUST start at 2 to the power 46 (the word `0x4000000000000001`), so that taking and giving up references to it needs no test, and a release that brings its count to zero MUST run no drop entry and free nothing.

#### Scenario: A static object survives its releases
- **WHEN** a Rust test of the runtime builds, in memory it owns, an object with the count word `0x4000000000000001` and a recording drop entry, and releases it three times
- **THEN** its count word is `0x3FFFFFFFFFFD0001`, the drop entry never ran and nothing was freed

#### Scenario: A static object whose count reaches zero is left alone
- **WHEN** a Rust test of the runtime builds, in memory it owns, an object with the count word 65537 (a count of one and bit 0) and a recording drop entry, and releases it
- **THEN** the drop entry never ran and nothing was freed

### Requirement: The Object Layout Is a Crate of Its Own
The object header, the count word's constants, the type descriptor, the creation-site record and the runtime table MUST be `#[repr(C)]` types of one crate, `prism-object`, that depends on nothing and exports the layout's version number, which MUST change whenever one of them changes incompatibly. Generated code, the runtime crates and foreign libraries MUST take the layout from that crate alone.

#### Scenario: The layout crate's types
- **WHEN** a Rust test of `prism-object` reads the sizes and field offsets of its types, its version constants and its own `Cargo.toml`
- **THEN** the header is 16 bytes with the count word at 0 and the descriptor's address at 8, the descriptor is 112 bytes with the offsets of "Type Descriptors Describe a Type to the Runtime", the layout version and the table version are 1, and the manifest lists no dependency

### Requirement: Type Descriptors Describe a Type to the Runtime
A type descriptor MUST be static read-only data of 112 bytes aligned to 8, laid out as `prism-object`'s `TypeDescriptor`: the type's size at offset 0, its alignment at 8 and a flags word at 12; its drop entry at 16, trace entry at 24 and equality entry at 32, each null when absent; null words reserved for a hash entry, a text entry and method tables at 40, 48 and 56; its name's address and length at 64 and 72; and its 256-bit type fingerprint at 80.

#### Scenario: The record matches the runtime's
- **WHEN** a Rust test lowers a file declaring `struct Todo { val title: String }` and `fun make(): Rc<Todo> = Rc(Todo("a"))`, and reads the data `main#type(main::Todo)` as `prism-object`'s `TypeDescriptor`
- **THEN** the data is 112 bytes, with the size 32, the alignment 8, the flags 1, the name `main::Todo`, the fingerprint of `main::Todo`, a drop entry that is `main#drop(main::Todo)`, and null trace, equality, hash, text and method-table words

### Requirement: Descriptors Flag Types That Can Be in No Cycle
Bit 0 of a descriptor's flags MUST be set exactly when a value of the type can hold neither a share nor a function value, in its fields, payloads, nullables, boxes and list elements: such a value is part of no reference cycle, and nothing needs to trace it. The other bits of the flags MUST be zero.

#### Scenario: Flags of a leaf, of a holder of shares and of a holder of a closure
- **WHEN** a Rust test lowers a file that constructs a share of each of `struct Leaf { val name: String }`, `struct Node { var next: Rc<Node>? }` and `struct Model { var onChange: (() -> Unit)? }`, and reads their descriptors
- **THEN** the flags are 1, 0 and 0, and the trace entries are null, `main#trace(main::Node)` and null

### Requirement: A Unit Defines the Descriptors Its Code Needs
Each code unit MUST define one descriptor, named `<unit>#type(<type>)`, per type it constructs a share of, keeps or remembers, with the entries its own code needs: the drop and trace entries of a share's contents, the drop and equality entries of a slot's type. A unit that only passes, clones or drops shares of a type MUST define no descriptor of it and no drop glue of its contents.

#### Scenario: A unit that only drops a share has no glue for its contents
- **WHEN** `lib/user.prism` declares `public struct User { val name: String }` and `public fun make(): Rc<User> = Rc(User("a" + "b"))`, and `app/main.prism` imports `/lib/user` and declares `fun main() { val u = make(); val v = u.clone(); println(v.name) }`
- **THEN** `prism run --check-allocations app/main.prism` prints `ab` and exits with status 0, `prism dump-clif lib/user.prism` prints `lib/user#drop(lib/user::User)`, and `prism dump-clif app/main.prism` prints no function `app/main#drop(lib/user::User)` and names no data `app/main#type(lib/user::User)`

### Requirement: Shares Are Allocated by the Runtime
Constructing a share MUST evaluate its argument, then call `prism_rt_object_allocate` once with the descriptor of the contents and the caller location record of the construction, or in a `@TrackCaller` body the location that body received, and move the value into the object the call returns, which is counted once. The runtime alone MUST write a new object's header: generated code MUST only add to and subtract from count words.

#### Scenario: Constructing a share in the IR dump
- **WHEN** `struct Todo { val title: String }` and `fun make(): Rc<Todo> = Rc(Todo("a"))` are declared and `prism dump-clif main.prism` runs
- **THEN** `main::make` calls `prism_rt_object_allocate` once, with the addresses of the data `main#type(main::Todo)` and of a location record of the file, and calls no `prism_rt_allocate`

### Requirement: Trace Glue Enumerates the Shares a Value Holds
The trace entry of a type that can hold a share MUST be the glue `<unit>#trace(<type>)`, taking a value's address, a visitor and a context word. It MUST call the visitor with the context and each share in the value that is not `null`, once, in the order drop glue reaches them: fields, the current variant's payloads, a present nullable, a box's contents, a list's elements. It MUST NOT enter the object a share refers to, nor a function value's environment. Other types MUST have no trace entry.

#### Scenario: Trace glue in the IR dump
- **WHEN** `struct Leaf { val name: String }`, `struct Node { var next: Rc<Node>?, val items: List<Rc<Leaf>>, val name: String }`, `fun leaf(): Rc<Leaf> = Rc(Leaf("l"))` and `fun node(): Rc<Node> = Rc(Node(null, listOf(), "n"))` are declared and `prism dump-clif main.prism` runs
- **THEN** after the file's functions it prints `function main#trace(main::Node)`, which calls its visitor on a path taken only when `next` is not 0 and in a loop over the elements of `items`, and it prints no `main#trace(main::Leaf)`

#### Scenario: Tracing visits each share once
- **WHEN** a Rust test compiles the declarations of "Trace glue in the IR dump" with `fun build(): Rc<Node> = Rc(Node(node(), listOf(leaf(), leaf()), "n"))`, calls `build`, and calls the trace entry of the result's descriptor on the result with a visitor that records its arguments
- **THEN** the visitor is called three times with the context it was given: with the share in `next`, then with the two elements of `items` in order

### Requirement: Descriptors May Be Defined Outside Generated Code
The runtime MUST use a descriptor only through its fields and its entries, called with the C calling convention, and MUST compare descriptors by fingerprint, size and alignment, never by where they are. So a loaded library that is not compiled Prism can define descriptors of its own, and an object of such a descriptor MUST be allocated, counted, destroyed and reported like any other.

#### Scenario: An object of a descriptor defined in Rust
- **WHEN** a Rust test of the runtime defines a descriptor for a Rust struct that owns a `String`, with the struct's size and alignment, the name `demo::Store`, bit 0 of the flags, no trace entry and a drop entry that drops the struct in place, allocates an object of it through the runtime table, writes a value into it and releases it, under the allocation check
- **THEN** the struct's `Drop` ran once, no allocation is live and no free was invalid

### Requirement: The Runtime Table Gives Foreign Code the Object Entry Points
`prism_rt_runtime_table` MUST return the runtime table: a `#[repr(C)]` struct that starts with its version and the object layout's version, followed by C function pointers that are only ever appended, each append raising the version: `allocate` (descriptor, site), `retain`, `release`, and `hold` and `unhold` (reference, label). Each MUST have the effect of the object entry point it stands for, `hold` that of a retain and `unhold` that of a release.

#### Scenario: An object made and released through the table
- **WHEN** a Rust test of the runtime takes the table, allocates an object whose descriptor has a recording drop entry through `allocate` with a null site, calls `retain`, `hold` with the label `demo::Handle`, `release` and `unhold` with the same label, and then `release`
- **THEN** the table's two versions are 1, the drop entry runs once, during the last call, and under the allocation check no allocation is live

### Requirement: Retain and Release Are Runtime Entry Points
The runtime MUST export `prism_rt_object_retain` and `prism_rt_object_release`, taking a reference, and `prism_rt_object_release_at`, taking the address of a place that holds one. They MUST have the effect of generated code taking and dropping a share, so that code that does not know the header's layout can hold objects. They MUST be called on the thread that allocated the object, and no other thread MUST read or write its count word.

#### Scenario: Holding an object without knowing its layout
- **WHEN** a Rust test of the runtime allocates an object whose descriptor has a recording drop entry, under the allocation check, retains it through `prism_rt_object_retain` and releases it twice through `prism_rt_object_release`
- **THEN** the drop entry runs once, during the second release, and afterwards no allocation is live and no free was invalid

## RENAMED Requirements

- FROM: `### Requirement: Share Drop Glue Frees After the Last Share`
- TO: `### Requirement: Releasing the Last Share Destroys the Object Through Its Descriptor`

## MODIFIED Requirements

### Requirement: A Share Is a Pointer to the Contents of a Counted Allocation
An `Rc<T>` value MUST be a non-null pointer to the contents of one object, made by the runtime where the share is constructed. Reads through a share MUST be those of a box. `Rc<T>?` MUST stay one pointer, `null` being 0. A clone MUST add one reference to the count word in place, with no glue. Dropping a share MUST call `prism_rt_object_release` with it, or `prism_rt_object_release_at`, the one drop glue of every `Rc` type, with its place's address.

#### Scenario: Share glue in the IR dump
- **WHEN** `prism dump-clif main.prism` runs on a file declaring `struct Todo { val title: String }` and `fun f(t: Rc<Todo>): Rc<Todo> { val u = t.clone(); return u }`
- **THEN** `main::f` adds 65536 to the count word, 16 bytes before the contents, in place, and drops its parameter by a call of `prism_rt_object_release` or `prism_rt_object_release_at`; the dump prints no `main#clone(Rc<main::Todo>)`, no `main#drop(Rc<main::Todo>)` and no `main#drop(main::Todo)`

### Requirement: Releasing the Last Share Destroys the Object Through Its Descriptor
Releasing a share MUST subtract one reference and, when the count reaches zero, run the drop entry of the descriptor in the object's header on the contents, when it has one, hooks included, then free the allocation with the size and alignment that descriptor gives, exactly once, whatever type the releasing code knows.

#### Scenario: Shares in a generic body
- **WHEN** `struct Todo { val title: String }` with `operator mut fun Todo.drop() { println("drop $title") }`, `struct Holder<T> { val value: T }` and `fun <T> share(x: T): Rc<T> = Rc(x)` are declared and `fun main() { val a = share(Todo("a")); val h = Holder(a.clone()); println(h.value.title) }` runs with `--check-allocations`
- **THEN** stdout is `a` then `drop a`, and the exit status is 0

#### Scenario: Releasing without the static type
- **WHEN** a Rust test of the runtime allocates an object of a descriptor of 24 bytes with a recording drop entry, under the allocation check, and releases it through `prism_rt_object_release_at`
- **THEN** the drop entry ran once with the contents' address, the allocation of 40 bytes is freed, no allocation is live and no free was invalid

### Requirement: Slot Type Records
Each code unit MUST define one type descriptor per type that its composed MIR keeps or remembers, named `<unit>#type(<type>)`, as that type's slot type record: its size and alignment, the address of its drop glue or null when it needs no drop, the address of its equality glue, its name as the slot dump prints it and its 256-bit type fingerprint. The record of a kept borrow's reference type MUST describe its identity: 16 bytes, no drop glue, and glue comparing both words.

#### Scenario: Records of a unit
- **WHEN** `struct Point : Copy { val x: Int }`, `compose fun Badge(n: Int) {}` and `compose fun P(n: Int) { val p = remember { Point(n) } }` are declared and `prism dump-clif main.prism` runs
- **THEN** it defines the data `main#type(Int)` and `main#type(main::Point)`, once each

#### Scenario: The record of a kept borrow
- **WHEN** `compose fun Show(s: &String) {}` is declared and `prism dump-clif main.prism` runs
- **THEN** it defines the data `main#type(&String)` with the size 16, a null drop entry and an equality entry comparing the two words of its values

### Requirement: Kept Values and References Are Compared by Equality Glue
Every type with a slot type record MUST have equality glue taking the two values' addresses and returning a `Bool` (scalars included): the type's `==`, except that a reference or a nullable of one compares its address, calling no glue of its referent type. Two function values MUST be equal exactly when they share a descriptor whose environment equality entry finds their environments equal, pointer captures compared by address and shares by allocation.

#### Scenario: A kept value that is never equal to itself
- **WHEN** `struct D : Copy { val v: Double }`, `compose fun Show(d: D) { println("show") }`, `fun screen(v: Double): compose () -> Unit = { Show(D(v)) }` and `fun main() { val nan = 0.0 / 0.0; val c = composition(screen(nan)); c.setContent(screen(nan)); c.setContent(screen(1.0)); c.setContent(screen(1.0)) }` run
- **THEN** `show` is printed three times: on both passes with `NaN`, and on the first pass with `1.0`

#### Scenario: A kept callback is compared by its address
- **WHEN** `compose fun Plus(onClick: &() -> Unit) {}` is declared and `prism dump-clif main.prism` runs
- **THEN** the unit defines `main#type(&() -> Unit)` with the size 8, a null drop entry and an equality entry comparing the two words, and `main::Plus` calls no environment equality entry

### Requirement: Glue Has No Function Table Slot
Drop, clone, equality, index-of and trace glue MUST have no slot in the function table: each is local to the code unit that generates it and named `<unit>#drop(<type>)`, `<unit>#clone(<type>)`, `<unit>#equals(<type>)`, `<unit>#indexOf(<type>)` or `<unit>#trace(<type>)` after that unit's name and the type it handles. A file's unit is named by its module, and an instance's unit by the instance's symbol.

#### Scenario: Glue of one type in two files
- **WHEN** `lib/user.prism` declares `public struct User { val name: String }` and `public fun drop(u: User): Unit {}`, and `app/main.prism` imports `/lib/user` and declares `fun keep(u: User) {}` and `fun main() { drop(User("a")); keep(User("b")) }`
- **THEN** `prism run --check-allocations app/main.prism` exits with status 0, and `prism dump-clif` of each file prints its own drop glue of `lib/user::User`, `lib/user#drop(lib/user::User)` and `app/main#drop(lib/user::User)`

#### Scenario: Glue of an instance
- **WHEN** `struct User : Clone { val name: String }`, `fun <T> discard(x: T) {}` and `fun <T : Clone> copy(x: &T): T = x.clone()` are declared and `fun main() { discard(User("a")); val u = copy(&User("b")); println(1) }` runs
- **THEN** `prism run --check-allocations main.prism` prints `1` and exits with status 0, and `prism dump-clif --instances main.prism` prints `main::discard<main::User>#drop(main::User)` after `main::discard<main::User>`, and `main::copy<main::User>#clone(main::User)` after `main::copy<main::User>`

### Requirement: Glue Checks the Stack
Every drop, clone, equality, index-of and trace glue function MUST check the stack on entry, as compiled bodies do, so that recursion through glue that exceeds the program's stack raises the runtime error "stack overflow".

#### Scenario: Dropping a very deep list
- **WHEN** `struct Node { val next: Heap<Node>? }` is declared and `fun main() { var list: Heap<Node>? = null; var i = 0; while (i < 1000000) { list = Heap(Node(list)); i += 1 }; println(i) }` runs
- **THEN** stdout holds `1000000` and a newline, stderr holds exactly `panic: stack overflow` and a newline, and the exit status is 101

#### Scenario: Dropping a very deep top-level value
- **WHEN** `struct Chain { val next: Heap<Chain>? }`, `struct Holder { var chain: Heap<Chain>? }` and `val GLOBAL = Holder(null)` are declared, and a `main` that builds a chain of 1,000,000 boxes, stores it in `GLOBAL.chain` and prints `end` runs with `--check-allocations`
- **THEN** stdout is `end`, stderr is exactly `panic: stack overflow`, and the exit status is 101: the glue that drops the top-level values once `main` returned still checks the stack

#### Scenario: Tracing a very deep leaked value
- **WHEN** `struct Leaf { val id: Int }`, `struct Chain { val next: Heap<Chain>?, val leaf: Rc<Leaf>? }` and `struct Root { var me: Rc<Root>?, var chain: Heap<Chain>? }` are declared, and a `main` that builds a chain of 1,000,000 boxes, puts it in a `Root` that holds a share of itself and prints `end` runs with `--check-allocations`
- **THEN** stdout is `end`, stderr is exactly `panic: stack overflow`, and the exit status is 101: the trace glue that the leak report calls once `main` returned recurses through the boxes and checks the stack

### Requirement: The Runtime Allocates and Frees
Every allocation and every free of a running program MUST go through the runtime's allocation functions, which take the size and the alignment of the memory, both when allocating and when freeing; the object entry points go through them with the size and alignment of the object's type descriptor. Generated code MUST NOT call an allocator of the platform directly. String operations other than building a literal and reading `length` MUST be calls of runtime functions.

#### Scenario: Concatenation calls the runtime
- **WHEN** `fun join(a: &String, b: &String): String = a + b` is declared and `prism dump-clif main.prism` runs
- **THEN** the body of `join` builds its result with a call of a runtime function and calls neither `malloc` nor `free`

### Requirement: Small Owned Environments Are Held in the Function Value
When an owned environment's layout fits in one pointer-sized word, the function value MUST hold the environment's bytes in its environment word, and building it MUST NOT allocate. Its descriptor's drop entry MUST be null when none of its captures needs a drop, and otherwise its drop function, which drops the word's capture in place (a share, D5 of `shared-references`).

#### Scenario: A handler capturing one handle allocates nothing
- **WHEN** `struct Handle : Copy { val id: Int }`, `struct Button { val onClick: () -> Int }` and `fun button(h: Handle): Button = Button({ h.id * 2 })` are declared and `prism dump-clif main.prism` runs on a file holding them and `fun main() { val b = button(Handle(21)); println(b.onClick()) }`
- **THEN** no function of the file calls the runtime's allocation function, and `prism run --check-allocations main.prism` prints `42` and exits with status 0

#### Scenario: A handler copying a field through a borrow allocates nothing
- **WHEN** `struct Todo { val id: Int, val count: Int }`, `struct Button { val onClick: () -> Int }` and `fun button(t: &Todo): Button = Button({ t.id * 2 })` are declared and `prism dump-clif main.prism` runs on a file holding them and `fun main() { val t = Todo(21, 3); val b = button(t); println(b.onClick()) }`
- **THEN** no function of the file calls the runtime's allocation function, and `prism run --check-allocations main.prism` prints `42` and exits with status 0

#### Scenario: A handler sharing one value allocates nothing
- **WHEN** `struct Todo { val n: Int }`, `struct Button { val onClick: () -> Int }` and `fun button(t: &Rc<Todo>): Button = Button({ t.n * 2 })` are declared and `prism dump-clif main.prism` runs on a file holding them and `fun main() { val t = Rc(Todo(21)); val b = button(t); println(b.onClick()) }`
- **THEN** `main::button` does not call the runtime's allocation function, `main::button#closure0#drop-environment` releases the share by a call of `prism_rt_object_release` or `prism_rt_object_release_at`, calls no glue and frees nothing, and `prism run --check-allocations main.prism` prints `42` and exits with status 0
