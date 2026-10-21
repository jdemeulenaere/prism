## ADDED Requirements

### Requirement: Field Defaults in the Typed Tree
A struct item with field defaults MUST hold them as the defaults of its constructor: one parameter binding per field and one default slot per field, each default typed over the bindings of the earlier fields. A construction leaving out a field MUST hold an explicit default slot for it in its place among the fields, in declaration order, and its evaluation order MUST list only the written fields.

#### Scenario: A construction's default slot
- **WHEN** `prism dump-typed-tree` runs on a file declaring `struct Range2 { val start: Int, val end: Int = start + 10 }` and `fun f(): Range2 = Range2(1)`
- **THEN** the struct item prints the default of `end` as an addition of the binding `start` and `10`, and the construction in `f` prints the literal `1` for `start` and a default slot for `end`
