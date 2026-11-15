# Spec Delta: formatting

## ADDED Requirements

### Requirement: Supertype Lists Are Printed
The formatter MUST print a supertype list as ` : ` after the class's header or the interface's name, the supertypes as written, separated by `, `, each with its type arguments and its parenthesized arguments when written. A list that does not fit MUST break after its commas, the continuation lines indented one level, and a break written after a comma MUST be kept.

#### Scenario: A header with supertypes
- **WHEN** formatting `class ChatViewModel( private val repository:ChatRepository ):ViewModel( ),Listener` and `class ParseException(message: String, val position: Int): Exception( message )`
- **THEN** the results are `class ChatViewModel(private val repository: ChatRepository) : ViewModel(), Listener` and `class ParseException(message: String, val position: Int) : Exception(message)`

### Requirement: Interfaces Are Printed
The formatter MUST print an interface as its annotations on their own lines, its visibility, `fun` when written, `interface`, its name, type parameters and supertype list, and its body as a class body: abstract members as their signature alone, members with bodies as functions and properties are printed.

#### Scenario: An interface formatted
- **WHEN** formatting `interface   PostsRepository{fun loadPosts( ):Int;val size:Int get( )=0}` and `fun  interface Transform<T>:Named{ fun apply( value:T ):T }`
- **THEN** the results are `interface PostsRepository {`, `    fun loadPosts(): Int`, `    val size: Int get() = 0` and `}`, and `fun interface Transform<T> : Named {`, `    fun apply(value: T): T` and `}`, each on its own line

### Requirement: Inheritance Modifiers Are Printed as Written
The formatter MUST print the modifiers `open`, `abstract`, `override`, `final` and `protected` of a class, a member and a constructor parameter in the order they were written, each followed by one space, after the declaration's annotations. It MUST NOT add, remove or reorder one.

#### Scenario: Modifiers kept
- **WHEN** formatting `abstract  class Screen( open  val id:Int ){ protected   abstract fun title( ):Int ; final  override fun toString( ):String="s" }`
- **THEN** the result is `abstract class Screen(open val id: Int) {`, `    protected abstract fun title(): Int`, `    final override fun toString(): String = "s"` and `}`, each on its own line

### Requirement: Super and Object Expressions Are Printed
The formatter MUST print `super` and `super<Type>` as written before the `.` of their member, and an object expression as `object`, its supertype list when it has one, and a class body, whose closing brace ends the expression. Formatting a file with these forms MUST preserve its meaning and be idempotent.

#### Scenario: An object expression as an argument
- **WHEN** formatting `button.listener=object:Listener{override fun fire( ):Int=super< Listener >.fire( )+1}`
- **THEN** the result is `button.listener = object : Listener {`, `    override fun fire(): Int = super<Listener>.fire() + 1` and `}`, each on its own line

#### Scenario: The Kotlin originals of the hierarchy lines are fixed points
- **WHEN** formatting, from `docs/design/studies/user-code-samples/`, the declarations of `PostsRepository` and `FakePostsRepository` of `feed.kt` with their `suspend` words and coroutine calls removed, the headers of `TodoViewModel`, `ChatViewModel` and `SettingsViewModel`, and the two exception classes of `calc.kt`
- **THEN** the formatter changes nothing
