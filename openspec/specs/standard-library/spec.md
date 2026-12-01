# Standard Library Specification

## Purpose
The standard library is the Prism source the compiler ships under the reserved root package `prism`, kept in the repository's top-level `library/` directory and embedded in the executable: which modules exist, how files import their names (no module is implicit; only the built-in types and their members are everywhere), the `external` and `intrinsic` declaration forms that only the library may use, and how the library is checked.

## Requirements

### Requirement: The Compiler Ships the Library
The `prism` executable MUST contain the source of every library file and MUST NOT read library files from disk. The sources MUST be the `.prism` files under the top-level `library/` directory of the compiler's repository, the module `prism/<path>` being the file `library/prism/<path>.prism`, a file of the package `prism` or of a package below it ("The Library's Files"). It MUST also contain the precompiled library, which `cargo build` makes from those sources.

#### Scenario: A library module is imported
- **WHEN** `app/main.prism` declares `import /prism/core`, `import /prism/system` and `fun main() { println(1); exitProcess(3) }`, in a workspace with no `prism` directory
- **THEN** `prism run app/main.prism` prints `1` and exits with status 3

#### Scenario: The composer module is not in the prelude
- **WHEN** `prism check --explain-cache main.prism` runs on a file without imports, and again after the file declares `import /prism/composer`
- **THEN** the first explanation names no `prism/composer.prism`, and the second names it

### Requirement: Library Modules Compile Like Workspace Files
A library file MUST go through every stage a workspace file does, when the compiler is built: Phase 1 extracts its ABI, Phase 2 checks its bodies, and its code is a unit of its own. Its generics are instantiated per program. A program MUST take from the precompiled library each library file it reaches whose entry is for that file's inputs (`compilation-and-abi`), and MUST NOT parse, check or compile such a file. Of the other library files it MUST parse only those it reaches.

#### Scenario: Unreached modules are not parsed
- **WHEN** `prism check --explain-cache main.prism` runs on a file without imports
- **THEN** its file lines name `prism/core/primitives.prism`, `prism/collections/list.prism` and `main.prism`, and no other library file

#### Scenario: An imported module is parsed
- **WHEN** `prism check --explain-cache main.prism` runs on a file that declares `import /prism/compose/runtime/remember`
- **THEN** its file lines name the two member files, `prism/compose/runtime/remember.prism` and `main.prism`, and no other library file

#### Scenario: A cold start compiles no library file
- **WHEN** `PRISM_CACHE=off prism run --explain-cache --headless examples/apps/todo/main.prism` runs on a release build
- **THEN** every line of a library file reads `  precompiled <path>`, the app's three files read `  checked`, and a Rust test counting the parses of a run of it finds none of a library file

### Requirement: External Functions Are Runtime Entry Points
An `external fun` MUST declare, without a body, a function the runtime provides under the C symbol equal to its name. A call MUST go directly to that symbol with the platform's C calling convention, through no function-table slot. Naming an external as a value MUST give an adapter closure that calls it, as for any function.

#### Scenario: An external called from library code
- **WHEN** `/prism/system` declares `private external fun prism_rt_exit(status: Int): Nothing` and `public fun exitProcess(status: Int): Nothing = prism_rt_exit(status)`
- **THEN** the Cranelift IR of the unit of `prism/system` calls the imported function `prism_rt_exit` directly in the body of `exitProcess`, with no load from a slot, and declares it with the signature of the runtime's entry

### Requirement: Values Crossing an External Call
An external's machine signature MUST be the one a Prism function of the same signature has. Number, `Bool` and `Char` parameters MUST be passed by value, each at its width (code-generation, "Externals Pass Numbers at Their Width"), and a `String` or `String?`, parameter or result, as its reference. Any other value, held in memory (structs, enums, nullables, lists, boxes, function values), and any reference MUST be passed by address, with a Prism callee's ownership. A result held in memory MUST be written through an address passed first; a `Nothing` result never returns.

#### Scenario: A string result through an address
- **WHEN** a library test module declares `external fun prism_rt_int_to_string(value: Int): String` and `public fun text(n: Int): String = prism_rt_int_to_string(n)`, and its unit is compiled
- **THEN** the external is declared with a 32-bit integer parameter and a pointer result, which matches the runtime's entry, and `text` returns the reference it is given, with no address passed for the result

#### Scenario: A borrowed string is the address of its place
- **WHEN** a library test module declares `external fun prism_rt_string_hash(text: &String): Int` and `public fun hash(s: &String): Int = prism_rt_string_hash(s)`, and its unit is compiled
- **THEN** the external is declared with one pointer parameter and a 32-bit integer result, which matches the runtime's entry: the pointer is the address of a place that holds the string's reference, as for any reference

### Requirement: Externals Take Composable Content
An external MAY take a parameter of composable function type, passed by address and moved like any function value. `/prism/compose/runtime`'s `composition` and `setContent` and `/prism/compose/ui`'s `runApp` MUST give their content to the runtime this way, and the runtime MUST run such content as a composition's root (compose, "Root Content Is Called With the Force Bit").

#### Scenario: Content given to an external
- **WHEN** a library test module declares `private external fun prism_compose_start_composable(content: compose () -> Unit): Long` and `public fun start(content: compose () -> Unit): Long = prism_compose_start_composable(content)`, and its unit is compiled
- **THEN** the external is declared with one address parameter and a 64-bit result, which matches the runtime's entry, and `start` passes it the address of its content, moved

### Requirement: External Declarations Are Restricted
An external MUST NOT be `public`, generic, an extension or `compose`, MUST NOT have default values, and MUST NOT return a type holding a reference. Each such declaration MUST be rejected with `E4029` (`InvalidLibraryDeclaration`), naming the rule it breaks.

#### Scenario: Externals that cannot be declared
- **WHEN** a library test module declares `public external fun prism_rt_a(): Int`, `external fun <T> prism_rt_b(x: T)`, `external fun Int.prism_rt_c()`, `external fun prism_rt_d(n: Int = 0)` and `external fun prism_rt_e(s: &String): &Int`
- **THEN** the type checker emits `E4029` for each of the five, naming the rule each breaks

### Requirement: Intrinsic Declarations
An `intrinsic fun` or `intrinsic val` MUST declare, without a body, a function or extension property whose calls the compiler lowers itself. The compiler MUST hold a catalog of its intrinsics. A library declaration naming no intrinsic of the catalog, or whose signature differs from the catalog's (visibility, receiver and mode, type parameters and bounds, parameter names and types, result), MUST be rejected with `E4029`.

#### Scenario: An unknown intrinsic is rejected
- **WHEN** a library test module declares `public intrinsic fun Int.squared(): Int`
- **THEN** the type checker emits `E4029`, saying that the compiler provides no intrinsic `squared` on `Int`

#### Scenario: An intrinsic with another signature is rejected
- **WHEN** a library test module declares `public intrinsic mut fun <T> List<T>.removeLast(count: Int): T`
- **THEN** the type checker emits `E4029`, showing the signature the compiler provides, `public intrinsic mut fun <T> List<T>.removeLast(): T`

### Requirement: Intrinsic Calls Are Typed by Their Signatures
A call of an intrinsic MUST be checked as a call of its declared signature, except for those the catalog types by a rule:
- `print` and `println` (`fun <T> print(value: &T)`) take an argument with a text form (type-system, "Output Built-In Arguments"), and `println` also none;
- `contains` and `indexOf` of `List<T>` also need `==` on `T`;
- `remember` also takes keys ("Remember Takes Up to Three Keys").

#### Scenario: A signature-typed intrinsic
- **WHEN** `fun f(xs: &mut List<Int>): Int = xs.removeLast(1)` is checked
- **THEN** the type checker emits `E4004`, since `removeLast` is declared with no parameter

#### Scenario: A rule-typed intrinsic
- **WHEN** `fun f() { println(); println(1) }` is checked
- **THEN** the file typechecks, although `println` is declared with one parameter

### Requirement: Remember Takes Up to Three Keys
A call of `remember` (`fun <T> remember(calculation: () -> T): T`, whose result the catalog types as a copy of a `Copy` `T` and as a shared borrow of any other `T`) MUST also accept up to three keys before the calculation, each typed by a type parameter of its own bounded by `Copy` and borrow-free (compose, "Remembering With Keys").

#### Scenario: Keys of remember
- **WHEN** `compose fun f(a: Int, b: Bool) { val x = remember(a, b) { 1 }; val y = remember(a, b, 'c', 1.5) { 2 } }` is checked
- **THEN** the type checker accepts the first call and reports an argument count error (`E4004`) for the second, which has four keys

### Requirement: Intrinsic Extensions Are Members
An intrinsic extension, and every extension that `/prism/core` declares on a built-in type, function or property, MUST be a member of its receiver type wherever it is in scope: everywhere for `/prism/core`'s, where its module is imported otherwise. A call or read of it, through `&`, `&mut` and `Heap<T>`, MUST use it before any extension, after fields, `clone()` and `unbox()`. A workspace extension of that name on that receiver type, where the member is in scope, MUST be `E4010`.

#### Scenario: A workspace extension named like a member
- **WHEN** a file declares `fun Int.toString(): String = "x"`, `fun String.length(): Int = 0`, `fun <T> List<T>.add(element: T) {}` and `fun <T> List<T>.isNotEmpty(): Bool = false`
- **THEN** the type checker emits `E4010` for each, saying that the member of `/prism/core` always takes precedence

#### Scenario: A workspace extension named like a helper
- **WHEN** a file declares `fun <T> List<T>.map(f: (&T) -> Int): Int = 0` and `fun f(xs: &List<Int>): Int = xs.map { x -> x }`
- **THEN** the file typechecks, and the call resolves to the file's own extension

### Requirement: Library-Only Declarations Are Rejected in the Workspace
A workspace file declaring anything `external` or `intrinsic`, or carrying one of the library's annotations ("Library Annotations") on a declaration or a field, MUST be rejected in Phase 1 with `E3002` (`LibraryOnlyDeclaration`), at the modifier or the annotation's `@`, with help saying that only the bundled library may declare them.

#### Scenario: External declarations outside the bundled library rejected
- **WHEN** a workspace file declares `external fun f(): Int` or `public intrinsic fun g(): Int`
- **THEN** `prism check` reports `E3002` at `external`, and at `intrinsic`

#### Scenario: Annotations outside the bundled library rejected
- **WHEN** a workspace file declares `@Keeper struct S(val n: Int)` or `@TrackCaller fun f(): Int = 1`
- **THEN** `prism check` reports `E3002` at the `@` of each

#### Scenario: Annotations on class members outside the bundled library rejected
- **WHEN** a workspace file declares a class whose member function is annotated `@TrackCaller`
- **THEN** `prism check` reports `E3002` at the member's `@`, as for a top-level declaration

### Requirement: Library Annotations
The library MAY use nine annotations: `@ExplicitGroupsComposable` on a `compose fun`, `@Keeper` on a struct, `@DrivesComposition`, `@Asserts` and `@TrueForNull` on a function, `@Embedded` on a `val` field, `@TrackCaller` on a function, external or property, a member function or a member property of a class or an interface included, `@ObservableRead` on a property lending a reference, and `@IterationList` on one member function of a final class. An `@IterationList` member MUST be final, have a body, no parameters and no type parameters, not be composable, and have a written return type that is an `ArrayList`; any other use, a second one in a class, or one on anything but a member of a final class MUST be `E4029`. A `for` loop over an object of the class, through the class or any interface it implements, MUST call that member once, when the loop starts, and walk the `ArrayList` it gives in place of the class's iterator (compose, "A Loop Over a State List Walks Its List"). A `@Keeper` struct MUST hold the borrows of the arguments of the call returning it; calling a `@DrivesComposition` function in composable code MUST be `E4030`. A member that tracks its caller MUST receive its call's location through every call of it, a call through a class or an interface table included: `@TrackCaller` on a member marks the function, or the getter and the setter of a property, that the declaration introduces (the first declaration of it in its hierarchy), and every override of a marked member tracks its caller, whatever it writes, its default accessors included; a mark on an override of a member that does not track its caller changes nothing.

#### Scenario: A keeper declared by its annotation
- **WHEN** a library test module `/prism/test` declares `@Keeper public struct Holder(private val n: Int)` and `@DrivesComposition public fun hold(content: () -> Unit): Holder = Holder(1)`, and a workspace file importing it declares `struct Counter(val n: Int, val name: String)`, `fun consume(s: Counter) {}` and `fun main() { val s = Counter(0, "c"); val h = hold { println(s.name) }; consume(s); val k = h }`
- **THEN** the borrow checker emits `E5005` at `s` in `consume(s)`, labelling the content's borrow of `s` and the later use of `h`

#### Scenario: A function that drives compositions
- **WHEN** a library test module `/prism/test` declares `@DrivesComposition public fun drive(): Unit {}`, and a workspace file importing it declares `compose fun Screen() { drive() }` and `fun later() { drive() }`
- **THEN** the type checker emits `E4030` at `drive` in `Screen`, and accepts `later`

#### Scenario: Iteration list misused in the library
- **WHEN** a library test module declares `@IterationList` on a top-level function, on a member of an open class, on a member with a parameter, on a member returning a `List<Int>`, on a member of an interface, or on two members of one class
- **THEN** the type checker emits `E4029` for each, naming the rule

### Requirement: Annotation Rules in the Library
In a library module, one of the library's annotations on a kind of declaration it does not apply to, one written twice on one declaration, and `@DrivesComposition` on a composable MUST be rejected with `E4029`, naming the rule. An annotation of a name that does not exist is rejected there as in any file ("Unknown Annotations Are Rejected").

#### Scenario: Misused annotations in the library
- **WHEN** a library test module declares `@Embedded public fun a(): Int = 1`, `@Keeper public fun b(): Int = 1`, `@ExplicitGroupsComposable public fun c(): Unit {}`, `@Keeper @Keeper public struct D(private val n: Int)` and `@DrivesComposition public compose fun E(): Unit {}`
- **THEN** the type checker emits `E4029` for each of the five

#### Scenario: A default content of a function driving a composition
- **WHEN** a library test module declares `@DrivesComposition public fun drive(content: compose () -> Unit = { }): Unit {}`
- **THEN** the declaration typechecks: the default content is an owned function value, moved like an argument

### Requirement: The Core Module
`/prism/core` MUST declare `print` and `println` as public intrinsics, and nothing else. The member files MUST declare the built-in types' members and the collection interfaces: `/prism/core/primitives` the `toString()` of `Int`, `Double`, `Bool` and `Char`, in Prism, and the intrinsic `val String.length: Int`; `/prism/collections/iterator`, `iterable`, `collection`, `list`, `set` and `maps` the interfaces of collections (collections).

#### Scenario: Core names need no import
- **WHEN** a file without imports declares `fun f(): Int { val s = 42.toString(); return s.length }`
- **THEN** it typechecks: `toString()` and `length` are members of built-in types

#### Scenario: Core functions are imported
- **WHEN** `import /prism/core` and `fun main() { val s = 42.toString(); println(s.length) }` run, and the same `main` is checked without the import
- **THEN** the first prints `2`, and the second is rejected with `E4001` for `println` alone

#### Scenario: Declarations of the core module
- **WHEN** `prism abi` prints the ABIs of the member files
- **THEN** that of `/prism/core/primitives` holds `public fun Int.toString(): String` and `public intrinsic val String.length: Int`, that of `/prism/collections/list` holds `public interface List<out E> : Collection<E>` with `public operator fun get(index: Int): E`, and none holds an external

### Requirement: Ending the Process
`/prism/system` MUST declare `public fun exitProcess(status: Int): Nothing`. A call MUST flush the program's output and end the process with exit status `status & 255`. No further code of the program MUST run, no drop MUST run, and the check of `--check-allocations` MUST NOT run, as for a runtime error. Under `prism run --watch`, it MUST end the program's run as `main` returning with that status does.

#### Scenario: Exiting with a status
- **WHEN** `import /prism/system` and `fun main() { val s = "a" + "b"; print(s); exitProcess(7); println("never") }` run with `--check-allocations`
- **THEN** stdout holds `ab`, stderr is empty, and the exit status is 7

#### Scenario: Only the low bits of the status
- **WHEN** a program calls `exitProcess(258)`
- **THEN** its exit status is 2

#### Scenario: Exiting under a watch session
- **WHEN** `prism run --watch --edits edits main.prism` runs `import /prism/system` and `fun main() { println(1); exitProcess(3); println("never") }`, with an edit script whose only step is `after exit` and changes the program to print `2` and exit with status 4
- **THEN** stdout holds `1` and `2`, each on its own line, stderr holds `watch: main returned with status 3; waiting for changes`, `watch: running main again` and `watch: main returned with status 4; waiting for changes`, and the session's exit status is 4

### Requirement: Converting Between Int and Double
The member module `/prism/core/conversions` MUST declare, as public intrinsics, `fun Int.toDouble(): Double` and `fun Double.toInt(): Int`, among the conversions of "The Core Module Declares the Number Members". As members of built-in types, they MUST need no import. Their behavior is that of the execution requirement "Int and Double Conversions".

#### Scenario: Conversions need no import
- **WHEN** a file without imports declares `fun half(n: Int): Double = n.toDouble() / 2.0` and `fun whole(d: Double): Int = d.toInt()`
- **THEN** it typechecks

#### Scenario: Conversions in the ABI of the core module
- **WHEN** `prism abi` prints the ABI of `/prism/core/conversions`
- **THEN** it holds `public intrinsic fun Int.toDouble(): Double` and `public intrinsic fun Double.toInt(): Int`

### Requirement: The Library Passes Its Own Checks
Every library file MUST pass `prism check` with no diagnostic and `prism fmt --check`, and every external MUST match the runtime's function table. The files the executable contains MUST be exactly the `.prism` files of the top-level `library/` directory.

#### Scenario: The library is checked by the compiler's tests
- **WHEN** `cargo test -p prism-cli --test library_tests` runs
- **THEN** it checks and formats every embedded file, compares every external with the runtime table, and compares the embedded file list with the files of `library/prism/`, failing on any difference

### Requirement: The Compose Module
`/prism/compose/runtime` MUST declare the composables `remember`, `key` and `currentComposer` as intrinsics, and in Prism: `Composition`, a `@Keeper` struct with a private handle and a drop hook disposing it; `composition`, `setContent` and `recompose`, annotated `@DrivesComposition`, the first two taking their content by value; `dump`; `RecomposeScope : Copy` over a private word, with `invalidate`; and `currentRecomposeScope`, annotated `@ExplicitGroupsComposable`.

#### Scenario: Signatures of the compose module
- **WHEN** `prism abi` prints the ABI of `/prism/compose/runtime`
- **THEN** it holds `@Keeper public struct Composition` with the private field `handle: Long`, `@DrivesComposition public fun composition(content: compose () -> Unit): Composition`, `@DrivesComposition public fun Composition.setContent(content: compose () -> Unit): Unit`, `@DrivesComposition public fun Composition.recompose(): Bool`, `public fun Composition.dump(): String`, `public intrinsic compose fun <T> remember(calculation: () -> T): T`, `public intrinsic compose fun key(value: Int, content: compose () -> Unit)`, `public intrinsic compose fun currentComposer(): Long`, `public struct RecomposeScope : Copy` with the private field `word: Long`, `public compose fun currentRecomposeScope(): RecomposeScope` and `public fun RecomposeScope.invalidate(): Unit`

#### Scenario: Members of a composition
- **WHEN** a file declares `import /prism/compose/runtime`, `import /prism/core`, `fun Composition.recompose(): Bool = false` and `fun main() { val c = composition { }; println(c.recompose()) }`, and runs with `--check-allocations`
- **THEN** stdout is `false`: the file's own extension shadows the imported one, as for any imported extension

### Requirement: The Current Composer
`/prism/compose/runtime` MUST declare `public intrinsic compose fun currentComposer(): Long`, Compose's `currentComposer`, which gives the composer word of the body running it, the word the protocol functions of `/prism/composer` take. Its call MUST add no group and make no region need one.

#### Scenario: Protocol calls inside a composable
- **WHEN** `compose fun Cell(n: Int) { val k = currentComposer(); val v = rememberInt(k, 7) { println("computed"); 42 }; println(v) }` and `fun main() { val n = mutableStateOf(1); val c = composition { Cell(n.value) }; n.value = 2; c.recompose() }` run with `import /prism/composer`, `import /prism/compose/runtime` and `import /prism/core`, under `--check-allocations`
- **THEN** stdout is `computed`, `42` and `42`, one per line: the word slot was kept in `Cell`'s group across the passes

### Requirement: The UI Modules Are Bundled
The compiler MUST ship the UI toolkit as the bundled files of `/prism/compose/ui`, `/prism/compose/foundation`, `/prism/compose/layout` and `/prism/compose/material3`, beside those of `/prism/compose/runtime`. Their files MUST be checked, formatted and compiled by the library tests like every bundled file, and their externals MUST match `prism-ui`'s and `prism-compose`'s entry points.

#### Scenario: The UI modules' externals match the entry points
- **WHEN** `library_tests.rs` checks and compiles every bundled file
- **THEN** every file of `prism/compose/ui`, `prism/compose/foundation`, `prism/compose/layout` and `prism/compose/material3` passes `prism check`, `prism fmt --check` and the backend's check of each external, with no `E6005`

#### Scenario: The UI modules are not in the prelude
- **WHEN** `prism check --explain-cache` runs on a file without imports, and then on the same file with `import /prism/compose/material3/text`
- **THEN** the first lists no file of `prism/compose/`, and the second lists `prism/compose/material3/text.prism` and the files it reaches through imports, `prism/compose/foundation/basic_text.prism` and `prism/compose/ui/modifier.prism` among them, and neither `prism/composer.prism` nor `prism/compose/material3/button.prism`

### Requirement: The UI Handles and Node Functions Are Written in Prism
The library MUST declare, in Prism and with no intrinsic: in `/prism/compose/ui/node`, `NodeId : Copy` and the composables `Node` and `LeafNode`, all `internal`, the two annotated `@ExplicitGroupsComposable`, which start node groups through the protocol; in `/prism/compose/ui/handler_id`, `HandlerId : Copy`, public, over an `internal` word, the word of a callback's registration, compared by it; and in `/prism/compose/ui/run_app`, `runApp`, annotated `@DrivesComposition`.

#### Scenario: The public UI declarations
- **WHEN** `prism abi` prints the ABIs of `/prism/compose/ui/run_app` and `/prism/compose/ui/handler_id`
- **THEN** the first holds `@DrivesComposition public fun runApp` with the parameters `title: &String`, `width: Int` and `height: Int`, each with a default, and `content: compose () -> Unit`, and the second the public struct `HandlerId : Copy` with its `internal` field `word` and no `equals` operator

#### Scenario: Calling runApp with its defaults
- **WHEN** `fun main() { runApp { } }` runs with `import /prism/compose/ui/run_app` under `prism run --headless` with the script `dump`
- **THEN** stdout is `window 800x600`: `width` and `height` took their defaults

#### Scenario: A handler id cannot be made by a program
- **WHEN** a file importing `/prism/compose/ui/handler_id` declares `fun forge(): HandlerId = HandlerId(1)` and `fun word(h: HandlerId): Int = h.word`
- **THEN** the type checker emits `E4007` for the construction and for `word`, each naming the `internal` field `word` of `prism/compose/ui/handler_id`

### Requirement: Library Names Are Imported
A file MUST see a public function, extension, struct, enum or value of a library file only through an import of that file, as for a workspace file: no library file is imported implicitly. Without the import, a use MUST be reported as for any unknown name (`E4001`) or member (`E4006`), and an annotation naming such a struct or enum MUST be `E4001`, never an opaque type, each with help naming the import (diagnostics, "Unresolved Library Names Suggest Their Import").

#### Scenario: Library functions are imported
- **WHEN** a file without imports declares `fun main() { println(1) }`, and the same file then declares `import /prism/core`
- **THEN** the first is rejected with `E4001` for `println`, with help naming `import /prism/core`, and the second runs and prints `1`

#### Scenario: Library helpers are imported
- **WHEN** a file without imports declares `fun f(xs: &List<Int>): Int = xs.sumOf { x -> x }`, and the same file then declares `import /prism/collections/sum_of`
- **THEN** the first is rejected with `E4006` for `sumOf`, with help naming `import /prism/collections/sum_of`, and the second typechecks

#### Scenario: Members of a library type are imported
- **WHEN** a file without imports declares `fun f(scope: RecomposeScope) { scope.invalidate() }`, and the same file then declares `import /prism/compose/runtime/recompose_scope`
- **THEN** the first is rejected with `E4001` for `RecomposeScope` alone, with help naming `import /prism/compose/runtime/recompose_scope`, and the second typechecks

#### Scenario: Library types are imported
- **WHEN** a file without imports declares `struct Holder { val c: Composition }` and `fun f(s: &MutableState<Int>?) {}`, the same file then declares `import /prism/compose/runtime/composition` and `import /prism/compose/runtime/state`, and a file without imports declares its own `struct Composition(val n: Int)` and `fun size(c: &Composition): Int = c.n`
- **THEN** the first is rejected with `E4001` at `Composition` and at `MutableState`, each with help naming its import, and the second and third typecheck

### Requirement: Library Names Follow the Rules of Imports
A library name a file imports MUST behave as a name of any imported file: a top-level declaration of the same name in the file MUST shadow it (type-system, "Top-level declarations shadow imports"), a name or extension exported by two of its imports MUST be `E4012` at use, and the file's own extension MUST shadow an imported one. A file that does not import a library file MUST be free to declare any of its names as its own.

#### Scenario: A file's own declaration of a library name
- **WHEN** a file without imports declares `fun listOf(n: Int): Int = n` and `fun f(): Int = listOf(3)`, and another file declares the same with `import /prism/collections/list_of`
- **THEN** both typecheck, the call resolving to `main::listOf` in each

#### Scenario: An imported extension beside the library's
- **WHEN** `lib/util.prism` exports `public fun <T> List<T>.forEach(action: (&T) -> Unit): Unit {}`, a file importing only `/lib/util` declares `fun visit(n: &Int) {}` and `fun f(xs: &List<Int>) { xs.forEach(visit) }`, and a file importing `/lib/util` and `/prism/collections/for_each` declares the same
- **THEN** the first typechecks, the call resolving to `lib/util`'s extension, and the second is rejected with `E4012` naming `lib/util` and `prism/collections/for_each`

### Requirement: Built-In Types and Their Members Need No Import
The built-in types `Int`, `Double`, `Bool`, `Char`, `String`, `Unit`, `Nothing`, `Heap`, `Rc` and `Range`, the collection interfaces, and their members, MUST be in scope in every workspace file without an import. A built-in type's members MUST be the compiler's built-in members (`clone()`, `unbox()`) and the extensions that the library's member files declare on it, intrinsic or written in Prism ("Member Files").

#### Scenario: Members need no import
- **WHEN** a file without imports declares `fun f(xs: MutableList<Int>, s: &String): Int { xs.add(1); if (xs.isEmpty()) return 0; return xs.size + s.length + 42.toString().length + xs.indexOf(1) }`
- **THEN** the file typechecks

#### Scenario: An extension of a built-in type from another module is imported
- **WHEN** a file without imports declares `fun f(): Int { val d = 16.dp; return 0 }`
- **THEN** the type checker emits `E4006` for `dp`, with help naming `import /prism/compose/ui/dp`

#### Scenario: A share needs no import
- **WHEN** a file without imports declares `fun f(r: &Rc<String>): Rc<String> = r.clone()` and `fun g(): Int = Rc(1)`
- **THEN** the file typechecks

### Requirement: Intrinsic Functions Are Only Called
A library intrinsic function MUST only be called: naming it without a call MUST be rejected with `E4013`, since it has no code to name.

#### Scenario: Library intrinsics are only called
- **WHEN** a file declaring `import /prism/core` checks `fun f() { val p = println }`
- **THEN** the type checker emits `E4013` for `println`, a generic function used as a value

### Requirement: Scenarios Omit Library Imports
A scenario of these specifications whose program uses a library function, extension or type without showing an import MUST be read as that program with an import of each library file declaring a name it uses, and its fixture MUST declare those imports. A scenario about imports MUST show them.

#### Scenario: A scenario's program and its fixture
- **WHEN** a scenario runs `fun main() { println(listOf(1, 2).size) }` and shows no import
- **THEN** its fixture declares `import /prism/collections/list_of` and `import /prism/core`, and prints `2`

### Requirement: Members Written in Prism
The members of the built-in types that `/prism/core` writes in Prism MUST behave as the built-ins they replace, and a use of one MUST be a call of its declaration, never a built-in call:
- `toString()` of an `Int`, `Double`, `Bool` or `Char` gives the text `print` writes, through the runtime's `prism_rt_*_to_string` entries, declared as private externals;
- `isEmpty()` and `isNotEmpty()` compare `size` with `0`;
- `indices` is `0..<size`.

#### Scenario: Members written in Prism run
- **WHEN** `fun main() { val n: Int? = -3; println(n?.toString() ?: ""); println(1.5.toString() + true.toString() + 'c'.toString()); val xs = listOf(4, 5); println(xs.isEmpty()); println(xs.isNotEmpty()); for (i in xs.indices) print(i); println() }` runs with `--check-allocations`
- **THEN** stdout is `-3`, `1.5truec`, `false`, `true` and `01`, one per line, and the exit status is 0

#### Scenario: Members written in Prism are calls of their declarations
- **WHEN** `prism dump-typed-tree` runs on `fun f(n: Int, xs: &List<Int>): Bool = n.toString().length > 0 && xs.isEmpty() && xs.indices.start == 0`
- **THEN** the body calls `prism/core::Int.toString` with a shared receiver borrow of the binding `n`, `prism/core::List<T>.isEmpty` and `prism/core::List<T>.indices`, each with the type argument `Int` and a shared receiver borrow of the dereferenced binding `xs`, and no `builtin toString`, `builtin isEmpty` or `builtin indices`

### Requirement: Unit Properties Are Written in Prism
`/prism/compose/ui` MUST declare `public val Int.dp: Dp get() = Dp(this)` and `public val Int.sp: TextUnit get() = TextUnit(this)`, ordinary extension properties written in Prism and used where that module is imported. A file's own extension property `dp` or `sp` on `Int` MUST shadow them, as for any imported extension.

#### Scenario: A file's own unit property shadows the import
- **WHEN** a file declares `import /prism/compose/ui`, `import /prism/core`, `val Int.dp: Int get() = this * 2` and `fun main() { println(3.dp); println(4.sp.value) }`, and runs with `--check-allocations`
- **THEN** stdout is `6` then `4`, and the exit status is 0

### Requirement: The State Library
`/prism/compose/runtime` MUST declare in Prism, over observation entry points with no compiler-known declaration, `State<out T>`, `MutableState<T>`, `SnapshotMutableState<T>`, `SnapshotMutationPolicy<T>`, their class, `mutableStateOf`, `State.getValue`, `MutableState.setValue`, the 3 policies, `SnapshotStateList<T> : MutableList<T>`, `mutableStateListOf`, `SideEffect` in `state`, `snapshot_mutation_policy`, `snapshot_state_list`; only `remember`, `key` and `currentComposer` stay intrinsic.

#### Scenario: Signatures of the state library
- **WHEN** `prism abi` prints the ABI of `/prism/compose/runtime/state` and of `/prism/compose/runtime/snapshot_state_list`
- **THEN** they hold `public interface State<out T>` with `val value: T`, `public interface MutableState<T> : State<T>` with `var value: T`, `@TrackCaller public fun <T> mutableStateOf(value: T): MutableState<T>`, its overload taking a `SnapshotMutationPolicy<T>`, `public inline operator fun <T> State<T>.getValue`, `@TrackCaller public inline operator fun <T> MutableState<T>.setValue`, `public class SnapshotStateList<T> : MutableList<T>` and `@TrackCaller public fun <T> mutableStateListOf(vararg elements: T): SnapshotStateList<T>`, no struct, no `@ObservableRead`, no `@Embedded` and no `intrinsic` state declaration

#### Scenario: A program's own state type beside the library's
- **WHEN** a file that does not import `/prism/compose/runtime` declares `class MutableState<T>(var v: T)` and `fun main() { val s = MutableState(1); s.v = 2; println(s.v) }`
- **THEN** it runs and prints `2`: nothing in the compiler names the library's state types

#### Scenario: State declarations are imported
- **WHEN** a file declaring `import /prism/compose/runtime` declares `compose fun Counter() { val count = remember { mutableStateOf(0) }; SideEffect { } }` and `public fun counter(): MutableState<Int> = mutableStateOf(0)`
- **THEN** it typechecks, and `prism abi` writes the signature of `counter` as `public fun counter(): MutableState<Int>`

#### Scenario: Assigning the value of a read-only handle
- **WHEN** `fun f(s: State<Int>) { s.value = 1 }` is checked
- **THEN** the type checker emits `E4003`, saying that `value` cannot be assigned

#### Scenario: A state of an Int is not Copy
- **WHEN** `fun g(s: MutableState<Int>): Int { val a = s; val b = s; return 1 }` is checked
- **THEN** it typechecks: `a` and `b` are two more references to the one state, which is neither copied nor moved

#### Scenario: No state member is compiled for a program
- **WHEN** `prism check --explain-cache` runs on `examples/apps/counter/main.prism` and `examples/apps/todo/main.prism`
- **THEN** no `instantiate` line names a member of `State`, `MutableState` or `SnapshotStateList`; the lines that name the state library are `mutableStateOf`, `mutableStateListOf`, `State.getValue` and `MutableState.setValue`, one per type argument

### Requirement: Embedded Fields
A library struct MAY annotate one `val` field `@Embedded`: a borrow of the struct then converts to a borrow of that field where the field's type is expected, and lookups that miss on the struct continue on the field's type (type-system, "Mutable State Handles Convert to Read-Only Ones", "Lookups on a Mutable Handle Fall Back to State"). A workspace file using `@Embedded` MUST be `E3002`; two embedded fields, or one on a `var` field, MUST be `E4029`.

#### Scenario: Misused embedded fields in the library
- **WHEN** a library test module declares `public struct A { @Embedded val x: Int, @Embedded val y: Int }` and `public struct B { @Embedded var x: Int }`
- **THEN** the type checker emits `E4029` for each

### Requirement: Caller Tracking
A library function or property accessor MAY be annotated `@TrackCaller`: its located run-time errors, and those of the `@TrackCaller` functions it calls, MUST be reported at the location of its own call (code-generation, "Caller-Tracking Functions Take Their Call's Location"). A workspace file using it MUST be `E3002`.

#### Scenario: An unremembered state located at the program's call
- **WHEN** `compose fun Bad() { val s = mutableStateOf(0) }` is declared in `app/main.prism`, `mutableStateOf(0)` starting at line 6, column 29, and `fun main() { val c = composition { Bad() } }` runs
- **THEN** stderr is exactly `IllegalStateException: state created during composition outside remember` and `  at app/main.prism:6:29`, each followed by a newline, and the exit status is 101

### Requirement: Observable Reads
A library getter returning a borrow MAY be annotated `@ObservableRead` (`E3002` in workspace files): its borrow stays valid until each composition that registered the read has ended a later pass, and moves to new storage when the value changes. `/prism/compose/runtime` MUST declare `public intrinsic fun <T> keepForReaders(value: T, record: Int)`, keeping `value` until each composition reading `record` has ended its next pass, after its releases, or dropping it at once without readers.

#### Scenario: A state's value given to a child without a copy
- **WHEN** `compose fun Label(s: &String) { println("label $s") }` and `compose fun Screen(name: &MutableState<String>) { Label(name.value) }` are declared and `fun main() { val name = mutableStateOf("a" + "b"); val c = composition { Screen(name) }; name.value = "c" + "d"; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `label ab`, `label cd` and `true`, one per line, and the exit status is 0: the write gave the value new storage, so `Label` compared different and ran again, and the old value lived until the pass ended

#### Scenario: A text field showing its state
- **WHEN** a headless app composes `compose fun Echo() { val draft = remember { mutableStateOf("") }; Column { TextField(value = draft.value, onValueChange = { draft.value = it }); Text(draft.value) } }` under `--check-allocations`, and its script is `click textfield`, `type "ab"` and `dump`
- **THEN** the dump shows the text field and the text reading `ab`, and the exit status is 0

#### Scenario: A kept value outlives the write until its readers recompose
- **WHEN** a Rust test of `prism-compose` registers a reader of a record during a pass of a composition, keeps a value with a recording drop entry for that record, records a mark, runs the composition's next pass and records a second mark, then keeps a second value for a record without readers
- **THEN** the first drop is recorded once, between the two marks, and the second at once

### Requirement: Structural Equality of Type Parameters
`/prism/core` MUST declare `public intrinsic fun <T> structurallyEqual(a: &T, b: &T): Bool`, which for each instance compares with `T`'s equality (its `equals` operator, or structural equality, through shares' contents), compares function values by closure code and captures, and is `false` for a type without equality.

#### Scenario: Equality through a type parameter
- **WHEN** `fun <T> same(a: &T, b: &T): Bool = structurallyEqual(a, b)` is declared and `fun main() { println(same(1, 1)); println(same("a" + "b", "ab")); println(same(listOf(1), listOf(2))) }` runs with `--check-allocations`
- **THEN** stdout is `true`, `true` and `false`, one per line, and the exit status is 0

#### Scenario: An equality operator through a type parameter
- **WHEN** `struct P : Copy { val x: Int }`, `operator fun P.equals(other: &P): Bool = x / 10 == other.x / 10` and `fun <T> same(a: &T, b: &T): Bool = structurallyEqual(a, b)` are declared and `fun main() { println(same(P(1), P(5))); println(same(P(1), P(15))) }` runs with `--check-allocations`
- **THEN** stdout is `true` and `false`, one per line, and the exit status is 0: the instance compares with `P`'s `equals`

### Requirement: Annotations Every File May Write
Every file MAY write `@Composable` (`compose`) and the annotations that Kotlin code carries and that have no effect in Prism: `@OptIn`, `@Stable`, `@Immutable`, `@Preview`, `@Suppress`, `@Deprecated`, and every name made of `Jvm` and a capitalized word (`@JvmInline`, `@JvmStatic`, `@JvmName`). An ignored annotation MAY take any arguments and any use-site target and stand wherever an annotation may; it MUST change nothing of what the program means, of its ABI or of its code.

#### Scenario: Ignored annotations change nothing
- **WHEN** a program writes `@file:Suppress("unused")` above its imports, `@Stable struct Point : Copy { val x: Int }`, `@Immutable struct Name(val text: String)`, `@Deprecated("Use area2", ReplaceWith("area2(p)")) @JvmName("areaOf") fun area(@Suppress("UNUSED_PARAMETER") p: Point, scale: @JvmSuppressWildcards Int): Int = p.x * scale`, and `main` runs `@Suppress("UNUSED_VARIABLE") val unused = 1`, `println(@OptIn(Experimental::class) area(Point(3), 2))` and, for `val name = Name("six")`, `println(@Suppress("x") name.text)` and then `println(name.text)`
- **THEN** stdout is `6`, `six` and `six`, and the exit status is 0 under `--check-allocations`: an annotated argument is read in place, as the same argument without its annotation is

#### Scenario: Annotated lines of the Kotlin samples
- **WHEN** a file takes these lines unchanged from `docs/design/studies/user-code-samples/`: from `feed.kt`, `@OptIn(ExperimentalMaterial3Api::class)` and `@Composable`; from `chat.kt`, `private const val Me = "You"`, `private const val Contact = "Ada"`, `@Composable` and `fun MessageBubble(message: Message, isMine: Boolean, modifier: Modifier = Modifier) {`; from `settings.kt`, `private const val MaxNameLength = 30` and the eight lines of the header of `SwitchRow`, from `@Composable` to `) {`; with the declarations around them that make it a program
- **THEN** `prism check` accepts the file

### Requirement: Unknown Annotations Are Rejected
An annotation whose name is neither `Composable`, an ignored name nor, where they may stand, one of the library's MUST be rejected with `E4001`, in every file and at every place an annotation may stand. The message MUST name the annotation, and the help MUST list the annotations that exist.

#### Scenario: An unknown annotation
- **WHEN** a workspace file declares `@Serializable struct S(val n: Int)`, `fun f(@StringRes id: Int): Int = id`, `fun g(x: @Positive Int): Int = x` and `fun h() { @Lazy val x = 1; println(@Checked x) }`
- **THEN** the type checker emits `E4001` for each of the five annotations, each message naming it (`unresolved annotation '@Serializable'`), with help listing `@Composable` and the ignored annotations

#### Scenario: An unknown annotation in the library
- **WHEN** a library test module declares `@Fast public fun a(): Int = 1`
- **THEN** the type checker emits `E4001`, naming `@Fast`

### Requirement: Any Is a Built-In Type With Members in a Member File
`Any` MUST be in scope in every file without an import, as other built-in types. The library's member file `prism/core/primitives.prism` MUST declare its members, `public fun Any.equals(other: Any?): Boolean`, `public fun Any.hashCode(): Int` and `public fun Any.toString(): String`, in Prism over private runtime externals taking a `&Any`. They MUST be members: usable without an import, through `&` layers, before any extension. A use on an `Any` or an interface value MUST call the declaration.

#### Scenario: Members of Any need no import
- **WHEN** a file without imports declares `fun f(x: Any, y: &Any, z: Any?): Int = x.toString().length + y.hashCode() + (z?.toString()?.length ?: 0) + (if (x.equals(z)) 1 else 0)`
- **THEN** the file typechecks, `z?.toString()` having the type `String?`

#### Scenario: Declarations of Any's members
- **WHEN** `prism abi` prints the ABI of the member file `prism/core/primitives.prism`
- **THEN** it holds `public fun Any.equals(other: Any?): Boolean`, `public fun Any.hashCode(): Int` and `public fun Any.toString(): String`, and no external

#### Scenario: Members of Any are calls of their declarations
- **WHEN** `prism dump-typed-tree` runs on `fun f(x: &Any): Int = x.toString().length + x.hashCode()`
- **THEN** the body calls `prism/core/primitives::Any.toString` and `prism/core/primitives::Any.hashCode`, each with a shared receiver borrow of the dereferenced binding `x`, and no built-in

#### Scenario: A member of Any on an interface value runs the object's override
- **WHEN** `interface Named`, `class Tag(val n: Int) : Named { override fun toString(): String = "tag $n"; override fun equals(other: Any?): Boolean = other is Tag && other.n == n; override fun hashCode(): Int = n }` and `fun main() { val a: Named = Tag(1); val b: Named = Tag(1); println(a.toString()); println(a.equals(b)); println(a == b); println(a.hashCode()) }` run with `--check-allocations`
- **THEN** stdout is `tag 1`, `true`, `true` and `1`, one per line, and the exit status is 0

### Requirement: An Any Has a Text Form
An `Any` MUST be accepted wherever a value with a text form is: as an argument of `print` and `println`, and as a part of a string template, each giving the text its `toString()` returns. An `Any?` has the text `null` for null, like any nullable of a type with a text form (`type-system`, "A Nullable Template Part Prints Null"), as a printed argument and as a template part.

#### Scenario: Printing a word
- **WHEN** `fun f(x: Any, y: &Any): String { println(x); print(y); return "x = $x" }` is checked, and then `fun g(z: Any?): String = "$z"`
- **THEN** both typecheck, and `g(null)`, `g(1)` and `g("a")` give `null`, `1` and `a`; `println(w)` of an `Any?` holding null prints `null`, as Kotlin 2.1 does

### Requirement: Fact Annotations
`@Asserts` MUST be accepted on a library function whose first parameter is a `Boolean`, a nullable or a reference to a nullable, and `@TrueForNull` on one returning `Boolean` whose first parameter is a nullable or a reference to one; any other use in the library MUST be `E4029`, and either in a workspace file `E3002`. What a call of each gives is the rule of `type-system` ("Functions Annotated With Facts"). The compiler MUST NOT know any function by its name for this.

#### Scenario: Misused fact annotations in the library
- **WHEN** a library test module declares `@Asserts public fun a(n: Int): Unit {}`, `@Asserts public fun b(): Unit {}`, `@TrueForNull public fun c(s: &String?): Int = 1` and `@TrueForNull public fun d(s: String): Boolean = true`
- **THEN** the type checker emits `E4029` for each of the four, naming the rule

#### Scenario: Fact annotations outside the bundled library rejected
- **WHEN** a workspace file declares `@Asserts fun require(value: Boolean) {}`
- **THEN** `prism check` reports `E3002` at the `@`

#### Scenario: A function named require gives nothing by its name
- **WHEN** a workspace file declares `fun require(value: Boolean) {}` and `fun f(s: String?): Int { require(s != null); return s.length }`
- **THEN** the type checker emits `E4006` for `s.length`

### Requirement: Member Files
The members of the built-in types MUST be the extensions on them that `/prism/core/primitives` declares, and the collection interfaces MUST be those `/prism/collections/iterator`, `iterable`, `collection`, `list`, `set` and `maps` declare. Every workspace file MUST see them without an import, and nothing else of those files; members MUST take precedence over every extension, the file's own included. Member files MUST hold declarations only, bodies of one expression aside.

#### Scenario: A member wins over the file's own extension
- **WHEN** a file declares `fun <T> List<T>.isEmpty(): Boolean = true` and `fun main() { println(listOf(1).isEmpty()) }`
- **THEN** the program runs and prints `false`: the member `isEmpty` of `Collection<E>` declared by `/prism/collections/collection` always takes precedence over the file's own extension

#### Scenario: The interfaces need no import
- **WHEN** a file without imports declares `fun f(a: List<Int>, b: MutableMap<String, Set<Int>>, c: Iterable<String>): Int = a.size + b.size`
- **THEN** the file typechecks

### Requirement: Scenarios Written Before the Library Was Split
A requirement or scenario of these specifications that names a library module by its path before the library was split into small files (`/prism/collections`, `prism/compose/ui.prism`, `prism/compose/runtime::remember`) MUST be read with the files that took over that module: a declaration is named by the file that now declares it, and an import of such a module stands for the imports of the files that declare the names the scenario uses.

#### Scenario: A scenario naming a former module
- **WHEN** a scenario written before the split says that a body calls `prism/collections::listOf<Int>`, or that a file imports `/prism/compose/runtime` and calls `remember`
- **THEN** its fixture's snapshot shows `prism/collections/list_of::listOf<Int>`, and its fixture declares `import /prism/compose/runtime/remember`

### Requirement: The Library's Files
The bundled library MUST be `core`, `system` and `composer` of `library/prism/` and the files of `core`, `text`, `collections` and `compose/{runtime,ui,foundation,layout,material3}` (including `core/exceptions`, `core/preconditions`, `core/k_property` and `core/lazy`), named in lower case with `_` between words. A file's module path MUST be its path, which an import names (`import /prism/compose/material3/button`).

#### Scenario: A screen with the library's imports
- **WHEN** a file declares `import /prism/compose/layout/column`, `import /prism/compose/layout/padding`, `import /prism/compose/material3/text`, `import /prism/compose/ui/dp`, `import /prism/compose/ui/modifier`, `import /prism/compose/ui/run_app` and `fun main() { runApp { Column(modifier = Modifier.padding(8.dp)) { Text("a") } } }`, and runs with `--headless --check-allocations` and the script `dump`
- **THEN** the dump holds a `column #1` line with `padding(8)` and a `text #2` line showing `"a"`, stderr is empty and the exit status is 0

#### Scenario: The files of each directory
- **WHEN** `library_tests.rs` lists the bundled files by directory
- **THEN** `core` holds `primitives`, `equality`, `pair`, `exceptions`, `preconditions`, `k_property` and `lazy` among its files; `collections` holds the member files `iterator`, `iterable`, `collection`, `list`, `set` and `maps`, the implementation files `array_list`, `hash_map`, `linked_hash_map`, `hash_set`, `empty` and `vararg_list`, a file per constructor family (`list_of`, `mutable_list_of`, `set_of`, `map_of`) and a file per operator or family of operators; and the `compose` directories hold the files they held before, `measurable` and `placeable` declaring interfaces and classes

#### Scenario: A former module is not a file
- **WHEN** a file declares `import /prism/collections` and `fun main() { val xs = listOf(1) }`
- **THEN** resolution fails with `FileNotFound` (`E1002`), whose help lists the files of the library directory `prism/collections` as the imports to choose from, `import /prism/collections/list_of` among them

### Requirement: Library Files Stay Small
A library file MUST hold one component or concept and MUST NOT exceed 200 lines, comments included. The library's tests MUST fail for a file over the limit, naming it, so that no file grows into a monolith.

#### Scenario: A library file over the limit fails the library's tests
- **WHEN** `cargo test -p prism-cli --test library_tests` counts the lines of each bundled file
- **THEN** no file has more than 200, and the test names every file that would

### Requirement: Library Files Import What They Use
A library file MUST NOT see any library file implicitly, the member files included: the names and members it uses from another library file come from an explicit import of that file.

#### Scenario: A library module imports the core
- **WHEN** a library test module that uses `println` declares no import
- **THEN** the type checker emits `E4001` for `println` in that module, and accepts it once the module declares `import core`

#### Scenario: A library module imports the members it reads
- **WHEN** a library test module declares `public fun width(s: &String): Int = s.length` and no import
- **THEN** the type checker emits `E4006` for `length` in that module, and accepts it once the module declares `import /prism/core/primitives`

### Requirement: The Core Module Declares the Number Members
The member modules of `/prism/core` MUST declare, for the number types: in `/prism/core/primitives`, `toString()` of `Byte`, `Short`, `Long` and `Float`, in Prism; in `/prism/core/conversions`, as public intrinsics, the conversions of type-system's "Number Conversions Are Members", `val Char.code: Int` and `fun Int.toChar(): Char`; and in `/prism/core/bits`, as public intrinsics, the bit functions of "Bit Functions". As members of built-in types they MUST need no import.

#### Scenario: Number members in the ABI of the core module
- **WHEN** `prism abi` prints the ABIs of `/prism/core/primitives`, `/prism/core/conversions` and `/prism/core/bits`
- **THEN** they hold `public intrinsic fun Int.toLong(): Long`, `public intrinsic fun Double.toFloat(): Float`, `public intrinsic fun Long.shl(bitCount: Int): Long`, `public intrinsic fun Int.and(other: Int): Int`, `public intrinsic fun Long.inv(): Long`, `public intrinsic val Char.code: Int`, `public intrinsic fun Int.toChar(): Char`, `public fun Long.toString(): String` and `public fun Byte.toString(): String`

#### Scenario: Number members need no import
- **WHEN** a file without imports declares `fun f(l: Long, c: Char): Int = (l shr 3).toInt() + c.code`
- **THEN** it typechecks

### Requirement: The Inherited Bodies of Any's Members Are Library Functions
The member file of `Any` MUST declare three `internal` functions that are the inherited bodies of `equals`, `hashCode` and `toString` for an object: identity, the identity hash, and the class's qualified name, `@` and that hash in hexadecimal. They MUST NOT dispatch to an override. Their function-table slots MUST fill positions 0 to 2 of the table of every class that does not override the member, and they MUST be what a `super` call reaches when no superclass overrides it.

#### Scenario: The defaults in a class's table and behind super
- **WHEN** `open class Node` and `class Leaf : Node() { override fun toString(): String = "leaf of " + super.toString(); override fun hashCode(): Int = super.hashCode() + 1 }` are declared and `fun main() { val l = Leaf(); val n = Node(); println(l.toString().length > 16); println(l.hashCode() - 1 == (l as Node).hashCode() - 1); println(n.equals(n)); println(n.equals(l)) }` runs with `--check-allocations`, and `prism dump-layout` runs on the file
- **THEN** stdout is `true`, `true`, `true` and `false`, one per line, the text of `l` starts with `leaf of main::Leaf@`, and the dump shows positions 0 to 2 of `main::Node` and position 0 of `main::Leaf` filled by the three library functions

#### Scenario: An override of hashCode that raises under the default text
- **WHEN** `open class Node`, `fun zero(): Int = 0` and `class Bad : Node() { override fun hashCode(): Int = 1 / zero() }` are declared and `fun main() { println(Bad().toString()) }` runs with `--check-allocations`
- **THEN** the run ends with status 101 and `division by zero`, and the allocation check reports nothing: the inherited `toString` makes no text for a hash that raised

### Requirement: The Precompiled Library Matches Its Sources
For the target of the machine that built it, the precompiled library MUST hold, for every library file that passes its checks, exactly what compiling that file from its embedded source gives: its ABI and ABI hash, its summary, its generic records, its code and what its code needs of other units. The library's tests MUST compile every bundled file from its source and fail, naming the file, where an entry differs or is missing.

#### Scenario: The shipped library is the library
- **WHEN** a Rust test of `library_tests.rs` compiles every bundled library file from its source with the precompiled library disabled, and compares each result with the precompiled entry of that file
- **THEN** every file has an entry, and each entry's ABI hash, summary, records and code are byte for byte those of the fresh compilation

### Requirement: A Library File That Does Not Compile Is Left Out
A library file that fails its checks or its code generation when the compiler is built MUST be left out of the precompiled library with every library file that imports it, directly or not, with a build warning naming each; building the compiler MUST NOT fail for it. A program that reaches such a file MUST compile it from its source, reporting its errors as for any library file.

#### Scenario: A broken library module is compiled at run time
- **WHEN** a Rust test builds a precompiled library from the bundled library with `prism/core/pair` replaced by a module holding a type error, and a program importing `/prism/collections/map_of` runs with it
- **THEN** the builder names `prism/core/pair` and the files that import it as left out, and the run reports the type error at `prism/core/pair.prism` with the location it reports today

### Requirement: Numbers, Characters and Booleans Have hashCode
`hashCode()` MUST be a member of `Int`, `Short`, `Byte`, `Long`, `Float`, `Double`, `Char` and `Boolean`, declared in the scalars' member file, giving Kotlin's hash, the same as the value's hash as a word: the value, `(v xor (v ushr 32)).toInt()` for a `Long`, the bits with a canonical NaN for `Float` and `Double` (folded for `Double`), the code for a `Char`, and 1231 or 1237 for a `Boolean`.

#### Scenario: Hashes of scalars
- **WHEN** a `main` prints `7.hashCode()`, `1234567890123L.hashCode()`, `1.5.hashCode()`, `(0.0 / 0.0).hashCode()`, `'x'.hashCode()` and `true.hashCode()`
- **THEN** stdout is `7`, `1912276436`, `1073217536`, `2146959360`, `120` and `1231`, as Kotlin 2.1 prints them

### Requirement: Comparable and Comparator Are Library Interfaces
`/prism/core/comparable` MUST declare `public interface Comparable<in T> { public operator fun compareTo(other: T): Int }` and `/prism/core/comparator` `public fun interface Comparator<in T> { public fun compare(a: T, b: T): Int }`, each in a file of its own. A class MUST be able to implement either, a lambda to convert to a `Comparator`, and a `Comparable` class to be ordered with `<`.

#### Scenario: Ordering money two ways
- **WHEN** `class Money(val cents: Int) : Comparable<Money> { override fun compareTo(other: Money): Int = cents - other.cents }` is declared and `fun main() { val a = Money(3); val b = Money(5); val byDescending = Comparator<Money> { x, y -> y.cents - x.cents }; val anything = Comparator<Any> { x, y -> 0 }; val loose: Comparator<Money> = anything; println(a < b); println(byDescending.compare(a, b)); println(loose.compare(a, b)) }` runs with `--check-allocations`
- **THEN** stdout is `true`, `2` and `0`, one per line, and the exit status is 0: a `Comparator<Any>` is a `Comparator<Money>`

### Requirement: Numbers, Characters, Booleans and Strings Are Comparable
`Int`, `Long`, `Short`, `Byte`, `Char`, `Float`, `Double`, `Boolean` and `String` MUST implement `Comparable<Self>`, so that they satisfy a bound `T : Comparable<T>` and a call of `compareTo` through `Comparable` gives Kotlin's order: `Double`'s total order (`-0.0 < 0.0`, NaN above every number), `false < true`, strings by UTF-16 units.

#### Scenario: Scalars where a Comparable is expected
- **WHEN** `fun <T : Comparable<T>> larger(a: T, b: T): T = if (a > b) a else b` is declared and `fun main() { println("${larger(1, 2)} ${larger("b", "a")} ${larger(-0.0, 0.0)} ${listOf(3, 1, 2).sorted()} ${listOf(Double.NaN, 1.0).sorted()}") }` runs with `--check-allocations`
- **THEN** stdout is `2 b 0.0 [1, 2, 3] [1.0, NaN]`, as Kotlin 2.1, and the exit status is 0

### Requirement: The Exception Hierarchy Module
`/prism/core/exceptions` MUST declare `open class Throwable` (with `message`, `cause`, construction location, and Kotlin's `toString()`) and Kotlin's standard hierarchy (`Exception`, `RuntimeException`, `Error`, and the thirteen standard subclasses), open to user subclasses and under 200 lines. It MUST be imported explicitly and NOT linked unless imported.

#### Scenario: Standard exception classes and toString
- **WHEN** a program importing `/prism/core/exceptions` constructs each standard exception with and without messages and causes and prints `toString()`, `message`, and `cause`
- **THEN** each matches Kotlin's parent hierarchy, constructors, and `<SimpleName>: <message>` or `<SimpleName>` text form

#### Scenario: User subclass of standard exception
- **WHEN** a program declares `class DomainError(msg: String) : IllegalStateException(msg)` and prints `DomainError("bad").toString()`
- **THEN** it prints `DomainError: bad`, dynamically using the subclass's simple name

### Requirement: Preconditions and Resource Closing
`/prism/core/preconditions` MUST declare `require`, `requireNotNull`, `check`, `checkNotNull`, `error`, `TODO`, and `use`, throwing Kotlin's exception classes with Kotlin's default messages and providing `@Asserts` flow facts.

#### Scenario: Preconditions throw Kotlin exceptions and narrow types
- **WHEN** `require(x != null)` succeeds on `x: String?` and `require(false)` runs
- **THEN** `x` is narrowed to `String` after the first call, and the second throws `IllegalArgumentException: Failed requirement.`

### Requirement: The Property Reflection Interface
`/prism/core/k_property` MUST declare `public interface KProperty<out V> { public val name: String }`, under 200 lines, imported explicitly when user code names `KProperty`.

#### Scenario: KProperty is imported to write a custom delegate
- **WHEN** a file imports `/prism/core/k_property` and declares `operator fun getValue(thisRef: Any?, property: KProperty<*>): String = property.name`
- **THEN** it compiles and `property.name` returns the delegated property's name

### Requirement: Lazy Initialization
`/prism/core/lazy` MUST declare `public interface Lazy<out T> { public val value: T; public fun isInitialized(): Boolean }`, `public fun <T> lazy(initializer: () -> T): Lazy<T>` and `public operator fun <T> Lazy<T>.getValue(thisRef: Any?, property: KProperty<*>): T = value`. Single-threaded `lazy` MUST run `initializer` at most once on first read, cache `null` results, release `initializer` once initialized, and leave the lazy uninitialized to retry if `initializer` throws.

#### Scenario: Lazy runs once, caches null, releases captures and retries on throw
- **WHEN** a program uses `val x by lazy { ... }` for a computed value, a `null` value of `String?`, a lambda capturing an object, and an initializer that throws on its first call and succeeds on its second, run under `--check-allocations`
- **THEN** each matches Kotlin's `UnsafeLazyImpl` output, `isInitialized()` flips from `false` to `true`, `null` does not re-run the initializer, captured objects are freed once initialized, and the throwing lazy retries cleanly
