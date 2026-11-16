## ADDED Requirements

### Requirement: Edits of a Class's Type Parameters Keep the Program
Under `prism run --watch`, an edit that only adds, removes or renames a type parameter of a class or interface, or changes its bound or variance, MUST keep the program running and its state, since no object depends on its arguments; an edit that changes what a stored property or an overridable member declares with a type parameter MUST be judged as any change of a layout or of a table is.

#### Scenario: A bound loosened, then a property retyped
- **WHEN** `prism run --watch` runs a program declaring `open class Entity(val id: Int)`, `class Repository<T : Entity>(var last: T)` and `val kept: Repository<Entity> = Repository(Entity(7))`, whose `main` calls four times a function that prints `kept.last.id` and replaces `last` with an `Entity` of the next id; after the first line the bound is changed to `Any` and the uses to `(kept.last as Entity).id`, then after the second `var last: T` is changed to `var last: Entity`
- **THEN** the first edit is applied and the state kept (the second line is `8`), and the second runs `main` again with the line naming the changed layout of `main::Repository` (`7` to `10` follow)

#### Scenario: An override's form changed in a file main does not import
- **WHEN** `lib/base.prism` declares `public open class G<T>(val seed: T) { public open fun pick(x: T, flag: Boolean): T }` and `public interface Src<T> { public fun produce(): T }`, `app/middle.prism` imports it and declares `public open class M : G<Double>(1.5)`, `app/model.prism` declares `public class C : M()` overriding `pick` at `Double` with `super.pick(x, flag) + 1.0` and `public class LongSrc(val n: Long) : Src<Long>`, and `app/main.prism` imports `model` alone, holds a `C` and a `LongSrc` and calls `c.pick(11.5, true)` before and after an edit of a file it does not import, under `--check-allocations`; each edit alone: `pick`'s parameter and result made `Double` in `G` (or, from there, made `T` again); a second type parameter added to `G` (and `M`'s supertype given it); `G`'s bound made `Any`; `Src`'s parameter made `out`; an override of `pick` added to `M`
- **THEN** an edit that changes which form `C.pick` takes (made concrete, made `T` again) or adds an override runs `main` again, naming the classes whose overridable members changed; an edit of type parameters alone (added, bound, variance) is applied and the running `main` goes on; every run prints `12.5` for the call (`24.0` after the override of `M`) and the exit status is 0, no box leaked

#### Scenario: A parameter made nullable under a dispatched call
- **WHEN** `prism run --watch` runs a program declaring `interface Sink<T> { fun put(x: T): Int }`, `class Counted : Sink<Int>` whose override adds `x` to a total, and `val kept: Counted`, whose `main` prints `feed(kept)` twice, `feed` calling `put(2)` through a `Sink<Int>`; after the first line `put`'s parameter is made `T?` and the override's `Int?`, adding `(x ?: 0) * 10`
- **THEN** the edit is applied, since the member's form is a word before and after it (no table changes), and the second line is `22`
