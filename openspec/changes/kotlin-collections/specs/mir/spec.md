## ADDED Requirements

### Requirement: Array Operations Are Rvalues
A `WordArray` or `IntArray` read, write and `size` MUST be MIR rvalues and statements of their own (`array_get`, `array_set`, `array_size`), over an operand of the array and an `Int` index; a read of a word array MUST give an owned share, a write MUST consume its value. Making, copying and filling arrays MUST be calls of runtime entries.

#### Scenario: An array read and write in MIR
- **WHEN** `prism dump-mir` runs on a library test module whose function reads `a.get(i)` and writes `a.set(i, v)` of a `WordArray`
- **THEN** the body holds an `array_get` and an `array_set` statement, and no call of a list built-in

### Requirement: For Loops Over Interfaces Branch on ArrayList
A `for` loop whose iterable's static type is `ArrayList` or an interface it implements MUST evaluate the iterable once, test its class (`isArrayList`), and build one loop with one body whose start, test and step branch on the test: on an `ArrayList`, the count read once (`arrayListModifications`), the cursor against `arrayListLength`, and `arrayListNext` with the checks of "Changing a Collection While Iterating It Raises"; otherwise the protocol. The variable MUST be fresh each iteration.

#### Scenario: The two loops in MIR
- **WHEN** `prism dump-mir` runs on `fun f(xs: Iterable<String>): Int { var n = 0; for (s in xs) n += s.length; return n }`
- **THEN** after the iterable's local, a call of the built-in `isArrayList` decides between the built-in `arrayListModifications` and the interface call of `iterator`, the loop's test between `arrayListLength` against the cursor and `hasNext`, and its step between `arrayListNext` with the cursor and the count and the interface call of `next`, before one body

### Requirement: A Cast Read Through at Once Is a Borrow
A cast `x as C` to a class, `x` a binding or what a binding's shared borrow refers to, used only to read a `Copy` property as a value, MUST be lowered as a shared borrow of `x`, an unbox of it into a `&C` (the class test, no count) and the property copied at once into a temporary: no share, no drop. Every other use of a cast's result MUST take its share as before.

#### Scenario: A cast read through in MIR
- **WHEN** `prism dump-mir` runs on a loop over `&List<Shape>` whose body adds `(s as Square).side`
- **THEN** the body borrows the element, unboxes the borrow into a `&Square`, copies `side` out of it into a temporary, and holds no `share`, no `drop` of a `Square` and no unbox of a moved word

#### Scenario: A cast read through, against its source changing
- **WHEN** a program reads `(s as Square).side` with `s` a `var` replaced right after the read and in the same statement, the source's last other reference released before the read, the cast's result stored in a `val`, returned and passed to a function, and, as its own program, a cast that fails while the body holds other objects, under the allocation check
- **THEN** it prints what Kotlin prints, the failed cast ends the program with the class-cast error and releases what the frames hold once, and nothing leaks or is freed twice

### Requirement: Vararg Lists Are Built by the Library Before the Call
A vararg's elements MUST be evaluated into operands in order, each the word of its element, then passed to one call of the built-in `varargList` writing a temporary of type `List<E>`, which the call takes in the vararg's place; the backend lowers that built-in to the array of the words and a call of the library's `/prism/collections/vararg_list::varargList`, which gives an `ArrayList` over the array or, for no element, the shared empty list. A spread MUST pass the built-in `varargSpread` of its collection, lowered to a call of the library's copy.

#### Scenario: A vararg call in MIR
- **WHEN** `prism dump-mir` runs on `fun sum(vararg xs: Int): Int = xs.size` and `fun f(): Int = sum(1, 2)`
- **THEN** `f` boxes the two operands, calls the built-in `varargList` with them, then `sum` with its result

## REMOVED Requirements

### Requirement: Elements Are Index Projections of Their List
**Reason**: An element is the result of a `get` call; the built-in list's places are gone.
**Migration**: None.

### Requirement: For Loops Over Lists Walk Them by Index
**Reason**: Replaced by "For Loops Over Interfaces Branch on ArrayList".
**Migration**: None.

### Requirement: List Operations Are Built-In Calls
**Reason**: List operations are member calls; arrays have rvalues ("Array Operations Are Rvalues").
**Migration**: Dumps show member calls of the interfaces.

### Requirement: Vararg Lists Are Built Before the Call
**Reason**: Replaced by "Vararg Lists Are Built by the Library Before the Call".
**Migration**: Dumps show a call of the builder instead of `builtin varargList`.
