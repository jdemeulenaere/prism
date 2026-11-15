## ADDED Requirements

### Requirement: A Word Is Null, a Reference or a Narrow Immediate
A word MUST be 64 bits holding one of: 0, for `null`; a reference, the non-zero address of an object's contents, a multiple of 16; or a narrow immediate, whose bit 0 is 1 and bit 1 is 0, with a type id in bits 2 to 31 and the value's 32 bits in bits 32 to 63. Generated code and the runtime MUST build no other word: bit 1 is reserved for immediates of more than 32 bits.

#### Scenario: Words of a Boolean and a Char
- **WHEN** a Rust test compiles `fun yes(): Any = true`, `fun no(): Any = false` and `fun letter(): Any = 'a'`, and calls them
- **THEN** they return the words `0x0000000100000005`, `0x0000000000000005` and `0x0000006100000011`

### Requirement: Type Ids Below 16 Belong to the Runtime
The type id of a narrow immediate MUST be 1 for a `Boolean`, 2 for a `Byte`, 3 for a `Short`, 4 for a `Char`, 5 for a 32-bit `Int` and 6 for a 32-bit `Float`. 0 MUST never be used, 7 to 15 are reserved, and ids from 16 are assigned when units are linked. The payload MUST be canonical: 0 or 1 for a `Boolean`, a `Char` zero-extended, an integer sign-extended to 32 bits, the bits of a `Float`.

#### Scenario: The word's constants
- **WHEN** a Rust test of `prism-object` reads the ids of its `word` module and calls its functions
- **THEN** the six ids are 1 to 6 in the order above and the first assigned id is 16, the tags of ids 1 and 4 are 5 and 17, the narrow immediate of id 4 and payload 97 is `0x0000006100000011`, and of the words 0, 5, 16 and `0x0000006100000011` only 16 is a reference

### Requirement: Any and Any? Are One Word
A value of type `Any` MUST be one word that is never 0, and a value of type `Any?` the same word, 0 exactly when it is `null`, with no tag byte. Both MUST be laid out with a size and an alignment of 8, and passed and returned by value as a 64-bit integer.

#### Scenario: The layout of words
- **WHEN** `struct Slot { val value: Any, var next: Any? }` is declared with a function taking a `Slot`, and `prism dump-layout main.prism` runs
- **THEN** it shows `Any` and `Any?` with size 8 and alignment 8 and no tag, and `main::Slot` with size 16

#### Scenario: Signatures over words
- **WHEN** `fun pick(a: Any, b: Any?): Any? = b` is declared and `prism dump-clif main.prism` runs
- **THEN** `pick` takes two 64-bit integers and returns a 64-bit integer

### Requirement: Scalars Have One Word Form, Fixed by Their Width
Converting a scalar to a word MUST depend on its type alone. A `Boolean`, a `Char` or a number of at most 32 bits MUST become the narrow immediate of its type's id, built in place with no call. A 64-bit number MUST become a reference to a box, made by one call of the runtime. An `Rc<T>` or an `Any` MUST be the word unchanged, and a `null` MUST be 0.

#### Scenario: Boxing in the IR dump
- **WHEN** `fun b(x: Boolean): Any = x`, `fun c(x: Char): Any = x`, `fun d(x: Double): Any = x`, `fun s(x: Rc<Double>): Any = x` and `fun n(x: Char?): Any? = x` are declared and `prism dump-clif main.prism` runs
- **THEN** `b` and `c` call nothing and combine their parameter, shifted left by 32, with the constants 5 and 17; `d` calls `prism_rt_box_double` once, with its parameter and the address of a location record; `s` returns its parameter; and `n` gives 0 on the path where the tag byte of its parameter is 0

#### Scenario: A 64-bit integer is a box
- **WHEN** a Rust test compiles `fun box(n: Int): Any = n`, calls it with 7, and reads the word and the 16 bytes before the address it holds
- **THEN** the word is a non-zero multiple of 16, the count word is 65536, the other word is the address of the runtime's descriptor of 64-bit integers, whose name is `Int`, and the 8 bytes at the address hold 7

### Requirement: Boxes Are Objects of the Runtime's Descriptors
A box MUST be an object whose contents are the number's 8 bytes and whose header names one of two descriptors that the runtime defines once per process, for 64-bit integers and for `Double`s: size 8, alignment 8, no drop and no trace entry, flags bits 0 and 1, and equality, hash and text entries. Boxes MUST be allocated only by the runtime's `prism_rt_box_long` and `prism_rt_box_double`, counted once.

#### Scenario: A box made by the runtime
- **WHEN** a Rust test of the runtime calls `prism_rt_box_double` with 1.5 and a null site, under the allocation check, reads the object's header and descriptor, and then calls `prism_rt_word_release` with the word
- **THEN** the count word was 65536, the descriptor has the name `Double`, the size 8, the flags 3, null drop and trace entries and equality, hash and text entries, and after the release no allocation is live and the allocation freed was 24 bytes

### Requirement: Every Unbox Checks the Word Before Reading It
An unbox or a type test MUST decide from the word alone, and MUST load nothing through a word that is 0 or has bit 0 set. It MUST test an immediate kind by comparing the word's low 32 bits with the kind's tag, a 64-bit number by the header's descriptor word being the address of the runtime's descriptor, `Any` by the word not being 0, and a nullable type by 0 or its payload's test. A passing unbox MUST give the high 32 bits, or the box's contents.

#### Scenario: Unboxing in the IR dump
- **WHEN** `fun c(x: Any): Char = x as Char` and `fun d(x: &Any?): Double = x as Double` are declared and `prism dump-clif main.prism` runs
- **THEN** `c` compares the low 32 bits of the word with 17 and returns the word shifted right by 32; `d` tests the word for 0 and for bit 0 before it loads the 8 bytes before the address, compares them with the address of `prism_rt_double_descriptor`, and returns the 8 bytes at the address; and each calls `prism_rt_class_cast_failed` only from a block of its own

#### Scenario: Every kind of word against every kind of type
- **WHEN** a Rust test compiles `fun isBoolean(x: &Any?): Boolean = x is Boolean` and its likes for `Char`, `Double`, `Int`, `Rc<Int>`, `Any` and `Double?`, and calls each with 0, the words of `true` and of `'a'`, a boxed 1.5, a boxed 7 and a share of 7, under the allocation check
- **THEN** each test of a type passes for the one word of that type and no other, the test for `Any` passes for every word but 0, the test for `Double?` passes for 0 and the boxed 1.5, no count word changes, and no free is invalid

### Requirement: Shares Are Tested by Their Descriptor
A test or cast to `Rc<T>` MUST pass exactly when the word is a reference whose header's descriptor is the testing unit's own descriptor of `T`, or matches it by fingerprint, size and alignment, which the runtime's `prism_rt_word_is` decides. A box MUST never pass as a share, nor a share as a number. A passing cast MUST give the word itself as the share and change no count.

#### Scenario: Casting to a share in the IR dump
- **WHEN** `struct Todo { val id: Int }` and `fun f(x: Any): Rc<Todo> = x as Rc<Todo>` are declared and `prism dump-clif main.prism` runs
- **THEN** `f` compares the 8 bytes before the address in the word with the address of the data `main#type(main::Todo)`, calls `prism_rt_word_is` with the word and that address only on the path where they differ, and returns its parameter; it adds to no count word

#### Scenario: A share made by another file
- **WHEN** `lib/user.prism` declares `public struct User { val name: String }` and `public fun make(): Any = Rc(User("a" + "b"))`, and `app/main.prism` imports `/lib/user` and declares `fun main() { val u = make() as Rc<User>; println(u.name) }`
- **THEN** `prism run --check-allocations app/main.prism` prints `ab` and exits with status 0: the object's descriptor is `lib/user`'s, which matches `app/main`'s

### Requirement: Failed Casts Are Raised From Cold Blocks
A cast whose check fails MUST call `prism_rt_class_cast_failed`, which never returns, from a cold block of its own, with the word, the descriptor tested for or null, the name of the cast's type and the cast's location. A failed safe cast MUST NOT call it: it gives `null`, after releasing its operand, as a dropped word is released, when the cast consumed it.

#### Scenario: A safe cast in the IR dump
- **WHEN** `struct Todo { val id: Int }` and `fun f(x: Any): Rc<Todo>? = x as? Rc<Todo>` are declared and `prism dump-clif main.prism` runs
- **THEN** `f` calls `prism_rt_object_release` with its parameter and returns 0 on the path where the test fails, returns its parameter on the other, and never calls `prism_rt_class_cast_failed`

### Requirement: Words Are Retained in Place and Released by the Runtime
Cloning an `Any` held in a local MUST, when the word is a reference, add one reference to its object's count word in place, and copy the word. Dropping one MUST test the word in place and call `prism_rt_object_release` only when it is a reference: `null` and an immediate MUST cost no call. The drop, clone and equality glue of the type `Any` MUST be the runtime's `prism_rt_word_release_at`, `prism_rt_word_clone_at` and `prism_rt_word_equals_at`: no unit generates glue for `Any` itself.

#### Scenario: Counting a word in the IR dump
- **WHEN** `fun f(x: &Any): Any { val y = x.clone(); return y }` and `fun g(x: Any) {}` are declared and `prism dump-clif main.prism` runs
- **THEN** `f` adds 65536 to the 8 bytes found 16 before the address in the word, on a path taken only when the word is a reference (not 0, bit 0 clear); `g` calls `prism_rt_object_release` once with its parameter, on such a path too; and the dump prints no `main#drop(Any)` and no `main#clone(Any)`

#### Scenario: Glue of a list of words
- **WHEN** `fun f(xs: List<Any?>): List<Any?> = xs.clone()` is declared and `prism dump-clif main.prism` runs
- **THEN** `main#clone(List<Any?>)` and `main#drop(List<Any?>)` call `prism_rt_word_clone_at` and `prism_rt_word_release_at` for each element, and no other glue

### Requirement: Equality, Hash and Text of Words Are Runtime Calls
`==` on two words MUST be one call of `prism_rt_word_equals`, and `hashCode()` and `toString()` of an `Any` calls of `prism_rt_word_hash` and `prism_rt_word_to_string`. The runtime MUST answer for an immediate of an id below 16 from the word alone, for a reference through the descriptor in its header, and for an immediate of another id through the descriptor published for that id.

#### Scenario: Comparing words in the IR dump
- **WHEN** `fun f(a: &Any, b: &Any?): Boolean = a == b` is declared and `prism dump-clif main.prism` runs
- **THEN** `f` loads the two words and calls `prism_rt_word_equals` once with them, and calls no glue

#### Scenario: An immediate of a registered id
- **WHEN** a Rust test of the runtime takes the id of a new fingerprint, publishes for it a descriptor of size 4 with a recording text entry, and calls `prism_rt_word_to_string` with the narrow immediate of that id and the payload 3
- **THEN** the id is 16 or more, the entry is called once with the address of four bytes holding 3, and the result is the text the entry wrote

### Requirement: Hash and Text Entries
A descriptor's hash entry MUST take a value's address and return the hash in the low 32 bits of its result. Its text entry MUST take the address of a result and a value's address, and write the value's text there as an owned `String`. Without a hash entry, an object's hash MUST depend on its type alone when its descriptor has an equality entry and on its identity otherwise. Without a text entry, its text MUST be its descriptor's name, `@` and its hash in hexadecimal.

#### Scenario: Entries of a descriptor defined in Rust
- **WHEN** a Rust test of the runtime defines a descriptor with recording equality, hash and text entries, allocates two objects of it, and calls `prism_rt_word_equals` with both, then `prism_rt_word_hash` and `prism_rt_word_to_string` with the first
- **THEN** the equality entry is called once with the two references, the hash is the low 32 bits of what the hash entry returned, and the text is what the text entry wrote

#### Scenario: An object without entries
- **WHEN** a Rust test of the runtime allocates two objects of a descriptor named `demo::Handle` with no equality, hash or text entry
- **THEN** each equals itself and not the other, the hash of one is the same on two calls and differs from the other's, and the text of each is `demo::Handle@` followed by its hash in hexadecimal

### Requirement: Type Ids Are Assigned When a Unit Is Linked
An artifact MUST hold no type id: a descriptor that asks for one is listed by its artifact and has a tag word of 0 there. Defining the unit, fresh or from the cache, MUST ask the runtime's registry for the id of the descriptor's fingerprint and write `id << 2 | 1` into the tag word it loads. A fingerprint MUST keep one id, 16 or more, for the life of the process, and a cache key or an ABI hash MUST NOT depend on an id.

#### Scenario: The same fingerprint in two units
- **WHEN** a Rust test builds three artifacts, each with one descriptor asking for an id, two of them with the same fingerprint, encodes them, defines them in one linker, links, and encodes them again
- **THEN** the two descriptors of one fingerprint are loaded with the same tag word and the third with another, each `id << 2 | 1` for an id of 16 or more, and the encoded artifacts are the same bytes before and after, with tag words of 0

#### Scenario: A cached unit gets its id like a fresh one
- **WHEN** a Rust test decodes the encoded artifact of the scenario above in a process whose registry has already assigned 100 other ids, and defines it
- **THEN** its descriptor is loaded with the tag of the id the registry now gives its fingerprint, which is above 115

#### Scenario: Two processes that number types differently
- **WHEN** a Rust test runs itself as two child processes, each defining the artifacts of the same two units, whose descriptors ask for an id, in one order and in the other, and printing the encoded artifacts and the tag words loaded
- **THEN** the unit defined first has the tag of id 16 and the other of id 17 in each process, so the two types have each other's ids, and the encoded artifacts are the same bytes in both

### Requirement: The Registry Publishes the Descriptor of Each Id
The registry MUST give, for an id, the descriptor published for it: the runtime's own for ids 1 to 15, and otherwise the descriptor of the load made current last. A load MUST publish its descriptors when it becomes current, never while it is only prepared, and a program MUST retract what it published when its modules are freed. Reading the descriptor of an id MUST take no lock.

#### Scenario: The runtime's own ids
- **WHEN** a Rust test of the runtime asks the registry for the descriptors of the ids 1 and 4
- **THEN** it gets descriptors named `Boolean` and `Char`, of sizes 1 and 4, with the tag words 5 and 17 and bit 0 of their flags set

#### Scenario: A program retracts its descriptors
- **WHEN** a Rust test links a program from an artifact whose descriptor asks for an id, reads the registry's descriptor of that id, drops the program, and reads it again
- **THEN** the first read gives a descriptor with the artifact's fingerprint and the second gives none, and linking the artifact again gives the same id

### Requirement: Word Coercions Add Linear Compile Time
Checking, lowering and compiling conversions to `Any`, type tests, casts and comparisons of words MUST take time linear in their number: each MUST cost a constant in every stage, with no analysis across statements.

#### Scenario: Compile timing of word coercions
- **WHEN** `compile_timing`'s `word-coercions` shape generates files of 256, 1,024 and 4,096 functions, each boxing a `Boolean`, a `Char` and a `Double`, testing and casting an `Any` parameter to each of them, comparing two words and cloning one, and runs under `PRISM_ASSERT_TIMING=1`
- **THEN** each stage of at least 5 ms grows at most x4.6 per x4

### Requirement: The Program Thread Reaches Its Cache Without a Thread-Local Access
One thread at a time MAY be the program thread: a thread that starts a run asks, and is when no live thread is. Its allocations, frees, objects and boxes MUST make no call on their fast paths: they find its cache through a static, behind one comparison that identifies the thread. Any other thread MUST take the entry points' out-of-line paths, to the same effect. A thread MUST give the place up when its run ends, when it gives its cache away, and when it ends.

#### Scenario: One thread at a time is the program thread
- **WHEN** a Rust test of `prism-runtime`, in a process of its own, asks for the place on one thread, then on a second while the first has it, makes the first leave and both ask again, ends the second and asks on a third, and then gives the first thread's cache away
- **THEN** the first thread is the program thread and the second is not; after the first left, the second is and the first is not; the third is once the second ended; and a thread that gave its cache away is not until it asks again

#### Scenario: Blocks cross between the program thread and the others
- **WHEN** the same test allocates blocks of 1, 24, 32, 300, 1,024 and 1,025 bytes through `prism_rt_allocate` and boxes numbers, past the limits of the thread's lists, on the program thread and on another thread, and has each thread check and free the blocks the other allocated
- **THEN** every block holds the bytes written to it until it is freed, on whichever thread, and every box its number

#### Scenario: The allocation check sees the program thread's allocations
- **WHEN** the same test starts a run under the allocation check on the program thread, allocates 24 blocks, frees them, boxes a number and releases it
- **THEN** the check counts 24 live allocations, then 1 and then none, and the run finishes with status 0

## MODIFIED Requirements

### Requirement: The Object Layout Is a Crate of Its Own
The object header, the count word's constants, the type descriptor, the creation-site record, the runtime table and the word's constants and type ids MUST be `#[repr(C)]` types and constants of one crate, `prism-object`, that depends on nothing and exports the layout's version number, which MUST change whenever one of them changes incompatibly. Generated code, the runtime crates and foreign libraries MUST take the layout from that crate alone.

#### Scenario: The layout crate's types
- **WHEN** a Rust test of `prism-object` reads the sizes and field offsets of its types, its version constants and its own `Cargo.toml`
- **THEN** the header is 16 bytes with the count word at 0 and the descriptor's address at 8, the descriptor is 120 bytes with the offsets of "Type Descriptors Describe a Type to the Runtime", the layout version is 2 and the table version is 1, and the manifest lists no dependency

### Requirement: Type Descriptors Describe a Type to the Runtime
A type descriptor MUST be static read-only data of 120 bytes aligned to 8, laid out as `prism-object`'s `TypeDescriptor`: the type's size at offset 0, its alignment at 8 and a flags word at 12; its drop, trace, equality, hash and text entries at 16, 24, 32, 40 and 48, each null when absent; a null word reserved for method tables at 56; its name's address and length at 64 and 72; its 256-bit type fingerprint at 80; and a 32-bit tag word at 112, 0 unless its values are narrow immediates.

#### Scenario: The record matches the runtime's
- **WHEN** a Rust test lowers a file declaring `struct Todo { val title: String }` and `fun make(): Rc<Todo> = Rc(Todo("a"))`, and reads the data `main#type(main::Todo)` as `prism-object`'s `TypeDescriptor`
- **THEN** the data is 120 bytes, with the size 32, the alignment 8, the flags 1, the name `main::Todo`, the fingerprint of `main::Todo`, a drop entry that is `main#drop(main::Todo)`, an equality entry that is `main#equals(main::Todo)`, null trace, hash, text and method-table words, and a tag word of 0

### Requirement: Descriptors Flag Types That Can Be in No Cycle
Bit 0 of a descriptor's flags MUST be set exactly when a value of the type can hold neither a share, a word nor a function value, in its fields, payloads, nullables, boxes and list elements: such a value is part of no reference cycle, and nothing needs to trace it. Bit 1 MUST be set exactly for a box: an object that stands for a number and has no identity. The other bits of the flags MUST be zero.

#### Scenario: Flags of a leaf, of a holder of shares and of a holder of a closure
- **WHEN** a Rust test lowers a file that constructs a share of each of `struct Leaf { val name: String }`, `struct Node { var next: Rc<Node>? }` and `struct Model { var onChange: (() -> Unit)? }`, and reads their descriptors
- **THEN** the flags are 1, 0 and 0, and the trace entries are null, `main#trace(main::Node)` and null

#### Scenario: Flags of a holder of a word
- **WHEN** a Rust test lowers a file that constructs a share of `struct Slot { var value: Any? }`, and reads its descriptor and the runtime's descriptor of `Double` boxes
- **THEN** the flags of `main::Slot` are 0 and its trace entry is `main#trace(main::Slot)`, and the flags of the box descriptor are 3

### Requirement: A Unit Defines the Descriptors Its Code Needs
Each code unit MUST define one descriptor, named `<unit>#type(<type>)`, per type it constructs a share of, tests a word for, keeps or remembers, with the entries its own code needs: the drop, trace and equality entries of a share's contents, the drop and equality entries of a slot's type, and none for a type it only tests for. A unit that only passes, clones or drops shares of a type MUST define no descriptor of it and no glue of its contents.

#### Scenario: A unit that only drops a share has no glue for its contents
- **WHEN** `lib/user.prism` declares `public struct User { val name: String }` and `public fun make(): Rc<User> = Rc(User("a" + "b"))`, and `app/main.prism` imports `/lib/user` and declares `fun main() { val u = make(); val v = u.clone(); println(v.name) }`
- **THEN** `prism run --check-allocations app/main.prism` prints `ab` and exits with status 0, `prism dump-clif lib/user.prism` prints `lib/user#drop(lib/user::User)`, and `prism dump-clif app/main.prism` prints no function `app/main#drop(lib/user::User)` and names no data `app/main#type(lib/user::User)`

#### Scenario: A unit that only tests for a share
- **WHEN** `struct Todo { val title: String }` and `fun isTodo(x: &Any): Boolean = x is Rc<Todo>` are declared, with no construction of a `Todo`, and a Rust test lowers the file and reads the data `main#type(main::Todo)`
- **THEN** it has the size 32, the name and the fingerprint of `main::Todo`, and null drop, trace and equality entries, and the unit has no function `main#drop(main::Todo)` and no `main#equals(main::Todo)`

### Requirement: Trace Glue Enumerates the Shares a Value Holds
The trace entry of a type that can hold a share or a word, and of no other type, MUST be the glue `<unit>#trace(<type>)`, taking a value's address, a visitor and a context word. It MUST call the visitor once with each share that is not `null` and each word that is a reference, in the order drop glue reaches them: fields, the current variant's payloads, a present nullable, a box's contents, a list's elements. It MUST NOT enter the object a reference refers to, nor a function value's environment.

#### Scenario: Trace glue in the IR dump
- **WHEN** `struct Leaf { val name: String }`, `struct Node { var next: Rc<Node>?, val items: List<Rc<Leaf>>, val name: String }`, `fun leaf(): Rc<Leaf> = Rc(Leaf("l"))` and `fun node(): Rc<Node> = Rc(Node(null, listOf(), "n"))` are declared and `prism dump-clif main.prism` runs
- **THEN** after the file's functions it prints `function main#trace(main::Node)`, which calls its visitor on a path taken only when `next` is not 0 and in a loop over the elements of `items`, and it prints no `main#trace(main::Leaf)`

#### Scenario: Tracing visits each share once
- **WHEN** a Rust test compiles the declarations of "Trace glue in the IR dump" with `fun build(): Rc<Node> = Rc(Node(node(), listOf(leaf(), leaf()), "n"))`, calls `build`, and calls the trace entry of the result's descriptor on the result with a visitor that records its arguments
- **THEN** the visitor is called three times with the context it was given: with the share in `next`, then with the two elements of `items` in order

#### Scenario: Tracing visits words that are references
- **WHEN** a Rust test compiles `struct Slot { val a: Any, val b: Any?, val c: Any, val d: List<Any> }` and `fun build(t: Rc<Int>): Rc<Slot> = Rc(Slot(true, null, 1.5, listOf('x', t)))`, calls `build` with a share, and calls the trace entry of the result's descriptor on the result with a visitor that records its arguments
- **THEN** the visitor is called twice: with the box of `c`, then with the share that is the second element of `d`; it is never called with an immediate or with 0

### Requirement: The Runtime Table Gives Foreign Code the Object Entry Points
`prism_rt_runtime_table` MUST return the runtime table: a `#[repr(C)]` struct that starts with its version and the object layout's version, followed by C function pointers that are only ever appended, each append raising the version: `allocate` (descriptor, site), `retain`, `release`, and `hold` and `unhold` (reference, label). Each MUST have the effect of the object entry point it stands for, `hold` that of a retain and `unhold` that of a release.

#### Scenario: An object made and released through the table
- **WHEN** a Rust test of the runtime takes the table, allocates an object whose descriptor has a recording drop entry through `allocate` with a null site, calls `retain`, `hold` with the label `demo::Handle`, `release` and `unhold` with the same label, and then `release`
- **THEN** the table's version is 1 and its object layout's version is 2, the drop entry runs once, during the last call, and under the allocation check no allocation is live
