## MODIFIED Requirements

### Requirement: Library-Only Declarations Are Rejected in the Workspace
A workspace file declaring anything `external` or `intrinsic`, or carrying one of the library's annotations ("Library Annotations") on a declaration or a field, MUST be rejected in Phase 1 with `E3002` (`LibraryOnlyDeclaration`), at the modifier or the annotation's `@`, with help saying that only the bundled library may declare them. `@Weak` is accepted in workspace files.

#### Scenario: External declarations outside the bundled library rejected
- **WHEN** a workspace file declares `external fun f(): Int` or `public intrinsic fun g(): Int`
- **THEN** `prism check` reports `E3002` at `external`, and at `intrinsic`

#### Scenario: Annotations outside the bundled library rejected
- **WHEN** a workspace file declares `@Keeper struct S(val n: Int)` or `@TrackCaller fun f(): Int = 1`
- **THEN** `prism check` reports `E3002` at the `@` of each

#### Scenario: Annotations on class members outside the bundled library rejected
- **WHEN** a workspace file declares a class whose member function is annotated `@TrackCaller`
- **THEN** `prism check` reports `E3002` at the member's `@`, as for a top-level declaration

#### Scenario: Weak annotation accepted in workspace files
- **WHEN** a workspace file declares `class Comment(@Weak val parent: Comment?)`
- **THEN** Phase 1 does not emit `E3002` and `prism check` accepts the declaration

### Requirement: Annotations Every File May Write
Every file MAY write `@Composable` (`compose`), `@Weak` (`weak-references`), and Kotlin's no-op annotations: `@OptIn`, `@Stable`, `@Immutable`, `@Preview`, `@Suppress`, `@Deprecated`, and `Jvm` plus a capitalized word (`@JvmInline`, `@JvmStatic`, `@JvmName`). An ignored annotation MAY take any arguments and any use-site target and stand wherever an annotation may; it MUST change nothing of what the program means, of its ABI or of its code.

#### Scenario: Ignored annotations change nothing
- **WHEN** a program writes `@file:Suppress("unused")` above its imports, `@Stable struct Point : Copy { val x: Int }`, `@Immutable struct Name(val text: String)`, `@Deprecated("Use area2", ReplaceWith("area2(p)")) @JvmName("areaOf") fun area(@Suppress("UNUSED_PARAMETER") p: Point, scale: @JvmSuppressWildcards Int): Int = p.x * scale`, and `main` runs `@Suppress("UNUSED_VARIABLE") val unused = 1`, `println(@OptIn(Experimental::class) area(Point(3), 2))` and, for `val name = Name("six")`, `println(@Suppress("x") name.text)` and then `println(name.text)`
- **THEN** stdout is `6`, `six` and `six`, and the exit status is 0 under `--check-allocations`: an annotated argument is read in place, as the same argument without its annotation is

#### Scenario: Annotated lines of the Kotlin samples
- **WHEN** a file takes these lines unchanged from `docs/design/studies/user-code-samples/`: from `feed.kt`, `@OptIn(ExperimentalMaterial3Api::class)` and `@Composable`; from `chat.kt`, `private const val Me = "You"`, `private const val Contact = "Ada"`, `@Composable` and `fun MessageBubble(message: Message, isMine: Boolean, modifier: Modifier = Modifier) {`; from `settings.kt`, `private const val MaxNameLength = 30` and the eight lines of the header of `SwitchRow`, from `@Composable` to `) {`; with the declarations around them that make it a program
- **THEN** `prism check` accepts the file

### Requirement: Unknown Annotations Are Rejected
An annotation whose name is neither `Composable`, `Weak`, an ignored name nor, where they may stand, one of the library's MUST be rejected with `E4001`, in every file and at every place an annotation may stand. The message MUST name the annotation, and the help MUST list the annotations that exist.

#### Scenario: An unknown annotation
- **WHEN** a workspace file declares `@Serializable struct S(val n: Int)`, `fun f(@StringRes id: Int): Int = id`, `fun g(x: @Positive Int): Int = x` and `fun h() { @Lazy val x = 1; println(@Checked x) }`
- **THEN** the type checker emits `E4001` for each of the five annotations, each message naming it (`unresolved annotation '@Serializable'`), with help listing `@Composable`, `@Weak` and the ignored annotations

#### Scenario: An unknown annotation in the library
- **WHEN** a library test module declares `@Fast public fun a(): Int = 1`
- **THEN** the type checker emits `E4001`, naming `@Fast`

### Requirement: The Library's Files
The bundled library MUST be `core`, `system` and `composer` of `library/prism/` and the files of `core`, `text`, `collections` and `compose/{runtime,ui,foundation,layout,material3}` (including `core/exceptions`, `core/preconditions`, `core/k_property`, `core/lazy` and `core/weak_reference`), named in lower case with `_` between words. A file's module path MUST be its path, which an import names (`import /prism/compose/material3/button`).

#### Scenario: A screen with the library's imports
- **WHEN** a file declares `import /prism/compose/layout/column`, `import /prism/compose/layout/padding`, `import /prism/compose/material3/text`, `import /prism/compose/ui/dp`, `import /prism/compose/ui/modifier`, `import /prism/compose/ui/run_app` and `fun main() { runApp { Column(modifier = Modifier.padding(8.dp)) { Text("a") } } }`, and runs with `--headless --check-allocations` and the script `dump`
- **THEN** the dump holds a `column #1` line with `padding(8)` and a `text #2` line showing `"a"`, stderr is empty and the exit status is 0

#### Scenario: The files of each directory
- **WHEN** `library_tests.rs` lists the bundled files by directory
- **THEN** `core` holds `primitives`, `equality`, `pair`, `exceptions`, `preconditions`, `k_property`, `lazy` and `weak_reference` among its files; `collections` holds the member files `iterator`, `iterable`, `collection`, `list`, `set` and `maps`, the implementation files `array_list`, `hash_map`, `linked_hash_map`, `hash_set`, `empty` and `vararg_list`, a file per constructor family (`list_of`, `mutable_list_of`, `set_of`, `map_of`) and a file per operator or family of operators; and the `compose` directories hold the files they held before, `measurable` and `placeable` declaring interfaces and classes

#### Scenario: A former module is not a file
- **WHEN** a file declares `import /prism/collections` and `fun main() { val xs = listOf(1) }`
- **THEN** resolution fails with `FileNotFound` (`E1002`), whose help lists the files of the library directory `prism/collections` as the imports to choose from, `import /prism/collections/list_of` among them

## ADDED Requirements

### Requirement: WeakReference Module
`/prism/core/weak_reference` MUST declare `public class WeakReference<T : Any>(referent: T)` with `public fun get(): T?` and `public fun clear()`, under 200 lines, imported explicitly. Reference objects with identity use a weak cell that reads `null` once gone; non-identity values (immediates, static objects, number boxes, value-semantic function values) do not guarantee strong-reference identity tracking, and non-cell words stay until `clear()`.

#### Scenario: WeakReference holds heap objects weakly and numbers until clear
- **WHEN** a file importing `/prism/core/weak_reference` creates a `WeakReference` to a class instance that is then released, and a `WeakReference` to `42` and `42L`, calling `get()` before and after `clear()`, under `--check-allocations`
- **THEN** the class `WeakReference` returns `null` after its referent dies, the numeric `WeakReference`s return `42` and `42L` until `clear()` and `null` afterwards, and nothing leaks
