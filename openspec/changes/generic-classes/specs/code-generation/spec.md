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
