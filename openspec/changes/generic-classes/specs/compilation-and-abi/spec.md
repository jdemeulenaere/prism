## ADDED Requirements

### Requirement: Generic Classes Need No Instances
A use of a generic class or interface of another file at any type arguments MUST need no instance, no generic record and no cache entry of its own: the class's unit MUST compile its bodies once, and an edit of one of its bodies MUST check and compile no other file again.

#### Scenario: A body edit under two users
- **WHEN** `lib/box.prism` declares `public class Box<T>(public val value: T) { public fun get(): T = value }`, `app/a.prism` and `app/b.prism` import it and use `Box<Int>` and `Box<Long>`, `app/main.prism` imports both, the program runs with `prism run --explain-cache app/main.prism`, the body of `get` is changed to `return value`, and the program runs again
- **THEN** the second run lists `lib/box.prism` as `checked` and `app/a.prism`, `app/b.prism` and `app/main.prism` as `reused`, and lists no instance entry for `Box`

### Requirement: An Override's Form Is Covered by Its Importers' Keys
Each file MUST give every override it knows the form (a word or a typed value at each parameter and the result) its own file gives it, whatever order it meets the classes in. An edit of a supertype that changes an override's form MUST change the check key of every file that calls the override, imported or not.

#### Scenario: An override's form follows its supertypes' edits
- **WHEN** `lib/base.prism` declares `public open class G<T>(val seed: T)` with `public open fun pick(x: T, flag: Boolean): T` and `public interface Src<T>`, `app/middle.prism` declares `public open class M : G<Double>(1.5)`, `app/model.prism` declares `public class C : M()` overriding `pick` at `Double` and `public class LongSrc(val n: Long) : Src<Long>`, `app/main.prism` imports `model` alone and calls both, and the program runs with `prism run --explain-cache --check-allocations` after each of these edits in turn: `pick` made `Double` in `G`; made `T` again; a second type parameter added to `G` (and `M`'s supertype given it); `G`'s bound made `Any`; `Src`'s parameter made `out`; an override of `pick` added to `M`; `pick` removed from `G` and introduced by `M`
- **THEN** each run lists `app/main.prism` as `checked`, except the run after `T` is restored, which lists it as `reused` (the cache holds the first run's entry for that content), and each prints what a run without the cache prints

## MODIFIED Requirements

### Requirement: Generic Signatures in the ABI
Phase 1 MUST record each exported function's, extension's, struct's, enum's, class's and interface's type parameters, in order, with their bounds and, for a class or interface, their variance. A type parameter in a signature, field, member or payload type MUST be recorded as a reference to its position, never bound to a type of the same name. The ABI hash MUST cover the number of type parameters, their bounds, their variance and these references, and MUST NOT depend on type parameter names.

#### Scenario: Type parameters recorded by position
- **WHEN** `lib/box.prism` declares `public struct T { val n: Int }`, `public struct Box<T>(val v: T)` and `public fun <A, B : Copy> pair(a: A, b: B): Box<A>`
- **THEN** the ABI records `Box` with one type parameter whose field `v` is type parameter 0, not the struct `T`, and `pair` with type parameters `A` (unbounded) and `B` (bounded by `Copy`), parameters of type parameter 0 and 1, and the return type `Box` from module `lib/box` applied to type parameter 0

#### Scenario: Changing a bound changes the ABI hash
- **WHEN** `public fun <T> keep(x: T): Int` becomes `public fun <T : Copy> keep(x: T): Int`, or `public struct Box<T>(val v: T)` gains a second type parameter
- **THEN** the exported ABI hash changes

#### Scenario: Renaming a type parameter of a struct
- **WHEN** `public struct Box<T>(val v: T)` becomes `public struct Box<U>(val v: U)`
- **THEN** the exported ABI hash is unchanged

#### Scenario: The type parameters of a class
- **WHEN** `lib/source.prism` declares `public interface Source<out T> { public fun next(): T }` and `public class Cell<T : Any>(public val value: T) : Source<T> { override fun next(): T = value }`, and is edited, each edit alone: `T` renamed `E` in `Cell`; `out` removed; the bound `Any` made `Any?`
- **THEN** `prism abi lib/source.prism` prints `Source<out T>` and `Cell<T : Any>` with the supertype `Source<T>` and the property `value` of type parameter 0, the same hash after the first edit and another after each of the others
