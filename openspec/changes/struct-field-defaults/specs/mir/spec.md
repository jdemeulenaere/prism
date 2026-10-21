## ADDED Requirements

### Requirement: Field Defaults Are Generator Bodies
Each field's default value MUST be lowered to its own body in the struct's file, which returns the field's value and takes shared borrows of the earlier field values the default may read. A construction omitting the field MUST evaluate its given arguments in source order into temporaries, then call the generators of the omitted fields in field order with borrows of those values, then build the struct.

#### Scenario: A construction calling a field default
- **WHEN** `prism dump-mir` runs on a file declaring `struct Range2 { val start: Int, val end: Int = start + 10 }` and `fun f(): Range2 = Range2(1)`
- **THEN** the generator of `end` takes a `&Int` and returns its dereference plus `10`, and `f` holds `1` in a temporary, calls the generator with a shared borrow of it, and builds `Range2` from both values
