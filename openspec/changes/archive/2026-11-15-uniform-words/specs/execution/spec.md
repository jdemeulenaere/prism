## ADDED Requirements

### Requirement: A Value Converted to Any and Cast Back Is Unchanged
A value converted to an `Any` and cast back to its type MUST be the value it was: the same number, character or boolean, and for a share the same object. Converting a `Boolean`, a `Char` or a number of at most 32 bits MUST allocate nothing; a 64-bit number is boxed, and its box freed when the last word holding it is dropped. An `Any` MUST print as the value it holds.

#### Scenario: Numbers, characters and booleans in a list of words
- **WHEN** `fun main() { val xs: List<Any> = listOf(true, 'c', 1.5, 7); for (x in xs) println(x); val d = (xs[2] as Double) + 1.0; println(d); println(xs[1] as Char); println(xs[0] as Boolean && xs[3] as Int == 7) }` runs with `--check-allocations`
- **THEN** stdout is `true`, `c`, `1.5`, `7`, `2.5`, `c` and `true`, one per line, and the exit status is 0

#### Scenario: A share comes back as the same object
- **WHEN** `struct Counter { var n: Int }` is declared and `fun main() { val c = Rc(Counter(1)); val x: Any = c.clone(); val d = x as Rc<Counter>; d.n += 41; println(c.n) }` runs with `--check-allocations`
- **THEN** it prints `42` and exits with status 0

### Requirement: Type Tests Tell What a Word Holds
`e is T` MUST be `true` exactly when the word holds a value of the type `T`: a boolean, a character or a number of exactly that type, a share of exactly that contents type, for `Any` any value but `null`, and for a nullable type also `null`. `e !is T` MUST be its negation. A test MUST change nothing: no count, no value.

#### Scenario: Telling words apart
- **WHEN** `struct Todo { val id: Int }` and `fun kind(x: Any?): String = if (x is Boolean) "boolean" else if (x is Char) "char" else if (x is Double) "double" else if (x is Rc<Todo>) "todo" else if (x !is Any) "null" else "other"` are declared and `fun main() { println(kind(true)); println(kind('c')); println(kind(1.5)); println(kind(Rc(Todo(1)))); println(kind(null)); println(kind(Rc(1.5))) }` runs with `--check-allocations`
- **THEN** stdout is `boolean`, `char`, `double`, `todo`, `null` and `other`, one per line, and the exit status is 0

#### Scenario: A share of a number is not a number
- **WHEN** `fun main() { val boxed: Any = 7; val shared: Any = Rc(7); println(boxed is Int); println(shared is Int); println(boxed is Rc<Int>); println(shared is Rc<Int>); println(boxed == shared) }` runs with `--check-allocations`
- **THEN** stdout is `true`, `false`, `false`, `true` and `false`, one per line, and the exit status is 0

### Requirement: A Failed Cast Is a Runtime Error
A cast `e as T` of a word that does not hold a `T` MUST end the program with the runtime error `class cast: <found> cannot be cast to <type>`, located at the cast, where `<found>` is `null`, the name of the type of the number, character or boolean held, or the name of the object's type. A cast to a nullable type MUST accept `null`. This is the error that becomes Kotlin's `ClassCastException` when errors become exceptions.

#### Scenario: Casting a word to another type
- **WHEN** `struct Todo { val id: Int }` is declared and a `main` prints `before` and then runs `val x: Any = 'c'; println(x as Double)`, or `val y: Any? = null; println(y as Char)`, or `val z: Any = Rc(Todo(1)); println(z as Double)`, or `val w: Any = 1.5; println((w as Rc<Todo>).id)`
- **THEN** stdout holds `before` and a newline, stderr holds `panic: class cast: Char cannot be cast to Double`, `panic: class cast: null cannot be cast to Char`, `panic: class cast: main::Todo cannot be cast to Double` or `panic: class cast: Double cannot be cast to Rc<main::Todo>` respectively, with the location of the cast, and the exit status is 101

#### Scenario: A cast to a nullable type accepts null
- **WHEN** `fun main() { val y: Any? = null; val c = y as Char?; println(c == null); val d = y as? Double; println(d ?: 0.5) }` runs with `--check-allocations`
- **THEN** it prints `true` and `0.5` and exits with status 0

### Requirement: A Safe Cast Gives Null Instead of an Error
`e as? T` MUST give the value `e as T` gives when the word holds a `T`, and `null` otherwise, raising no error. A failed safe cast that consumed its operand MUST drop it at once, so a shared value it held alone is destroyed there.

#### Scenario: A failed safe cast drops what it consumed
- **WHEN** `struct Todo { val title: String }` with `operator mut fun Todo.drop() { println("drop $title") }` and `struct Other { val n: Int }` are declared and `fun main() { val x: Any = Rc(Todo("a")); val o = x as? Rc<Other>; println(o == null); val y: Any = 1.5; println((y as? Char) == null); println(y as? Double ?: 0.0) }` runs with `--check-allocations`
- **THEN** stdout is `drop a`, `true`, `true` and `1.5`, one per line, and the exit status is 0

### Requirement: Words Compare as the Values They Hold
`==` on two words MUST be `true` exactly when both are `null`, or both hold values of one type that are equal: two booleans, characters or integers of the same value; two `Double`s with the same bits, every NaN counting as one value; two shares whose contents are equal by their type's `==`. Values of different types MUST differ, whatever their values. `!=` MUST be its negation.

#### Scenario: Comparing numbers, characters and null as words
- **WHEN** `fun same(a: Any?, b: Any?): Boolean = a == b` is declared and `fun main() { println(same(1.5, 1.5)); println(same('a', 'a')); println(same(true, 'a')); println(same(7, 7.0)); println(same(null, null)); println(same(null, false)); val nan = 0.0 / 0.0; println(nan == nan); println(same(nan, nan)); println(0.0 == -0.0); println(same(0.0, -0.0)) }` runs with `--check-allocations`
- **THEN** stdout is `true`, `true`, `false`, `false`, `true`, `false`, `false`, `true`, `true` and `false`, one per line, and the exit status is 0

#### Scenario: Shares compare as words as they compare as shares
- **WHEN** `struct P { val x: Int, val name: String }` and `fun same(a: Any, b: Any): Boolean = a == b` are declared and `fun main() { println(Rc(P(1, "a")) == Rc(P(1, "a"))); println(same(Rc(P(1, "a")), Rc(P(1, "a")))); println(same(Rc(P(1, "a")), Rc(P(2, "a")))); println(same(Rc(P(1, "a")), Rc(1))) }` runs with `--check-allocations`
- **THEN** stdout is `true`, `true`, `false` and `false`, one per line, and the exit status is 0

#### Scenario: A word compared with a number
- **WHEN** `fun main() { val x: Any = 1.5; println(x == 1.5); println(x == 2.5); println('c' != x) }` runs with `--check-allocations`
- **THEN** stdout is `true`, `false` and `true`, one per line, and the exit status is 0: each number compared is boxed for the comparison and freed after it

### Requirement: Words Have Kotlin's Hash Codes and Texts
`hashCode()` of an `Any` MUST be Kotlin's for the value held: 1231 for `true` and 1237 for `false`, the code of a `Char`, an integer's value folded to 32 bits, a `Double`'s bits folded to 32 bits. Two words that are equal MUST have the same hash. `toString()` MUST be the text `print` writes for a number, character or boolean, and for an object its type's text, by default its name, `@` and its hash in hexadecimal.

#### Scenario: Hash codes and texts of words
- **WHEN** `fun main() { val xs: List<Any> = listOf(true, false, 'a', 1.5, 7); for (x in xs) println(x.hashCode()); val d: Any = 1.5; println(d.toString() + xs[0].toString() + xs[2].toString()); println("$d") }` runs with `--check-allocations`
- **THEN** stdout is `1231`, `1237`, `97`, `1073217536`, `7`, `1.5truea` and `1.5`, one per line, and the exit status is 0

#### Scenario: Equal shares have equal hashes
- **WHEN** `struct P { val x: Int }` is declared and `fun main() { val a: Any = Rc(P(1)); val b: Any = Rc(P(1)); println(a == b); println(a.hashCode() == b.hashCode()); println(a.toString() == b.toString()) }` runs with `--check-allocations`
- **THEN** stdout is `true`, `true` and `true`, one per line, and the exit status is 0

### Requirement: Words Are Counted Like Shares
A word that holds an object MUST count as one reference to it: `x.clone()` takes another, dropping a word gives one up, and the object is destroyed with its last reference, wherever the words are held (locals, fields, nullables, list elements, boxes, shares, closures, top-level values). A word that holds a boolean, a character or a number of at most 32 bits owns nothing.

#### Scenario: A shared value held by two words is dropped once
- **WHEN** `struct Todo { val title: String }` with `operator mut fun Todo.drop() { println("drop $title") }` is declared and `fun main() { val a: Any = Rc(Todo("a")); val b = a.clone(); val n: Any = 1.5; val m = n.clone(); println(a == b); println(n == m); println("end") }` runs with `--check-allocations`
- **THEN** stdout is `true`, `true`, `end` and `drop a`, one per line, and the exit status is 0

#### Scenario: Words in fields, lists, closures and top-level values
- **WHEN** `struct Slot { val value: Any, var next: Any? }` and `val KEPT: Any = 2.5` are declared and `fun main() { val s = Slot(1.5, null); var t = Slot('c', Rc(s)); t.next = 3.5; val xs: List<Any?> = listOf(t.value.clone(), null, KEPT.clone()); val f = { println(xs.size) }; f(); println(KEPT) }` runs with `--check-allocations`
- **THEN** it prints `3` and `2.5` and exits with status 0: the boxes of `1.5`, `3.5` and `2.5`, and the share of `s`, are each freed once

### Requirement: Leaked Boxes and Cycles Through Words Are Reported
Under `--check-allocations`, a box still live when `main` returns MUST be listed among the leaked objects by the name of its number type and the place where the number was converted, and an object that a live object holds through a word MUST be found through it, so that a cycle through a field of type `Any` or `Any?` is reported as a cycle.

#### Scenario: A cycle through a word and the box it holds
- **WHEN** `main.prism` declares `struct Node { var other: Any?, val weight: Any }` and `fun main() { val a = Rc(Node(null, 1.5)); a.other = a.clone(); println("end") }`, `Rc(` starting at line 6, column 13 and `1.5` at column 27, and runs with `--check-allocations`
- **THEN** stderr is exactly `allocation check: allocations still live at exit: 2 (56 bytes)`, `allocation check: objects still live at exit: 2`, `  Double, created at main.prism:6:27: 1`, `  main::Node, created at main.prism:6:13: 1`, `allocation check: reference cycles: 1` and `  main::Node (main.prism:6:13) -> main::Node (main.prism:6:13)`, one per line, and the exit status is 102

### Requirement: Boxes Are Counted by Type
While `--check-allocations` or `--frame-stats` is on, the runtime MUST count, per thread, the boxes made of each number type, and give the counts by type name to the code that asks for them, so that a test can bound the boxes a stretch of a program makes. Counting MUST allocate nothing, and without either option nothing MUST be counted.

#### Scenario: Counting the boxes of a function
- **WHEN** a Rust test compiles `fun box(d: Double): Any = d` and `fun tag(b: Boolean, c: Char): Any = if (b) c else b`, resets the box counts under the allocation check, calls `box` three times and `tag` twice, releasing each result, and reads the counts
- **THEN** the counts are `Double`: 3 and nothing else

#### Scenario: Nothing is counted without the options
- **WHEN** the same test runs the same calls with the allocation check and frame statistics off
- **THEN** the counts are empty

### Requirement: Word Coercions Meet Their Targets
On a release build on a developer machine, converting a `Char` to an `Any`, casting it back and dropping the word MUST cost at most 0.3 ns more than passing the `Char`, and converting a `Double`, casting it back and releasing its box at most 2.4 ns more than passing the `Double`. A timing benchmark MUST report both against their targets, with the costs of a word cloned and dropped, compared and tested; it MUST NOT fail a test run on the time alone.

#### Scenario: The word benchmark
- **WHEN** the ignored benchmark `word_timing` runs `prism run` on its programs of 100 million tags and 10 million boxes, and on their typed baselines, on a release build
- **THEN** it reports the cost of one tag and checked untag and of one box, checked unbox and release, as medians over repeated runs, against the 0.3 ns and 2.4 ns targets, and fails on a time only when `PRISM_ASSERT_TIMING=1` is set
