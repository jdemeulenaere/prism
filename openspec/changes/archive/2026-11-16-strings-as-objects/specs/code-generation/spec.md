# Spec Delta: code-generation

## ADDED Requirements

### Requirement: Every String Has the Runtime's Descriptor
The header of every string object, a literal or one made at run time, in any module, MUST hold the address of the runtime's one `String` descriptor. That descriptor MUST have no drop and no trace entry and be flagged as never part of a cycle and as a value without identity; its equality, hash and text entries MUST be the string's `==`, its `hashCode()` and the string itself.

#### Scenario: A string behaves the same in a word
- **WHEN** `fun main() { val s = "ab" + 1.toString(); val a: Any = s; val b: Any = "ab1"; println(a == b); println(a.hashCode() == s.hashCode()); println(a.toString()); println(a is String) }` runs with `--check-allocations`
- **THEN** it prints `true`, `true`, `ab1` and `true`, and the exit status is 0

### Requirement: Sharing and Releasing a String
A share of a string place MUST load the reference and add one reference to its object's count word in place, with no call, after a test for `null` when the place is a `String?`. A drop of a string MUST call `prism_rt_object_release`, or `prism_rt_object_release_at` as drop glue. No unit MUST generate drop, clone or equality glue for `String` itself.

#### Scenario: A share is counted in place
- **WHEN** `fun twice(s: String): String { val t = s; return t + s }` is declared and `prism dump-clif main.prism` runs
- **THEN** the body of `twice` adds to a count word in place where `t` is initialized, calls the runtime's concatenation once and its object release for `t` and `s`, and calls no clone function

### Requirement: Variable-Size Objects Are Freed by Their Contents
A descriptor flagged as variable-size MUST describe objects whose allocation the runtime computes from their contents: for a string, the header, the two length words, the bytes padded to a multiple of 4, and 4 bytes for every 64 units after the first 64 when the text is not ASCII. Freeing such an object MUST give the allocator the size and alignment it was allocated with. Only the runtime defines such descriptors.

#### Scenario: Strings of every size are freed with their size
- **WHEN** a Rust test of the runtime makes and releases, under the allocation check with its quarantine, strings of every byte length from 0 to 300, ASCII and not, with and without a lone surrogate, by each creation path
- **THEN** no invalid free is reported, no allocation is live, and each string's block has the size class of the size its lengths give

## MODIFIED Requirements

### Requirement: Keepable Closures Compare and Duplicate Their Environments
A closure that captures nothing, or whose captures are pointers, shares, owned `Copy` values and owned strings, MUST have an environment equality entry, comparing two environments' captures in capture order: a pointer by its address, a share by its allocation, and a `Copy` value or a string with `==`. When such a closure's environment is allocated and needs no drop (it owns no share and no string), it MUST also have an environment duplicate entry returning a new allocation holding a copy of the captures. Every other closure MUST have neither.

#### Scenario: Entries of closures
- **WHEN** `fun keep(f: escaping () -> Unit) {}` and `fun main() { val a = 1L; val b = 2L; keep { println(a + b) }; val s = "x" + "y"; keep { println(s) } }` are declared and `prism dump-clif main.prism` runs
- **THEN** it prints `main::main#closure0#equals-environment` and `main::main#closure0#duplicate-environment`, and for `main::main#closure1`, which owns a string, `main::main#closure1#equals-environment` and no duplicate entry

### Requirement: Scalar Values Are Represented Natively
A `Byte`, a `Short`, an `Int` and a `Long` MUST be integers of 8, 16, 32 and 64 bits, a `Float` and a `Double` IEEE 754 floats of 32 and 64 bits, a `Boolean` a byte holding 0 or 1, a `Char` a 32-bit integer holding one UTF-16 unit, zero-extended, and a reference a pointer. `Unit` and `Nothing` MUST have no representation: a `Unit` parameter or result is left out of a function's signature, and a function returning `Nothing` has no result. Functions MUST use the host platform's C calling convention.

#### Scenario: Signatures of scalar functions
- **WHEN** `fun f(n: Int, b: Bool, c: Char, d: Double, r: &Int): Double = d` and `fun g(n: Int) {}` are declared and `prism dump-clif main.prism` runs
- **THEN** `f` takes a 32-bit integer, an 8-bit integer, a 32-bit integer, a 64-bit float and a pointer and returns a 64-bit float, and `g` takes a 32-bit integer and returns nothing

#### Scenario: Signatures over every number type
- **WHEN** `fun h(b: Byte, s: Short, l: Long, x: Float): Long = l` is declared and `prism dump-clif main.prism` runs
- **THEN** `h` takes an 8-bit, a 16-bit and a 64-bit integer and a 32-bit float, and returns a 64-bit integer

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

### Requirement: Hash and Text Entries
A descriptor's hash entry MUST take a value's address and return the hash in the low 32 bits of its result. Its text entry MUST take a value's address and return a reference to a string, which the caller owns. Without a hash entry, an object's hash MUST depend on its type alone when its descriptor has an equality entry and on its identity otherwise. Without a text entry, its text MUST be its descriptor's name, `@` and its hash in hexadecimal.

#### Scenario: Entries of a descriptor defined in Rust
- **WHEN** a Rust test of the runtime defines a descriptor with recording equality, hash and text entries, allocates two objects of it, and calls `prism_rt_word_equals` with both, then `prism_rt_word_hash` and `prism_rt_word_to_string` with the first
- **THEN** the equality entry is called once with the two references, the hash is the low 32 bits of what the hash entry returned, and the text is the string the text entry returned

#### Scenario: An object without entries
- **WHEN** a Rust test of the runtime allocates two objects of a descriptor named `demo::Handle` with no equality, hash or text entry
- **THEN** each equals itself and not the other, the hash of one is the same on two calls and differs from the other's, and the text of each is `demo::Handle@` followed by its hash in hexadecimal

### Requirement: Owned Environments Are One Allocation
A closure that owns at least one capture, unless its environment is held inline, MUST allocate its environment once where it is built, with exactly the size and alignment of the environment's layout: each owned capture by value and each borrowed capture as a pointer, laid out like a struct's fields. Calling the closure MUST NOT allocate.

#### Scenario: An owning closure allocates once
- **WHEN** `fun make(s: String, n: Int): () -> Int = { s.length + n }` is declared and `prism dump-clif main.prism` runs on a file holding it and `fun main() { val g = make("abc", 1); println(g() + g()) }`
- **THEN** the body of `make` calls the runtime's allocation function once and `main::make#closure0` calls none, and `prism run --check-allocations main.prism` prints `8`, reports no live allocation and exits with status 0: a string is one word, so the string and the `Int` take two words, which are not held inline

## RENAMED Requirements

- FROM: `### Requirement: Strings Are a Pointer, Two Lengths and a Capacity`
- TO: `### Requirement: A String Is One Word`
- FROM: `### Requirement: A String Owns a Buffer Exactly When Its Capacity Is Positive`
- TO: `### Requirement: Results That Need No Object Allocate Nothing`
- FROM: `### Requirement: String Literals Are Static Data`
- TO: `### Requirement: String Literals Are Static Objects`
