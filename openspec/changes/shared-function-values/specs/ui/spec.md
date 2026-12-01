# Spec Delta: ui

## ADDED Requirements

### Requirement: Callback Parameters Are Compose's
Toolkit callback parameters MUST match Compose: `onClick: () -> Unit` (`Button`, `clickable`), `onCheckedChange: ((Boolean) -> Unit)?` (`Checkbox`), `onValueChange` (`toggleable`, `TextField`, `BasicTextField`), `Layout`'s `measurePolicy`, and `Modifier.layout`'s `measure`. Deviations: `Layout` takes a function over `&List<Measurable>` (lent reused list) not `MeasurePolicy`; `TextField`/`BasicTextField` take `value: &String` (like `Text`); unimplemented optional params are omitted.

#### Scenario: The toolkit's callback parameters in the ABI
- **WHEN** `prism abi` prints the ABIs of `/prism/compose/material3` and `/prism/compose/foundation`
- **THEN** `onClick` of `Button` and `clickable` is shown as `onClick: () -> Unit`, and no parameter of the two modules is a reference to a function type or `escaping`

#### Scenario: A row passes its callback on
- **WHEN** a headless app composes `compose fun Row(label: String, onPick: () -> Unit) { Button(onClick = onPick) { Text(label) } }` and `compose fun Screen() { val n = remember { mutableStateOf(0) }; Column { Row("add") { n.value += 1 }; Text("${n.value}") } }` under `--check-allocations`, and its script is `click button 1` and `dump`
- **THEN** the dump holds a text node reading `1`, and the exit status is 0

### Requirement: Content Parameters the Composition Keeps Are Not Inline
A composable whose content parameter the composition keeps to restart it MUST NOT be `inline fun`, since nothing is expanded at calls and a kept lambda cannot borrow its caller's frame. The Compose-`inline` composables in `/prism/compose` kept non-inline for this reason are: `Column`, `Row`, `Box`, and `Layout` (each starts a restart scope keeping `content`; `Button`, `Surface`, `runApp`, `composition`, and `setContent` are non-inline in Compose too, while `remember` and `key` are `inline`).

#### Scenario: Column keeps its content
- **WHEN** `prism abi` prints the ABI of `/prism/compose/layout/column`
- **THEN** `Column` is not marked `inline`, and its `content` parameter is a composable function type without a modifier

#### Scenario: Row, Box, and Layout keep their content
- **WHEN** `prism abi` prints the ABIs of `/prism/compose/layout/row`, `/prism/compose/layout/box`, and `/prism/compose/ui/layout`
- **THEN** none of `Row`, `Box`, or `Layout` is marked `inline`, and each declares its `content` parameter without `noinline` or `crossinline`

## MODIFIED Requirements

### Requirement: Modifiers Hold the Callbacks They Name
`clickable`, `toggleable` and `Modifier.layout` MUST stay plain functions, as in Compose. A modifier MUST own a share of each callback it names, so it MAY be stored, remembered and given to any number of nodes, and MUST hold no borrow: `Modifier` is not a keeper.

#### Scenario: A modifier stored past its callbacks rejected
- **WHEN** a headless app's screen declares `class SavedModifier(val value: Modifier)` and `val saved = remember { mutableStateOf(SavedModifier(Modifier)) }`, composes `Button(onClick = { saved.value = SavedModifier(Modifier.clickable { println("x") }) }) { Text("make") }` and a `Box(modifier = saved.value.value.size(20.dp)) { }`, under `--check-allocations`, and its script clicks the button and then the box
- **THEN** the program is accepted, where storing a clickable modifier was `E5007`: stdout is `x`, nothing is live at exit, and the exit status is 0

## REMOVED Requirements

### Requirement: Callback Parameters Are Function References
**Reason**: The function reference type `&F` leaves the language; callbacks are function values in Compose's signatures ("Callback Parameters Are Compose's").
**Migration**: Write `onClick: () -> Unit`; its scenario "A row's checkbox writes its item's own state" stays under "Callback Parameters Are Compose's" once its fixture is rewritten by the codemod.

### Requirement: Nodes Name Handlers Their Groups Own
**Reason**: A registration owns a share of its callback (`compose`, "A Handler Entry Owns What It Calls"), so the callback need not outlive a group; its three scenarios keep running and move under that requirement with the codemod.
**Migration**: None.
