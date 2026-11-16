## MODIFIED Requirements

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

## ADDED Requirements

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
