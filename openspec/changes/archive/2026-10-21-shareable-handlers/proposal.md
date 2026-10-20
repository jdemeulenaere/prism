# Proposal: shareable-handlers

## Why

A function value is a move-only owner of its environment (`escaping-closures` D11), so a reusable composable cannot take Compose's value plus event lambda and use the lambda freely. It cannot forward a handler parameter from inside a content lambda (`Row { Button(onClick = onRemove) }` is `E4017`, `{ onRemove() }` `E4028`: content lambdas may run again, so they never give a capture away), and it cannot share one callback among several handlers (`for (f in Filters) { Button(onClick = { onSelect(f) }) }`). The todo app's `TodoRow` and `FilterRow` therefore take state objects instead of callbacks, against Compose's stateless-composable guideline. The user agreed review items C1 and C5 together (`docs/milestone-2-review-notes.md`, "Candidate improvements", 2026-10-20): handler (`attached`) function values become `Copy` handles into the composition-owned handler table, environments freed when their group leaves (R1 to R3 of `owned-state`), and non-attached function values stay move-only. The user parked C7 in favour of Compose's `value` plus `onValueChange: (T) -> Unit` shape (C8), which needs exactly this.

## What Changes

- **Attached function values are `Copy` handles** (user direction 2026-10-20). `attached` becomes part of the function type itself: a value of `attached () -> Unit` is one word naming an entry of the handler table, which holds the closure's environment. It copies freely, so a composable declares `onRemove: attached () -> Unit` and may call it, forward it, keep a local copy of it, capture it in content lambdas and in other handlers, and give it to several handlers. `==` compares handles. Plain and `escaping` function values are unchanged and stay move-only.
- **Making an attached value registers it.** A closure literal or an owned (`escaping`) function value given to an `attached` parameter is registered at the call; a borrowing function value stays `E5007`. An attached value given to a plain parameter is lent through a view that allocates nothing; given to an `escaping` or generic parameter, stored, returned or remembered, it is `E5010`, as today. A default value of an attached parameter is registered at the call like an argument. **BREAKING**: function types differing only by `attached` on a parameter no longer convert in place (their parameters have different representations); named functions still convert through their adapters.
- **The group that made a handler owns it** (user direction 2026-10-20). During a pass, a registration belongs to the innermost group open at the call, or to the `remember` slot whose calculation runs; it is released when that group leaves its composition, at the end of the pass, after the group's node and before its restart function and slots (R1). A group that runs again and makes an equal handler at the same position keeps the old handle, so a callback rebuilt each pass with equal captures is the same handle and the children it is passed to skip (as Compose's strong skipping remembers lambdas by their captures); an unequal one gets a new handle and the old one is released at the end of that pass, after every holder was given the new one. Outside a pass, a registration lasts until the end of its statement, or as long as the binding its call initializes, unless a composition takes it as its content (`composition`, `setContent`, `runApp`), which then owns it until it is disposed or its content replaced.
- **No stale handlers in UI code.** Attached values can only reach parameters, locals, closure captures, kept arguments and the nodes and effects of descendants, so whoever holds a handle is replaced or removed in the pass that releases it. The generational check stays as the safety net (`stale handler`), reachable only through plain data naming a handler (`HandlerId` in a stored `Modifier`).
- **Calling attached values anywhere.** Handlers, side effects, measure policies, plain code and composition may call them; during a pass they follow the pass's rules (a state write is `state written during composition`), as calling a lambda during composition does in Compose.
- **Skipping keeps working, cheaper.** Composables keep an attached argument as its handle and compare it by identity: one word, no environment comparison and no duplicate. Steady-state passes that rebuild equal handlers allocate nothing, whatever the size of their environments.
- **One handler table, in the compose runtime.** `prism-ui`'s handler table moves into `prism-compose`, which owns entries by group, `remember` slot, statement or composition. Nodes name handlers without owning them, so one handler may be given to any number of nodes, including handlers owning a `String` (no more `ui misuse: a handler that owns captures that are not Copy was given to two nodes`). `HandlerId` is the handle's word and compares it; `prism_ui_handlers_equal` and handler interning go.
- **The todo app follows Compose.** `TodoRow(todo, onToggle, onRemove)` forwards its callbacks from inside its row's content, and `FilterRow(selected, onSelect)` shares one `onSelect` among its three buttons through a loop; new sessions show a remove after the screen recomposed and every filter selected in turn, under the allocation check.
- **Not in scope:** attached values in fields, lists or states (a stored handler naming a group-owned entry, as `data class Action(val onClick: () -> Unit)` would need), plain function-typed parameters of composables defaulting to `attached`, composable `attached` content lambdas as keepable parameters, forwarding plain content lambdas from inside other content lambdas (a `ROADMAP.md` follow-up of `owned-state`), C8's toolkit API changes, and C7.

## Capabilities

### New Capabilities
<!-- none -->

### Modified Capabilities
- `type-system`: `attached` function types as `Copy` one-word types, registration at attached parameters, lending to plain parameters, conversions of function types with attached parameters.
- `ownership`: attached function types among the built-in `Copy` types.
- `references`: where attached values may go (`E5010`), registrations outside composable code lasting until the end of their statement (`E5006`), adoption by compositions.
- `compose`: handlers owned by groups, `remember` slots, statements and compositions; equal handlers keeping their handle; release order and disposal; kept attached arguments compared by identity; calling handlers; side effects holding handles; handler costs.
- `ui`: nodes naming handlers their groups own, shared handlers, handler identity in modifiers, measure policies and layout modifiers, steady-state allocations, misuse.
- `code-generation`: one-word attached values, registration where they are made, calls through the table, plain views, kept-value equality; `HandlerId`'s equality operator removed.
- `mir`: attach rvalues, registration locals, calls of attached values.
- `typed-tree`: attach and plain-view coercions.
- `execution`: attached values running in program code; live handlers in the allocation check.
- `standard-library`: `HandlerId` without its `equals` operator.
- `example-apps`: the todo app's `TodoRow(todo, onToggle, onRemove)` and `FilterRow(selected, onSelect)` and their sessions.

## Impact

- `crates/prism-typed-tree` (`Type::Fn` gains the attached flag, `CoercionKind::{Attach, PlainView}`), `crates/prism-typechecker` (`checker.rs` coercions, `captures.rs`, assignability, Copy markers), `crates/prism-ast`/`prism-parser`/`prism-abi` (the flag moves from the parameter kind to the type; syntax and ABI text unchanged).
- `crates/prism-mir` (attach rvalue, registration locals, calls of attached values), `crates/prism-borrowck` (`escapes.rs`, `loan_flow.rs`, registration loans, `E5006` and `E5010` texts), `crates/prism-compose-transform` (`stability.rs`, `rewrite.rs`: kept handles).
- `crates/prism-compose` (new `handlers.rs`: the table, owners, positional reuse, release; `composition.rs`, `composer.rs`, `entry.rs`, `functions.rs`), `crates/prism-ui` (`handlers.rs` removed, nodes and setters name handles, `entry.rs`), `crates/prism-runtime` (`FunctionValue` helpers), `crates/prism-codegen` (layout, glue, calls, registration, contracts).
- `library/prism/compose/ui.prism` (`HandlerId`, registration externals' comments, `prism_ui_handlers_equal`), `foundation.prism`, `runtime.prism`.
- `examples/apps/todo/model.prism`, `screen.prism`, sessions; fixtures under `crates/prism-cli/tests/fixtures/`; compile-timing shapes; `crates/prism-ui/tests/allocations.rs`, `crates/prism-compose/tests/allocations.rs`.
- `openspec/specs/diagnostics/spec.md` (rows of `E5006`, `E5010`, `E4017`, `E4028`), `ROADMAP.md` (C1, C5 and handler-interning follow-ups), `docs/milestone-2-review-notes.md` (C1, C5 done), AGENTS.md §3 lines.
