## ADDED Requirements

### Requirement: Field Accesses Are Calls Around Their Scope
A borrow or write of a guarded field MUST lower to a located call beginning its access, shared or exclusive, with the field's address and size, before the borrow or write. On every path out of the access's scope, the body MUST end the accesses the scope began by restoring the depth it saved where the scope started. The accesses a call whose result can hold a borrow leaves held MUST end with the caller's scope.

#### Scenario: An access around a call that changes a field
- **WHEN** `prism dump-mir` runs on a file declaring `struct Bag { var items: List<Int> }` and `fun f(b: &Bag) { b.items.add(1); println(1) }`
- **THEN** the body calls `access begin exclusive` with the address of `(*b).items` before the call of `add`, and ends the accesses of that statement after it, before the call of `println`

#### Scenario: A borrow bound to a val ends its access with its block
- **WHEN** `prism dump-mir` runs on a file declaring `struct Bag { var items: List<Int> }` and `fun g(b: &Bag): Int { val items = &b.items; println(items.size); return 1 }`
- **THEN** the body calls `access begin shared` before `items` is initialized and ends the block's accesses once, when the block's locals end, on the path that returns

#### Scenario: A copied simple field has no access
- **WHEN** `prism dump-mir` runs on a file declaring `struct Counter { var n: Int }` and `fun h(c: &Counter): Int { c.n += 1; return c.n }`
- **THEN** the body has no access call
