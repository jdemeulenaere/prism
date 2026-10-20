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
