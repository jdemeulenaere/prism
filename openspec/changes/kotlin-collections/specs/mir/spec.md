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

### Requirement: Vararg Lists Are Built by the Library Before the Call
A vararg's elements MUST be evaluated into operands in order, then passed to a call of the library's `ArrayList` builder writing a temporary of type `List<E>`, which the call takes in the vararg's place; no element passes the shared empty list, and a spread passes the builder's copy of its collection.

#### Scenario: A vararg call in MIR
- **WHEN** `prism dump-mir` runs on `fun sum(vararg xs: Int): Int = xs.size` and `fun f(): Int = sum(1, 2)`
- **THEN** `f` calls the builder with the two operands, then `sum` with its result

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
