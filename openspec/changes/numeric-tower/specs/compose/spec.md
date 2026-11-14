## MODIFIED Requirements

### Requirement: The Composer Protocol Module
The bundled library module `/prism/composer` MUST declare the composer protocol for code written by hand in the form composables are lowered to. Composers, compositions, scopes and group keys MUST be `Long` words there. Each public function MUST behave as the requirement it names describes, through a private external of the compose runtime.

#### Scenario: The protocol module is imported
- **WHEN** a file without imports declares `fun main() { val c = startComposition { k -> } }`
- **THEN** the type checker emits `E4001` for `startComposition`, and the file runs once it declares `import /prism/composer` and disposes `c`

### Requirement: Composition Functions of the Protocol
`/prism/composer` MUST declare `startComposition(content: escaping (Long) -> Unit): Long`, `setCompositionContent(composition: Long, content: escaping (Long) -> Unit)`, `recomposeComposition(composition: Long): Bool`, `disposeComposition(composition: Long)`, `rootScope(composition: Long): Long` and `dumpComposition(composition: Long): String`.

#### Scenario: The root scope of a composition
- **WHEN** a program prints `rootScope(c) == rootScope(c)` for a started composition `c`, invalidates it and recomposes
- **THEN** it prints `true`, and the recomposition runs the root content again and returns `true`

### Requirement: Group Functions of the Protocol
`/prism/composer` MUST declare `startGroup(composer: Long, key: Long)`, `startMovableGroup(composer: Long, key: Long, dataKey: Long)`, `startRestartGroup(composer: Long, key: Long)`, `startNodeGroup(composer: Long, key: Long, kind: Int): Long`, which returns the group's node, `endGroup(composer: Long)`, which ends replaceable, movable and node groups, and `endRestartGroup(composer: Long, restart: escaping (Long) -> Unit)`.

#### Scenario: A node group returns its node
- **WHEN** a content prints the result of `startNodeGroup(k, 1, 7)` on two passes
- **THEN** it prints the same number twice

### Requirement: Scope Functions of the Protocol
`/prism/composer` MUST declare `skipping(composer: Long): Bool`, `skipToGroupEnd(composer: Long)`, `currentScope(composer: Long): Long` and `invalidate(scope: Long)`.

#### Scenario: Skipping is false on the first pass
- **WHEN** a content starts a restart group and prints `skipping(k)` in it, and is recomposed through its root scope
- **THEN** it prints `false` and then `true`

### Requirement: Slot Functions of the Protocol
`/prism/composer` MUST declare `rememberInt(composer: Long, typeTag: Int, calc: () -> Int): Int`, which remembers a word slot of tag `typeTag`, and `changedInt(composer: Long, typeTag: Int, value: Int): Bool`, which compares `value` with a word slot of tag `typeTag`.

#### Scenario: Two tags at two positions
- **WHEN** a group remembers `rememberInt(k, 1) { 10 }` and then `rememberInt(k, 2) { 20 }`, and is recomposed
- **THEN** both values are returned again without running either calculation, and the dump shows `word 1 = 10` and `word 2 = 20`
