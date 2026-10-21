## ADDED Requirements

### Requirement: Toolkit Composables Take Values and Callbacks
As Compose hoists state, every public composable of the toolkit modules MUST take what it shows as values, its content as composable lambdas and its events as `attached` callbacks, and MUST NOT take a `State` or a `MutableState` in any parameter, receiver or context type. This is guidance, not a compiler rule: an app's composable that takes a state, to read it late as Compose's deferred reads do, MUST be accepted without a diagnostic.

#### Scenario: Toolkit composables take no state
- **WHEN** the library's tests read the public composables of `/prism/compose/ui`, `/prism/compose/foundation`, `/prism/compose/layout` and `/prism/compose/material3` from their ABIs
- **THEN** no parameter, receiver or context type of any of them names `State` or `MutableState`, and `Text`, `Column`, `Box`, `Button`, `Checkbox` and `TextField` are among them

#### Scenario: A composable taking a state is accepted
- **WHEN** a headless app declares `compose fun Label(count: &State<Int>) { Text("count ${count.value}") }` and a screen remembering `val count = remember { mutableStateOf(0) }` that composes `Button(onClick = { count.value += 1 }) { Text("+") }` and `Label(count)`, and its script is `dump recompositions`, `click "+"`, `dump recompositions` and `dump`, under `--check-allocations`
- **THEN** it checks with no diagnostic and exits with status 0, the second section lists `ran 1 skipped 0` for `Label` alone, and the dump shows the text `count 1`
