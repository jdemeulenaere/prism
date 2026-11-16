## ADDED Requirements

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

## MODIFIED Requirements

### Requirement: Scalar Values Are Represented Natively
A `Byte`, a `Short`, an `Int` and a `Long` MUST be integers of 8, 16, 32 and 64 bits, a `Float` and a `Double` IEEE 754 floats of 32 and 64 bits, a `Boolean` a byte holding 0 or 1, a `Char` a 32-bit Unicode scalar value, and a reference a pointer. `Unit` and `Nothing` MUST have no representation: a `Unit` parameter or result is left out of a function's signature, and a function returning `Nothing` has no result. Functions MUST use the host platform's C calling convention.

#### Scenario: Signatures of scalar functions
- **WHEN** `fun f(n: Int, b: Bool, c: Char, d: Double, r: &Int): Double = d` and `fun g(n: Int) {}` are declared and `prism dump-clif main.prism` runs
- **THEN** `f` takes a 32-bit integer, an 8-bit integer, a 32-bit integer, a 64-bit float and a pointer and returns a 64-bit float, and `g` takes a 32-bit integer and returns nothing

#### Scenario: Signatures over every number type
- **WHEN** `fun h(b: Byte, s: Short, l: Long, x: Float): Long = l` is declared and `prism dump-clif main.prism` runs
- **THEN** `h` takes an 8-bit, a 16-bit and a 64-bit integer and a 32-bit float, and returns a 64-bit integer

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
A parameter whose type is a `String`, a struct, an enum or a nullable laid out with a tag MUST be passed as the address of memory the caller owns for the duration of the call, and such a result MUST be written to memory whose address the caller passes before the other arguments. A function's machine signature MUST NOT depend on the layout of any type.

#### Scenario: Signature of a function over structs
- **WHEN** `struct Point : Copy { val x: Int, val y: Int }` and `fun f(p: Point, n: Int): Point = p` are declared and `prism dump-clif main.prism` runs
- **THEN** `f` takes three machine values, the result's address, the address of `p` and the 32-bit `n`, and returns nothing

#### Scenario: A field added keeps the signature
- **WHEN** `Point` of that file gains a field `val z: Int`
- **THEN** `prism dump-clif main.prism` shows the same signature for `f`

#### Scenario: Signature of a function over strings
- **WHEN** `fun greet(name: String, n: Int): String = name` is declared and `prism dump-clif main.prism` runs
- **THEN** `greet` takes three machine values, the result's address, the address of `name` and the 32-bit `n`, and returns nothing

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

### Requirement: Closure Code Is a Function With Its Own Slot
Each closure body outside a generic body MUST be compiled as a function of its file's code unit with its own function-table slot, named `<parent symbol>#closure<i>` after the body it is lowered in and its index there. Its signature MUST be its body's, with the environment's address after the result address and before the parameters.

#### Scenario: Closure functions in the IR dump
- **WHEN** `fun run(f: () -> Int): Int = f()` is declared and `prism dump-clif main.prism` runs on a file holding `fun main() { val a = 1; println(run { a + 1 }) }`
- **THEN** it prints the functions `main::run`, `main::main` and `main::main#closure0`, the last taking one pointer and returning a 32-bit integer, and `prism run main.prism` prints `2`

#### Scenario: Symbols of nested and default closures
- **WHEN** `fun run(f: () -> Int): Int = f()` and `fun pick(n: Int, f: () -> Int = { 3 }): Int = n + f()` are declared and `prism dump-clif main.prism` runs on a file holding `fun main() { println(run { run { 1 } }); println(pick(1)) }`
- **THEN** it prints the functions `main::main#closure0`, `main::main#closure0#closure0` and `main::pick#default(f)#closure0`, and `prism run main.prism` prints `1` and then `4`

### Requirement: Lists Grow by Doubling
A vararg's list of `n` elements (`listOf`'s among them) MUST have capacity exactly `n`, and no buffer for `n = 0`. A full list's `add` or `insert` MUST first grow it to twice its capacity, or to 4 from 0, moving elements bitwise through the runtime, so `add` takes amortized constant time; otherwise `add` MUST write in place without calling the runtime. `removeAt`, `removeLast` and `clear` MUST keep the capacity. A buffer size beyond a machine word MUST be the runtime error "out of memory".

#### Scenario: Growing during a million adds
- **WHEN** `fun main() { var xs = listOf<Int>(); for (i in 0..<1000000) xs.add(i); var sum = 0L; for (x in xs) sum += x; println(sum) }` runs with `--check-allocations`
- **THEN** it prints `499999500000`, reports no live allocation and exits with status 0

### Requirement: Element Accesses Are Bounds Checked
Computing the address of an element place MUST compare its index, sign-extended to a word and read as unsigned, with the list's size, and call the runtime's list-index error when it is not smaller, located at the source of the access. `insert` MUST accept an index from 0 to the size inclusive, and `removeLast` MUST call the runtime's empty-list error on an empty list.

#### Scenario: The bounds check in the IR dump
- **WHEN** `fun get(xs: &List<Int>, i: Int): Int = xs[i]` is declared and `prism dump-clif main.prism` runs
- **THEN** the body of `get` loads the size of the list, compares `i` with it, and calls the runtime's list-index error on the failing branch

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

### Requirement: Compositions and Scopes Are Library Structs
`Composition` and `RecomposeScope` MUST be laid out as the structs `/prism/compose/runtime` declares, one `Long` field each. Dropping a `Composition` MUST run its drop hook, which disposes the composition, through drop glue like any hooked type, with no special case in the backend.

#### Scenario: Layout of a composition
- **WHEN** `prism dump-layout main.prism` runs on a file declaring `struct Screen { val c: Composition, val s: RecomposeScope }` and `fun f(s: Screen) {}`
- **THEN** it shows `Screen` with size 16 and alignment 8, and `prism/compose/runtime::Composition` and `prism/compose/runtime::RecomposeScope` with size 8, each holding the field it declares

#### Scenario: The drop glue of a composition calls its hook
- **WHEN** `prism dump-clif` runs on `struct Screen { val c: Composition }` and `fun f(s: Screen) {}`
- **THEN** the drop glue of `Screen` calls that of `prism/compose/runtime::Composition`, which calls the hook `prism/compose/runtime::Composition.drop` through its slot, and nothing in the unit calls `prism_compose_dispose` directly

### Requirement: A Box Is a Pointer to an Exactly Sized Allocation
A `Heap<T>` value MUST be a non-null pointer to its contents, held in an allocation of exactly the size and alignment of `T` made through the runtime. Constructing a box MUST evaluate its argument before allocating. A box of a zero-sized `T` MUST allocate nothing and hold a non-null address aligned for `T`. A `Heap<T>?` MUST stay one pointer, `null` being 0.

#### Scenario: Constructing a box allocates its contents' size
- **WHEN** `struct Point : Copy { val x: Int, val y: Int }` and `fun f(p: Point): Heap<Point> = Heap(p)` are declared and `prism dump-clif main.prism` runs
- **THEN** the body of `f` calls the runtime's allocation function with size 8 and alignment 4 and writes `p` into the allocation

#### Scenario: A box of a zero-sized value allocates nothing
- **WHEN** `struct Marker : Copy {}` is declared and `fun main() { val h = Heap(Marker()); val g = h.clone(); println(1) }` runs
- **THEN** it prints `1`, and the program makes no allocation

### Requirement: Objects Have a Sixteen-Byte Header
The allocation of a share MUST be an object: its contents preceded by a 16-byte header, the count word at the contents' address minus 16 and the address of a type descriptor of the contents' type at minus 8. The allocation MUST be aligned to the larger of 16 and the contents' alignment, so that a reference is a non-zero multiple of 16, and hold nothing else but padding before the header. The descriptor word MUST NOT change while the object lives.

#### Scenario: The header of a new object
- **WHEN** a Rust test compiles `fun make(): Rc<Int> = Rc(7)`, calls it and reads the 16 bytes before the address it returns
- **THEN** the address is a multiple of 16, the count word is 65536, and the other word points at a descriptor with the name `Int`, the size 4 and the alignment 4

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

### Requirement: Every Unbox Checks the Word Before Reading It
An unbox or a type test MUST decide from the word alone, and MUST load nothing through a word that is 0 or has bit 0 set. It MUST test an immediate kind by comparing the word's low 32 bits with the kind's tag, a 64-bit number by the header's descriptor word being the address of the runtime's descriptor, `Any` by the word not being 0, and a nullable type by 0 or its payload's test. A passing unbox MUST give the high 32 bits, or the box's contents.

#### Scenario: Unboxing in the IR dump
- **WHEN** `fun c(x: Any): Char = x as Char` and `fun d(x: &Any?): Double = x as Double` are declared and `prism dump-clif main.prism` runs
- **THEN** `c` compares the low 32 bits of the word with 17 and returns the word shifted right by 32; `d` tests the word for 0 and for bit 0 before it loads the 8 bytes before the address, compares them with the address of `prism_rt_double_descriptor`, and returns the 8 bytes at the address; and each calls `prism_rt_class_cast_failed` only from a block of its own

#### Scenario: Every kind of word against every kind of type
- **WHEN** a Rust test compiles `fun isBoolean(x: &Any?): Boolean = x is Boolean` and its likes for `Char`, `Double`, `Int`, `Long`, `Rc<Int>`, `Any` and `Double?`, and calls each with 0, the words of `true` and of `'a'`, a boxed 1.5, the immediate 7, a boxed `7L` and a share of 7, under the allocation check
- **THEN** each test of a type passes for the one word of that type and no other, the test for `Any` passes for every word but 0, the test for `Double?` passes for 0 and the boxed 1.5, no count word changes, and no free is invalid

### Requirement: Calls Go Through the Function Table
Every call of a top-level function, extension, default value generator or top-level `val` accessor, in the same file or another, other than a call of an external function ("External Functions Are Called by Symbol"), MUST load its target from the callee's slot in the program's function table and call it indirectly. A slot MUST keep its address for the life of the program, and a slot whose function is not linked MUST hold a stub that ends the program with a runtime error. No call MUST be inlined.

#### Scenario: Calls within and across files are indirect
- **WHEN** `app/main.prism` imports `/lib/math`, which declares `public fun twice(n: Int): Int = n * 2`, and declares `fun helper(): Int = 1` and `fun main() { println(twice(helper())) }`
- **THEN** `prism dump-clif app/main.prism` shows each of the two calls in `main` as a load from the callee's slot followed by an indirect call, and `prism run app/main.prism` prints `2`

#### Scenario: Recursive calls
- **WHEN** `fun fact(n: Long): Long = if (n <= 1) 1 else n * fact(n - 1)` and `fun main() { println(fact(20)) }` run
- **THEN** the program prints `2432902008176640000`

### Requirement: Keepable Closures Compare and Duplicate Their Environments
A closure that captures nothing or owns only `Copy` captures MUST have an environment equality entry, comparing two environments' captures with `==` in capture order. When such a closure's environment is allocated, it MUST also have an environment duplicate entry returning a new allocation holding a copy of the captures. Every other closure MUST have neither.

#### Scenario: Entries of closures
- **WHEN** `fun keep(f: escaping () -> Unit) {}` and `fun main() { val a = 1L; val b = 2L; keep { println(a + b) }; val s = "x" + "y"; keep { println(s) } }` are declared and `prism dump-clif main.prism` runs
- **THEN** it prints `main::main#closure0#equals-environment` and `main::main#closure0#duplicate-environment`, and neither for `main::main#closure1`
