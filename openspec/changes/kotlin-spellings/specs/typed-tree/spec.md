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
