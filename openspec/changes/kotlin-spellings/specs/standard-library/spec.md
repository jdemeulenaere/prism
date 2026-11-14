# Spec Delta: standard-library

## MODIFIED Requirements

### Requirement: Library-Only Declarations Are Rejected in the Workspace
A workspace file declaring anything `external` or `intrinsic`, or carrying one of the library's annotations ("Library Annotations") on a declaration or a field, MUST be rejected in Phase 1 with `E3002` (`LibraryOnlyDeclaration`), at the modifier or the annotation's `@`, with help saying that only the bundled library may declare them.

#### Scenario: External declarations outside the bundled library rejected
- **WHEN** a workspace file declares `external fun f(): Int` or `public intrinsic fun g(): Int`
- **THEN** `prism check` reports `E3002` at `external`, and at `intrinsic`

#### Scenario: Annotations outside the bundled library rejected
- **WHEN** a workspace file declares `@Keeper struct S(val n: Int)` or `@TrackCaller fun f(): Int = 1`
- **THEN** `prism check` reports `E3002` at the `@` of each

### Requirement: Annotation Rules in the Library
In a library module, one of the library's annotations on a kind of declaration it does not apply to, one written twice on one declaration, and `@DrivesComposition` on a composable MUST be rejected with `E4029`, naming the rule. An annotation of a name that does not exist is rejected there as in any file ("Unknown Annotations Are Rejected").

#### Scenario: Misused annotations in the library
- **WHEN** a library test module declares `@Embedded public fun a(): Int = 1`, `@Keeper public fun b(): Int = 1`, `@ExplicitGroupsComposable public fun c(): Unit {}`, `@Keeper @Keeper public struct D(private val n: Int)` and `@DrivesComposition public compose fun E(): Unit {}`
- **THEN** the type checker emits `E4029` for each of the five

#### Scenario: A default content of a function driving a composition
- **WHEN** a library test module declares `@DrivesComposition public fun drive(content: compose () -> Unit = { }): Unit {}`
- **THEN** the type checker emits `E4029`, saying that a function that drives a composition cannot have a default content: the default would be composed where the call is written

## ADDED Requirements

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
