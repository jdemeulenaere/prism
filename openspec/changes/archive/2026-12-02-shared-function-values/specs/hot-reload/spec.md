# Spec Delta: hot-reload

## ADDED Requirements

### Requirement: A Closure Object Keeps the Descriptor It Was Made With
A closure object made before a reload MUST keep its descriptor, in a module that stays mapped: it MUST be compared, hashed, traced, promoted and released by that descriptor and its capture table. When the reload leaves its lambda's contract as it was, a call MUST run the new code through the slot; when the reload changes what the lambda captures, the object MUST keep calling the code it was made for, and objects the new code builds MUST have the new descriptor.

#### Scenario: A kept lambda whose captures change keeps its version
- **WHEN** a `--watch` session runs an app whose button's `onClick` lambda captures one state, the lambda is edited to capture a second state as well, and the button is clicked before and after the composition recomposes
- **THEN** no click reads a capture the object does not hold, the object made before the reload is released by the descriptor it was made with, and the session ends with nothing live under `--check-allocations`

#### Scenario: A kept lambda whose body changes runs the new body
- **WHEN** a `--watch` session runs an app whose button's `onClick` lambda is `{ n.value += 1 }`, the body is edited to `{ n.value += 10 }` and the button is clicked
- **THEN** the count rises by 10: the object made before the reload calls through its lambda's slot
