## MODIFIED Requirements

### Requirement: The UI Handles and Node Functions Are Written in Prism
`/prism/compose/ui` MUST declare, in Prism and with no intrinsic: `NodeId : Copy`, with `package` visibility, and `HandlerId : Copy`, public, each over a `package` word, a `HandlerId` being the word of a handler's handle and compared by it; the `package` composables `Node` and `LeafNode`, annotated `@ExplicitGroupsComposable`, which start node groups through the protocol; and `runApp`, annotated `@DrivesComposition`.

#### Scenario: The public UI declarations
- **WHEN** `prism abi` prints the ABI of `/prism/compose/ui`
- **THEN** it holds `@DrivesComposition public fun runApp` with the parameters `title: &String`, `width: Int` and `height: Int`, each with a default, and `content: attached compose () -> Unit`, and the public struct `HandlerId : Copy` with its `package` field `word`, and no `equals` operator of `HandlerId` and none of `NodeId`, `Node` and `LeafNode`, which are not public

#### Scenario: Calling runApp with its defaults
- **WHEN** `fun main() { runApp { } }` runs with `import /prism/compose/ui` under `prism run --headless` with the script `dump`
- **THEN** stdout is `window 800x600`: `width` and `height` took their defaults

#### Scenario: A handler id cannot be made by a program
- **WHEN** a file importing `/prism/compose/ui` declares `fun forge(): HandlerId = HandlerId(1)` and `fun word(h: HandlerId): Int = h.word`
- **THEN** the type checker emits `E4007` for the construction and for `word`, each naming the `package` field `word` of `prism/compose/ui`

### Requirement: Annotation Rules in the Library
In a library module, an annotation of another name, an annotation on a kind of declaration it does not apply to, an annotation written twice on one declaration, `@DrivesComposition` on a composable, and `@DrivesComposition` on a function giving a default value to an `attached` parameter MUST be rejected with `E4029`, naming the rule.

#### Scenario: Misused annotations in the library
- **WHEN** a library test module declares `@Stable public fun a(): Int = 1`, `@Keeper public fun b(): Int = 1`, `@ExplicitGroupsComposable public fun c(): Unit {}`, `@Keeper @Keeper public struct D(private val n: Int)` and `@DrivesComposition public compose fun E(): Unit {}`
- **THEN** the type checker emits `E4029` for each of the five

#### Scenario: A default content of a function driving a composition
- **WHEN** a library test module declares `@DrivesComposition public fun drive(content: attached compose () -> Unit = { }): Unit {}`
- **THEN** the type checker emits `E4029`, saying that a function annotated `@DrivesComposition` gives no default value to an `attached` parameter
