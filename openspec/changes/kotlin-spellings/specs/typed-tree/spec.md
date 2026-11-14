# Spec Delta: typed-tree

## ADDED Requirements

### Requirement: Increments Are Compound Assignments
An increment whose value is discarded MUST be the compound assignment statement that `x += 1` or `x -= 1` is, with the literal `1`, or `1.0` for a `Double`, as its value. One whose value is used MUST be a block: for a postfix operator a binding of the target's value, the compound assignment, and a read of the binding as the block's value; for a prefix operator the compound assignment and a read of the target. Indices of the target are bound first, once each.

#### Scenario: A discarded increment
- **WHEN** `prism dump-typed-tree` runs on `fun f(xs: &mut List<Int>, i: Int) { var n = 0; n++; --n; xs[i]++ }` and on `fun g(xs: &mut List<Int>, i: Int) { var n = 0; n += 1; n -= 1; xs[i] += 1 }`
- **THEN** the body of `f` prints as the body of `g` does: three compound assignments of the literal `1`

#### Scenario: An increment used for its value
- **WHEN** `prism dump-typed-tree` runs on `fun f(xs: &mut List<Int>, i: Int): Int { var n = 0; val a = n++; val b = ++n; return a + b + xs[i + 1]-- }`
- **THEN** `n++` is a block binding `n`, adding `1` to `n` and giving the binding; `++n` a block adding `1` and reading `n`; and `xs[i + 1]--` a block that binds `i + 1` first and uses the binding as the index of both the read and the compound assignment

### Requirement: A Postfix Increment Through a Setter Writes the Value It Read
A postfix increment or decrement whose value is used and whose target is written through a setter or a `set` operator MUST be a block binding the target's value, calling the setter or `set` with the binding plus or minus the literal, and reading the binding, so that the getter or `get` is called once. A prefix one MUST stay the compound assignment and a read of the target.

#### Scenario: A postfix increment through a setter
- **WHEN** `prism dump-typed-tree` runs on `struct Counter { var count: Int }`, `var Counter.twice: Int get() = count * 2 set(value) { count = value / 2 }` and `fun f(c: &Counter): Int = c.twice++`
- **THEN** the body of `f` is a block binding the result of the getter's call, calling the setter with the binding plus `1`, and giving the binding: the getter is called once
