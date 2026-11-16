## ADDED Requirements

### Requirement: Edits of a Class's Type Parameters Keep the Program
Under `prism run --watch`, an edit that only adds, removes or renames a type parameter of a class or interface, or changes its bound or variance, MUST keep the program running and its state, since no object depends on its arguments; an edit that changes what a stored property or an overridable member declares with a type parameter MUST be judged as any change of a layout or of a table is.

#### Scenario: A bound loosened, then a property retyped
- **WHEN** `prism run --watch` runs a program declaring `open class Entity(val id: Int)` and `class Repository<T : Entity>(var last: T)`, whose `main` keeps a `Repository<Entity>` in a state and prints `last.id` on each frame; the bound is changed to `Any` and the use to `(last as Entity).id`, then `var last: T` is changed to `var last: Entity`
- **THEN** the first edit is applied and the state kept, and the second runs `main` again with the line naming the changed layout of `main::Repository`
