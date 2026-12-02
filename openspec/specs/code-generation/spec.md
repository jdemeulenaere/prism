# Code Generation Specification

## Purpose

The code generation specification defines the Tier 1 backend: how the elaborated MIR of each file is compiled into native code in memory, which constructs the backend compiles today and how it rejects the others, how generated functions are named and called, and how values are represented. What a running program does is the `execution` spec's.

## Requirements

### Requirement: Tier 1 Compiles Elaborated MIR in Memory
`prism run` MUST compile the elaborated MIR of every file of the program into native code in the memory of the `prism` process, or load that code from the build cache (the `build-cache` spec), without invoking any external program such as a linker or an assembler. Every body MUST be compiled, closure bodies included, except generic bodies and the closures inside them, which are compiled only as the instances the program calls.

#### Scenario: Running a scalar program
- **WHEN** `fun square(x: Int): Int = x * x` and `fun main() { println(square(7)) }` are declared in `main.prism` and `prism run main.prism` runs
- **THEN** it prints `49` and exits with status 0, and no other process is started

#### Scenario: An uncalled generic function is not compiled
- **WHEN** `fun <T> keep(x: T): T = x` and `fun main() { println(1) }` are declared and `prism run main.prism` runs
- **THEN** it prints `1` and exits with status 0

#### Scenario: A called generic function is compiled per instance
- **WHEN** `fun <T> keep(x: T): T = x` and `fun main() { println(keep(1)); println(keep(true)) }` are declared and `prism run main.prism` runs
- **THEN** it prints `1` and `true` and exits with status 0

#### Scenario: A closure is compiled
- **WHEN** `fun twice(f: (Int) -> Int, x: Int): Int = f(f(x))` and `fun main() { println(twice({ n -> n * 3 }, 2)) }` are declared and `prism run main.prism` runs
- **THEN** it prints `18` and exits with status 0

#### Scenario: A warm run starts no compilation
- **WHEN** `prism run main.prism` runs twice, with the cache enabled, on the program that calls `keep(1)` and `keep(true)`
- **THEN** the second run prints `1` and `true` and compiles no function, every unit and instance being loaded from the cache

### Requirement: One Code Unit per File
Each file MUST be compiled into its own code unit from its own elaborated MIR alone. A code unit MUST refer to the functions and top-level values of other files only by their symbols, so that its code does not depend on how those files are compiled.

#### Scenario: Compiling independent source files
- **WHEN** a program has an entry file `app/main.prism` importing `/lib/math`
- **THEN** each of the two files is code-generated as a standalone unit, and `prism dump-clif app/main.prism` names the functions of `lib/math` only by their symbols

### Requirement: Symbols Derive from Declaration Paths
Every compiled function of a declaration MUST have a symbol derived from its declaration's identity alone: `<module>::<name>` for a function, `<module>::<receiver>.<name>` for an extension without a context, where the receiver is written as the ABI writes its type constructor, `<function symbol>#default(<parameter>)` for a default value's generator, and `<module>::<name>#init` and `<module>::<name>#get` for a top-level `val`'s initializer and accessor. Symbols MUST be unique in a program.

#### Scenario: Symbols of a file
- **WHEN** `lib/math.prism`, in package `lib`, declares `public fun Int.double(): Int = this * 2`, `public fun scale(a: Int, b: Int = 2): Int = a * b` and `public val BASE: Int = 3`
- **THEN** `prism dump-clif lib/math.prism` prints the functions `lib/math::Int.double`, `lib/math::scale`, `lib/math::scale#default(b)`, `lib/math::BASE#init` and `lib/math::BASE#get`

### Requirement: Extensions With a Context Have Their Own Symbols
An extension with a context parameter MUST have the symbol `<module>::<receiver>.<name>#context(<context>)`, the receiver and the context type written as the ABI writes their type constructors, so extensions differing only by context have distinct symbols; its default generators MUST append `#default(<parameter>)` to it.

#### Scenario: Symbols of extensions differing by context
- **WHEN** `lib/layout.prism`, in package `lib`, declares `public struct Modifier : Copy { val fraction: Double }`, `public struct RowScope : Copy {}`, `public struct ColumnScope : Copy {}`, `context(scope: RowScope) public fun Modifier.weight(w: Double, fill: Bool = true): Modifier = Modifier(w)` and `context(scope: ColumnScope) public fun Modifier.weight(w: Double): Modifier = Modifier(w)`
- **THEN** `prism dump-clif lib/layout.prism` prints the functions `lib/layout::lib/layout.Modifier.weight#context(lib/layout.RowScope)`, `lib/layout::lib/layout.Modifier.weight#context(lib/layout.RowScope)#default(fill)` and `lib/layout::lib/layout.Modifier.weight#context(lib/layout.ColumnScope)`, the receiver and the context written as the ABI writes their type constructors

### Requirement: Glue Has No Function Table Slot
Drop, clone, equality, index-of and trace glue MUST have no slot in the function table: each is local to the code unit that generates it and named `<unit>#drop(<type>)`, `<unit>#clone(<type>)`, `<unit>#equals(<type>)`, `<unit>#indexOf(<type>)` or `<unit>#trace(<type>)` after that unit's name and the type it handles. A file's unit is named by its module, and an instance's unit by the instance's symbol.

#### Scenario: Glue of one type in two files
- **WHEN** `lib/user.prism` declares `public struct User { val name: String }` and `public fun drop(u: User): Unit {}`, and `app/main.prism` imports `/lib/user` and declares `fun keep(u: User) {}` and `fun main() { drop(User("a")); keep(User("b")) }`
- **THEN** `prism run --check-allocations app/main.prism` exits with status 0, and `prism dump-clif` of each file prints its own drop glue of `lib/user::User`, `lib/user#drop(lib/user::User)` and `app/main#drop(lib/user::User)`

#### Scenario: Glue of an instance
- **WHEN** `struct User : Clone { val name: String }`, `fun <T> discard(x: T) {}` and `fun <T : Clone> copy(x: &T): T = x.clone()` are declared and `fun main() { discard(User("a")); val u = copy(&User("b")); println(1) }` runs
- **THEN** `prism run --check-allocations main.prism` prints `1` and exits with status 0, and `prism dump-clif --instances main.prism` prints `main::discard<main::User>#drop(main::User)` after `main::discard<main::User>`, and `main::copy<main::User>#clone(main::User)` after `main::copy<main::User>`

### Requirement: Calls Go Through the Function Table
Every call of a top-level function, extension, default value generator or top-level `val` accessor, in the same file or another, other than a call of an external function ("External Functions Are Called by Symbol"), MUST load its target from the callee's slot in the program's function table and call it indirectly. A slot MUST keep its address for the life of the program, and a slot whose function is not linked MUST hold a stub that ends the program with a runtime error. No call MUST be inlined.

#### Scenario: Calls within and across files are indirect
- **WHEN** `app/main.prism` imports `/lib/math`, which declares `public fun twice(n: Int): Int = n * 2`, and declares `fun helper(): Int = 1` and `fun main() { println(twice(helper())) }`
- **THEN** `prism dump-clif app/main.prism` shows each of the two calls in `main` as a load from the callee's slot followed by an indirect call, and `prism run app/main.prism` prints `2`

#### Scenario: Recursive calls
- **WHEN** `fun fact(n: Long): Long = if (n <= 1) 1 else n * fact(n - 1)` and `fun main() { println(fact(20)) }` run
- **THEN** the program prints `2432902008176640000`

### Requirement: Slot References Are Resolved When Code Is Finalized
Code MUST name a slot only by its symbol, and the linker MUST resolve each slot reference to the address of the slot that the table maps the symbol to when the code is finalized. Under `prism run --watch`, a symbol MAY be mapped to a new slot when its code's contract changes (`hot-reload`). Code finalized before then MUST keep calling the old slot.

#### Scenario: A repointed slot keeps its address
- **WHEN** a Rust test links a program defining `main::value`, records the address of its slot, and links a reload defining `main::value` again with the same signature
- **THEN** the table maps `main::value` to the same slot address, and the slot holds the reload's code

### Requirement: Scalar Values Are Represented Natively
A `Byte`, a `Short`, an `Int` and a `Long` MUST be integers of 8, 16, 32 and 64 bits, a `Float` and a `Double` IEEE 754 floats of 32 and 64 bits, a `Boolean` a byte holding 0 or 1, a `Char` a 32-bit integer holding one UTF-16 unit, zero-extended, and a reference a pointer. `Unit` and `Nothing` MUST have no representation: a `Unit` parameter or result is left out of a function's signature, and a function returning `Nothing` has no result. Functions MUST use the host platform's C calling convention.

#### Scenario: Signatures of scalar functions
- **WHEN** `fun f(n: Int, b: Bool, c: Char, d: Double, r: &Int): Double = d` and `fun g(n: Int) {}` are declared and `prism dump-clif main.prism` runs
- **THEN** `f` takes a 32-bit integer, an 8-bit integer, a 32-bit integer, a 64-bit float and a pointer and returns a 64-bit float, and `g` takes a 32-bit integer and returns nothing

#### Scenario: Signatures over every number type
- **WHEN** `fun h(b: Byte, s: Short, l: Long, x: Float): Long = l` is declared and `prism dump-clif main.prism` runs
- **THEN** `h` takes an 8-bit, a 16-bit and a 64-bit integer and a 32-bit float, and returns a 64-bit integer

### Requirement: References to Scalars
A shared or mutable reference whose referent the backend supports MUST point at the borrowed place itself: borrowing a local MUST keep that local in memory for as long as its storage lives and give its address, and reading or writing through a reference MUST read or write the referent.

#### Scenario: Writing through a mutable reference
- **WHEN** `fun bump(r: &mut Int) { *r = r + 1 }` is declared and `fun main() { var n = 1; bump(&mut n); bump(&mut n); println(n) }` runs
- **THEN** the program prints `3`

#### Scenario: Default value reading an earlier argument
- **WHEN** `fun f(a: Int, b: Int = a + 1): Int = a * b` is declared and `fun main() { println(f(3)); println(f(3, 5)) }` runs
- **THEN** the program prints `12` and then `15`

### Requirement: Borrowing a Value Without a Representation Needs No Storage
A borrow of a place whose type has no representation (`Unit`, `Nothing`) MUST be the non-null address 1, the dangling address of a one-byte alignment, for explicit and implicit borrows, mutable borrows, captures by reference and element borrows alike. Nothing MUST read or write through it, and a nullable borrow of such a place MUST be non-null.

#### Scenario: Borrowing a Unit value
- **WHEN** `fun f() {}`, `fun <T> count(v: &T): Int = 1` and `fun <T> set(v: &mut T, w: T) { *v = w }` are declared and `fun main() { var u: Unit = f(); println(count(u)); println(count(&u)); set(&mut u, f()) }` runs with `--check-allocations`
- **THEN** it prints `1` and `1`, writes nothing to stderr and exits with status 0

#### Scenario: A closure captures a Unit local by reference
- **WHEN** `fun f() {}` is declared and `fun main() { var u: Unit = f(); val same = { -> println(u == f()) }; same(); val reset = { -> u = f() }; reset(); val again = { -> println(u == f()) }; again() }` runs with `--check-allocations`
- **THEN** it prints `true` twice, writes nothing to stderr and exits with status 0

#### Scenario: Borrowed Unit values compare and clone
- **WHEN** `fun f() {}`, `fun same(a: &Unit, b: &Unit): Bool = a == b`, `fun has(a: &Unit?): Bool = a != null` and `fun <T : Clone> copy(a: &T): T = a.clone()` are declared and `fun main() { val u: Unit = f(); val n: Unit? = u; println(same(u, f())); println(has(n)); println(copy(&u) == u) }` runs with `--check-allocations`
- **THEN** it prints `true` three times, writes nothing to stderr and exits with status 0

#### Scenario: Elements and states of Unit are borrowed
- **WHEN** `fun f() {}` and `fun <T> count(v: &T): Int = 1` are declared and `fun main() { val xs = listOf(f(), f()); for (x in xs) { println(count<Unit>(x)) }; val s = mutableStateOf(f()); println(count<Unit>(s.value)); s.update { u -> println(count<Unit>(u)) } }` runs with `--check-allocations`
- **THEN** it prints `1` four times, writes nothing to stderr and exits with status 0

### Requirement: Structs Are Laid Out Inline
A struct value MUST be stored inline, its fields in its own storage without heap indirection. Its fields MUST be placed in order of decreasing alignment, fields of equal alignment in declaration order, each at the next multiple of its alignment; the struct's alignment MUST be its largest field's (1 without fields) and its size the end of its last field rounded up to that alignment.

#### Scenario: Value struct definition
- **WHEN** `struct Point { val x: Double, val y: Double }` is declared and used in `fun main() { val p = Point(1.0, 2.0); println(p.y) }`
- **THEN** `prism dump-layout main.prism` shows `Point` with size 16 and alignment 8, `x` at offset 0 and `y` at offset 8, and `prism run main.prism` prints `2.0`

#### Scenario: Fields ordered by alignment
- **WHEN** `struct S { val a: Bool, val n: Int, val b: Bool }` is declared
- **THEN** `prism dump-layout` shows `S` with size 8, `n` at offset 0, `a` at 4 and `b` at 5

#### Scenario: Fields of every width
- **WHEN** `struct T { val a: Int, val l: Long, val b: Byte, val s: Short, val x: Float }` is declared
- **THEN** `prism dump-layout` shows `T` with size 24 and alignment 8, `l` at offset 0, `a` at 8, `x` at 12, `s` at 16 and `b` at 18

### Requirement: Enums Are Laid Out as a Tag and Payloads
An enum value MUST store its variant's index, in declaration order, in the smallest unsigned integer of 8, 16 or 32 bits that numbers every variant, at offset 0, followed by the variant's payload, laid out as a struct's fields are, starting after the tag. All variants MUST share the storage after the tag; the enum's size MUST be its largest variant's end rounded up to its alignment.

#### Scenario: Payload-free enum
- **WHEN** `enum Color { Red, Green, Blue }` is declared
- **THEN** `prism dump-layout` shows `Color` with size 1, alignment 1 and an 8-bit tag at offset 0

#### Scenario: Recursive enum with Heap indirection
- **WHEN** `enum Expr { Literal(Int), Add(Heap<Expr>, Heap<Expr>) }` is declared
- **THEN** `prism dump-layout` shows a finite layout for `Expr`: size 24, an 8-bit tag at offset 0, the payload of `Literal` at 4, and the payloads of `Add` at 8 and 16

#### Scenario: A small payload follows the tag
- **WHEN** `enum Flag { On(Bool), Off }` is declared
- **THEN** `prism dump-layout` shows `Flag` with size 2, its tag at offset 0 and the payload of `On` at 1

### Requirement: Nullables Are Laid Out With a Tag or as a Null Pointer
A `T?` MUST be laid out as an 8-bit tag at offset 0, 0 for `null` and 1 otherwise, followed by `T` at the next multiple of its alignment, except that `(&T)?`, `(&mut T)?` and `Heap<T>?` MUST be a single pointer whose value is 0 exactly when it is `null`.

#### Scenario: A nullable integer
- **WHEN** a body holds a value of type `Int?`
- **THEN** `prism dump-layout` shows `Int?` with size 8, its tag at offset 0 and its payload at 4

#### Scenario: An optional borrow is one pointer
- **WHEN** `struct Point : Copy { val x: Int }` is declared and a function takes `a: (&Point)?` and `b: (&mut Point)?`
- **THEN** `prism dump-layout` shows both nullable types with the size and alignment of a pointer and no tag

### Requirement: Instances of Generic Types Are Laid Out by Substitution
A generic struct or enum used at concrete type arguments outside a generic body MUST be laid out as its declaration with the arguments substituted for its type parameters, and values of it MUST be compiled like those of any struct or enum.

#### Scenario: A generic struct at concrete types
- **WHEN** `struct Pair<A, B>(val a: A, val b: B)` is declared and `fun main() { val p = Pair(1, true); println(p.b) }` runs
- **THEN** `prism dump-layout main.prism` shows `Pair<Int, Boolean>` with size 8, `a` at 0 and `b` at 4, and the program prints `true`

### Requirement: Layouts of Types From Modules Not Imported
A file MUST lay out every value it can hold, including values of private types and of types defined in modules it does not import, from its own declarations and the ABIs of its direct imports alone.

#### Scenario: A type reached through an imported struct
- **WHEN** `geo/core.prism` declares `public struct Vec : Copy { val x: Int }`, `geo/shapes.prism` imports `/geo/core` and declares `public struct Circle : Copy { val center: Vec, val r: Int }`, `public fun unit(): Circle = Circle(Vec(3), 1)` and `public fun norm(v: Vec): Int = v.x`, and `app/main.prism` imports only `/geo/shapes` and declares `fun main() { val c = unit(); val d = c; println(d.r); println(norm(c.center)) }`
- **THEN** `prism run app/main.prism` prints `1` and then `3`, and `prism dump-layout app/main.prism` shows `geo/shapes::Circle` with size 8

#### Scenario: A private field type
- **WHEN** `lib/a.prism` declares `struct Secret : Copy { val k: Int }`, `public struct Outer : Copy { val s: Secret, val n: Int }` and `public fun make(): Outer = Outer(Secret(1), 2)`, and `app/main.prism` imports `/lib/a` and declares `fun main() { val o = make(); println(o.n) }`
- **THEN** `prism run app/main.prism` prints `2`

### Requirement: Aggregates Are Passed by Address
A parameter whose type is a struct, an enum or a nullable laid out with a tag MUST be passed as the address of memory the caller owns for the duration of the call, and such a result MUST be written to memory whose address the caller passes before the other arguments. A `String` and a `String?` MUST be passed and returned as one pointer. A function's machine signature MUST NOT depend on the layout of any type.

#### Scenario: Signature of a function over structs
- **WHEN** `struct Point : Copy { val x: Int, val y: Int }` and `fun f(p: Point, n: Int): Point = p` are declared and `prism dump-clif main.prism` runs
- **THEN** `f` takes three machine values, the result's address, the address of `p` and the 32-bit `n`, and returns nothing

#### Scenario: A field added keeps the signature
- **WHEN** `Point` of that file gains a field `val z: Int`
- **THEN** `prism dump-clif main.prism` shows the same signature for `f`

#### Scenario: Signature of a function over strings
- **WHEN** `fun greet(name: String, n: Int): String = name` is declared and `prism dump-clif main.prism` runs
- **THEN** `greet` takes two machine values, the reference `name` and the 32-bit `n`, and returns a pointer

### Requirement: Top-Level Values Have Storage and an Accessor
Each top-level `val` MUST have storage and an initialization state that belong to the program ("Top-Level Storage Belongs to the Program"), and an accessor, compiled in its file's code unit, that initializes the storage on its first call, as the `execution` spec defines, and returns its address. A read of a top-level `val`, in its own file or another, MUST call the accessor through the function table.

#### Scenario: Reading an imported top-level value
- **WHEN** `lib/config.prism` declares `public val LIMIT: Int = 10`, and `app/main.prism` imports `/lib/config` and declares `fun main() { println(LIMIT + 1) }`
- **THEN** `prism run app/main.prism` prints `11`

### Requirement: Top-Level Storage Belongs to the Program
The linker MUST allocate the storage and initialization state of each top-level `val` in the program's value table, keyed by the value's symbol and value key (`hot-reload`). The value's file's code unit MUST import them as the data symbols `<module>::<name>#storage` and `<module>::<name>#state`.

#### Scenario: Storage is imported by the unit
- **WHEN** `prism dump-clif lib/config.prism` runs on `public val LIMIT: Int = 10`
- **THEN** the accessor `lib/config::LIMIT#get` addresses `lib/config::LIMIT#storage` and `lib/config::LIMIT#state` as imported data symbols

### Requirement: Cranelift IR Dump
`prism dump-clif <file.prism>` MUST print, as deterministic text, the Cranelift IR of each function the backend generates for the file, in body order, followed by the file's glue in order of names, each headed by its symbol. Like `prism dump-mir --composed`, it MUST compile the file alone, against its direct imports' ABIs, so it prints no instance. When the file has errors of any stage, including `E6001`, it MUST report them, print no IR, and exit with a failure status.

#### Scenario: Dumping a file's IR
- **WHEN** `prism dump-clif main.prism` runs twice on a file that `prism run` accepts
- **THEN** it prints the same text both times and exits with status 0

#### Scenario: Dumping a file the backend rejects
- **WHEN** `prism dump-clif main.prism` runs on a file holding `fun first(w: Widget): Int = 1`, with no declaration of `Widget`
- **THEN** it reports `E6001`, prints no IR, and exits with a failure status

### Requirement: Layout Dump
`prism dump-layout <file.prism>` MUST print, as deterministic text, the layout of each struct and enum the file declares, in declaration order, then of every other struct, enum, nullable and list type that a compiled body of the file holds, by rendered name: size, alignment, and the offset of every field, tag and payload. A type without a layout yet MUST be listed with the construct it waits for. With type or borrow errors it MUST report them, print nothing and exit with a failure status.

#### Scenario: Dumping a file's layouts
- **WHEN** `prism dump-layout main.prism` runs twice on a file that `prism check` accepts
- **THEN** it prints the same text both times and exits with status 0

#### Scenario: A type without a layout yet
- **WHEN** `prism dump-layout main.prism` runs on a file declaring `struct Task { val run: () -> Unit }`, `struct Box<T>(val v: T)` and `struct Odd { val w: Widget }`, with no declaration of `Widget`
- **THEN** it lists `Task` with size 16 and `run` at offset 0, `Box` as laid out per instance, and `Odd` as having no layout because of values of unknown type `Widget`, and exits with status 0

#### Scenario: Dumping a file with errors
- **WHEN** `prism dump-layout main.prism` runs on `struct P { val x: Int }` and `fun f(): Int = nope`
- **THEN** it reports `E4001`, prints no layout, and exits with a failure status

### Requirement: A String Is One Word
A `String` value MUST be one pointer, never null: the address of the contents of a string object, which hold the text's byte length as 32 bits at offset 0, with bit 31 set when the text holds a lone surrogate, its length in UTF-16 units as 32 bits at offset 4, and its bytes from offset 8. A `String?` MUST be the same pointer, 0 for `null`. Structs, enums and nullables MUST lay out a `String` as a pointer.

#### Scenario: A struct holding a string
- **WHEN** `struct User { val name: String, val age: Int }` is declared and used in `fun main() { val u = User("Ada", 36); println(u.age) }`
- **THEN** `prism dump-layout main.prism` shows `User` with size 16 and alignment 8, `name` at offset 0 and `age` at 8, and `prism run main.prism` prints `36`

#### Scenario: A nullable string
- **WHEN** a body holds a value of type `String?`
- **THEN** `prism dump-layout` shows `String?` with size 8, as a nullable pointer with no tag

### Requirement: Results That Need No Object Allocate Nothing
A string operation whose result is empty MUST give the runtime's static empty string, and one whose result is one of its operands MUST give that operand, shared: neither allocates. Any other result MUST be one object, allocated once, whose size follows from its two lengths.

#### Scenario: An empty concatenation owns nothing
- **WHEN** `fun main() { val s = "" + ""; println(s.length) }` runs
- **THEN** it prints `0` and makes no allocation

#### Scenario: A concatenation with an empty operand shares the other
- **WHEN** `fun main() { val a = 77.toString(); val b = a + ""; val c = "" + b; println(c) }` runs under the allocation check
- **THEN** it prints `77` and makes one allocation, the text of `a`, which is not live afterwards

### Requirement: String Literals Are Static Objects
Each distinct string literal of a file MUST be one static object of its code unit: a header whose count word has the static bit, the two lengths, the bytes and, for text that is not ASCII and over 64 units, its index. Evaluating the literal MUST give that object's reference without allocating, and cloning it MUST allocate nothing. Counting MUST NOT destroy it: its text stays readable whatever references are released.

#### Scenario: Literals do not allocate
- **WHEN** `fun main() { val s = "hi"; val t = s.clone(); println(s); println(t) }` runs
- **THEN** it prints `hi` twice and makes no allocation

#### Scenario: A literal survives unbalanced releases
- **WHEN** a Rust test of the backend compiles `fun text(): String = "static text"`, calls it once, and releases the reference it got 100,000 times
- **THEN** a further call gives the same reference, whose text is `static text`, and the allocation check reports no free

### Requirement: The Runtime Allocates and Frees
Every allocation and every free of a running program MUST go through the runtime's allocation functions, which take the size and the alignment of the memory, both when allocating and when freeing; the object entry points go through them with the size and alignment of the object's type descriptor. Generated code MUST NOT call an allocator of the platform directly. String operations other than building a literal and reading `length` MUST be calls of runtime functions.

#### Scenario: Concatenation calls the runtime
- **WHEN** `fun join(a: &String, b: &String): String = a + b` is declared and `prism dump-clif main.prism` runs
- **THEN** the body of `join` builds its result with a call of a runtime function and calls neither `malloc` nor `free`

### Requirement: Drops Run Drop Glue
Each drop that the elaborated MIR keeps, guarded by a drop flag or not, MUST run the drop glue of the dropped place's type on that place. A type that owns no storage (no `String`, `Heap<T>` or function value in it, through any field, payload or nullable) and reaches no drop hook through its own definition, fields, payloads or nullables MUST have no drop glue: its drops MUST run no code.

#### Scenario: A non-Copy struct is moved and dropped
- **WHEN** `struct Counter { var n: Int }`, `fun take(c: Counter): Int = c.n` and `fun flag(): Bool = false` are declared and `fun main() { val c = Counter(4); if (flag()) println(take(c)); println(1) }` runs
- **THEN** the program prints `1` and exits with status 0

#### Scenario: Dropping a struct frees its strings
- **WHEN** `struct User { val name: String, val nick: String?, val age: Int }` is declared and `fun main() { val u = User("A" + "da", "a".clone() + "da", 36); println(u.age) }` runs with `--check-allocations`
- **THEN** it prints `36`, reports no live allocation and exits with status 0

#### Scenario: A type of integers with a drop hook has drop glue
- **WHEN** `struct Handle { val id: Int }`, `operator mut fun Handle.drop() { println(id) }` and `struct Pair { val a: Handle, val n: Int }` are declared and `fun main() { val p = Pair(Handle(4), 1) }` runs
- **THEN** it prints `4`: `Pair` owns no storage but reaches a drop hook, so its drops run glue

### Requirement: Drop Glue Drops Each Owned Part
Dropping a `String` MUST release its reference, which frees the string object when it was the last. Dropping a struct or enum with a drop hook MUST first call the hook with the value's address. Dropping a struct MUST then drop its fields in declaration order, dropping an enum the payloads of its current variant in order, and dropping a nullable its payload when it is not `null`. A field or payload whose type owns no storage and reaches no drop hook MUST be skipped.

#### Scenario: Dropping an enum drops its current variant
- **WHEN** `enum Message { Text(String, Int), Empty }` is declared and `fun main() { val a = Message.Text(1.toString(), 2); val b = Message.Empty; println(1) }` runs with `--check-allocations`
- **THEN** it prints `1`, reports no live allocation and exits with status 0

#### Scenario: The hook runs before the parts are dropped
- **WHEN** `struct Inner { val name: String }`, `operator mut fun Inner.drop() { println("inner") }`, `struct Outer { val inner: Inner, val label: String }` and `operator mut fun Outer.drop() { println("outer " + inner.name) }` are declared and `fun main() { val o = Outer(Inner(1.toString()), 2.toString()) }` runs with `--check-allocations`
- **THEN** it prints `outer 1` and `inner`, reports no live allocation and exits with status 0

### Requirement: Clone Glue Builds Independent Values
The built-in `clone()` of a value whose type owns storage or reaches a clone hook MUST run its type's clone glue: a `String` is shared, one more reference to the same object and no allocation; a type with a clone hook gets the hook's result, called on the source; any other struct a clone of each field in declaration order, an enum of its current variant's payloads, a nullable `null` or a clone of its payload. Parts owning no storage and reaching no clone hook MUST be copied bitwise.

#### Scenario: Cloning a struct of strings
- **WHEN** `struct User : Clone { val name: String, val id: Int }` is declared and `fun main() { val a = User(7.toString(), 7); val b = a.clone(); println(b.name); println(a.name) }` runs with `--check-allocations`
- **THEN** it prints `7` twice, reports no live allocation and exits with status 0

#### Scenario: A clone hook replaces the field-wise clone
- **WHEN** `struct Tag : Clone { val name: String, val id: Int }`, `operator fun Tag.clone(): Tag = Tag("copy of " + name, id + 1)` and `struct Labeled : Clone { val tag: Tag, val n: Int }` are declared and `fun main() { val a = Labeled(Tag(1.toString(), 1), 5); val b = a.clone(); println(b.tag.name); println(b.tag.id); println(b.n) }` runs with `--check-allocations`
- **THEN** it prints `copy of 1`, `2` and `5`, reports no live allocation and exits with status 0

### Requirement: Glue Calls Hooks Through the Function Table
Drop and clone glue MUST call a type's hook as a call of a Prism function: through the slot of the hook's symbol, an extension's (`main::main.Session.drop`, its receiver named with its module) or, for a generic type, an instance's (`main::main.Owned.clone<String>`), never directly, whether the glue belongs to the type's own unit, an importer's or an instance's. Glue MUST run no user code other than hooks.

#### Scenario: Drop glue calls the hook through its slot
- **WHEN** `prism dump-clif main.prism` runs on a file declaring `struct Session { val id: Int, val name: String }`, `operator mut fun Session.drop() {}` and `fun f(s: Session) {}`
- **THEN** it prints `function main#drop(main::Session)`, which loads the slot of `main::main.Session.drop` and calls it with the value's address before calling the runtime's string drop for `name`, and `f` calls `main#drop(main::Session)` directly

#### Scenario: An importer's glue calls the hook of an imported type
- **WHEN** `lib/net.prism` declares `public struct Session(val id: Int)` and `operator mut fun Session.drop() {}`, and `app/main.prism` imports `/lib/net` and declares `fun f(s: Session) {}`
- **THEN** `prism dump-clif app/main.prism` prints `app/main#drop(lib/net::Session)`, which calls `lib/net::lib/net.Session.drop` through its slot

#### Scenario: Clone glue calls a generic type's clone hook instance
- **WHEN** a file declares `struct Owned<T> : Clone { val v: T }`, `operator fun <T : Clone> Owned<T>.clone(): Owned<T> = Owned(v.clone())` and `fun f(o: &Owned<String>): Owned<String> = o.clone()`
- **THEN** `prism dump-clif main.prism` prints `main#clone(main::Owned<String>)`, which calls the instance `main::main.Owned.clone<String>` through its slot, and `prism dump-clif --instances main.prism` prints the instance's unit

### Requirement: Glue Is Local to Its Code Unit
Each code unit, a file's or an instance's, MUST generate the drop, clone and equality glue of the types its bodies drop, clone, or compare through boxes, as lists or beyond the inline budget of equality, and the index-of glue of the lists its bodies search, including types of other modules and the types those reach through boxes and lists, and call it directly, not through the function table, so that a unit's code depends only on its own MIR.

#### Scenario: Drop glue in the IR dump
- **WHEN** `prism dump-clif main.prism` runs on a file declaring `struct User { val name: String }` and `fun f(u: User) {}`
- **THEN** after the file's functions it prints the drop glue of `main::User`, headed `function main#drop(main::User)`, and `f` calls it on its argument directly

#### Scenario: Clone glue in the IR dump
- **WHEN** `prism dump-clif main.prism` runs on a file declaring `struct User : Clone { val name: String, val id: Int }` and `fun f(u: &User): User = u.clone()`
- **THEN** after the file's functions it prints the clone glue of `main::User`, headed `function main#clone(main::User)`, which `f` calls

#### Scenario: Glue of an imported recursive type
- **WHEN** `lib/tree.prism` declares `public enum Tree { Leaf, Node(Heap<Tree>, Int, Heap<Tree>) }` and `public fun leaf(): Tree = Tree.Leaf`, and `app/main.prism` imports `/lib/tree` and declares `fun main() { val t = Tree.Node(Heap(leaf()), 1, Heap(leaf())); println(t == t) }`
- **THEN** `prism run --check-allocations app/main.prism` prints `true` and exits with status 0, and `prism dump-clif app/main.prism` prints `app/main#drop(lib/tree::Tree)`, `app/main#drop(Heap<lib/tree::Tree>)` and `app/main#equals(lib/tree::Tree)`

### Requirement: A Box Is a Pointer to an Exactly Sized Allocation
A `Heap<T>` value MUST be a non-null pointer to its contents, held in an allocation of exactly the size and alignment of `T` made through the runtime. Constructing a box MUST evaluate its argument before allocating. A box of a zero-sized `T` MUST allocate nothing and hold a non-null address aligned for `T`. A `Heap<T>?` MUST stay one pointer, `null` being 0.

#### Scenario: Constructing a box allocates its contents' size
- **WHEN** `struct Point : Copy { val x: Int, val y: Int }` and `fun f(p: Point): Heap<Point> = Heap(p)` are declared and `prism dump-clif main.prism` runs
- **THEN** the body of `f` calls the runtime's allocation function with size 8 and alignment 4 and writes `p` into the allocation

#### Scenario: A box of a zero-sized value allocates nothing
- **WHEN** `struct Marker : Copy {}` is declared and `fun main() { val h = Heap(Marker()); val g = h.clone(); println(1) }` runs
- **THEN** it prints `1`, and the program makes no allocation

### Requirement: Box Glue Drops the Contents Before Freeing
Dropping a `Heap<T>` MUST run the drop glue of `T` on its contents when `T` owns storage, and then free the allocation, which MUST be freed exactly once. Unboxing MUST move the contents out and free the allocation without dropping them. Each box type that a unit drops MUST have its own drop glue, named after the box type.

#### Scenario: Box glue in the IR dump
- **WHEN** `prism dump-clif main.prism` runs on a file declaring `enum Expr { Lit(Int), Add(Heap<Expr>, Heap<Expr>) }` and `fun f(e: Expr) {}`
- **THEN** after the file's functions it prints `function main#drop(main::Expr)` and `function main#drop(Heap<main::Expr>)`, each calling the other, and the latter freeing the allocation after the call

#### Scenario: A struct holding a heap value
- **WHEN** `struct Node { val next: Heap<Int>? }`, `fun size(n: &Node): Int = 1` and `fun main() { println(size(Node(Heap(1)))) }` are declared
- **THEN** `prism run --check-allocations main.prism` prints `1` and exits with status 0

### Requirement: Cloning a Box Allocates a New Box
The clone glue of `Heap<T>` MUST allocate a new box and clone the contents into it, by the clone glue of `T` when `T` owns storage and by a bitwise copy otherwise, so that the clone shares no memory with the original.

#### Scenario: Box clone glue in the IR dump
- **WHEN** `prism dump-clif main.prism` runs on a file declaring `fun f(h: &Heap<Int>): Heap<Int> = h.clone()`
- **THEN** it prints `function main#clone(Heap<Int>)`, which `f` calls, and which calls the runtime's allocation function

### Requirement: Boxes of Aggregates Are Compared by Equality Glue
Comparing the contents of two boxes whose contents are a struct, an enum or a nullable of one MUST call the equality glue of the contents' type, a function of its code unit named `<module>#equals(<type>)` that compares two values structurally as `==` does, without comparing addresses. Contents of other types MUST be compared inline.

#### Scenario: Equality glue in the IR dump
- **WHEN** `prism dump-clif main.prism` runs on a file declaring `enum Expr { Lit(Int), Add(Heap<Expr>, Heap<Expr>) }` and `fun same(a: &Expr, b: &Expr): Bool = a == b`
- **THEN** it prints `function main#equals(main::Expr)`, which calls itself for the boxed payloads of `Add`, and `same` compares the variants inline and calls the glue for `Add`'s payloads

### Requirement: Large Aggregates Are Compared by Equality Glue
Each `==` and `!=`, and each equality glue function, MUST expand inline at most 32 comparisons of the struct, enum and nullable parts it compares, counting one for each scalar, string, enum tag, nullable presence and box compared by glue that a part's expansion holds. A part in memory whose expansion does not fit in what remains MUST be compared by calling its equality glue, `<module>#equals(<type>)`, which expands that type's own parts under its own budget.

#### Scenario: A large struct is compared by equality glue
- **WHEN** `prism dump-clif main.prism` runs on a file declaring `struct P : Copy { val a: Int, val b: Int, val c: Int, val d: Int }`, `struct Q : Copy { val a: P, val b: P, val c: P, val d: P }`, `struct R : Copy { val a: Q, val b: Q, val c: Q }` and `fun same(x: R, y: R): Bool = x == y`
- **THEN** `same` calls `main#equals(main::R)`, which compares the fields `a` and `b` inline and calls `main#equals(main::Q)` for `c`, and `main#equals(main::Q)` compares its sixteen `Int`s inline, calling no equality glue

### Requirement: Equality Glue Gives the Full Expansion's Result
Comparing through equality glue MUST give the same result as the full inline expansion: padding, inactive payloads and addresses are never compared. Generating code for equality MUST take time linear in the number of fields and payloads of the types compared.

#### Scenario: Equality of a large aggregate
- **WHEN** a program declares a struct of five structs, each holding two `Copy` structs of two `Int`s, a `String`, an `Int?` and an enum with a `Double` and a struct payload, and prints the comparisons of such values that are equal, that differ in the `Int?` of the first part, in the struct payload, the string, the presence of the `Int?` or the variant of the last part, and of a value holding `NaN` with itself
- **THEN** `prism run --check-allocations` prints `true` for the equal values and for `!=` of the values of different variants, `false` for the others, and exits with status 0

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

### Requirement: Stack Checks Are Reload Points
The stack check on entry to every compiled body and to glue MUST, on its cold path, call the runtime with the stack pointer it compared: a body calls `prism_rt_stack_check_raise` with its unit's location record of its file and its declaration's line and column, glue calls `prism_rt_stack_check_failed`. When the limit held the reload interrupt, that call MUST restore the limit, apply the pending reload and return, and the function MUST continue; otherwise a body's call raises "stack overflow" (or the injected error) at the declaration and never returns, and glue's returns 1 and the program ends. The fast path MUST stay one load, one comparison and one branch.

#### Scenario: The cold path of a stack check
- **WHEN** `prism dump-clif main.prism` runs on `fun helper(): Int = 1` and `fun main() { println(helper()) }`
- **THEN** the entry block of `main::main` loads `prism_rt_stack_limit`, compares the stack pointer with it, and branches to a cold block that calls `prism_rt_stack_check_raise` and jumps back to the body

#### Scenario: An interrupt does not end the program
- **WHEN** a Rust test runs `fun value(): Int = 1` and `fun main() { var n = 0; while (value() == 1) { n += 1 } }`, and stores the reload interrupt into the stack limit with a pending reload that makes `value` return `2`
- **THEN** `main` returns, and the program exits with status 0 and no runtime error

### Requirement: Constructs the Backend Lacks Are Rejected Before Code Generation
Before generating any code, the backend MUST check every body it compiles and report `E6001` (`UnsupportedByBackend`) for the first construct of each body that it does not support, naming the construct. An unsupported parameter or return type MUST be reported at the declaration, anything else at the first statement or terminator using it, in block order. A rejected program MUST NOT run. `prism check` MUST NOT report `E6001`.

#### Scenario: A struct is rejected
- **WHEN** `struct P { val w: Widget }`, with no declaration of `Widget`, and `fun use(p: P): Int = 1` and `fun main() { println(1) }` are declared
- **THEN** `prism check main.prism` passes, and `prism run main.prism` reports `E6001` at the declaration of `use`, naming values of unknown type `Widget`, prints nothing to stdout and exits with status 1

#### Scenario: A recursive enum runs
- **WHEN** `enum Expr { Literal(Int), Add(Heap<Expr>, Heap<Expr>) }` and `fun main() { val e = Expr.Add(Heap(Expr.Literal(1)), Heap(Expr.Literal(2))); println(1) }` are declared
- **THEN** `prism run --check-allocations main.prism` prints `1`, writes nothing to stderr and exits with status 0

#### Scenario: Unsupported constructs in several forms
- **WHEN** a program declares `fun first(w: Widget): Int = 1`, or `fun second(): Int { val g: Gadget? = null; return 1 }`, with no declaration of `Widget` or `Gadget`
- **THEN** `prism run` reports `E6001` naming values of unknown type `Widget` at the declaration of `first`, and `Gadget` at the statement assigning `null`, and runs nothing

#### Scenario: Composables are compiled
- **WHEN** a program's `main` runs `val c: compose () -> Unit = {}`, or the program declares `compose fun Label() {}` and `fun main() { println(1) }`
- **THEN** `prism run` reports no `E6001`, and the second form prints `1`

#### Scenario: One error per body
- **WHEN** `fun f(a: Widget, b: Gadget): Int = 1` and `fun g(c: Widget): Int = 2` are declared, with no declaration of `Widget` or `Gadget`, with a `main` that calls neither
- **THEN** `prism run` reports exactly two `E6001`, one at the declaration of `f`, naming `Widget`, and one at the declaration of `g`

### Requirement: A Template Is One Runtime Call
The backend MUST lower a template rvalue to one call of a runtime function receiving a table of the parts in order and returning the result's reference: text parts as the address, byte length and UTF-16 length of the code unit's literal data, string parts as their references, and scalar parts as their values, a `Char` as its unit. A template MUST NOT call any other string or conversion function of the runtime, and MUST NOT be rejected with `E6001`.

#### Scenario: A template calls the runtime once
- **WHEN** `fun label(n: Int, d: Double, s: &String): String = "Count: $n of $s at $d"` is declared and `prism dump-clif main.prism` runs
- **THEN** the body of `label` calls the runtime's template function once and calls no runtime concatenation or `toString()` function

### Requirement: A Template Allocates Its Result Once
The runtime MUST format a template's scalar parts itself, with the text their built-in `toString()` gives, and MUST build the result with exactly one allocation, the string object, sized exactly for its text; with none when the result is empty, and none when one string part is the whole result, which is then that string, shared.

#### Scenario: A template allocates its result once
- **WHEN** `fun label(n: Int, s: &String): String = "Count: $n, ${n * 2} of $s"` is compiled and called with `7` and a borrowed literal `"x"`, then its result is dropped, under the allocation check
- **THEN** the result is `Count: 7, 14 of x`, exactly one allocation is made, and none is live afterwards
- **WHEN** `fun empty(s: &String): String = "$s$s"` is called with a borrowed empty literal
- **THEN** the result is empty and no allocation is made

#### Scenario: A template of one string shares it
- **WHEN** `fun same(s: &String, e: &String): String = "$e$s$e"` is compiled and called with a string made at run time and a borrowed empty literal, under the allocation check
- **THEN** the result is the string it was given, the same object, and no allocation is made by the call

### Requirement: Instances Are Code Units of Their Own
Each instance of a generic body that a program needs MUST be compiled exactly once per program, into a code unit of its own, built from the instance's MIR alone, and MUST have its own slot in the function table. Every call of an instance, from any file or from another instance, MUST go through that slot, so that no other unit's code depends on a generic body.

#### Scenario: Calls of an instance go through its slot
- **WHEN** `lib/box.prism` declares `public fun <T> keep(x: T): T = x`, and `app/main.prism` imports `/lib/box` and declares `fun main() { println(keep(1)) }`
- **THEN** `prism dump-clif app/main.prism` shows the call in `main` as a load from the slot `lib/box::keep<Int>#slot` followed by an indirect call, and `prism run app/main.prism` prints `1`

#### Scenario: One instance for every caller
- **WHEN** in that workspace `app/other.prism` imports `/lib/box` and declares `public fun other(): Int = keep(2)`, and `app/main.prism` also imports `/app/other` and prints `other()`
- **THEN** `prism dump-clif --instances app/main.prism` prints the function `lib/box::keep<Int>` once, and `prism run app/main.prism` prints `1` and `2`

### Requirement: Instance Code Units Are Dumped on Request
`prism dump-clif --instances <file.prism>` MUST compile the program whose entry is the file and print, as deterministic text, the Cranelift IR of every instance code unit it needs, in order of the instances' symbols, each function headed by its symbol and followed by the unit's glue. When any file of the program has errors of any stage, it MUST report them, print no IR and exit with a failure status.

#### Scenario: Dumping a program's instances
- **WHEN** `prism dump-clif --instances main.prism` runs twice on a program that `prism run` accepts and that calls `fun <T> keep(x: T): T = x` as `keep(1)` and `keep("a")`
- **THEN** it prints the functions `main::keep<Int>` and `main::keep<String>` both times, in that order, and exits with status 0

### Requirement: Instance Symbols Name Their Type Arguments
An instance's symbol MUST be its generic's symbol followed by its type arguments in angle brackets, separated by `, `, with every struct and enum qualified by its module. An instance of a default value's generator MUST be `<instance symbol>#default(<parameter>)`.

#### Scenario: Symbols of instances
- **WHEN** `lib/box.prism` declares `public struct Box<T>(val v: T)`, `public fun <T> keep(x: T): T = x`, `public fun <T> Box<T>.get(): &T = &v` and `public fun <T : Copy> pad(x: T, y: T = x): T = y`, `lib/user.prism` declares `public struct User { val name: String }`, and `app/main.prism` imports both and declares `fun main() { val u = keep(User("a")); println(Box(1).get()); println(pad(2)) }`
- **THEN** `prism dump-clif --instances app/main.prism` prints the functions `lib/box::keep<lib/user::User>`, `lib/box::lib/box.Box.get<Int>`, `lib/box::pad<Int>` and `lib/box::pad<Int>#default(y)`, and `prism run --check-allocations app/main.prism` prints `1` and `2`

### Requirement: The Backend Checks Each Instance
The backend MUST check each instance it compiles as it checks every other body, closures of the instance included, and MUST report an unsupported construct of an instance at its location in the generic's source, once however many instances share it.

#### Scenario: An unsupported construct in a generic body
- **WHEN** `lib/run.prism` declares `public fun <T> later(x: T): Int { val g: Widget? = null; return 1 }`, with no declaration of `Widget`, and `app/main.prism` imports `/lib/run` and declares `fun main() { println(later(1)); println(later(true)) }`
- **THEN** `prism check app/main.prism` passes, and `prism run app/main.prism` reports exactly one `E6001`, at `null` in `lib/run.prism`, naming values of unknown type `Widget`, and runs nothing

### Requirement: Function Values Are a Descriptor and an Environment
A value of a function type, composable or not, MUST be 16 bytes with the alignment of a pointer: the address of its closure's descriptor at offset 0, never null, and at offset 8 its environment word: the address of its environment, null when the closure captures nothing, or the environment itself when it is held inline. It MUST be held, passed and returned in memory like a struct, and a nullable function value MUST be laid out with a tag byte.

#### Scenario: Layout of a struct holding a function value
- **WHEN** `prism dump-layout main.prism` runs on a file declaring `struct Task { val run: () -> Unit, val id: Int }` and `fun later(f: (() -> Unit)?) {}`
- **THEN** it shows `Task` with size 24 and alignment 8, `run` at offset 0 and `id` at 16, and `(() -> Unit)?` with size 24, its tag at offset 0 and its payload at 8

#### Scenario: Signature of a function taking a function value
- **WHEN** `fun call(f: () -> Int): Int = f()` is declared and `prism dump-clif main.prism` runs
- **THEN** `call` takes one machine value, the address of `f`, and returns a 32-bit integer

#### Scenario: An escaping parameter is represented alike
- **WHEN** `fun call(f: escaping () -> Int): Int = f()` is declared and `prism dump-clif main.prism` runs
- **THEN** `call` takes one machine value, the address of `f`, and returns a 32-bit integer

### Requirement: Each Closure Has a Descriptor
Each compiled closure body MUST have one descriptor, static data of its unit named `<closure symbol>#descriptor`, of four words: the address of the slot of the closure's code; the environment's drop entry, `#drop-environment` or null (null for a borrowing closure); and the equality and duplicate entries of keepable closures, or null. Every value the closure builds MUST point at that descriptor.

#### Scenario: Building a closure names its descriptor
- **WHEN** `fun run(f: () -> Int): Int = f()` is declared and `prism dump-clif main.prism` runs on a file holding `fun main() { val a = 1; println(run { a + 1 }) }`
- **THEN** the body of `main` writes the address of the data symbol `main::main#closure0#descriptor` into the closure value it passes to `run`

### Requirement: Closure Code Is a Function With Its Own Slot
Each closure body outside a generic body MUST be compiled as a function of its file's code unit with its own function-table slot, named `<parent symbol>#closure<i>` after the body it is lowered in and its index there. Its signature MUST be its body's, with the environment's address after the result address and before the parameters.

#### Scenario: Closure functions in the IR dump
- **WHEN** `fun run(f: () -> Int): Int = f()` is declared and `prism dump-clif main.prism` runs on a file holding `fun main() { val a = 1; println(run { a + 1 }) }`
- **THEN** it prints the functions `main::run`, `main::main` and `main::main#closure0`, the last taking one pointer and returning a 32-bit integer, and `prism run main.prism` prints `2`

#### Scenario: Symbols of nested and default closures
- **WHEN** `fun run(f: () -> Int): Int = f()` and `fun pick(n: Int, f: () -> Int = { 3 }): Int = n + f()` are declared and `prism dump-clif main.prism` runs on a file holding `fun main() { println(run { run { 1 } }); println(pick(1)) }`
- **THEN** it prints the functions `main::main#closure0`, `main::main#closure0#closure0` and `main::pick#default(f)#closure0`, and `prism run main.prism` prints `1` and then `4`

### Requirement: Calls of Function Values Go Through the Descriptor's Slot
A call of a function value MUST load the slot address from the value's descriptor and the code from that slot, and call it indirectly with the value's environment address, so that a repointed slot is followed by every value built before. No call of a function value MUST be inlined.

#### Scenario: A call of a function value in the IR dump
- **WHEN** `fun call(f: () -> Int): Int = f()` is declared and `prism dump-clif main.prism` runs
- **THEN** the body of `call` loads the descriptor from `f`, the slot address from the descriptor and the code from the slot, and calls it indirectly passing the environment address loaded from `f`

#### Scenario: A repointed closure slot is followed
- **WHEN** a program declares `fun run(f: () -> Int): Int = f()` and `fun main() { println(run { 1 }); println(run { 2 }) }`, and before `main` runs the slot of `main::main#closure0` is pointed at the code of `main::main#closure1`
- **THEN** the program prints `2` twice

### Requirement: Environments of Borrowing Closures Hold Pointers in the Creating Frame
The environment of a closure that captures only by borrow MUST hold the address of each captured place, one pointer per capture in capture order, in stack storage of the function that builds the closure. Building or calling such a closure MUST NOT allocate. A closure that owns any capture MUST NOT keep its environment in the creating frame.

#### Scenario: A writing closure allocates nothing
- **WHEN** `fun repeat(n: Int, f: () -> Unit) { var i = 0; while (i < n) { f(); i += 1 } }` is declared and `prism dump-clif main.prism` runs on a file holding `fun main() { var count = 0; repeat(3) { count += 1 }; println(count) }`
- **THEN** no function of the file calls the runtime's allocation function, and `prism run main.prism` prints `3`

#### Scenario: A closure built in an earlier iteration still runs
- **WHEN** `fun main() { val a = 10; var keep: () -> Int = { 0 }; var i = 0; while (i < 3) { val g = { a + 1 }; if (i == 0) keep = g; i += 1 }; println(keep()) }` runs with `--check-allocations`
- **THEN** it prints `11`, reports no live allocation and exits with status 0: `a` is declared in a block enclosing `keep`'s, so the closure keeps borrowing it

### Requirement: Dropping a Function Value Runs Its Drop Entry
Dropping a function value, alone or as a part of a struct, enum or nullable, MUST run the drop glue of its function type, `<module>#drop(<function type>)`, which MUST call the descriptor's drop entry with the environment's address when the entry is not null and do nothing otherwise.

#### Scenario: Drop glue of a function type in the IR dump
- **WHEN** `prism dump-clif main.prism` runs on a file declaring `struct Task { val run: () -> Int, val name: String }` and `fun f(t: Task) {}`
- **THEN** after the file's functions it prints `function main#drop(() -> Int)` and `function main#drop(main::Task)`, which calls it for `run`

#### Scenario: Dropping a struct holding a function value
- **WHEN** `struct Task { val run: () -> Int, val name: String }` is declared and `fun main() { val t = Task({ 7 }, "a" + "b"); println(t.run()); println(t.name) }` runs with `--check-allocations`
- **THEN** it prints `7` and then `ab`, reports no live allocation and exits with status 0

### Requirement: Closures of Instances Are Compiled in the Instance's Unit
The closures lowered inside a generic body MUST be compiled as part of each instance of that body, in the instance's code unit, each with its own slot and named `<instance symbol>#closure<i>`.

#### Scenario: A closure in an instance
- **WHEN** `fun run(g: () -> Int): Int = g()` and `fun <T : Copy> count(x: T, f: (T) -> Int): Int = run { f(x) + 1 }` are declared and `prism dump-clif --instances main.prism` runs on a file holding `fun main() { println(count(2) { n -> n * 10 }) }`
- **THEN** it prints the functions `main::count<Int>` and `main::count<Int>#closure0`, and `prism run main.prism` prints `21`

### Requirement: Owned Environments Are One Allocation
A closure that owns at least one capture, unless its environment is held inline, MUST allocate its environment once where it is built, with exactly the size and alignment of the environment's layout: each owned capture by value and each borrowed capture as a pointer, laid out like a struct's fields. Calling the closure MUST NOT allocate.

#### Scenario: An owning closure allocates once
- **WHEN** `fun make(s: String, n: Int): () -> Int = { s.length + n }` is declared and `prism dump-clif main.prism` runs on a file holding it and `fun main() { val g = make("abc", 1); println(g() + g()) }`
- **THEN** the body of `make` calls the runtime's allocation function once and `main::make#closure0` calls none, and `prism run --check-allocations main.prism` prints `8`, reports no live allocation and exits with status 0: a string is one word, so the string and the `Int` take two words, which are not held inline

### Requirement: Owned Environments Are Freed by Their Drop Function
Each closure with an environment that is allocated, or held inline with a capture needing a drop, MUST have a function `<closure symbol>#drop-environment` in its code unit, named by its descriptor's drop entry, that drops each owned capture needing a drop, in capture order, and then frees the environment when it is allocated. Dropping the function value MUST run it exactly once.

#### Scenario: The environment's drop function in the IR dump
- **WHEN** `fun make(s: String, n: Int): () -> Int = { s.length + n }` is declared and `prism dump-clif main.prism` runs
- **THEN** it prints the function `main::make#closure0#drop-environment`, which drops a `String` and calls the runtime's free function, and the data `main::make#closure0#descriptor` names it as its drop entry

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

### Requirement: Compiled Units Are Relocatable Artifacts
The backend MUST compile each file's and each instance's code unit into an artifact of machine code, data objects and relocations that name their targets by symbol, and MUST define every unit of a load from its artifact, whether it was just compiled or read from the build cache, so that cached code is linked exactly as fresh code is.

#### Scenario: Cached units run as fresh ones
- **WHEN** a program whose files and instances hold string literals, top-level values, drop glue and calls between files is run twice with `prism run --check-allocations` and the cache enabled
- **THEN** the second run loads every unit from the cache, and both runs print the same output, report no leak and exit with status 0

#### Scenario: Dumps never read the cache
- **WHEN** `prism dump-clif app/main.prism` runs before and after `prism run app/main.prism` fills the cache
- **THEN** it prints the same text both times

### Requirement: External Functions Are Called by Symbol
A call of an `external fun` MUST be a direct call of the imported symbol named like the function, with the platform's C calling convention and the machine signature the same Prism signature has: scalar parameters by value, every other parameter as an address, a result held in memory through an address passed first, and no result for `Unit` and `Nothing`. An external MUST have no function-table slot and no code of its own. A hot reload never changes what it calls.

#### Scenario: A direct call of an external
- **WHEN** the unit of `/prism/system` is compiled for a program that calls `exitProcess(1)`
- **THEN** `exitProcess`'s code calls `prism_rt_exit` directly, passing `status` as a 32-bit integer, and the program's function table has no slot named `prism/system::prism_rt_exit`

### Requirement: Externals Match the Runtime
The backend MUST find each external it calls among the runtime's entry points by symbol, and MUST compare the machine signature it derives with the one that entry records: the parameter types, the result type, and whether the function never returns. A missing symbol or any difference MUST be reported as `E6005` (`ExternalMismatch`) at the external's declaration, naming the symbol and both signatures. `prism check` never reports it.

#### Scenario: An external with the wrong signature
- **WHEN** a library test module declares `external fun prism_rt_print_int(value: Double)` and a program calls it
- **THEN** compiling the program reports `E6005`, saying that the runtime's `prism_rt_print_int` takes `i64` where the declaration passes `f64`

#### Scenario: An unknown external symbol
- **WHEN** a library test module declares `external fun prism_rt_missing(): Int` and a program calls it
- **THEN** compiling the program reports `E6005`, saying that the runtime has no entry point `prism_rt_missing`

#### Scenario: An Int where the runtime takes 64 bits
- **WHEN** a library test module declares `external fun prism_rt_print_int(value: Int)` and a program calls it
- **THEN** compiling the program reports `E6005`, saying that the runtime's `prism_rt_print_int` takes `i64` where the declaration passes `i32`

### Requirement: Composables Take the Composer and Change Words
The machine signature of a composable function, and the signature of the code of a composable closure, MUST be that of its declared parameters followed by the composer and its change words, each a 64-bit integer. A call of a composable function value MUST pass the environment, the arguments, the composer and the change words, in that order.

#### Scenario: Signature of a composable
- **WHEN** `compose fun Label(n: Int) {}` is declared and `prism dump-clif main.prism` runs
- **THEN** `main::Label` takes the 32-bit `n` and two 64-bit integers, the composer and one change word

#### Scenario: A call of a composable function value
- **WHEN** `compose fun Column(content: compose () -> Unit) { content() }` is declared and `prism dump-clif main.prism` runs
- **THEN** the call of `content` in `main::Column` passes the environment, then `Column`'s composer and a change word

#### Scenario: Signature of a composable taking a borrow
- **WHEN** `compose fun Show(s: &String, n: Int) {}` is declared and `prism dump-clif main.prism` runs
- **THEN** `main::Show` takes the address of `s`, the 32-bit `n` and two 64-bit integers, the composer and one change word, and no version word

### Requirement: Composer Operations Call the Compose Runtime
Each composer operation of composed MIR MUST be a direct call of the compose runtime entry point that implements it, by symbol, with the machine signature that the runtime's table lists. A value given to a slot MUST be passed by address and moved into the runtime.

#### Scenario: A restart group in the IR dump
- **WHEN** `compose fun Badge(n: Int) { println(n) }` is declared and `prism dump-clif main.prism` runs
- **THEN** `main::Badge` calls `prism_compose_start_restart_group` first and `prism_compose_end_restart_group` before each return

### Requirement: Slot Type Records
Each code unit MUST define one type descriptor per type that its composed MIR keeps or remembers, named `<unit>#type(<type>)`, as that type's slot type record: its size and alignment, the address of its drop glue or null when it needs no drop, the address of its equality glue, its name as the slot dump prints it and its 256-bit type fingerprint. The record of a kept borrow's reference type MUST describe its identity: 16 bytes, no drop glue, and glue comparing both words.

#### Scenario: Records of a unit
- **WHEN** `struct Point : Copy { val x: Int }`, `compose fun Badge(n: Int) {}` and `compose fun P(n: Int) { val p = remember { Point(n) } }` are declared and `prism dump-clif main.prism` runs
- **THEN** it defines the data `main#type(Int)` and `main#type(main::Point)`, once each

#### Scenario: The record of a kept borrow
- **WHEN** `compose fun Show(s: &String) {}` is declared and `prism dump-clif main.prism` runs
- **THEN** it defines the data `main#type(&String)` with the size 16, a null drop entry and an equality entry comparing the two words of its values

### Requirement: Compositions and Scopes Are Library Structs
`Composition` and `RecomposeScope` MUST be laid out as the structs `/prism/compose/runtime` declares, one `Long` field each. Dropping a `Composition` MUST run its drop hook, which disposes the composition, through drop glue like any hooked type, with no special case in the backend.

#### Scenario: Layout of a composition
- **WHEN** `prism dump-layout main.prism` runs on a file declaring `struct Screen { val c: Composition, val s: RecomposeScope }` and `fun f(s: Screen) {}`
- **THEN** it shows `Screen` with size 16 and alignment 8, and `prism/compose/runtime::Composition` and `prism/compose/runtime::RecomposeScope` with size 8, each holding the field it declares

#### Scenario: The drop glue of a composition calls its hook
- **WHEN** `prism dump-clif` runs on `struct Screen { val c: Composition }` and `fun f(s: Screen) {}`
- **THEN** the drop glue of `Screen` calls that of `prism/compose/runtime::Composition`, which calls the hook `prism/compose/runtime::Composition.drop` through its slot, and nothing in the unit calls `prism_compose_dispose` directly

### Requirement: Keepable Closures Compare and Duplicate Their Environments
A closure that captures nothing, or whose captures are pointers, shares, owned `Copy` values and owned strings, MUST have an environment equality entry, comparing two environments' captures in capture order: a pointer by its address, a share by its allocation, and a `Copy` value or a string with `==`. When such a closure's environment is allocated and needs no drop (it owns no share and no string), it MUST also have an environment duplicate entry returning a new allocation holding a copy of the captures. Every other closure MUST have neither.

#### Scenario: Entries of closures
- **WHEN** `fun keep(f: escaping () -> Unit) {}` and `fun main() { val a = 1L; val b = 2L; keep { println(a + b) }; val s = "x" + "y"; keep { println(s) } }` are declared and `prism dump-clif main.prism` runs
- **THEN** it prints `main::main#closure0#equals-environment` and `main::main#closure0#duplicate-environment`, and for `main::main#closure1`, which owns a string, `main::main#closure1#equals-environment` and no duplicate entry

### Requirement: Top-Level Initializers Run as Program Code
The initializer of a top-level value MUST run between a call that marks program code and a call that ends it, so it may create states even when it first runs during a pass.

#### Scenario: A global state first read during composition
- **WHEN** `val Theme: MutableState<Int> = mutableStateOf(3)` and `compose fun C() { println(Theme.value) }` are declared and `fun main() { val c = composition { C() } }` runs with `--check-allocations`
- **THEN** stdout is `3`, and the exit status is 0

### Requirement: UI Entry Points Are Checked Like Runtime Entry Points
The JIT MUST resolve `prism-ui`'s entry points by symbol, as it resolves the runtime's and the compose runtime's. The backend MUST find every external that names one in `prism-ui`'s table, and MUST compare its machine signature with the table's (code-generation, "Externals Match the Runtime").

#### Scenario: A UI entry point declared with the wrong signature
- **WHEN** a library test module declares `private external fun prism_ui_set_enabled(node: Int, enabled: Double)` and a program calls it
- **THEN** compiling the program reports `E6005`, saying that the entry point `prism_ui_set_enabled` takes `i8` where the declaration passes `f64`

### Requirement: Equality Calls a Type's Equality Operator
Where the equality expansion or an equality glue function compares two values of a struct or enum with an `equals` operator, it MUST call that function, through the function table, with the addresses of the two values, instead of expanding its fields or payloads, counting one comparison toward the inline budget. Glue of nullables, boxes, lists, kept values and state records MUST reach it the same way.

#### Scenario: Equality expansion calling equals
- **WHEN** `prism dump-clif main.prism` runs on a file declaring `struct User { val id: Int, val name: String }`, `operator fun User.equals(other: &User): Bool = id == other.id`, `struct Team { val lead: User, val size: Int }` and `fun same(a: &Team, b: &Team): Bool = a == b`
- **THEN** `same` compares `size` inline and calls the function of `User.equals` for `lead`, and no code compares the `name` strings

#### Scenario: List search calling equals
- **WHEN** `prism dump-clif main.prism` runs on a file declaring that `User` and `fun has(xs: &List<User>, u: &User): Bool = xs.contains(u)`
- **THEN** the index-of glue of `List<User>` calls the function of `User.equals` for each element compared

### Requirement: Accesses Live on a Per-Thread Stack
The runtime MUST keep, per thread, a stack of held field accesses, each with its memory's start and size, its kind and its holes (a static table of the guarded fields its value holds through fields and nullables). Beginning an access MUST fail with `field accessed while borrowed`, located at it, when it overlaps a held access, one of them exclusive and outside the other's holes, and push it otherwise. Ending accesses MUST mark them ended and pop ended ones at the top; layouts MUST NOT change.

#### Scenario: Accesses in a Rust test
- **WHEN** a Rust test begins a shared access to 24 bytes at an address, begins a second shared access inside them, then an exclusive access to 8 bytes after them, then restores the depth saved before the first
- **THEN** every begin succeeds, the depth goes from 0 to 3 and back to 0, and an exclusive access inside the first range begun before the restore is refused, which generated code reports as `field accessed while borrowed`

#### Scenario: Writes within a hole of a shared access
- **WHEN** a Rust test begins a shared access to 24 bytes whose holes table names 16 bytes at offset 8, then exclusive accesses to those 16 bytes, to 8 bytes inside them, to the 24 bytes and to their first 8, then, once it ended, an exclusive access to the hole and the shared access after it
- **THEN** the exclusive accesses within the hole succeed and the other two are refused, and the shared access begins beside the exclusive one its hole holds

### Requirement: Accesses Cost Constant Work Per Borrow
Beginning an access MUST cost one call, a scan of the held accesses and one push, and ending an access one call; only an overlap reads a holes table, whose size is fixed by the accessed type. Reads, writes and borrows of `var` fields of `Copy` types MUST make no access call, and code that borrows no guarded field MUST make none but the depth reads around calls whose result holds a reference.

#### Scenario: A loop over a guarded field
- **WHEN** a program declares `struct Bag { var items: List<Int> }` and sums a 1,000-element `bag.items` through a `&Bag` with one `for` loop
- **THEN** the loop begins one access, before its first iteration, and ends it once

### Requirement: A Share Is a Pointer to the Contents of a Counted Allocation
An `Rc<T>` value MUST be a non-null pointer to the contents of one object, made by the runtime where the share is constructed. Reads through a share MUST be those of a box. `Rc<T>?` MUST stay one pointer, `null` being 0. A clone MUST add one reference to the count word in place, with no glue. Dropping a share, a string, an array or the nullable of one MUST subtract one reference from the count word in place while the count stays at least one, and call `prism_rt_object_release` with it otherwise, which destroys the object; `null` owns nothing. A word that is a reference is released the same way after its test.

#### Scenario: Share glue in the IR dump
- **WHEN** `prism dump-clif main.prism` runs on a file declaring `struct Todo { val title: String }` and `fun f(t: Rc<Todo>): Int { val u = t.clone(); return 1 }`
- **THEN** `main::f` adds 65536 to the count word, 16 bytes before the contents, in place, and drops the clone `u` by subtracting it in place, with a call of `prism_rt_object_release` only where the count was one; its parameter is lent and never released; the dump prints no `main#clone(Rc<main::Todo>)`, no `main#drop(Rc<main::Todo>)` and no `main#drop(main::Todo)`

### Requirement: Releasing the Last Share Destroys the Object Through Its Descriptor
Releasing a share MUST subtract one reference and, when the count reaches zero, run the drop entry of the descriptor in the object's header on the contents, when it has one, hooks included, then free the allocation with the size and alignment that descriptor gives, exactly once, whatever type the releasing code knows.

#### Scenario: Shares in a generic body
- **WHEN** `struct Todo { val title: String }` with `operator mut fun Todo.drop() { println("drop $title") }`, `struct Holder<T> { val value: T }` and `fun <T> share(x: T): Rc<T> = Rc(x)` are declared and `fun main() { val a = share(Todo("a")); val h = Holder(a.clone()); println(h.value.title) }` runs with `--check-allocations`
- **THEN** stdout is `a` then `drop a`, and the exit status is 0

#### Scenario: Releasing without the static type
- **WHEN** a Rust test of the runtime allocates an object of a descriptor of 24 bytes with a recording drop entry, under the allocation check, and releases it through `prism_rt_object_release_at`
- **THEN** the drop entry ran once with the contents' address, the allocation of 40 bytes is freed, no allocation is live and no free was invalid

### Requirement: Shares Compare Their Contents
`==` and `!=` on `Rc<T>` MUST compare the contents with `T`'s equality, as for `Heap<T>`, and a share type MUST have equality exactly when its contents' type does.

#### Scenario: Equal contents of distinct shares
- **WHEN** a program prints `Rc("a" + "b") == Rc("ab")` and `Rc(1) != Rc(1)`
- **THEN** stdout is `true` and `false`

### Requirement: Kept Values Live in Stable Storage of Their Group
A value the composition keeps for a call (a moved temporary, a closure, a share) MUST be stored by the compose runtime where it does not move while kept, and the call MUST pass its kept address. A kept closure MUST be a function value owning its environment, compared with a new one through its descriptor's equality entry, pointer captures by address. A released kept value MUST be dropped by its type's drop glue.

#### Scenario: Kept values in a Rust test
- **WHEN** a Rust test of `prism-compose` keeps two values for one group in a pass, runs the group again keeping an equal first value and another second one, and ends the pass
- **THEN** the first value keeps its address and the new equal one is dropped at once, and the old second value is dropped at the end of the pass

### Requirement: A Function Reference Is a Pointer to a Function Value
A value of type `&F` for a function type `F` MUST be the address of a function value, and calling it MUST load the descriptor and environment word from that address and call through the descriptor's slot, with no lookup in any table.

#### Scenario: Calling a callback parameter
- **WHEN** `compose fun Button(onClick: &() -> Unit) { onClick() }` is declared and `prism dump-clif main.prism` runs
- **THEN** the call of `onClick` in `main::Button` loads the descriptor from `onClick`'s address and calls through its slot, calling no compose runtime entry point

### Requirement: Kept Values and References Are Compared by Equality Glue
Every type with a slot type record MUST have equality glue taking the two values' addresses and returning a `Bool` (scalars included): the type's `==`, except that a reference or a nullable of one compares its address, calling no glue of its referent type. Two function values MUST be equal exactly when they share a descriptor whose environment equality entry finds their environments equal, pointer captures compared by address and shares by allocation.

#### Scenario: A kept value that is never equal to itself
- **WHEN** `struct D : Copy { val v: Double }`, `compose fun Show(d: D) { println("show") }`, `fun screen(v: Double): compose () -> Unit = { Show(D(v)) }` and `fun main() { val nan = 0.0 / 0.0; val c = composition(screen(nan)); c.setContent(screen(nan)); c.setContent(screen(1.0)); c.setContent(screen(1.0)) }` run
- **THEN** `show` is printed three times: on both passes with `NaN`, and on the first pass with `1.0`

#### Scenario: A kept callback is compared by its address
- **WHEN** `compose fun Plus(onClick: &() -> Unit) {}` is declared and `prism dump-clif main.prism` runs
- **THEN** the unit defines `main#type(&() -> Unit)` with the size 8, a null drop entry and an equality entry comparing the two words, and `main::Plus` calls no environment equality entry

### Requirement: The Runtime Gives the Equality Glue of Scalars, Callbacks and References
The equality glue of a type whose values are one scalar (one function per width: `Boolean` and `Byte`, `Short`, `Int`, `Char` and an enum class's entry, `Long`, `Float`, `Double`), of every function type and of a kept reference MUST be the runtime's, which every unit's records and comparisons name: no unit, an instance's included, generates it again. A `Float` or `Double` compares as Kotlin's boxed values (`compose`, "Kept Numbers Compare as Kotlin's Boxed Values").

#### Scenario: Records name the runtime's glue of scalars, callbacks and references
- **WHEN** a Rust test lowers a file declaring `compose fun Plus(onClick: &() -> Unit) {}` and `compose fun Screen(n: Int) { Button(onClick = { println(n) }) {} }`, and a file whose composable remembers a value and keeps an `Int`
- **THEN** the equality entry of `main#type(&() -> Unit)` is `prism_rt_equals_64`, that of `main#type(() -> Unit)` is `prism_rt_function_value_equals_at`, that of `main#type(Int)` is `prism_rt_equals_32`, and neither unit has a function named `main#equals(...)` or `main#identity(...)` for them

### Requirement: Caller-Tracking Functions Take Their Call's Location
A call of a function annotated `@TrackCaller`, or of a member that tracks its caller (standard-library, "Library Annotations"), MUST pass the location of the call as a hidden last argument, and inside such a function every located run-time error (an external's error, a field access conflict) and every call of another function or member that tracks its caller MUST use that location instead of its own. A call through a class or an interface table MUST pass it as the last argument of the indirect call, a register argument where the platform's convention gives one: no store to memory, and nothing more for a call of a member that does not track its caller.

#### Scenario: A state written during composition is located at the program's write
- **WHEN** `fun reset(s: MutableState<Int>) { s.value = 0 }` and `compose fun Bad(s: MutableState<Int>) { reset(s) }` are declared in `app/main.prism`, `s.value = 0` starting at line 7, column 35, and `fun main() { val s = mutableStateOf(1); val c = composition { Bad(s) } }` runs
- **THEN** stderr is exactly `IllegalStateException: state written during composition` and `  at app/main.prism:7:35`, each followed by a newline, and the exit status is 101: the write is a call of `MutableState.value#set` through the interface's table, which passes its location to `SnapshotMutableStateImpl`'s setter

### Requirement: Small Allocations Come from a Per-Thread Pool
The runtime's allocation functions MUST serve a request of 1 to 1,024 bytes aligned to at most 16 from the calling thread's pool: free lists of blocks by size class, every 16 bytes up to 256 and four classes per doubling above (320 to 1,024), carved from 64 KiB chunks obtained from the system, each holding blocks of one class. A block MUST be aligned to 16 and have no header: its free finds its class from the size it is given. Any other request MUST go to the system allocator.

#### Scenario: Requests map to size classes
- **WHEN** a Rust test of `prism-runtime` asks the pool for the class of every size from 1 to 1,024
- **THEN** each size gets the smallest class that holds it: 1 and 16 the 16-byte class, 17 the 32-byte class, 256 the 256-byte class, 257 the 320-byte class and 1,024 the 1,024-byte class; and a request of 1,025 bytes, or of 64 bytes aligned to 32, is not pooled

#### Scenario: Blocks have no header
- **WHEN** a Rust test of `prism-runtime` runs a child process that allocates 64 blocks of 16 bytes aligned to 8 in a row, before anything else uses the pool, and writes all 16 bytes of each
- **THEN** every address is a multiple of 16, each block is 16 bytes after the previous one, and every block still holds what was written

#### Scenario: Blocks of a class are next to one another
- **WHEN** a Rust test of `prism-runtime` runs a child process that allocates, sixty times in turn and before anything else uses the pool, a block of 24 bytes, one of 200 and one of 1,000
- **THEN** each block of a size is next to the previous block of that size, at the distance of its class (32, 208 and 1,024 bytes), and the pool obtained three chunks

#### Scenario: Allocations of every size class
- **WHEN** `fun main() { var kept = listOf<String>(); var s = ""; for (i in 0..<1100) { s = s + "x"; kept.add(s.clone()) }; var total = 0; for (k in kept) total += k.length; println(total); println(kept[15].length + kept[16].length + kept[1023].length + kept[1024].length) }` runs with `--check-allocations` and the imports of `/prism/collections` and `/prism/core`
- **THEN** it prints `605550` and `2082`, reports no live allocation and exits with status 0

### Requirement: A Freed Block Is the Next One Given
A freed pooled block MUST go to the free list of its class on the thread that frees it, and an allocation MUST take the block its thread freed last in that class before any other. A reallocation between two sizes of one class MUST keep the address.

#### Scenario: A loop reuses one block
- **WHEN** a Rust test of `prism-runtime` allocates 48 bytes and frees them a million times on one thread
- **THEN** every allocation after the first gives the first one's address, and the pool obtains no chunk after the first

#### Scenario: A reallocation within a class keeps the address
- **WHEN** a Rust test of `prism-runtime` reallocates a block of 33 bytes to 48 bytes, then to 49, then to 2,000 and to 4,000
- **THEN** the first reallocation gives the same address, the others move the block, and its first 33 bytes are kept throughout

#### Scenario: A list grows out of the pool
- **WHEN** `fun main() { var xs = listOf<Int>(); for (i in 0..<5000) { xs.add(i) }; var sum = 0; for (x in xs) sum += x; println(sum); var ys = listOf<String>(); for (i in 0..<300) { ys.add(i.toString()) }; println(ys[299]) }` runs with `--check-allocations` and the imports of `/prism/collections` and `/prism/core`
- **THEN** it prints `12497500` and `299`, reports no live allocation and exits with status 0

### Requirement: A Block Is Freed on Any Thread
A pooled block MUST be freeable on a thread other than the one that allocated it, and MUST then serve that thread's allocations. A thread MUST keep at most a bounded list per class (256 KiB of blocks, between 64 and 4,096 blocks): a list at its limit gives half of its blocks to a pool all threads share, from which a thread whose list is empty takes before it obtains a chunk.

#### Scenario: A block freed on another thread is reused
- **WHEN** a Rust test of `prism-runtime` allocates 100,000 blocks of 48 bytes on one thread, frees them all on a second thread, which then ends, and allocates 100,000 blocks of 48 bytes on the first thread again
- **THEN** every block holds what its thread wrote until it is freed, and the pool obtains no chunk for the second round

#### Scenario: A thread that only frees keeps a bounded list
- **WHEN** a Rust test of `prism-runtime` allocates 100,000 blocks of 48 bytes on one thread, frees them all on a second thread, which stays alive, and allocates 100,000 blocks of 48 bytes on the first thread again
- **THEN** the pool obtains at most 256 KiB of chunks for the second round

### Requirement: A Thread That Ends Gives Its Free Memory to the Others
When a thread ends, its free blocks and the unused ends of its chunks MUST go to the shared pool. A thread that still allocates or frees after that, as the destructors of its other thread-local values may, MUST work from the shared pool. The program's thread, parked after a runtime error or an exit under `--watch`, MUST give its free memory the same way.

#### Scenario: A thread's memory serves the next thread
- **WHEN** a Rust test of `prism-runtime` runs, one after another, ten threads that each allocate 10,000 blocks of 64 bytes, free them and end
- **THEN** the pool obtains chunks for the first thread only

#### Scenario: A parked thread's memory serves the next run
- **WHEN** a Rust test of `prism-runtime` runs a thread that allocates 10,000 blocks of 64 bytes, frees them, releases its cache as the program's thread does before it parks, and stays alive, and then a second thread that allocates 10,000 blocks of 64 bytes
- **THEN** the pool obtains no chunk for the second thread, and the first thread still allocates and frees afterwards

#### Scenario: A destructor allocates after the pool's own
- **WHEN** a Rust test of `prism-runtime` runs a thread whose thread-local value, registered before the thread's first allocation, frees a pooled block and allocates another in its destructor
- **THEN** the destructor's free and allocation work from the shared pool, and a block of that size allocated afterwards on another thread obtains no chunk

### Requirement: The Pool Keeps Its Memory
The pool MUST NOT return a chunk to the system, and a free block MUST stay in its size class: the memory a program frees serves its later allocations of that class. Memory obtained from the system allocator for a request the pool does not serve MUST be returned to it when freed, as before.

#### Scenario: Freed memory serves the next allocations
- **WHEN** a Rust test of `prism-runtime` allocates 100,000 blocks of 64 bytes, frees them all and allocates 100,000 again, on one thread
- **THEN** the pool obtains no chunk for the second round, and the bytes of the chunks it obtained never decrease

### Requirement: The prism Executable Allocates from the Pool
The `prism` executable's global allocator MUST be the pool, by the same rules, so that the compose and UI runtimes and the compiler allocate from it. `--frame-stats` MUST count as before: one allocation and one free per allocation and free of the program thread, whether generated code or a runtime made it, a reallocation as one of each, and the chunks the pool obtains not at all.

#### Scenario: Runtime allocations are counted once
- **WHEN** a Rust test of `prism-runtime` whose global allocator is the counting allocator enables counting and, on a fresh thread, makes one allocation, one reallocation and one free through the runtime's allocation functions, then boxes a value and drops it
- **THEN** the thread's counts are 3 allocations and 3 frees

#### Scenario: Frame statistics count a handler's allocations
- **WHEN** a test of `run_cli_tests.rs` runs headless with `--frame-stats` an app whose button's handler builds a list of 1,000 strings, each `"s" + i.toString()`, and drops it, with the script `frame`, `click "go"`, `frame`, `click "go"` and `frame`
- **THEN** the report's median and largest frames each count at least 3,000 allocations and fewer than 3,100, and the live allocations after the frames differ by fewer than 100

### Requirement: Allocation Cost Target
On a release build, a pooled allocation and its free made by a Prism program SHOULD take under 6 ns together for a 32-byte box, whether each allocation is freed before the next or a thousand are made and then freed, and under 8 ns for a 128-byte box, whose value is also copied into it. The allocation benchmark MUST measure and report it.

#### Scenario: Allocation benchmark
- **WHEN** `crates/prism-cli/tests/allocation_timing.rs` runs on a release build
- **THEN** it reports the cost of an allocation and its free for boxes of 32 and of 128 bytes, and for bursts of 1,000 boxes of 32 bytes, each as the difference with the same loop without the box, and passes only if the 32-byte ones are under 6 ns and the 128-byte one under 8 ns

### Requirement: Objects Have a Sixteen-Byte Header
The allocation of a share MUST be an object: its contents preceded by a 16-byte header, the count word at the contents' address minus 16 and the address of a type descriptor of the contents' type at minus 8. The allocation MUST be aligned to the larger of 16 and the contents' alignment, so that a reference is a non-zero multiple of 16, and hold nothing else but padding before the header. The descriptor word MUST NOT change while the object lives.

#### Scenario: The header of a new object
- **WHEN** a Rust test compiles `fun make(): Rc<Int> = Rc(7)`, calls it and reads the 16 bytes before the address it returns
- **THEN** the address is a multiple of 16, the count word is 65536, and the other word points at a descriptor with the name `Int`, the size 4 and the alignment 4

### Requirement: The Count Word Holds a Count and Flags
An object's count word MUST hold the number of references to it in bits 16 to 62, so that one reference is 65536, and flags in bits 0 to 7. Taking a reference MUST add 65536 and giving one up MUST subtract it, and neither MUST change a flag; the object is destroyed when the count reaches zero. While an object's drop entry runs, its count word MUST hold a count of one and bit 3.

#### Scenario: Counting leaves the flags alone
- **WHEN** a Rust test of the runtime allocates an object, sets bits 1 and 4 to 7 of its count word, retains it twice and releases it twice
- **THEN** the count word is 65536 plus those five bits, and the object is still live

#### Scenario: The count word while an object is destroyed
- **WHEN** a Rust test of the runtime releases the only reference to an object whose drop entry records the count word of its own object
- **THEN** the entry records 65544: a count of one and bit 3

### Requirement: Reserved Bits of the Count Word
The flags of a count word MUST be: bit 0, a static object; bit 1, a weak reference to the object exists; bit 2, the object is immutable and shared between threads; bit 3, the object is being destroyed; bits 4 to 7, reserved (no cycle collector exists); bit 8, a closure in a frame; bit 9 and bit 63, a part closure. Bits 10 to 15 MUST be zero. Generated code and the runtime MUST leave bits 4 to 7 zero, and leave bits 1 and 2 zero until weak references and shared objects exist.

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
The object header, the count word's constants, the type descriptor, the creation-site record, the runtime table and the word's constants and type ids MUST be `#[repr(C)]` types and constants of one crate, `prism-object`, that depends on nothing and exports the layout's version number, which MUST change whenever one of them changes incompatibly. Generated code, the runtime crates and foreign libraries MUST take the layout from that crate alone.

#### Scenario: The layout crate's types
- **WHEN** a Rust test of `prism-object` reads the sizes and field offsets of its types, its version constants and its own `Cargo.toml`
- **THEN** the header is 16 bytes with the count word at 0 and the descriptor's address at 8, the descriptor is 128 bytes with the offsets of "Type Descriptors Describe a Type to the Runtime", the layout version is 5 and the table version is 2, and the manifest lists no dependency

### Requirement: Type Descriptors Describe a Type to the Runtime
A type descriptor MUST be static read-only data of 128 bytes aligned to 8, laid out as `prism-object`'s `TypeDescriptor`: the type's size at offset 0, its alignment at 8 and a flags word at 12; its drop, trace, equality, hash and text entries at 16, 24, 32, 40 and 48, each null when absent; its directory word at 56, 0 for a type without tables; its name's address and length at 64 and 72; its 256-bit type fingerprint at 80; a 32-bit tag word at 112, 0 unless its values are narrow immediates; and its iteration entry at 120, the address of the function-table slot of the member annotated `@IterationList` of a class that declares one (standard-library, "Library Annotations"), null for every other type.

#### Scenario: The record matches the runtime's
- **WHEN** a Rust test lowers a file declaring `struct Todo { val title: String }` and `fun make(): Rc<Todo> = Rc(Todo("a"))`, and reads the data `main#type(main::Todo)` as `prism-object`'s `TypeDescriptor`
- **THEN** the data is 128 bytes, with the size 32, the alignment 8, the flags 1, the name `main::Todo`, the fingerprint of `main::Todo`, a drop entry that is `main#drop(main::Todo)`, an equality entry that is `main#equals(main::Todo)`, null trace, hash and text words, a directory word of 0, a tag word of 0 and a null iteration entry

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

### Requirement: Shares Are Allocated by the Runtime
Constructing a share MUST evaluate its argument, then call `prism_rt_object_allocate` once with the descriptor of the contents and the caller location record of the construction, or in a `@TrackCaller` body the location that body received, and move the value into the object the call returns, which is counted once. The runtime alone MUST write a new object's header: generated code MUST only add to and subtract from count words.

#### Scenario: Constructing a share in the IR dump
- **WHEN** `struct Todo { val title: String }` and `fun make(): Rc<Todo> = Rc(Todo("a"))` are declared and `prism dump-clif main.prism` runs
- **THEN** `main::make` calls `prism_rt_object_allocate` once, with the addresses of the data `main#type(main::Todo)` and of a location record of the file, and calls no `prism_rt_allocate`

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

### Requirement: Descriptors May Be Defined Outside Generated Code
The runtime MUST use a descriptor only through its fields and its entries, called with the C calling convention, and MUST compare descriptors by fingerprint, size and alignment, never by where they are. So a loaded library that is not compiled Prism can define descriptors of its own, and an object of such a descriptor MUST be allocated, counted, destroyed and reported like any other.

#### Scenario: An object of a descriptor defined in Rust
- **WHEN** a Rust test of the runtime defines a descriptor for a Rust struct that owns a `String`, with the struct's size and alignment, the name `demo::Store`, bit 0 of the flags, no trace entry and a drop entry that drops the struct in place, allocates an object of it through the runtime table, writes a value into it and releases it, under the allocation check
- **THEN** the struct's `Drop` ran once, no allocation is live and no free was invalid

### Requirement: The Runtime Table Gives Foreign Code the Object Entry Points
`prism_rt_runtime_table` MUST return the runtime table: a `#[repr(C)]` struct that starts with its version and the object layout's version, followed by C function pointers that are only ever appended, each append raising the version: `allocate` (descriptor, site), `retain`, `release`, and `hold` and `unhold` (reference, label). Each MUST have the effect of the object entry point it stands for, `hold` that of a retain and `unhold` that of a release.

#### Scenario: An object made and released through the table
- **WHEN** a Rust test of the runtime takes the table, allocates an object whose descriptor has a recording drop entry through `allocate` with a null site, calls `retain`, `hold` with the label `demo::Handle`, `release` and `unhold` with the same label, and then `release`
- **THEN** the table's version is 1 and its object layout's version is 2, the drop entry runs once, during the last call, and under the allocation check no allocation is live

### Requirement: Retain and Release Are Runtime Entry Points
The runtime MUST export `prism_rt_object_retain` and `prism_rt_object_release`, taking a reference, and `prism_rt_object_release_at`, taking the address of a place that holds one. They MUST have the effect of generated code taking and dropping a share, so that code that does not know the header's layout can hold objects. They MUST be called on the thread that allocated the object, and no other thread MUST read or write its count word.

#### Scenario: Holding an object without knowing its layout
- **WHEN** a Rust test of the runtime allocates an object whose descriptor has a recording drop entry, under the allocation check, retains it through `prism_rt_object_retain` and releases it twice through `prism_rt_object_release`
- **THEN** the drop entry runs once, during the second release, and afterwards no allocation is live and no free was invalid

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
- **WHEN** a Rust test compiles `fun box(n: Long): Any = n`, calls it with 7, and reads the word and the 16 bytes before the address it holds
- **THEN** the word is a non-zero multiple of 16, the count word is 65536, the other word is the address of the runtime's descriptor of 64-bit integers, whose name is `Long`, and the 8 bytes at the address hold 7

#### Scenario: An Int is an immediate
- **WHEN** a Rust test compiles `fun word(n: Int): Any = n` and calls it with 7 under the allocation check
- **THEN** it returns the word `0x0000000700000015`, and no allocation is made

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
- **WHEN** a Rust test compiles `fun isBoolean(x: &Any?): Boolean = x is Boolean` and its likes for `Char`, `Double`, `Int`, `Long`, `Rc<Int>`, `Any` and `Double?`, and calls each with 0, the words of `true` and of `'a'`, a boxed 1.5, the immediate 7, a boxed `7L` and a share of 7, under the allocation check
- **THEN** each test of a type passes for the one word of that type and no other, the test for `Any` passes for every word but 0, the test for `Double?` passes for 0 and the boxed 1.5, no count word changes, and no free is invalid

### Requirement: Shares Are Tested by Their Descriptor
A test or cast to `Rc<T>` MUST pass exactly when the word is a reference whose header's descriptor is the testing unit's own descriptor of `T`, or matches it by fingerprint, size and alignment, which the runtime's `prism_rt_word_is` decides. A box MUST never pass as a share, nor a share as a number. A passing cast MUST give the word itself as the share and change no count.

#### Scenario: Casting to a share in the IR dump
- **WHEN** `struct Todo { val id: Int }`, `fun make(): Any = Rc(Todo(1))` and `fun f(): Rc<Todo> = make() as Rc<Todo>` are declared and `prism dump-clif main.prism` runs
- **THEN** `f` compares the 8 bytes before the address in the word with the address of the data `main#type(main::Todo)`, calls `prism_rt_word_is` with the word and that address only on the path where they differ, and returns the call's result; it adds to no count word (a word place would be shared before the cast: `ownership`, "A Place of Word Type Is Read by Sharing")

#### Scenario: A share made by another file
- **WHEN** `lib/user.prism` declares `public struct User { val name: String }` and `public fun make(): Any = Rc(User("a" + "b"))`, and `app/main.prism` imports `/lib/user` and declares `fun main() { val u = make() as Rc<User>; println(u.name) }`
- **THEN** `prism run --check-allocations app/main.prism` prints `ab` and exits with status 0: the object's descriptor is `lib/user`'s, which matches `app/main`'s

### Requirement: Failed Casts Are Raised From Cold Blocks
A cast whose check fails MUST call `prism_rt_raise_class_cast`, which never returns, from a cold block of its own, with the word, the descriptor tested for or null, the name of the cast's type and the cast's location. A failed safe cast MUST NOT call it: it gives `null`, after releasing its operand, as a dropped word is released, when the cast consumed it.

#### Scenario: A safe cast in the IR dump
- **WHEN** `struct Todo { val id: Int }`, `fun make(): Any = Rc(Todo(1))` and `fun f(): Rc<Todo>? = make() as? Rc<Todo>` are declared and `prism dump-clif main.prism` runs
- **THEN** `f` calls `prism_rt_object_release` with the call's result and returns 0 on the path where the test fails, returns the result on the other, and never calls `prism_rt_raise_class_cast`

### Requirement: Words Are Retained in Place and Released by the Runtime
Cloning an `Any` held in a local MUST, when the word is a reference, add one reference to its object's count word in place, and copy the word. Dropping one MUST test the word in place and call `prism_rt_object_release` only when it is a reference: `null` and an immediate MUST cost no call. The drop, clone and equality glue of the type `Any` MUST be the runtime's `prism_rt_word_release_at`, `prism_rt_word_clone_at` and `prism_rt_word_equals_at`: no unit generates glue for `Any` itself.

#### Scenario: Counting a word in the IR dump
- **WHEN** `fun f(x: &Any): Any { val y = x.clone(); return y }`, `fun g(x: &Any) { val y = x.clone() }` and `fun h(x: Any) {}` are declared and `prism dump-clif main.prism` runs
- **THEN** `f` adds 65536 to the 8 bytes found 16 before the address in the word, on a path taken only when the word is a reference (not 0, bit 0 clear); `g` calls `prism_rt_object_release` once with its clone, on such a path too; `h`, which is lent its parameter, calls no release; and the dump prints no `main#drop(Any)` and no `main#clone(Any)`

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
A descriptor's hash entry MUST take a value's address and return the hash in the low 32 bits of its result. Its text entry MUST take a value's address and return a reference to a string, which the caller owns. Without a hash entry, an object's hash MUST depend on its type alone when its descriptor has an equality entry and on its identity otherwise. Without a text entry, its text MUST be its descriptor's name, `@` and its hash in hexadecimal.

#### Scenario: Entries of a descriptor defined in Rust
- **WHEN** a Rust test of the runtime defines a descriptor with recording equality, hash and text entries, allocates two objects of it, and calls `prism_rt_word_equals` with both, then `prism_rt_word_hash` and `prism_rt_word_to_string` with the first
- **THEN** the equality entry is called once with the two references, the hash is the low 32 bits of what the hash entry returned, and the text is the string the text entry returned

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

### Requirement: Symbols of Overloaded Functions
A function whose name is declared once in its file MUST keep the symbol `m::name`. The functions of a name declared several times, and a function named like a struct of its file, MUST be named `m::name(P1, P2)`, a `vararg` parameter written `vararg E`; slots, default generators, closures and restart functions derive from that symbol. An exported function's symbol MUST depend only on the exported declarations of its name, a private one's on every one of its file.

#### Scenario: Symbols of two overloads
- **WHEN** `prism dump-clif` runs on a file `main.prism` declaring `fun area(r: Double): Double = r`, `fun area(w: Double, h: Double = 1.0): Double = w * h`, `fun one(): Int = 1` and `fun main() { println(area(2.0) + area(2.0, 3.0)) }`
- **THEN** the unit defines `main::area(Double)`, `main::area(Double, Double)` with the default generator `main::area(Double, Double)#default(h)`, `main::one` and `main::main`, and `main` calls the slots of the two overloads

#### Scenario: A private overload leaves the exported symbol alone
- **WHEN** `lib/geo.prism` exports `public fun area(r: Double): Double = r` and declares the private `fun area(s: &String): Double = area(1.0)`, and `app/main.prism` imports it and calls `area(2.0)`
- **THEN** the unit of `lib/geo` defines `lib/geo::area` and `lib/geo::area(&String)`, and `app/main` calls the slot of `lib/geo::area`

### Requirement: A Class Has a Descriptor Flagged as a Class
A unit that declares a class MUST define one type descriptor for it, `<unit>#type(<module>::<Class>)`, describing the class's contents: their size and alignment, their drop and trace entries when they need one, no equality, hash or text entry, the class's qualified name and type fingerprint. Bit 3 of its flags MUST be set, marking a class, and bit 0 exactly when no stored property can hold a class value, a share, a word or a function value.

#### Scenario: The descriptor of a class
- **WHEN** a unit declaring `class Todo(val id: Int, var title: String) { var next: Todo? = null }` and `class Leaf(val id: Int)` is compiled
- **THEN** it defines `main#type(main::Todo)` with a drop entry, a trace entry, null equality, hash and text words, the name `main::Todo` and flags `8`, and `main#type(main::Leaf)` with no entry and flags `9`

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

### Requirement: Externals Pass Numbers at Their Width
An `external fun` MUST pass a `Byte` as an 8-bit integer, a `Short` as 16 bits, an `Int` as 32, a `Long` as 64, a `Float` as a 32-bit float and a `Double` as a 64-bit one, and the runtime's entry MUST record the same. An entry point the backend calls on its own with an integer of fewer bits than the entry takes MUST receive it sign-extended.

#### Scenario: The widths of the library's externals
- **WHEN** `library_tests.rs` compiles every bundled module
- **THEN** no `E6005` is reported: `prism_rt_exit` takes a 32-bit status, and `prism_compose_start_node_group` takes two 64-bit integers and a 32-bit kind and returns a 64-bit node

#### Scenario: A Byte printed through the 64-bit entry
- **WHEN** `fun main() { val b: Byte = -3; println(b) }` is declared, and `prism dump-clif main.prism` and `prism run main.prism` run
- **THEN** the body of `main` sign-extends `b` to 64 bits and calls `prism_rt_print_int`, and the program prints `-3`

### Requirement: Integer Arithmetic Has No Overflow Check
`+`, `-`, `*` and unary `-` of an integer type MUST compile to the machine operation alone, with no branch. `/` and `%` MUST branch to a cold block for a zero divisor, and MUST give the wrapped result for the smallest value and `-1` without trapping.

#### Scenario: An addition in the IR dump
- **WHEN** `fun add(a: Int, b: Int): Int = a + b` is declared and `prism dump-clif main.prism` runs
- **THEN** the body of `main::add` adds two 32-bit integers and returns the sum, with no cold block besides its stack check's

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
A class that is not abstract MUST have, in the unit that declares it, one data object holding its descriptor at the address `D` that its objects' headers hold, and around it: at `D + 128` its depth and its table's length, 32 bits each; at `D + 136` a display of eight ids, the class's ancestors from the outermost at index 0 to the class itself at its depth, zero beyond; from `D + 200` its class table; and before `D` its interface directory. An abstract class and an interface MUST have none.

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
- **THEN** the call of `area` in `f` is a load of the 8 bytes before the receiver's address, a load at offset 224 of that address, a load through the result and an indirect call; and the call of `fixed` loads its code from the slot of `main::Shape.fixed`

### Requirement: Interface Calls Check the Receiver and Probe the Directory
An interface call MUST, in this order: take the descriptor from the header of the receiver word, or from the runtime's registry in a cold block when bit 0 of the word is set; fail when the directory word is 0; compute the entry from the interface's id and the directory word; fail when the entry's id is not the interface's; then load the table from the entry, the slot from the table at the member's position and the code from the slot. Failing MUST raise the failed cast from a cold block.

#### Scenario: An interface call in the IR dump
- **WHEN** `interface Named { fun id(): Int }` and `fun f(n: Named): Int = n.id()` are declared and `prism dump-clif main.prism` runs
- **THEN** `f` tests bit 0 of `n`, loads the 8 bytes before its address, loads and tests the word at offset 56, compares the two words of the directory entry it computes with the id of `main::Named`, and calls indirectly through two more loads; `prism_rt_class_cast_failed` and `prism_rt_word_descriptor` are called only from cold blocks

#### Scenario: A word that is no object of the interface
- **WHEN** `interface Named { fun id(): Int }`, `interface Box<T> { fun get(): T }`, `class Todo` and `class Wrong : Box<Named> { override fun get(): Named = make() }` are declared, where a library test helper `make` returns a `Todo` through a conversion that is not checked, and `fun main() { val b: Box<Named> = Wrong(); println(b.get().id()) }` runs
- **THEN** stderr is `ClassCastException: main::Todo cannot be cast to main::Named`, located at the call of `id`, and the exit status is 101: no function of `Todo` is called

### Requirement: Class and Interface Tests Compare Ids
A test or cast to a class at a depth below 8 MUST compare the id at that index of the display of the operand's descriptor with the class's id; an operand that is a word MUST first be tested for 0, for bit 0 and for a zero directory word. A test to a class at depth 8 or more MUST call the runtime with the word, the id and the depth. A test to an interface MUST be the directory probe of an interface call. A passing cast MUST give the operand's word.

#### Scenario: Tests in the IR dump
- **WHEN** `interface Named`, `open class Shape`, `class Circle : Shape(), Named` and `fun f(s: Shape, a: Any?): Boolean = s is Circle || a is Shape || a is Named` are declared and `prism dump-clif main.prism` runs
- **THEN** the test of `s` is two loads and one comparison with the id of `main::Circle`, at offset 144 of the descriptor; the tests of `a` first compare the word with 0 and test its bit 0; and no test calls the runtime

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
- **THEN** `a == b` is one comparison of two words, and `c == d` loads the word at offset 32 of the descriptor of `c`, compares `c` and `d` on the path where it is null, and calls through offset 200 on the other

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

### Requirement: Every String Has the Runtime's Descriptor
The header of every string object, a literal or one made at run time, in any module, MUST hold the address of the runtime's one `String` descriptor. That descriptor MUST have no drop and no trace entry and be flagged as never part of a cycle and as a value without identity; its equality, hash and text entries MUST be the string's `==`, its `hashCode()` and the string itself.

#### Scenario: A string behaves the same in a word
- **WHEN** `fun main() { val s = "ab" + 1.toString(); val a: Any = s; val b: Any = "ab1"; println(a == b); println(a.hashCode() == s.hashCode()); println(a.toString()); println(a is String) }` runs with `--check-allocations`
- **THEN** it prints `true`, `true`, `ab1` and `true`, and the exit status is 0

### Requirement: Sharing and Releasing a String
A share of a string place MUST load the reference and add one reference to its object's count word in place, with no call, after a test for `null` when the place is a `String?`. A drop of a string MUST call `prism_rt_object_release`, or `prism_rt_object_release_at` as drop glue. No unit MUST generate drop, clone or equality glue for `String` itself.

#### Scenario: A share is counted in place
- **WHEN** `fun twice(s: String): String { var t = s; t = t + s; return t }` is declared and `prism dump-clif main.prism` runs
- **THEN** the body of `twice` adds to a count word in place where `t` is initialized, calls the runtime's concatenation once and its object release where the string `t` holds is replaced and where `t` is dropped, and calls no clone function; `s` is lent and never released (a `val t = s` would be a lent copy of it, with no count at all)

### Requirement: Variable-Size Objects Are Freed by Their Contents
A descriptor flagged as variable-size MUST describe objects whose allocation the runtime computes from their contents: for a string, the header, the two length words, the bytes padded to a multiple of 4, and 4 bytes for every 64 units after the first 64 when the text is not ASCII. Freeing such an object MUST give the allocator the size and alignment it was allocated with. Only the runtime defines such descriptors.

#### Scenario: Strings of every size are freed with their size
- **WHEN** a Rust test of the runtime makes and releases, under the allocation check with its quarantine, strings of every byte length from 0 to 300, ASCII and not, with and without a lone surrogate, by each creation path
- **THEN** no invalid free is reported, no allocation is live, and each string's block has the size class of the size its lengths give

### Requirement: Calls Carry No Error
A function MUST return only its result, and a call of generated code MUST be followed by no test for an error: an error leaves a call by unwinding ("A Raise Unwinds to the Nearest Protected Call"). No signature, ABI hash, check key, slot contract or type fingerprint MUST depend on whether a body can raise.

#### Scenario: No error in the IR dump
- **WHEN** `fun half(n: Int): Int = n / 2`, `fun twice(f: () -> Int): Int = f() + f()` and `fun main() { println(twice({ half(4) })) }` are declared and `prism dump-clif main.prism` runs
- **THEN** `half` returns one value, its result, and neither call of `f` in `twice` nor the call of `twice` in `main` is followed by a branch on a value it returned

#### Scenario: A body that starts raising changes no hash
- **WHEN** `lib/math.prism` declares `public fun half(n: Int): Int = n`, `app/main.prism` imports `/lib/math` and prints `half(4)`, the program runs, the body of `half` becomes `n / (n - 4)`, and the program runs again with `--explain-cache`
- **THEN** `prism abi lib/math.prism` prints the same hash before and after, only `lib/math.prism` is checked and compiled again, and the second run ends with the division's error

### Requirement: Frames Record What They Hold
A body that holds a value needing a drop across a point that can raise MUST keep a shadow frame in its stack frame: a link to the previous one, the address of a static table naming each record's drop glue and kind, and one word per record, set when its value is written whole and cleared when it is moved or dropped. The table MUST list the records in the order a `return` drops them. A lent value MUST have no record. A body that holds no such value MUST keep none.

#### Scenario: A frame and its records in the IR dump
- **WHEN** `fun g() {}` and `fun f(s: String) { val t = s + "!"; g(); println(t) }` are declared and `prism dump-clif main.prism` runs
- **THEN** `f` links a shadow frame whose table has a record for `t` and none for the lent `s`, sets the record of `t` after the concatenation, clears it before `t`'s drop, and unlinks the frame before it returns

#### Scenario: No frame without a value to release
- **WHEN** `fun half(n: Int): Int = n / 2` and `fun first(xs: &List<Int>): Int = xs[0]` are declared and `prism dump-clif main.prism` runs
- **THEN** neither function links a shadow frame nor defines a table

#### Scenario: A temporary moved before anything can raise
- **WHEN** `fun take(s: String): Int = s.length` and `fun f(): Int = take("a" + "b")` are declared and `prism dump-clif main.prism` runs
- **THEN** `take` neither records nor releases `s`, which it is lent; `f` records the concatenation's temporary across the call and releases it after the call, the one case where the lent convention moves a record from the callee to the caller

#### Scenario: A member of a class links no frame
- **WHEN** `class Counter { var count: Int = 0; fun bump(by: Int): Int { count += by; return count } }` is declared and `prism dump-clif main.prism` runs
- **THEN** `Counter.bump` links no shadow frame and releases nothing: its receiver is lent

### Requirement: Owned Arguments Are Recorded Before the Entry Check
A body MUST link its shadow frame and set the records of the arguments it owns (single-owner values, and the value parameters of constructors and initializers) before its stack check, so that an error raised at its entry releases them. A body whose only records are its arguments and that has no point past its entry that can raise MUST link its frame only on the failing path of that check. A lent argument MUST NOT be recorded.

#### Scenario: An argument released by an error at the entry
- **WHEN** `struct Label { val text: String }` and `fun size(l: Label): Int = 1` are declared and `prism dump-clif main.prism` runs
- **THEN** `size` links a shadow frame recording `l` only in the cold block where its stack check fails, before raising, and its other path stores nothing for it

#### Scenario: A lent argument is not recorded
- **WHEN** `fun name(s: String): String = s` is declared and `prism dump-clif main.prism` runs
- **THEN** `name` links no shadow frame, defines no table, and retains `s` once for its result

### Requirement: Runtime Calls of Generated Code Are Protected
Every call that the runtimes make of generated code that can raise (the program's entry and every call of a function value) MUST go through the protected call, which returns the error a raise inside it unwound to, or none. Glue entries, which never raise, MAY be called directly. A test MUST list every place the runtimes call generated code and fail on one that is neither a protected call nor a glue entry.

#### Scenario: The calls of generated code are listed
- **WHEN** the test that reads the sources of the runtime crates runs
- **THEN** every conversion of a code address into a callable function is in its table, each named as a protected call or a glue entry, and the test fails on a new one that is not

#### Scenario: A handler's error comes back as a value
- **WHEN** a Rust test calls, as a function value, generated code that divides by zero
- **THEN** the call returns the error object, the test's frame and every Rust frame below it continue, and the shadow frames are those of before the call

### Requirement: A Raise Unwinds to the Nearest Protected Call
Raising an error MUST release, newest frame first, the set records of every shadow frame above the innermost protected call, end the field accesses those frames began, restore that call's saved registers and return from it with the error. A raise while records are being released, or with no protected call, MUST be fatal.

#### Scenario: Registers survive a raise
- **WHEN** a Rust test sets every callee-saved register to a known value, makes a protected call of code that raises through three frames, and reads the registers after the call returns the error
- **THEN** every register holds the value it was set to

#### Scenario: A raise from a drop hook during a raise
- **WHEN** with `fun zero(): Int = 0`, `struct Bomb { val n: Int }` and `operator mut fun Bomb.drop() { println(n / zero()) }`, `fun main() { val b = Bomb(1); println(1 / zero()) }` runs with `--check-allocations`
- **THEN** stderr holds the hook's `ArithmeticException: / by zero` located in the hook, and the exit status is 101 with no allocation check

### Requirement: Runtime Entries Raise as Their Last Action
A runtime entry that fails (the raise entries of run-time checks, a string's character, the state checks, and the composition's driving entries) MUST return through its own frames and raise only when no frame of the runtime holds anything, so that no frame of the runtime is left by a raise. An entry's symbol MUST have one address.

#### Scenario: A pass's error is raised after the pass ended
- **WHEN** `fun zero(): Int = 0`, `@Composable fun Bad() { println(1 / zero()) }` and `fun main() { val t = "c" + "d"; val c = composition { Bad() } }` run with `--check-allocations`
- **THEN** the composition's entry returns through the runtime's frames, disposes the composition and then raises, stderr holds only the division's error, and the exit status is 101 with no leak

### Requirement: Glue Calls User Code Through a Protected Call
Glue, an equality expansion and a class descriptor's adapters MUST call a hook, an `equals` operator or an override of `equals`, `hashCode` or `toString` through the protected call and, when it returns an error, call the runtime entry that reports it and ends the program (`execution`, "Fatal Errors End the Program Without Cleanup").

#### Scenario: Drop glue around a hook
- **WHEN** `prism dump-clif main.prism` runs on a file declaring `struct Session { val id: Int, val name: String }`, `operator mut fun Session.drop() {}` and `fun f(s: Session) {}`
- **THEN** `main#drop(main::Session)` returns nothing, calls the hook through the protected call, and branches on its result to a cold block that calls the runtime's fatal entry

### Requirement: Accessors Call Their Initializer Through a Protected Call
A top-level value's accessor MUST call its initializer through the protected call. When the initializer raises, the accessor MUST end the program-code window it opened, leave the value uninitialized, and raise the error again in the reader.

#### Scenario: The accessor of a value whose initializer raises
- **WHEN** `fun zero(): Int = 0` and `val LIMIT: Int = 10 / zero()` are declared and `prism dump-clif main.prism` runs
- **THEN** `main::LIMIT#get` calls `main::LIMIT#init` through the protected call and, on the path where it returned an error, calls the entry that ends program code, stores the uninitialized state and raises that error

### Requirement: An Error Is an Object of the Runtime
An error word MUST refer either to a `prism::RuntimeError` object allocated by the runtime or directly to a thrown `Throwable` object. Whoever handles the error MUST release it. Under the allocation check either MUST be counted like any object and reported with its creation site if leaked.

#### Scenario: An error that is never released
- **WHEN** a Rust test of the runtime makes the error of a division by zero at `main.prism:3:9` under the allocation check, keeps it and finishes the run
- **THEN** the leak report lists `  prism::RuntimeError, created at main.prism:3:9: 1`

#### Scenario: An error reported at a boundary is freed
- **WHEN** the same test hands the error to the function that reports an uncaught error
- **THEN** stderr holds `ArithmeticException: / by zero` and `  at main.prism:3:9`, and the run reports no leak

#### Scenario: A thrown error reported at a boundary is freed
- **WHEN** `import /prism/core/exceptions` and `fun main() { val s = "a" + "b"; throw IllegalStateException(s) }` run with `--check-allocations`
- **THEN** stderr holds `IllegalStateException: ab` and the location of `IllegalStateException(s)`, and no leak is reported

### Requirement: The Protected Call Is Written per Target
The protected call and its resume MUST be written for each target the runtime is built for: aarch64 with Mach-O or ELF objects. Building the runtime for any other target MUST fail with a message naming the protected-call trampoline, never fall back to another mechanism.

#### Scenario: A target without the trampoline
- **WHEN** `cargo build -p prism-runtime --target wasm32-unknown-unknown` runs
- **THEN** it fails with an error saying that the protected-call trampoline of `prism-runtime` is not written for this target

#### Scenario: The ELF form assembles
- **WHEN** `cargo build -p prism-runtime --target aarch64-linux-android` runs
- **THEN** it succeeds: the trampoline's ELF form assembles

### Requirement: Generated Code Runs on the Program's Thread
One thread at a time MUST run generated code: the thread that holds the program role. A run's thread MUST hold it from before the heads are reset, when the run starts, until the run has ended; a fatal error that parks the thread under `--watch` MUST give it up. A runtime call of generated code on a thread without the role MUST take it for the call, waiting while another thread holds it.

#### Scenario: A call from another thread
- **WHEN** a Rust test holds the program role and makes a protected call of a compiled function that divides by zero from a second thread
- **THEN** the call waits until the role is given back, and then gives the error

### Requirement: A Raise Checks That Its Frames Are Its Thread's
A raise that finds a protected record or a shadow frame of another thread than its own MUST end the program with `panic: internal error: generated code called from a thread that is not the program's` before anything is released.

#### Scenario: Two threads in generated code at once
- **WHEN** a Rust test holds the role and raises inside a protected call while a second thread, which does not hold it, is inside a call made through the trampoline itself
- **THEN** the raise ends the program with that internal error

### Requirement: Errors Add Linear Compile Time
Keeping records MUST add at most one pass over each body's statements and work per record, and no work to the borrow-checking stage. `compile_timing` MUST hold the shapes `error-edges` (values that need a drop, live across calls that can raise and moved in creation order) and `raise-sites` (run-time checks among live values), and every shape MUST keep its growth assertion.

#### Scenario: Timing the error shapes
- **WHEN** `PRISM_ASSERT_TIMING=1 cargo test --release -p prism-cli --test compile_timing -- --ignored --nocapture` runs
- **THEN** `error-edges` and `raise-sites` grow by at most 4.6 times from 1,024 to 4,096 in every stage, as every other shape does

### Requirement: A Generic Class Has One Layout and One Descriptor
A stored property whose declared type is a type parameter MUST be one word, null until written, whatever the type argument. A generic class MUST have one layout, one descriptor, one id and one set of tables, none of which names a type argument, and its drop and trace glue MUST release and trace such a property as a word.

#### Scenario: Dumping the layout of a generic class
- **WHEN** `prism dump-layout` runs on a file declaring `class Box<T>(val value: T, val count: Int)` and functions taking a `Box<Int>` and a `Box<Long>?`
- **THEN** it prints `Box<Int>` and `Box<Long>?` as 8 bytes, and one `contents of main::Box` with `value: Any?` and `count: Int`

### Requirement: Functions Take Their Parameters in the Introducing Declaration's Form
A member's machine signature MUST be its introducing declaration's: a parameter or result declared with a type parameter there is a word, whatever an override writes. Where one member implements members whose introducing declarations give it different forms, its class MUST have a thunk `<class>.<member>#as(<supertype>)` in the second form, which converts and calls the member through the class's table.

#### Scenario: A thunk between a class and a generic interface
- **WHEN** `open class IntOrder { open fun compare(a: Int, b: Int): Int = a - b }` and `open class Reversed : IntOrder(), Comparator<Int> { override fun compare(a: Int, b: Int): Int = b - a }` are declared and `prism dump-layout` and `prism dump-clif` run
- **THEN** under `tables of main::Reversed` the class table fills `compare()` with `main::Reversed.compare`, and under `as prism/core/comparator::Comparator` the position `compare()` is filled with `main::Reversed.compare#as(Comparator)`, a function that takes the object and two words, unboxes them and calls the class table's position

#### Scenario: An override in the generic form
- **WHEN** `class Descending : Comparator<Int> { override fun compare(a: Int, b: Int): Int = b - a }` is declared and `prism dump-clif` runs
- **THEN** `main::Descending.compare` takes the object and two 64-bit words and returns a 32-bit integer, and the class has no thunk

### Requirement: Symbols of Overloaded Members and Constructors
A member function MUST have the symbol `m::m.C.` and its table key without a trailing `()`: `m::m.C.name`, or `m::m.C.name(P1, P2)` for an overloaded name; a private member's carries its own parameter types when another member function of its name exists. A class with several constructors that are not private MUST name them `m::C(P1, P2)` and their initializers `m::C#init(P1, P2)`; with one, `m::C` and `m::C#init`. Generators and slots derive from these.

#### Scenario: The symbols of overloaded members and constructors
- **WHEN** a unit `main` declaring `class Pen(val w: Int) { constructor(s: String) : this(s.length); fun draw(n: Int): Int = n; fun draw(s: String): Int = 0; fun lift(): Int = 1 }` is compiled
- **THEN** it defines the functions `main::Pen(Int)`, `main::Pen(String)`, `main::Pen#init(Int)`, `main::Pen#init(String)`, `main::main.Pen.draw(Int)`, `main::main.Pen.draw(String)` and `main::main.Pen.lift`, each with a slot, the types written as the ABI writes them

### Requirement: A Data Class's Members Are Glue of Its Layout
A data class's generated `equals`, `hashCode` and `toString` MUST fill its descriptor's equality, hash and text entries and its slots for `Any`'s members. The form of `equals` that `==` calls, which takes no share of its operands, MUST be compiled from the layout, reading both objects in place after one descriptor compare. They MUST reach a property's own `equals`, `hashCode` or `toString` from generated code, so that an error it raises unwinds.

#### Scenario: Equality of data objects in the IR dump
- **WHEN** `data class P(val x: Int, val s: String)` and `fun same(a: P, b: P): Boolean = a == b` are declared and `prism dump-clif main.prism` runs
- **THEN** `same` calls the class's equality function directly, which compares the descriptors, then the `Int` fields inline and the strings through the string's equality, and no function calls `prism_rt_word_equals`

### Requirement: A Data Class's Members Read Its Table
A data class whose properties are numbers, `Char`, `Boolean`, `String`, `Unit`, words or nullables of them, and whose base is in its own unit, MUST have a table of its properties (names, offsets, kinds) in its unit's data, and its members `equals`, `hashCode` and `toString` MUST each be one call of the runtime's entry with the table. Adjacent properties compared by their bits MUST be compared as one range. Other data classes' members MUST be glue.

#### Scenario: The member equals in the IR dump
- **WHEN** `data class P(val x: Int, val s: String)` is declared and compared with `==` and `prism dump-clif main.prism` runs
- **THEN** the member `equals` calls `prism_rt_data_equals_owned` with the class's table, and `hashCode` and `toString` call their entries likewise

### Requirement: Calls of copy and componentK Are Written at the Call
No unit MUST compile the generated `copy` or `componentK` for a call that may read every property it keeps: a call of `copy` MUST construct the class from the written arguments and the receiver's other properties where it is written, and a call of `componentK` or a destructuring MUST read the property. Only a `copy` keeping a property less visible than itself, or beside another member named `copy`, MUST be compiled by its unit.

#### Scenario: No copy in the IR dump
- **WHEN** `data class P(val x: Int, val s: String)` is declared, `p.copy(x = 2)` and `val (a, b) = p` are written and `prism dump-clif main.prism` runs
- **THEN** the unit has no function `copy`, `copy#default` or `component1`

### Requirement: An Enum Class Has a Registered Type Id
An enum class's descriptor MUST ask for a type id, and its word form MUST be the narrow immediate of that id with the ordinal as payload. The descriptor's equality, hash and text entries MUST answer from static data of the unit (names, hashes), without initializing the entries' properties.

#### Scenario: The word of an entry
- **WHEN** `enum class Mode { On, Off }` and `fun word(): Any = Mode.Off` are declared and a Rust test calls `word` after linking
- **THEN** it returns `1 << 32 | id << 2 | 1` for the id the registry gave `Mode`'s fingerprint, an id of 16 or more

### Requirement: An Object's Storage Is Read Without a Share
An object's instance and an enum class's entry table MUST live in top-level storage of their unit, initialized as top-level values are; a read of an initialized object MUST take no share of it, since its storage is not written while `main` runs.

#### Scenario: Reading an object in a loop
- **WHEN** `object Counter { var n: Int = 0 }` and `fun bump() { Counter.n += 1 }` are declared and `prism dump-clif main.prism` runs
- **THEN** `bump` tests the storage's state byte, loads the instance and writes its field, and calls no retain or release

### Requirement: A Loop Over a State List Calls the Member Its Descriptor Names
A loop's `iterationForm` MUST tell an `ArrayList` (its class id at its display depth), an object whose descriptor's iteration entry is set, and any other word apart, in line. `iterationList` MUST call the code of that entry's slot indirectly with the object, lent as a member's receiver is, as a virtual call does; an error the member raises unwinds as any call's. The class's tables fingerprint MUST cover the entry (hot-reload, "A Reload That Changes a Class's Tables Runs main Again").

#### Scenario: A loop over a state list makes no iterator
- **WHEN** the todo app's typing frame runs, whose `TodoScreen` loops over the state list `list.items` with a `for`
- **THEN** the frame allocates 3 objects, as before state lists were classes, and `app_frame_timing` reads that count: the loop makes no `StateListIterator`

### Requirement: A Foreign Function Is Called Through Its Shim
An item of a Rust module MUST be an external of that module whose entry is its shim in the loaded library, called directly with the external convention ("Externals Pass Numbers at Their Width"), a `String` lent as `&String`, the address of the place holding it, and the call's location last; the shim MUST give a `String` result as a new reference and MAY raise, as its last action. A program that imports no Rust module MUST NOT look for foreign entries.

#### Scenario: A call over numbers
- **WHEN** a crate exports `pub fn add(a: i32, b: i64) -> i64` and a program prints `add(2, 40L)`
- **THEN** the shim is called with a 32-bit and a 64-bit integer and a location, and `42` is printed

#### Scenario: A lent string is not copied
- **WHEN** a program calls an exported `pub fn count(text: &str) -> usize` with a string of ASCII text under `--check-allocations`
- **THEN** the call allocates nothing and the run reports no leak

### Requirement: A Library Is Refused Unless It Matches
Before any code of a program runs, `prism run` MUST load the library, hand it the runtime table, and refuse it with `E6006`, naming the reason, when its table version is newer than the runtime's, it was built with `panic = "abort"`, or the record of an item the program was checked against differs from the one the loaded library exports.

#### Scenario: A library rebuilt behind the session
- **WHEN** a Rust test loads a library whose exported record of `greet` differs from the record the program was checked against
- **THEN** loading fails with `E6006`, saying that the library does not match the records the program was checked against

### Requirement: The Runtime's Arrays
The runtime MUST provide one array object, the standard header, a 32-bit length and its elements inline, of words or of 32-bit integers, with the runtime's descriptors (a word array releases and traces its words). The library's internal `WordArray` and `IntArray` MUST be these; `size`, `get` and `set` MUST be lowered inline, `set` storing the new word before releasing the old.

#### Scenario: A word array in the IR dump
- **WHEN** `prism dump-clif` runs on a library test module reading and writing a `WordArray`
- **THEN** a read is a load at the element's offset and a share, a write a store followed by a release of the old word, and neither calls the runtime

#### Scenario: Static empty arrays
- **WHEN** a Rust test of the runtime releases the static empty word array 100,000 times more than it retains it
- **THEN** it is never freed, and an `ArrayList` made with no capacity allocates nothing until its first `add`

### Requirement: ArrayList Reads and Loops Are Inline After a Class Test
A `for` loop, `xs[i]` or `xs.size` on a receiver whose static type is an interface `ArrayList` implements MUST compare the object's class id with `ArrayList`'s and, when equal, run inline (the loop's step: the count's check and the load after the array's own bounds check, the head having tested the length; `xs[i]`: the bounds check against the length and the load), and otherwise the interface call; both MUST give the same results and errors.

#### Scenario: Two forms of one loop
- **WHEN** `prism dump-mir` and `prism dump-clif` run on `fun f(xs: MutableList<Int>): Int { var s = 0; for (x in xs) s += x; return s + xs[0] + xs.size }`
- **THEN** the MIR's loop branches on the built-in `iterationForm` (`mir`, "For Loops Over Interfaces Branch on ArrayList") and its read and size are interface calls, which the IR branches on a class test of `xs` into an inline load after the bounds check against the length and the length's load, and the interface call otherwise; the loop's step loads the count, compares it with the one read before the loop, and loads the element after the array's bounds check, with no other compare

### Requirement: Word Equality, Hash and Text Reach Overrides From Generated Code
`==`, `hashCode()` and `toString()` on words in generated code MUST allow an error raised by a user's `equals`, `hashCode` or `toString` override to unwind like any other: adapters invoked through the runtime's word operations (`prism_rt_word_equals`, `_equals_at`, `_hash`, `_to_string`, `_default_text`) MUST leave a raised error pending (`prism_rt_pend_error`), and the word operations MUST raise it last holding nothing. Only the runtime's own Rust callers keep the fatal boundary.

#### Scenario: An equals that raises inside contains
- **WHEN** `class Bad { override fun equals(other: Any?): Boolean = listOf<Int>()[0] == 0 }` is declared and a headless app's handler calls `listOf(Bad()).contains(Bad())`, and the script clicks twice
- **THEN** each click reports `IndexOutOfBoundsException` uncaught in an event handler, and the app keeps running

### Requirement: Throwing an Object Raises It Directly
`throw` MUST call `prism_rt_throw` with the owned `Throwable` object reference, unwinding directly with that reference as the error word without allocating a wrapper record. Allocating any class under `Throwable` MUST store its constructor's creation site at `Throwable`'s location offset.

#### Scenario: Thrown object is raised without a wrapper
- **WHEN** `prism dump-clif` runs on `import /prism/core/exceptions` and `fun f(e: Throwable): Nothing { throw e }`
- **THEN** `f` calls `prism_rt_throw` with the retained `Throwable` reference and allocates no `RuntimeError`

### Requirement: Try Calls Its Outlined Body Behind a Protected Call
A `try` MUST call its outlined body through the protected call. On a non-zero error word, each `catch` clause MUST test a thrown object by its class display and a `RuntimeError` record by the runtime's kind table, materializing the library exception object only when a clause binds the error.

#### Scenario: Protected call in try IR
- **WHEN** `prism dump-clif` runs on a function containing `try { work() } catch (e: Exception) { 0 }`
- **THEN** the function calls its outlined `try` body through `prism_rt_protected_call`

### Requirement: Static Property Objects
For each delegated declaration, the code unit MUST emit one static object whose header holds `STATIC_COUNT_WORD` and the runtime's `KProperty` descriptor (`SingleInterfaceDescriptor` with `KPROPERTY_INTERFACE_ID` and a one-slot interface table for `name`) and whose contents hold the pointer to the static string literal of the property's name. Passing the `property` argument MUST load that static address without heap allocation, even when the file does not import `/prism/core/k_property`.

#### Scenario: Passing a delegated property allocates nothing
- **WHEN** a program delegates to a delegate that reads `property.name`, checks `property is KProperty<*>` and stores `property` in a local `Any`, and runs with `--check-allocations` and an allocation counter
- **THEN** `property.name` returns the property's name, `property is KProperty<*>` is `true`, and passing `property` makes zero heap allocations

### Requirement: Property Names Beside Descriptors
In a run with cycle reporting enabled, each compiled class, struct and closure descriptor MUST carry static metadata naming its traced properties or captures in trace order and marking nullable class or interface properties and lambda `this`-captures. Without cycle reporting, the backend MUST emit no metadata bytes and no extra instructions, and a unit's cache code key MUST include the report switch so cached units with and without metadata stay separate.

#### Scenario: Property metadata is omitted when cycle reporting is off
- **WHEN** a Rust test lowers a file declaring `class Node(val name: String) { var next: Node? = null }` with cycle reporting off and inspects its descriptor and data symbols
- **THEN** the descriptor's field-names flag is 0 and no property-name table data is emitted

#### Scenario: Property metadata names traced fields and marks weak candidates when cycle reporting is on
- **WHEN** a Rust test lowers a file declaring `class Node(val name: String) { var next: Node? = null; val items: MutableList<Node> = mutableListOf() }` with cycle reporting on and reads its descriptor's field-name table
- **THEN** the descriptor's field-names flag is set and the table names `next` (marked as a nullable class/interface reference) and `items` (not marked as a nullable class/interface reference) in trace order

#### Scenario: Code cache entries separate units with and without property metadata
- **WHEN** a program runs with the cache without cycle reporting and then with `--check-allocations`
- **THEN** the two runs do not share a unit code entry and each produces the descriptor form its switch requires
