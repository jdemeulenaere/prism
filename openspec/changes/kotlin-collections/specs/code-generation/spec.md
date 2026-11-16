## ADDED Requirements

### Requirement: The Runtime's Arrays
The runtime MUST provide one array object, the standard header, a 32-bit length and its elements inline, of words or of 32-bit integers, with the runtime's descriptors (a word array releases and traces its words). The library's internal `WordArray` and `IntArray` MUST be these; `size`, `get` and `set` MUST be lowered inline, `set` storing the new word before releasing the old.

#### Scenario: A word array in the IR dump
- **WHEN** `prism dump-clif` runs on a library test module reading and writing a `WordArray`
- **THEN** a read is a load at the element's offset and a share, a write a store followed by a release of the old word, and neither calls the runtime

#### Scenario: Static empty arrays
- **WHEN** a Rust test of the runtime releases the static empty word array 100,000 times more than it retains it
- **THEN** it is never freed, and an `ArrayList` made with no capacity allocates nothing until its first `add`

### Requirement: ArrayList Reads and Loops Are Inline After a Class Test
A `for` loop, `xs[i]` or `xs.size` on a receiver whose static type is an interface `ArrayList` implements MUST compare the object's class id with `ArrayList`'s and, when equal, run inline (the index loop with its modification checks, the bounds-checked load), and otherwise the interface call; both MUST give the same results and errors.

#### Scenario: Two forms of one loop
- **WHEN** `prism dump-mir` and `prism dump-clif` run on `fun f(xs: MutableList<Int>): Int { var s = 0; for (x in xs) s += x; return s + xs[0] + xs.size }`
- **THEN** the MIR's loop branches on the built-in `isArrayList` (`mir`, "For Loops Over Interfaces Branch on ArrayList") and its read and size are interface calls, which the IR branches on a class test of `xs` into an inline load after the bounds check against the length and the length's load, and the interface call otherwise

### Requirement: Word Equality, Hash and Text Reach Overrides From Generated Code
`==`, `hashCode()` and `toString()` on words in generated code MUST test identical words, immediates and null inline and call an object's descriptor entry from generated code, so that an error raised by a user's `equals`, `hashCode` or `toString` unwinds like any other; only the runtime's own Rust callers keep the protected call that ends the program on an error.

#### Scenario: An equals that raises inside contains
- **WHEN** `class Bad { override fun equals(other: Any?): Boolean = listOf<Int>()[0] == 0 }` is declared and a headless app's handler calls `listOf(Bad()).contains(Bad())`, and the script clicks twice
- **THEN** each click reports `IndexOutOfBoundsException` uncaught in an event handler, and the app keeps running

## REMOVED Requirements

### Requirement: Lists Are a Pointer, a Size and a Capacity
**Reason**: The built-in list is gone; a list is an object of a library class over the runtime's array ("The Runtime's Arrays").
**Migration**: None.

### Requirement: A List Owns a Buffer Exactly When It Has Capacity for Sized Elements
**Reason**: As above; an `ArrayList` holds a word array, the static empty one until its first `add`.
**Migration**: None.

### Requirement: Lists Grow by Doubling
**Reason**: Growth is `ArrayList`'s, written in Prism (one and a half times, as Kotlin's).
**Migration**: None.

### Requirement: Element Accesses Are Bounds Checked
**Reason**: Bounds are checked by the classes and the inline read ("ArrayList Reads and Loops Are Inline After a Class Test"), raising `IndexOutOfBoundsException`.
**Migration**: None.

### Requirement: List Drop and Clone Glue Handle Every Element
**Reason**: No glue per element type: a word array releases its words; collections are not cloned.
**Migration**: None.

### Requirement: List Equality and Search Are Glue
**Reason**: Equality and search are the classes' `equals`, `indexOf` and `contains`, over word equality.
**Migration**: None.
