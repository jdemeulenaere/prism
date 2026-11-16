## ADDED Requirements

### Requirement: Data, Enum, Sealed and Object Declarations Are Printed
`prism fmt` MUST print `data`, `sealed`, `enum`, `object`, `data object`, `companion object` and `typealias` declarations, `when` conditions and destructuring lambda parameters as Android Studio prints Kotlin: modifiers in Kotlin's order, an enum's entries one per line when the author broke them, kept on one line otherwise, the `;` after the last entry before members, and the author's line breaks kept by the rules of the other declarations.

#### Scenario: The study programs' declarations are fixed points
- **WHEN** `prism fmt --check` runs on files holding `calc.kt`'s `sealed interface Expr`, `feed.kt`'s `FeedUiState`, `todo.kt`'s `TodoFilter` and `settings.kt`'s `SettingsUiState` with their `when`s, copied as written
- **THEN** it reports no change
