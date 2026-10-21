## ADDED Requirements

### Requirement: Field Defaults in the ABI
A struct's exported definition MUST record, for each field, whether it has a default value and which earlier fields that default may read, and the ABI hash MUST cover each default's syntax, so that editing a field's default recompiles the files that import the struct, as editing a parameter's default does, and editing anything else of the struct's file does not.

#### Scenario: Changing a field default
- **WHEN** `lib/model.prism` exports `public struct Model { public val count: Int = 0 }`, `app/main.prism` imports it and constructs `Model()`, and the default changes to `1`
- **THEN** the ABI hash of `lib/model` changes, `app/main` is checked and compiled again, and running it reads `1`

#### Scenario: A body edit beside a field default
- **WHEN** a private function body of `lib/model.prism` changes and its struct's field defaults do not
- **THEN** the ABI hash of `lib/model` is unchanged and `app/main` is reused from the cache
