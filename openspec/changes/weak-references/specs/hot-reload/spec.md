## MODIFIED Requirements

### Requirement: A Class's Layout Fingerprint Covers Names and Mutability
The layout fingerprint of a class MUST cover, for each stored property in storage order, its name, mutability (`var`), `@Weak`, position and storage type, as a struct's type fingerprint covers its fields. Swapped properties, a renamed property, a `val` made `var`, or a property gaining or losing `@Weak` MUST change it: running code reads a `val` in place, unguarded, and no object made before a reload may be read with another layout or storage convention.

#### Scenario: Two properties of one type change places
- **WHEN** `class Model { var x: Int = 10; var y: Int = 20 }`, `fun show(m: Model) { println("${m.x} ${m.y}") }` and `fun main() { val m = Model(); show(m); m.x = 11; show(m) }` run under `after line 1: edit main.prism main.prism.v2`, where the declarations of `x` and `y` change places and nothing else changes
- **THEN** stdout holds `10 20`, then `10 20` and `11 20`, and stderr holds `reload: the layout of main::Model changed; running main again`: the object made before the edit is never read with `x` where it holds `y`

#### Scenario: A val property made a var
- **WHEN** `class Pet(val name: String)`, `class Model { val pet: Pet = Pet("first" + " pet") }`, `fun tick(m: Model) { }`, `fun use(s: &String, m: Model): Int { tick(m); println(s); return s.length }` and `fun main() { val m = Model(); println("start"); println(use(m.pet.name, m)) }` run under `after line 1: edit main.prism main.prism.v2`, where `pet` becomes a `var` and `tick` assigns `m.pet = Pet("other")`
- **THEN** stderr holds `reload: the layout of main::Model changed; running main again` and stdout holds `start`, then `start`, `first pet` and `9`: the `main` that lent `m.pet.name` in place never runs the `tick` that replaces `pet`

#### Scenario: Adding or removing @Weak on a class property restarts main
- **WHEN** `class Node(@Weak var parent: Node?)` runs under `--watch` and an edit removes `@Weak` from `parent`
- **THEN** stderr holds `reload: the layout of main::Node changed; running main again`, and `main` runs in a fresh program
