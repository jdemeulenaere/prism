# The Surface

**Status: accepted on 2026-11-14 ([D-007](../decision-log.md)), revised for D-008 to D-010.** The text holds the owner's amendments to the first design and what the later decisions changed: Rust packages and `.kt` sources ([D-008](../decision-log.md), [`interop.md`](interop.md)), generic code compiled once ([D-009](../decision-log.md), [`generics.md`](generics.md)) and exceptions ([D-010](../decision-log.md), [study](studies/errors.md)). Where this document and the decision log disagree, the log wins.

This is the target language; `openspec/specs/` describes what the compiler accepts today. It completes [D-005](../decision-log.md) (Kotlin's spellings) under the memory model of [D-004](memory-model.md), and is judged by gate 1: idiomatic Kotlin/Compose ports with at most 10% of lines changed, by a developer who has read only [the guide](../guide/prism-for-kotlin-developers.md).

## The rule behind every decision

**Prism takes Kotlin's rule unless that rule needs a Phase 1 that reads bodies, inference across functions, or run-time metadata about declarations.** Phase 1 extracts each file's ABI from its declarations alone; Phase 2 checks bodies. "Cost" below always means compile-time cost.

What a Kotlin developer can observe as different, in the order they will meet it:

1. A top-level declaration is private to its file unless it is marked `internal` or `public`, and a marked declaration, or a class member used from another file, has its type written (§4).
2. The JVM library, threads, reflection and annotation processors do not exist (§7).
3. A file is a module: it sees only the files it imports (`import model`, `import /prism/compose/material3/button`), with no default imports; its directory must match its `package` (§4).
4. Sealed subtypes are declared in the sealed type's file (§1).
5. Type arguments are inferred in one pass (§2).
6. Use-site variance, class delegation, local classes and user contracts are not supported (§7).

One more shows only when a program runs: an exception that nothing catches in an event handler or a composable stops there, is reported, and the app keeps running (§3). Everything else is Kotlin's.

## 1. Declarations

Adopted unchanged:

| Kotlin's rule | Cost |
|---|---|
| **Classes**: a primary constructor with `val`, `var` and plain parameters and defaults; secondary constructors; properties with initializers; getters and setters with `field`, `private set`; `init`; methods; nested and `inner` classes; `object`, `data object`, `companion object`; object expressions. Final unless `open`. Members win over extensions. | Phase 1 reads the header and the member signatures from syntax. Final members are called directly. |
| **Data classes**: `equals`, `hashCode`, `toString`, `copy` and `componentN` from the primary constructor. One with only `val` properties is a value (memory model): `===` with an operand typed as it is rejected, with help naming `==` (as on `String`, owner's answer to D5 of `data-enum-sealed`), so no typed code can tell that it is stored as an object for now; through `Any` or a type parameter `===` is identity. | Derived from the header in Phase 1; one set of glue per class. |
| **Enum classes**: constructor properties, methods, entries with bodies, `entries`, `values()`, `valueOf`, `name`, `ordinal`. Today's algebraic `enum` becomes a sealed hierarchy. | None. |
| **Interfaces**: abstract members, default methods, properties, generic interfaces, `fun interface` with SAM conversion. | One table per implementing class and interface, built at code generation, linear in members. A member of a generic interface has one slot (§2). |
| **Value classes**: `value class Dp(val value: Float)`, with `@JvmInline` accepted and optional. Stored as its property in typed code; in a generic position, an immediate when the property is a 32-bit primitive and a box otherwise (§2). | A registry lookup per value class and unit, when the unit is linked. |
| **Type aliases**, at top level. | Expanded at each use. |
| **`lateinit`**, with `::name.isInitialized`. An early read throws `UninitializedPropertyAccessException`. | None. |
| **Extensions**: functions and properties, on nullable and generic receivers (`fun String?.orEmpty()`, `fun <T> T.apply(…)`), and as members of a class (`RowScope`'s `Modifier.weight`). Every enclosing receiver is implicit, innermost first, with `this@label` and `@DslMarker`. Today's Prism consults only the innermost receiver and rejects both receiver forms. Context parameters (`context(scope: RowScope)`, a preview in Kotlin 2.2) stay. | One member lookup per enclosing receiver for a bare name; the nesting is lexical and shallow. |

Decisions:

**Inheritance: all of Kotlin's.** Kotlin: single inheritance from `open` or `abstract` classes, any number of interfaces, `override`, `super` and `super<T>`, `protected`, abstract and open properties. Prism: the same. A call of an open member indexes the class's table in the object's type descriptor, and an interface call finds the interface's table there. Final members and classes, the default, are called directly, and nothing is devirtualized across files. A parameter or result declared as a type parameter is a word in every function (§2), so a generic member has one table slot; an override takes the convention of the member it overrides, and there are no bridge methods. Why all of it: five of the six study programs need it (`: ViewModel()`, `: Exception(message)`), and interfaces alone would still change those lines. Cost: Phase 1 records supertypes and `override` signatures as written, and Phase 2 checks them against the supertypes' ABIs. A class's ABI hash includes its supertypes' hashes, so a changed base signature rechecks its subclasses and their users, and nothing else.

**Sealed hierarchies.** Kotlin: the direct subtypes are anywhere in the same package and module. Prism: in the sealed type's file. Why: the list of subtypes, which makes a `when` exhaustive, must be in the sealed type's own Phase 1 record, and Kotlin's rule would make it depend on every file of the package. Hierarchies spread over files are rare (Kotlin itself required one file until 1.5). Cost: none.

**Construction.** Kotlin: after the superclass constructor, initializers and `init` blocks run in textual order. Code may read a property before it is initialized (and see `null` or 0), and a superclass constructor may call an override. Prism: Kotlin's rule, with no restriction. Initializers and `init` blocks may call the class's own methods, pass `this` and capture it in a lambda, and a superclass constructor calls overrides. Only what a too-early read gives can differ:

- a non-null reference property throws `UninitializedPropertyAccessException`, the exception Kotlin has for `lateinit`, where the JVM hands out a `null` that the type denies;
- a number reads as zero (a `Boolean` as `false`) and a nullable property as `null`, as in Kotlin.

The compiler removes the check wherever the read is provably after initialization. Why no restriction: lambdas that use `this` in property initializers are how view models are written (`val results = query.map { search(it) }`), and `private val length = computeLength()` is working Kotlin. Why the exception: a `null` behind a non-null type must be unreachable (gate 2). Cost: one linear definite-assignment pass per class body, which removes the check from the reads it proves in initializers and `init` blocks. A read that keeps its check tests one word at run time; how much more can be proved without putting a fact about bodies in the ABI is open (§9).

**Overloading.** Kotlin: functions and constructors overload on parameter types, the most specific applicable candidate wins, and a lambda is analysed after the choice (`sumOf` is the exception). Prism today has no overloading by parameter types. It takes Kotlin's rule, because the toolkit must declare Compose's overloads (`padding`, `Text`, `items`, `Color`). Candidates are filtered by argument count, names and trailing lambda, then by the types of the other arguments, then by Kotlin's most-specific rule. When the remaining candidates all give a lambda the same parameter types, its result type may choose between them. What is still ambiguous is an error that asks for a type argument or the lambda's parameter types. Cost: every argument expression is checked exactly once, whatever the number of overloads; a `compile_timing` shape with wide overload sets guards this. An overload's ABI entry is its name and written parameter types.

As landed (`overloads`, 2026-11-15), three differences from Kotlin, each of which asks for a written type. An argument that the candidates still in the running give different parameter types is typed alone, with no expected type, and then fitted to the chosen parameter: `take(emptyList())` for `take(xs: List<Int>)` beside `take(n: Int)` is `E4013`, asking for `emptyList<Int>()`, where Kotlin checks the argument against each candidate. The candidates left after each argument are those its type fits, so an argument after the one that tells the overloads apart has its expected type (`Icon(Icons.Default.Info, contentDescription = null)`); none of the 110 calls of overloaded names in the six samples of the user-code study needs a type written. A generic candidate accepts an argument by the shape of its parameter type, its type arguments being inferred once it is chosen, so a conflict between them is reported on that candidate rather than moving the call to another one. And a lambda decides only by its result, between candidates that give it the same parameter types (`sumOf`); candidates that give it different ones need its parameter types written (`{ x: Int -> … }`), as in Kotlin. The review (2026-11-15) brought the most-specific rule to Kotlin's on three points: the parameters of `null` and of lambdas count (a lambda's by the parameter types it is given), so a call that Kotlin calls ambiguous is `E4041` rather than decided by its other arguments, and a function that is not generic is chosen when none is most specific. It found two more differences, both errors: a name of several functions passed to an overloaded call is typed alone (`E4041`), and a file's own `println` hides the library's, which is typed by a rule.

**Top-level properties and `const`.** Kotlin: `val` and `var` with initializers, getters, setters and delegates. On the JVM a file's properties are initialized when its class loads, and a `const val` is inlined where it is used. Prism: the same declarations. A file's properties are initialized in textual order the first time one of them is read (Kotlin/Native's rule). A `const val` takes a constant expression and is read, not inlined, by other files. Why: startup pays only for what runs, and editing a constant recompiles no dependent. Cost: none.

**Property delegation.** Kotlin: `val x by d` keeps `d`, reads through `d.getValue(thisRef, property)` and writes through `setValue`. The operators are members or extensions, `property` is a reflective `KProperty<*>`, and `provideDelegate` may intercept. Prism: the same convention for local, member and top-level properties. `KProperty<*>` exists with `name` only, a constant the compiler passes, and there is no `provideDelegate`. `by mutableStateOf(…)`, `by remember { … }` and `by lazy { … }` are ordinary library operators (`androidx.compose.runtime.getValue` and `setValue`, imported as in Kotlin), so the compiler knows nothing of state. A lambda that captures a delegated local captures the delegate. Cost: the operators are resolved once per declaration.

**Annotations.** Kotlin: annotation classes, read by reflection, processors and compiler plugins. Prism: Kotlin's syntax, arguments and `annotation class` declarations. An annotation is checked, then ignored unless the compiler or the library gives it a meaning (`@Composable`, `@DslMarker`, `@Deprecated`, `@Suppress`). `@OptIn`, `@Stable`, `@Immutable`, `@Preview` and the `@Jvm…` family are declared and have no effect, so their lines port unchanged (4 of the 19 lines the study had left). Cost: a name lookup.

## 2. Types

Adopted unchanged:

| Kotlin's rule | Cost |
|---|---|
| `Boolean`, `Unit`, `Nothing`. `Unit` is the only spelling: today's `()` goes. | None. |
| **Numbers**: `Byte`, `Short`, `Int` (32 bits), `Long`, `Float`, `Double`. An integer literal is an `Int`, a `Long` when too large, or the expected integer type; `L`, `f`, hexadecimal, binary and `_`; a decimal is a `Double`. No implicit conversion: `toLong()`, `toDouble()` and the rest. Mixed operands use overloaded operators (`Int + Long` is a `Long`). Overflow wraps, integer division by zero throws `ArithmeticException`, and bits are `shl`, `shr`, `ushr`, `and`, `or`, `xor`, `inv`. Unsigned types come later. | A literal is typed in constant time from its expected type. |
| **Nullability**: `T?`, `?.`, `?:`, `!!` (throws `NullPointerException`), `as?`. There are no platform types. | None. |
| `is`, `!is`, `as`, `as?`. Type arguments are not checked at run time (`is List<*>`), and a failed `as` throws `ClassCastException`. An unchecked cast (`x as List<Int>`) fails as on the JVM, with a `ClassCastException` when an element of the wrong type is read. | None; a tag or descriptor comparison at run time. |
| **Function types**: `(A) -> R`, `A.(B) -> R` (interchangeable with `(A, B) -> R`), nullable, with parameter names, `suspend`. Callable references: `::f`, `x::f`, `T::f`, `::T`, and `T::property` as a function. | None. |
| **`@Composable` function types**: `@Composable () -> Unit`, `@Composable ColumnScope.() -> Unit`. Distinct from plain function types, with no conversion either way; a lambda is composable when its expected type is. | A flag in the type. |
| **Bounds**: `<T : Comparable<T>>`, `where` for several bounds, `T?`. | Checked once at the declaration, as today. |
| **`reified`** type parameters of `inline` functions: `is T`, `as T`, `T::class`. | Resolved when the call is expanded. |
| **Arrays**: `Array<T>`, `IntArray` and the others, of fixed size. A primitive array is packed; an `Array<T>` holds words (below). | None. |

Decisions:

**Generic code is compiled once.** Kotlin on the JVM erases type arguments: a generic function, class or interface has one body, and a primitive is boxed where its type is a type argument. Prism: the same erasure ([`generics.md`](generics.md), D-009), over a uniform 64-bit word that is null, a pointer to an object, or an immediate carrying a 32-bit value with its type. Typed code keeps primitives raw, and the compiler converts where a typed value meets a type parameter, `Any`, an interface or a nullable primitive (`Int?`).

- An `Int`, `Float`, `Char`, `Boolean`, `Byte` or `Short`, or a value class over one, enters a generic position without allocation. A `Long`, a `Double` and a value class over one of them or over an object are boxed there, as on the JVM. Where that matters a program uses what Kotlin and Compose already provide: the primitive arrays, and the primitive state holders (`mutableLongStateOf`).
- A word is checked when it becomes a typed value again, so a wrong unchecked cast throws `ClassCastException` where the JVM would, and never corrupts memory.
- Outside an `inline` function `T` does not exist at run time: `is T` and `T::class` are Kotlin's errors there, and `x as T` is unchecked.
- Polymorphic recursion and non-regular generic types are accepted, as in Kotlin.

Why: Kotlin's semantics come back whole (a `List<Int>` is a `List<Any>`), an `Int` that meets `Any?` allocates nothing (`key(id)`, `remember(count)`), and the compiler keeps one body per declaration, with no instances to plan, hash or cache. Cost: a constant per conversion, and nothing that grows with the number of type arguments in use; editing a generic body regenerates one unit and re-checks no other file.

**`Any` is the top type.** Kotlin: every class extends `Any`, which declares `equals(other: Any?)`, `hashCode()` and `toString()`, and every type is a subtype of `Any?`. Prism: the same. Compose's signatures need it (`remember(key1: Any?)`, `LaunchedEffect`, `key = { it.id }`), and so does `equals`. An `Any` is the uniform word: an object's header, or an immediate's type id, leads to the type descriptor that answers `is` and carries equality, hash and text. An `Int`, `Float`, `Char`, `Boolean`, `Byte` or `Short`, or a value class over one, becomes an `Any` without allocation; a `Long`, a `Double` and the other value classes are boxed. `===` on such values, boxed or not, means `==`; Kotlin leaves the identity of boxes unspecified. On an operand typed as a data class of `val`s or a `String`, `===` is rejected (§1). Cost: none.

**Strings and characters.** Kotlin: a `String` is a sequence of UTF-16 code units, a `Char` is one unit, and `length` and `s[i]` take constant time. Prism counted Unicode scalar values until `strings-as-objects`, which gives Kotlin's units: the UTF-16 length is counted when a string is made and stored beside its UTF-8, and text that is not ASCII carries an index every 64 units, written at creation, so `s[i]` walks at most 64 units. Decision: Kotlin's observable semantics, over UTF-8 storage. `length`, `s[i]`, `substring`, the positions `indexOf` returns and `Char` mean what they mean in Kotlin: a position counts UTF-16 units, a character outside the Basic Multilingual Plane is two `Char`s, and `compareTo` orders by unit. Why: `source[pos]`, `substring(start, pos)` and `length` must mean what a port assumes.

The bytes are UTF-8, generalized to hold a lone surrogate, which `substring` can produce. A string is immutable and carries two flags from its creation: one says its text is ASCII, the other that its bytes are valid UTF-8 (no lone surrogate). Why UTF-8: Rust borrows a valid string as `&str` without a copy ([`interop.md`](interop.md)), and the runtime's files, network and text shaping are UTF-8. Compact UTF-16 storage was rejected: every non-ASCII string would be transcoded at each of those.

What it costs at run time:

- **ASCII text: constant time for every operation**, as in Kotlin. A position is a byte offset, so nothing is built.
- **Other text: amortized constant time.** The first operation that needs a position (`length`, `s[i]`, the bounds of `substring`, a result of `indexOf`) scans the string once and keeps its length with an index of byte offsets at regular intervals, as Swift's native strings do for UTF-16 offsets. From then on `length` is a read, and a position is a lookup and a walk bounded by the interval.
- **Any text, without the index:** iteration (`for (c in s)`), `==`, concatenation, templates, and handing the string to Rust or to the runtime work on the bytes.

Cost: none at compile time.

**Smart casts.** A smart cast applies to a stable expression, for as long as the fact holds on every path. Stable expressions are:

1. `this`, a parameter, and a `val` local (a `when (val x = …)` subject included);
2. a `var` local that no lambda or local function assigns, from the test to its next assignment (a loop that assigns it drops the fact on entry);
3. `a.p`, where `a` is stable and `p` is a `val` property that is stored (no getter, no delegate) and final (not `open`, abstract or an interface's), in any file.

Never stable: a `var` property, a property with a getter, a delegated property (a local `val state by …` included), a call's result, an indexed element. Facts come from `is`, `!is`, `== null`, `!= null`, `&&`, `||`, `!`, `when` branches, branches that exit (`return`, `throw`, `break`, `continue`, `?: return`) and loop conditions. The library's `require`, `check`, `requireNotNull`, `checkNotNull`, `isNullOrEmpty` and `isNullOrBlank` give facts through a library-only annotation in their ABI.

Kotlin differs in two places. It restricts rule 3 to the property's own module; Prism does not, because "stored and final" is part of a property's ABI entry, so making it computed already rechecks its users. And Kotlin accepts a `var` assigned by a lambda created after the use; Prism's rule 2 does not look at where the lambda is. Cost: one forward pass per body over a map from paths to facts, intersected where paths join.

As landed (`smart-casts`, 2026-11-15: null facts, on today's structs), more differences, each of which asks for a second test or a `val`. A read that a later assignment in its loop, or a lambda, makes impossible to narrow is an error at the read (`E4040`), where Kotlin does not narrow and reports the use. A read that needs no narrowing is not one: an argument for a nullable parameter, a value assigned to a nullable, the operand of `?:`, `?.` and `==`, and the subject of a `when` with an `else` are read at their declared type. A read whose type is inferred still is (`val t = s`, `listOf(s)`, the subject of a `when` without `else`): the pass gives the read its type before it knows what the read is for. What a `do`/`while` body learns does not hold after the loop. `x == y` with a non-null `y` proves nothing about `x`. And three differences that end with today's references: a path through a reference to a `Copy` value is not narrowed, a binding that is itself a reference to a nullable is not, and an assignment whose value assigns the variable its target narrowed is an error, since a place is evaluated after the value written to it.

**Variance.** Kotlin: declaration-site `out` and `in`, use-site projections, and `*`. Prism: declaration-site `out` and `in`, and `*`, for every type argument: a `List<Int>` is a `List<Any>`, as in Kotlin, because a list holds words whatever its element type. There are no use-site projections (`MutableList<out T>`). Nothing in the representation forbids them; they are left out for what they would add to the subtype test, which is an open question (§9). Cost: a subtype test compares type arguments by their declared variance.

**Type-argument inference.** Kotlin: a constraint system over all the arguments and the expected type, with builder inference. Prism: one pass. Type arguments come from the expected type, then from the arguments left to right, with lambdas last, each lambda checked once with its parameter types already known; several candidates for one parameter give their common supertype. There is no builder inference: `buildList<String> { … }` writes its argument unless the expected type gives it. Why: the design principle that prefers a written type to cross-argument inference. Cost: linear in the arguments.

**`inline`.** Kotlin: an `inline` function is expanded at its calls; its lambda parameters may only be called or passed to other inline parameters, unless `noinline`; `crossinline` forbids non-local returns. Prism: the same. The body is checked once, at its declaration, and expanded at each call in the caller's unit with the call's type arguments. Inside an expansion `T` is concrete, so a lambda's body runs on typed values and `reified T` is resolved there: this is where generic code is specialized, as in Kotlin. The body is not in the function's ABI hash. An inline function ships a record with its own hash, and a caller's code key covers the records it expanded while its check key does not: editing an inline body regenerates its callers' code and re-checks none of them. Cost: an expansion per call site, linear in the body, with no re-checking.

## 3. Expressions and statements

Adopted unchanged:

| Kotlin's rule | Cost |
|---|---|
| **`if` and `when`** as expressions. `when` with a subject, without one, and with `when (val s = …)`; conditions `is T`, `in range`, several per branch, a guard (`is Error if retries > 3 ->`, Kotlin 2.2) and `else`; exhaustive over sealed types, enums and `Boolean`. | Exhaustiveness is linear in the subtypes. |
| **Loops and ranges**: `for (x in …)` over anything with `operator fun iterator()`, with destructuring; `while`, `do`; `..`, `..<`, `until`, `downTo`, `step`, `indices`; `repeat`. | A `for` over an integer range is a counting loop. |
| **Labels**: `loop@`, `break@loop`, `continue@loop`, `return@forEach`, `this@Outer`. | None. |
| **Exceptions**: `throw` is an expression of type `Nothing`; `try`/`catch`/`finally` is an expression, with several `catch` clauses; nothing is checked; `Throwable`, `Exception` and Kotlin's standard subclasses. | None in the syntax; the mechanism is decided below. |
| **String templates** `$name` and `${expression}`, and raw strings `"""…"""`. | None. |
| **Operators**: `operator fun`, as a member or an extension, for the arithmetic and unary operators, `++` and `--` (`inc`, `dec`), `+=` (`plusAssign`, else `a = a + b`), `==` (`equals`), `<` (`compareTo`), `in`, `..`, `[]`, `()`, `iterator`, `componentN`, `getValue`; `===`; `infix fun`. | Constant per use, as today. |
| **Destructuring**: `val (a, b) = pair`, in lambda parameters and in `for`, with `_`, positional through `componentN`. Today's destructuring by field name goes. | None. |
| **Scope functions** `let`, `run`, `with`, `apply`, `also`, `takeIf`, `takeUnless`: inline library functions. In a composable, their lambdas may call composables. | Expanded at each call (§2, `inline`). |
| `?.` (also as an assignment target), `?:` (with `return` or `throw` on its right), `!!`. | None. |
| Local functions, anonymous functions (`fun(x: Int): Int { … }`), `it`, trailing lambdas, named and default arguments, `vararg` and `*`. | None. |

Decisions:

**`return` in a lambda.** Kotlin: a bare `return` returns from the enclosing `fun`, and is allowed only in a lambda passed to an `inline` function's parameter that is not `crossinline`. Elsewhere it is an error, and `return@label` leaves the lambda. Prism today lets `return` silently leave the lambda, so `xs.forEach { if (it > 1) return }` keeps looping. Prism takes Kotlin's rule exactly, with Kotlin 2.2's non-local `break` and `continue`. A lambda's value is its last expression. Why: the same text must not mean two things in two languages. Cost: a flag read from the callee's signature.

**`when` patterns.** Prism's constructor patterns (`Shape.Rect(val w, _) ->`), its `_` branch and the `,` between branches are not Kotlin. They leave with the algebraic `enum`, in the stage 7 codemod. Sealed types with smart casts express the same programs, no port writes the patterns, and one way to match keeps the checker, the formatter and the documents smaller. Cost: negative, one matcher instead of two.

**Exceptions: the mechanism.** Kotlin: a thrown exception unwinds the stack to the nearest matching `catch`, and one that nothing catches ends its thread, which for the UI thread is the app. Prism ([D-010](../decision-log.md), [study](studies/errors.md)): every function returns an error word in a second return register, null or the thrown object, and its caller tests it after the call. `throw` takes the body's cleanup path with the exception; a `try` ends that path at its handler, which tests the exception's class against each `catch` and continues outwards when none matches; `finally` is lowered on the normal and on the error path, as Kotlin's compiler does. Three things follow.

- **Run-time errors are Kotlin's exceptions**, thrown the same way: an index out of range, `!!` on null, a failed cast, an integer division by zero, a collection changed while it is iterated, a property read before its initialization (§1). Running out of memory stays fatal.
- **"May throw" is in no signature and no ABI hash**, since every function has the error word. Adding a `throw` to a body recompiles nothing else.
- **An exception that nothing catches stops at the runtime's boundary.** The runtime calls event handlers and composables (and measure policies and effects), catches what escapes them and hands it to the handler for uncaught exceptions, which by default prints the exception with its trace. The app keeps running, with the state the code wrote before it threw. What the screen shows after a composable threw is open (§9).

Why: gate 2 requires every run-time error to be recoverable, ports expect `try`/`catch`, and Rust's `Result` and panics need something to become (§4). Rejected: landing pads with an unwinder, a thread-local flag, checked errors with `throws`, and fatal errors behind a boundary that discards the composition. Cost: in the backend one more block and one conditional branch per call, and a cleanup block per local that owns something across a call; measured with a prototype, 4% to 8% of the pipeline on ordinary functions. At run time about 1% on call-heavy code, and 5.5% more code for the todo app. The todo app's cold first frame then takes 51.1 ms against a 50 ms target, so compiling only the library code a program reaches comes with the mechanism (packet 4 starts it).

## 4. Visibility, packages and imports

**Visibility.** Kotlin: `public` by default, `private` (to the file or the class), `protected`, and `internal` (to the module). Prism: **private by default** for top-level declarations (the user's decision, [D-012](../decision-log.md)), with Kotlin's keywords for the rest: `internal` is the workspace, since without build files nothing else is a module, `public` crosses packages, `protected` is for classes, and `package` (the directory) stays as a level Kotlin lacks. A class's members are as visible as the class unless marked `private` or `protected`, as in Kotlin. Why private: a file's ABI holds only what it exports, so adding or changing an unmarked declaration rechecks no other file, and nothing leaks by accident. A port marks what other files use; the error for using a private declaration from another file names the modifier to add. Cost: none.

**The written-type rule: what an exported declaration spells out.** Kotlin infers the type of any declaration from its initializer or expression body, so a file's API depends on bodies, its own and other files'. Prism reads the type of a marked top-level declaration, and of a class member, from its own text, in Phase 1:

- parameter types, always written, as in Kotlin;
- a written return or property type;
- `Unit` for a block body;
- the literal's type for a property initialized with a literal, `const` included;
- the overridden member's type for an `override` (other files find the member through the supertype).

A marked top-level declaration whose type cannot be read this way is an error at the declaration (`E3001`), as today: whoever exports it writes its type. A class member whose type cannot be read this way is inferred in Phase 2 as in Kotlin and **can be used inside its file only**: the ABI records it as a name without a type, and a use from another file is an error that quotes the member with the exact text to write (`var done: Boolean by mutableStateOf(false)`). Nothing is reported while the member is used in its own file only. Unmarked top-level declarations are private and never meet the rule: `fun main() = application { … }` needs nothing.

Why: this is invariant 1 and the user's stated principle (a written type before an expensive inference). Cost: none. Phase 1 stays syntactic and no file's ABI depends on another file's.

**What the ABI holds.** A file's ABI hash covers its non-private declarations: signatures with type parameters by position, class headers with supertypes and member signatures, whether each property is stored and final, the underlying type of a value class, a sealed type's subtypes, and the presence, not the text, of default arguments. It covers no body, those of generic and `inline` functions included (§2), no initializer and no private member. A private property can therefore change without rechecking another file, which means object layout is not compiled into dependents as constants: a dependent reads a stored property at an offset loaded from a cell of its own unit, which the load fills from the layout of the unit that declares the class (`classes`, D18).

**Files and imports (the user's decision, [D-013](../decision-log.md)).** Kotlin: a package is a namespace shared by every file of a directory, and an import names a declaration. Prism keeps its own rule: **a file is a module, and it sees only the files it imports.** `import model` names a sibling file and `import /prism/compose/material3/button` a root-anchored one; an import brings that file's exported declarations into scope. There is no visibility between the files of a directory without an import, no import of a whole directory, and no default import: a file imports `/prism/core` for `println` as it imports anything else. Built-in types and their members are in scope everywhere. The `package` line stays and must match the file's directory, which is what discovers the root without a marker file.

Why: a file's dependencies are exactly its import lines, so the build graph is read from the files themselves. A file that nothing imports is never read, so a broken draft breaks nothing. A file's check key is its content and the ABI hashes of the files it imports, with no index of a directory and no analysis of the names a file mentions. A port rewrites its import lines, which the line-diff gate leaves aside. Cost: none; resolving an import is one path lookup.

**Small files (the user's principle, D-013).** The file is the compilation unit, and builds are fast because units are small and independent. The bundled library and the examples keep one component or concept per file, as Compose's own sources do (`button`, `text`, `column`, `padding`), and nothing is allowed to grow into a monolith. The compiler's cost per file (reading a cached unit, linking it) is a cost to drive down, so that a program importing many small files starts as fast as one importing a few large ones.

**Rust packages.** A directory that holds a `Cargo.toml` is imported like a file, by its path (`import core` for a sibling directory, `import /core` from the root), and brings the crate's exported items into scope ([`interop.md`](interop.md), D-008). The `Cargo.toml` is Rust's file; Prism adds none.

**Kotlin sources.** Withdrawn with D-013: a `.kt` file's imports name declarations in packages, which Prism's files do not have. One Rust core under a Prism UI and a Kotlin UI (D-008) remains the Kotlin story.

**The library's layout.** The bundled library lives under the reserved root `prism`, split by Compose's modules and then by Compose's source files: `/prism/core/...`, `/prism/collections/...`, `/prism/compose/runtime/...`, `/prism/compose/ui/...`, `/prism/compose/foundation/...`, `/prism/compose/layout/...`, `/prism/compose/material3/...`, one small file per component or concept. Declarations keep Kotlin's and Compose's names; only the import lines of a port differ.

## 5. The standard library a port needs first

Everything is named as in Kotlin, lives in Kotlin's packages, and is imported by default where Kotlin imports it. The collection operators are `inline` extensions on `Iterable<T>`, as in Kotlin, with fast paths for lists inside the library.

**Tier 1, with stage 3 (every port needs it):**

- `kotlin`: `Any`, the numbers and their conversions, `Char` (`isDigit`, `isLetter`, `isLetterOrDigit`, `isWhitespace`, `code`), `Array<T>` and the eight primitive arrays, `Pair`, `Triple`, `to`, `Comparable<in T>`, `lazy`, the scope functions, `repeat`, `require`, `check`, `error`, `TODO`, the exception classes, `println`.
- `kotlin.text`: on `String`, `length`, indexing, `substring`, `trim`, the `isEmpty` and `isBlank` family, `startsWith`, `endsWith`, `contains`, `indexOf`, `split`, `replace`, `lowercase`, `uppercase`, `substringBefore` and `substringAfter`, `padStart`, `repeat`, `take`, `drop`, `lines`, `getOrNull`, `ifEmpty`, `toIntOrNull`, `toDoubleOrNull` and the other conversions, comparison; `StringBuilder` and `buildString`. **Landed** with `strings-as-objects`: Kotlin's members, and twelve files under `/prism/text/` (`substring`, `index_of`, `starts_with`, `substring_before`, `trim`, `is_blank`, `case`, `replace`, `pad`, `get_or_null`, `to_number`, `char`); `split`, `lines`, `StringBuilder`, `format`, `Regex` and the nullable-receiver functions wait.
- `kotlin.collections`: the interfaces `Iterable`, `Collection`, `List`, `Set`, `Map` and their `Mutable` forms, `Iterator`, `ArrayList`, `LinkedHashMap`, `LinkedHashSet` (with `HashMap` and `HashSet` as the same ordered types); the constructors `listOf`, `mutableListOf`, `emptyList`, `List(n) { }`, `setOf`, `mapOf`, `mutableMapOf`, `buildList`; the operators `map`, `mapNotNull`, `filter`, `filterIsInstance`, `forEach`, `forEachIndexed`, `flatMap`, `fold`, `sum`, `sumOf`, `count`, `any`, `all`, `none`, `first`, `last`, `find` and their `OrNull` forms, `indexOf`, `contains`, `getOrNull`, `getOrElse`, `getOrPut`, `take`, `drop`, `sorted`, `sortedBy` and the descending forms, `sortedWith`, `reversed`, `distinct`, `groupBy`, `groupingBy().eachCount()`, `associateBy`, `zip`, `withIndex`, `plus`, `minus`, `joinToString`, `toList`, `toSet`, `min`, `max`, `maxBy`, `isEmpty`, `isNotEmpty`, `indices`, `lastIndex`, `random`, and the mutators `add`, `addAll`, `remove`, `removeAt`, `removeAll { }`, `clear`.
- `kotlin.ranges` and `kotlin.comparisons`: `IntRange`, `LongRange`, `CharRange`, progressions, `coerceIn`, `coerceAtLeast`, `coerceAtMost`, `Comparator`, `compareBy`, `maxOf`, `minOf`.

**Tier 2, beside stages 4 and 5:** `kotlin.math` (`sqrt`, `pow`, `abs`, `min`, `max`, `floor`, `ceil`, `roundToInt`, the trigonometry, `PI`); `kotlin.random.Random`; `Result` with `runCatching`, `getOrNull`, `getOrElse`, `getOrThrow`, `onSuccess`, `onFailure`, `fold`; `Regex` (`matches`, `find`, `findAll`, `replace`); `kotlin.time` (`Duration`, `Clock`, `Instant`); `use`; `String.format` for `%d`, `%s`, `%f` and widths (JVM-only in Kotlin, but ports format numbers with it).

**Tier 3, with asynchronous code:** `kotlinx.coroutines` (`CoroutineScope`, `launch`, `async`, `Job`, `delay`, `withContext`, `Dispatchers`, `CancellationException`, `suspendCancellableCoroutine`) and `kotlinx.coroutines.flow` (`Flow`, `flow { }`, `collect`, `map`, `combine`, `stateIn`, `StateFlow`, `MutableStateFlow`, `update`, `asStateFlow`).

**Tier 4:** `kotlinx.io` files (its `ByteString` comes earlier, with the Rust packet that maps `Vec<u8>` to it), `kotlinx.datetime`, unsigned types, and **`Sequence`**. Sequences are decided as yes, but last: app code rarely needs laziness, `sequence { }` needs coroutines, and until then a port that drops `.asSequence()` gets the same results from the eager operators.

## 6. Formatting

Kotlin has no single formatter. Android Studio, with the official Kotlin style and the Android guide's 100 columns, keeps the line breaks an author wrote; ktfmt reflows everything. Today's `prism fmt` reflows too: it joins every list that fits, which alone takes the counter to 36.6% different.

**Decision: `prism fmt` follows the Kotlin coding conventions as Android Studio applies them, and keeps the author's line breaks.** The test: formatting the Kotlin originals of the corpus, read as Prism, changes nothing.

1. Four spaces, continuation lines four more, 100 columns. After an operator of a run the continuation is eight more, counted from the line the run starts on, as Android Studio indents it; four in a condition and before `?:`.
2. A parameter or argument list that ends with a trailing comma stays one element per line. A list without one is joined when it fits; when it does not, it is broken one per line and gets a trailing comma.
3. A break the author wrote is kept where the conventions allow one: before `.` and `?.` in a chain, after an operator, `=` and `->`, between an `if` and its `else`, before the `)` of a call written over lines. The `)` of an `if` or `while` condition over lines is on its own line, as Android Studio puts it. A line that fits is never broken, and a broken block is never joined. Blank lines are kept, one at most.
4. A declaration's annotations stay on their own lines (`@Composable` above `fun`). An annotation on a type, a parameter or a lambda stays inline.
5. Imports are one block in ASCII order, as ktlint and the Android guide sort them. Unused imports stay: the formatter resolves nothing.
6. It normalizes only indentation, spacing, brace placement, `;`, trailing whitespace and lines over 100 columns.

Why: gate 1 compares lines, so the layout Kotlin's tools produce must be a fixed point. Cost: none for the compiler; the formatter stays one pass.

## 7. What Prism will not support

| Not supported | Why | What a port does |
|---|---|---|
| Reflection: members of `KClass`, `::class.java`, `kotlin.reflect.full`, reading annotations | No run-time metadata beyond type descriptors; it would grow every binary and defeat dead-code removal. | Explicit code. `T::class` exists as an opaque key with `simpleName`; `KProperty` has `name`. |
| Java interop and the JVM library: `java.*`, `javax.*`, `System.*`, platform types | There is no JVM. | Kotlin's common library: `kotlin.time.Clock`, `kotlin.random`, `kotlinx.io`. |
| A Kotlin/Native library behind the foreign boundary; Prism inside a JVM or Android app | Not planned (D-008): a second runtime with its own collector and threads, and Prism on Android, which no gate asks for. | One Rust core for both UIs, exported with `#[prism::export(uniffi)]`; `.kt` sources of the subset (§4). |
| Android's framework: `android.*`, `Context`, `R` resources | Not the platform. Resources are decided with the toolkit. | Compose Desktop's entry point; strings in code for now. |
| Annotation processing and compiler plugins: kapt, KSP, Hilt, Room, Parcelize | They need a build system and generated sources; zero build files. | Dependencies passed to constructors. `@Serializable` will be built into the compiler later. |
| Threads: `Thread`, `synchronized`, `@Volatile`, dispatchers with real threads | Objects belong to one thread (memory model). | `Dispatchers.Default`, `IO` and `Main` are the UI loop; `withContext` is accepted and switches nothing. Heavy work goes to isolates, or to a Rust function exported as `background`. |
| Class delegation: `class A(b: B) : I by b` | The class's members would be generated from another file's interface; rare in app code. | Forwarding methods written out. |
| Local classes (a named class in a function) | Rare in app code. | A private class at file level. Object expressions and local functions are supported. |
| User contracts: `contract { }` | A body-level fact would enter the ABI. | Nothing: the library's own functions give smart casts (§2). |
| Use-site variance: `MutableList<out T>` | Left out for its cost in the subtype test; the representation allows it (§2, §9). | A type parameter, or `*`. |
| `provideDelegate`, context receivers (the syntax before context parameters), `expect`/`actual`, `dynamic` | Each is rare or tied to a platform Prism lacks. | A plain delegate; `context(name: T)`; one source set. |
| Destructors and finalizers | Memory model, item 7. | `use { }`, `onDispose`, `onCleared`. |
| Third-party Kotlin and Java libraries under their own names | They are JVM code, and Prism packages have no dependency mechanism (zero build files stands). | The bundled equivalents: Coil's `AsyncImage` is `prism.compose.image.AsyncImage`, with Coil's parameters. A Rust crate is a package (§4). |

Prism-only forms also leave, in the stage 7 codemod: `compose fun`, `Bool`, `struct`, the algebraic `enum` and its patterns, `&T` and the rest of the memory syntax, `package` visibility, slash and sibling imports, `()` for `Unit`.

## 8. Change packets

In dependency order. Sizes are estimates of compiler and library change: S under about 500 lines, M up to about 2,000, L more. Numbers are stable, since change packets cite them: a packet added since the design was accepted has a letter suffix or a number past 20.

| # | Packet | Size | Needs | Lands |
|---|---|---|---|---|
| 1 | `kotlin-spellings`: `@Composable` on functions, types, lambdas and getters; `Boolean`; `const val`; `++` and `--`; annotations with arguments and the ignored set. Old spellings stay accepted. | S | nothing | stage 0 |
| 2 | `kotlin-format`: the rules of §6, tested by the Kotlin originals as fixed points. | M | nothing | stage 0 |
| 3 | `numeric-tower`: 32-bit wrapping `Int`, `Long`, `Float`, `Short`, `Byte`, literal typing, conversions, mixed operators, the bit functions. The one flag day for fixture outputs. Implemented 2026-11-16: as designed, with integer division by zero still the located runtime error `division by zero` until exceptions exist, the conversions and bit functions in member files of their own, the library's 64-bit words as `Long`s, lists and strings bounded at the largest `Int`, and the integer literal's road among overloads (preferring `Int`, then `Long`). | L | nothing | stage 1 |
| 4 | ~~`packages-and-imports`~~ implemented, then reversed by D-013. `explicit-file-imports` restores files as modules with explicit imports, removes the package index, default imports and dependencies by mentioned name, and splits the library into small files. | L | nothing | now |
| 5 | ~~`public-by-default`~~ withdrawn (D-012): the default stays private. What is left is small and rides other packets: the error for a private declaration used from another file names the modifier to add; a property initialized with a literal takes the literal's type when exported. | S | 4 | with `classes` |
| 6 | `overloads`: overloading by parameter types with single-pass resolution, and its timing shape. Landed 2026-11-15: functions, extensions, operator functions and a struct's constructor overload; each argument is checked once (against the type the candidates left agree on, or alone and fitted after the choice, a lambda and `null` after it); lambda parameter types (`{ x: Int -> }`); `E4041`; a symbol carries parameter types only when its name is overloaded; the functions of one name that a file declares and that the files it imports give it are one set, the file's own first. The integer literal's road comes with `numeric-tower`, members and secondary constructors with `classes`. | M | nothing | stage 1 |
| 7 | `smart-casts`: the flow pass with null facts and `when (val …)`; `is` facts arrive with 9. Landed and reviewed 2026-11-15 with the differences from Kotlin of §2; `require`, `check` and their family are annotated by 14 and `stdlib-core`, which declare them. | M | nothing | stage 1 |
| 7a | `uniform-words`: the word of §2. The type-id registry, boxed `Long` and `Double`, retain, release, equality, hash and text over words, the two coercions with the checked unbox, `Any`, the uniform entry of function values; `word_timing` and the `word-coercions` shape. | M | 3, stage 1's headers | stage 2, first |
| 8 | `classes`: the surface half of stage 2: everything in the Classes row, Kotlin's construction with the checked early read, members before extensions, all enclosing receivers. Landed and reviewed 2026-11-15: a class is the share of its contents from MIR on, with naive counts and owned receivers; properties of other files' classes are read through offset cells filled at link; a changed layout runs `main` again under `--watch`. Left to their own packets: secondary constructors and overloaded members (`ROADMAP.md`, with what they need of `overloads`), generic classes, shared function values. | L | 7a | stage 2 |
| 9 | `interfaces-and-inheritance`: interfaces, generic ones compiled once with one table slot per member; `open` and `abstract`, `override`, `protected`, the members of `Any`, `is` and `as`, object expressions, `fun interface`. Moved out: member extensions and `@DslMarker` to `member-extensions`; Kotlin's `when` with `is` branches and the singletons (`object`, `companion object`) to 12. | L | 8 | stage 2 |
| 10 | `inline-functions`: `inline`, `noinline`, `crossinline`, `reified`, inline records in the callers' code keys, labels, non-local `return`, the error for a bare `return` elsewhere, anonymous and local functions, shared captured variables. | L | stage 2's shared function values | stage 2 |
| 11 | `generics-surface`: any bound, `where`, declaration-site variance for every type argument, `*`, generic and nullable receivers, one-pass inference stated in the spec. | M | 9 | stage 2 |
| 12 | `data-enum-sealed`: data classes, enum classes, sealed hierarchies, Kotlin's `when`, `componentN` destructuring, value classes with their immediates, type aliases. | L | 9 | stage 2 |
| 13 | `operators-and-delegation`: `plusAssign` and its family, `inc` and `dec`, `infix fun`, `by` with `getValue` and `setValue`, `lazy`, `lateinit`, top-level `var` and file initialization. | M | 8, 11 | stage 2 |
| 14 | `exceptions-surface`: the error-return convention of D-010 (the error word, cleanup paths, run-time errors thrown as Kotlin's exceptions), then `throw`, `try` as an expression, the exception classes, `require` and `check`, and the runtime's boundaries around event handlers and composables with the handler for uncaught exceptions. D-010's cold-start work comes with it. *Since `error-unwinding`, run-time errors unwind over shadow frames to a protected call rather than return an error word, and its D22 says what this packet builds on: `throw` calls the unwinder, `try` is an outlined body behind a protected call.* | L | 9 | stage 2 |
| 15 | `stdlib-core`: tier 1 of §5: strings stored as UTF-8 and observed as UTF-16, one collections runtime over words behind Kotlin's interfaces, the primitive arrays; the library half of stage 3. | L | 6, 9 to 12 | stage 3 |
| 15a | `generic-functions-once`: stage 6, now a deletion. The generic functions and extensions that still had instances lose them; instance planning, the generic records other than inline ones, the instance entries of the cache, `E4027` and `E6004` go (about 2,100 lines). | M | 15 | stage 6, right after stage 3 |
| 16 | `toolkit-as-compose`: the toolkit under `androidx.compose.*` with Compose's overloads, `Float` parameters, scope interfaces with member extensions, `Modifier` as an interface with a companion, the primitive state holders, `application { Window { } }`; the apps ported; the line-diff gate in CI, imports counted. This is stage 4. | L | 13, 15 | stage 4 |
| 17 | `stdlib-more`: tier 2 of §5. | M | 15 | beside stages 4 and 5 |
| 18 | `coroutines-surface`: `suspend` and the `kotlinx.coroutines` names, with phase 3's design. | L | 14 | beside stage 5 |
| 19 | `porting-test`: the blind porting harness, and the guide's examples as fixtures. | S | 16 | after stage 4 |
| 20 | `old-surface-removal`: a sixth step of stage 7. | L | all | stage 7 |
| 21 | ~~`kotlin-sources`~~ withdrawn (D-013). | | | |

The interoperability packets are those of [`interop.md`](interop.md) §10, and fall here:

| Packet of `interop.md` | Place |
|---|---|
| 1, `foreign-object-abi` | Stage 1, folded into the `object-headers` packet. |
| 2, `kotlin-sources` | Packet 21 above. |
| 3, `rust-packages`; 4, `rust-data-and-errors`; 5, `rust-objects-and-callbacks` | After stage 3, in this order. They need the package index and dependency keys of packet 4, what Rust's types and errors become (9, 12, 14), and the strings, collections and `ByteString` of 15. Gate 7's reference app runs after 5. |
| 6, `rust-async` | With packet 18, in phase 3. |
| 7, `uniffi-compatible-exports` | After 5 of `interop.md`. |
| 8, `rust-hosted-apps`; 9, `rust-in-prism-build` | With `prism build`, in phase 4. |
| 10, `uniffi-consumer` | Optional, on demand. |

How they interleave with the migration:

- **A fixture is written once, in the final surface.** Packets 1 to 7 need nothing from the memory model, so they land during stages 0 and 1. The 200 or so fixtures stage 2 adds, and everything stages 3 and 4 convert, are then written with Kotlin's spellings, packages and visibility.
- **Until stage 7 the old forms stay accepted**, so apart from the four flips below, no existing fixture is edited for the surface before the codemod. Packet 20 extends that codemod: the one rewrite of about 800 fixtures that removes the memory syntax also rewrites `compose fun`, `Bool`, `struct`, `enum`, imports and visibility.
- **Four flips cannot be additive**, and each is placed where it invalidates least. The width of `Int` (packet 3) and the public default (packet 5, which edits the fixtures that expect an unmarked declaration to be hidden, or that reuse a name in two files of a package) come before stage 2 adds fixtures. String positions, UTF-16 units where today's count scalar values, come with stage 3, which re-blesses the string snapshots anyway. The bare `return` in a lambda becomes an error in packet 10, which edits the fixtures that use it. None of these fixtures was counted for this design.
- **Stage 2 opens with `uniform-words` (7a)**, so the classes of 8 and the interfaces of 9 are compiled once from their first day, and no fixture is written against a class with one instance per type argument. Until stage 3 a struct is a type argument of a class only if it is immutable, and it is boxed.
- **Packets 8 to 14 are stage 2 and its tail**, and must be done before stage 3: the collections are interfaces (9), their operators are `inline` (10) and generic over bounds (11), and writing the library before them would mean writing it twice. `memory-model.md` lists `inline` under stage 3, whose library is its first user; the packet lands before that library. Delegation (13) must precede stage 4, whose state library is `by mutableStateOf`.
- **Stage 6 is a deletion (15a), possible right after stage 3.** Once strings, collections and today's immutable structs are objects, no type argument is a single-owner value, and the generic functions that still had instances lose them. Polymorphic recursion is accepted for classes from packet 8 and for functions from here.
- **Gate 1 is first measurable after packet 16**, with imports counted and the formatter of packet 2 run on both sides.
- **Invariants to reword.** `AGENTS.md` §2 names the old forms in invariants 2 (slash and sibling imports), 4 (`struct`, `enum`) and 6 (`compose fun`). Their substance stands: single-file units with written types at the boundary, and no marker files. Packets 1, 4 and 5 carry the rewording. Invariant 3 says a non-generic body edit recompiles nothing downstream; with 15a that holds for generic bodies too, and an `inline` body regenerates its callers' code only.

## 9. The decisions I am least sure of

The first two were accepted as designed (D-007). The other three appeared when the text was reconciled with D-007's amendments, D-009 and D-010; none reopens a decision.

1. **The written-type rule (§4).** It keeps Phase 1 syntactic at the price of the most idiomatic Compose line, `var done by mutableStateOf(false)`, needing `: Boolean` once another file reads the property. The alternative is a completion step between the phases that checks only untyped members' initializers, on demand, and hashes the resulting types; it is Kotlin's behaviour, and it makes one file's ABI depend on others'. Reverse it if the blind porting test fails mostly on this error. Measured on the six samples (940 lines): 0 lines as written, 4 when each app is split into model and UI files.
2. **The library under `kotlin.*`, `kotlinx.*` and `androidx.*` (§4).** Imports port unchanged, but the names promise Kotlin's and Google's libraries, and a missing function reads as a broken dependency. The fallback, `prism.*` with a prefix substitution in the guide, is mechanical.
3. **Where the check of an early read can be removed (§1).** In initializers and `init` blocks a definite-assignment pass proves reads. Anywhere else, the class's own methods included, a read is early only if `this` left a constructor that had not finished, and whether a constructor lets `this` out, the class's own or a superclass's in another file, is a fact about bodies, which the ABI must not hold. So either such a read of a non-null reference property keeps its test, a compare and a branch that is never taken, or the classes whose constructors keep `this` to themselves are marked in a way other files can see. The `classes` packet should keep the test, measure it on the frame benchmarks, and only then look for more to prove.
4. **Use-site variance (§2, §7).** Its first reason went with D-009: nothing is stored unboxed in a generic position any more. What remains is the cost of projections in the subtype test and in one-pass inference, against Kotlin's own library signatures, which use them (`Comparator<in T>`, `Array<out T>`) and which the bundled library would have to restate with type parameters. `generics-surface` should decide with that list in hand.
5. **After an exception leaves a composable (§3).** D-010 has the runtime catch it at that boundary and keep the app running; the study leaves what the app then shows to the toolkit. The choices are to keep the last complete frame and report, or to discard the composition and compose again from the root, which loses remembered state. An event handler raises no such question. `toolkit-as-compose` decides. *Decided by `error-unwinding` (ER-D13 of its design, carried from `error-returns`): the pass keeps what it composed, what the error skipped keeps what it had, the error is reported and the app goes on; `try` around a composable call is an error, as in Compose (its D22).*
