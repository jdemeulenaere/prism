# Spec Delta: formatting

## ADDED Requirements

### Requirement: Kotlin Spellings Are Printed as Written
The formatter MUST print each of these as the source wrote it: `@Composable` or `compose` (never one for the other), `Boolean` or `Bool`, `const`, `++` and `--` before or after their operand without a space, and an annotation's use-site target and arguments, text unchanged. An annotation of a parameter, a type, an expression, a local declaration or an accessor MUST stay inline, followed by one space; `@file:` annotations MUST come first, one per line, before a blank line.

#### Scenario: Kotlin spellings formatted
- **WHEN** formatting a file that declares `@OptIn(ExperimentalMaterial3Api::class)   @Composable fun Screen(  done:Boolean,content  :  @Composable RowScope.()->Unit ) { }`, `compose fun Old(on: Bool, slot: compose () -> Unit) { }`, `private   const val Me="You"` and `fun count(xs: &mut List<Int>) { var n = 0; n ++; -- n; xs[0] ++ }`
- **THEN** the output holds `@OptIn(ExperimentalMaterial3Api::class)` and `@Composable` on their own lines above `fun Screen(done: Boolean, content: @Composable RowScope.() -> Unit) {}`, `compose fun Old(on: Bool, slot: compose () -> Unit) {}` unchanged, `private const val Me = "You"`, and the statements `n++`, `--n` and `xs[0]++`

#### Scenario: Inline annotations formatted
- **WHEN** formatting `fun f(@Suppress( "UNUSED_PARAMETER" )   x: Int, label:   @Composable (()->Unit)?) { @Suppress("UNUSED_VARIABLE")   val y = @Suppress("x")   x }` and `val Theme.accent: Int\n    @Composable   get() = base`
- **THEN** the output is `fun f(@Suppress( "UNUSED_PARAMETER" ) x: Int, label: @Composable (() -> Unit)?) {`, a body line `@Suppress("UNUSED_VARIABLE") val y = @Suppress("x") x`, and the getter `@Composable get() = base`: argument text is kept exactly, and each annotation is followed by one space

#### Scenario: File annotations formatted
- **WHEN** formatting a file that starts with `@file:Suppress("unused")   @file:JvmName("Utils")\npackage demo\nfun f() {}`
- **THEN** the output starts with the two annotations, one per line, a blank line, `package demo`, a blank line and the function
