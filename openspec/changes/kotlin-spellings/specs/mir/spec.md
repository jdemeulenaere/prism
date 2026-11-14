# Spec Delta: mir

## MODIFIED Requirements

### Requirement: Instance MIR Dump
`prism dump-mir --instances <file.prism>` MUST print, as deterministic text, the elaborated MIR of every instance that the program whose entry is the file needs, in order of their symbols, each headed by the generic's path followed by its type arguments. When any file of the program has errors, it MUST report them, print no MIR and exit with a failure status.

#### Scenario: Dumping the instances of a program
- **WHEN** `lib/box.prism` declares `public fun <T> keep(x: T): T = x`, and `app/main.prism` imports `/lib/box` and declares `fun main() { println(keep(1)); println(keep(true)) }`
- **THEN** `prism dump-mir --instances app/main.prism` prints the bodies `fun lib/box::keep<Boolean>(_1: Boolean): Boolean` and then `fun lib/box::keep<Int>(_1: Int): Int`, the same text on every run, and exits with status 0

### Requirement: Generic Composables Are Composed Once
A generic composable MUST be composed once, in its polymorphic MIR, and its record MUST hold the composed bodies, its restart closure included. Its instances MUST substitute the composed MIR, with the slot types of its kept and remembered values substituted too.

#### Scenario: Instances of a generic composable
- **WHEN** `compose fun <T : Copy> Show(x: T) { }` is declared and `fun main() { val c = composition { Show(1); Show(true) } }` runs through `prism dump-mir --instances main.prism`
- **THEN** it prints `main::Show<Boolean>` and `main::Show<Int>`, each keeping its argument in a slot of its own type argument, each with its restart closure
