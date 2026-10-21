## ADDED Requirements

### Requirement: Comparable Lambdas Capture Versions and Identities
In composed MIR, a closure a composable body gives to a plain non-composable function parameter of a composable call returning `Unit`, which borrows its captures and whose captures all have an identity, MUST capture the version of each reference capture and each capture reached through a reference after its other captures, as a composable closure does, and MUST record one capture identity per capture local: `address`, `value` or `version`. Any other closure MUST record none.

#### Scenario: A provider's captures in composed MIR
- **WHEN** `prism dump-mir --composed` runs on a file declaring `compose fun Count(n: () -> Int) {}` and `compose fun Screen(items: &State<List<String>>, tick: &State<Int>) { val list = &items.value; val k = tick.value; Count(n = { list.size + k }) }`
- **THEN** `main::Screen` builds the closure value from a borrow of `(*list)`, a borrow of `k` and a borrow of the local holding the version it derives for `list`, and the closure's body has the capture locals `*list`, `k` and `$version(*list)` and is marked `comparable [address, value, version]`

#### Scenario: A closure given to a plain function records no identity
- **WHEN** `prism dump-mir --composed` runs on a file declaring `fun run(f: () -> Int): Int = f()` and `compose fun Screen(s: &String) { println(run { s.length }) }`
- **THEN** the closure's body has the single capture local `*s` and is not marked `comparable`

### Requirement: Skippable Bodies Keep Lambdas
A skippable body MUST test each plain function argument with `keepable_lambda` before its restart group, taking its replaceable path when it is not keepable, and keep it with `keep_lambda` of its function type, which gives its bits as `keep` does. Its restart closure MUST read it with `kept_lambda` of its function type and pass it to the composable moved.

#### Scenario: A skippable body keeping a lambda
- **WHEN** `compose fun Count(n: () -> Int) { println(n()) }` is composed
- **THEN** `prism dump-mir --composed` shows `main::Count` call `composer keepable_lambda` with a borrow of `n` and switch on its result to a path that starts a replaceable group, then call `composer keep_lambda<() -> Int>` with its composer, a borrow of `n` and its bits, and the body `main::Count#restart` read `composer kept_lambda<() -> Int>` slot 0 and call `main::Count` with it moved and the force bit
