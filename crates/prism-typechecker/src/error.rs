//! Semantic analysis and type checker diagnostic error representations.

use crate::types::Type;
use prism_ast::{Span, TypeMarker, Visibility};
use std::fmt;

/// What assigns a local where a fact about it cannot see the assignment (`E4040`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmartCastObstacle {
    /// A lambda, which may run at any time.
    Lambda,
    /// The loop around the read, the fact being from before the loop.
    Loop,
    /// An expression written after the read and evaluated before it: the value of an
    /// assignment whose target is the read, or the index of a list that is.
    Evaluation,
}

/// Which outlined `try` region of a composable context rejected a `@Composable` call (`E4008`,
/// D8 of `exceptions-surface`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TryComposeContext {
    /// Not inside an outlined `try` region of a composable context.
    None,
    /// Inside a `try` block.
    TryBlock,
    /// Inside a `catch` block of a `try`/`finally` (outlined alongside `try` so `finally` runs
    /// if the `catch` raises).
    CatchUnderFinally,
}

/// Semantic and type checking error categories (`E4001` - `E4025`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TypeError {
    /// E4001: Identifier not found in current lexical scope or module environment.
    UnresolvedSymbol {
        name: String,
        span: Span,
        /// The library modules declaring `name` publicly, whose import would resolve it, which
        /// the driver fills before rendering (D8 of `explicit-library`); empty when built.
        import_suggestions: Vec<String>,
        /// The type of the innermost implicit receiver where the name is used, if there is
        /// one: an extension of it that a library file declares under the name is suggested
        /// too (`layout` in a measure policy, whose receiver is a `MeasureScope`).
        receiver: Option<Type>,
    },

    /// E4001: An annotation names a type that is neither built in, a type parameter in scope,
    /// nor a struct or enum the file declares or imports (D15 of `explicit-library`).
    UnresolvedTypeName {
        name: String,
        span: Span,
        /// The library modules declaring a public struct or enum `name`, whose import would
        /// resolve it, which the driver fills before rendering; empty when built.
        import_suggestions: Vec<String>,
    },

    /// E4002: `++` or `--` on a target that is neither an `Int` nor a `Double` (D10 of
    /// `kotlin-spellings`).
    IncrementMismatch {
        operator: &'static str,
        ty: Type,
        help: String,
        span: Span,
    },

    /// E4038: A `const val` whose type is not one a constant may have, or whose initializer
    /// is not a constant expression (D9 of `kotlin-spellings`). `message` says which.
    NotAConstant { message: String, span: Span },

    /// E4039: A type test or a cast that cannot be checked (D9 of `uniform-words`): the
    /// operand of `operator` (`is`, `!is`, `as`, `as?`) is not an `Any` or an `Any?`, or the
    /// type it names has no word form. `reason` says which; the span is the operand's or the
    /// type's.
    InvalidTypeTest {
        operator: &'static str,
        reason: InvalidTypeTestReason,
        span: Span,
    },

    /// E4040: A read that a fact narrowed to `ty`, of the local `name` that is assigned, at
    /// `assignment`, where the fact cannot see it: `obstacle` says where (D6, D7, D12 and D25
    /// of `smart-casts`).
    SmartCastImpossible {
        name: String,
        ty: Type,
        obstacle: SmartCastObstacle,
        assignment: Span,
        span: Span,
    },

    /// E4007: A member or a constructor of a class used where it is not visible (D14 of
    /// `classes`): a `private` one outside the body of its class, or a `package` or `internal`
    /// one outside its package or origin. `member` is `None` for a constructor.
    HiddenMember {
        member: Option<String>,
        class: String,
        visibility: Visibility,
        span: Span,
    },

    /// E4007: A private member of a class whose declared type uses an `out` or `in` type
    /// parameter against its variance, used on a receiver other than `this` (Kotlin's
    /// "private to this", D8 of `generic-classes`).
    PrivateToThis {
        member: String,
        class: String,
        span: Span,
    },

    /// E4042: A stored property of a class that construction does not initialize on every
    /// path, reported at the property, or, with `read`, a direct read of one in an
    /// initializer or `init` block before it is initialized on every path, reported at the
    /// read (D13 of `classes`). `related` is the property's declaration for a read, and for a
    /// property the `if` or `when` whose branches disagree, when there is one.
    PropertyNotInitialized {
        property: String,
        class: String,
        read: bool,
        related: Option<Span>,
        span: Span,
    },

    /// E4043: A member of a class used from another file whose declaration does not give its
    /// type (D14 of `classes`): it is inferred in its own file, and no other file's check may
    /// depend on that body.
    TypeNotWritten {
        member: String,
        class: crate::types::NominalId,
        /// The first line of the member's declaration with its inferred type written in:
        /// what to write. The checker of the using file cannot know it; whoever drives the
        /// check fills it from the declaring file's own check.
        declaration: Option<String>,
        span: Span,
    },

    /// E4044: A class or member declaration that breaks a rule of its form (D23 of
    /// `classes`): an initializer on a property without a backing field, a setter on a `val`,
    /// a setter more visible than its property, a secondary constructor that does not
    /// delegate, a delegation cycle, a member that hides a member of `Any`, a drop or clone
    /// hook for a class, a receiver mode on an extension of a class.
    InvalidClassDeclaration {
        message: String,
        help: Option<String>,
        span: Span,
    },

    /// E4045: A supertype list that breaks a rule of D4 of `interfaces-and-inheritance`: a
    /// final class extended, a second class, a class without its constructor's arguments or an
    /// interface with some, a repeated supertype, a cycle, a supertype less visible than the
    /// declaration, an argument of the superclass's constructor that reads the object.
    InvalidSupertype {
        message: String,
        help: Option<String>,
        span: Span,
    },

    /// E4046: An override or a modifier that breaks a rule of D5 of
    /// `interfaces-and-inheritance`: a member that hides an inherited one without `override`,
    /// an `override` of nothing or of a final member, a mismatched signature, a narrower
    /// visibility, `abstract` with a body or outside an abstract class, a `super` call that
    /// names no implementation.
    InvalidOverride {
        message: String,
        help: Option<String>,
        span: Span,
    },

    /// E4047: A concrete class or object without an implementation of a member it inherits, or
    /// with two inherited ones; a construction of an abstract class or an interface (D5 of
    /// `interfaces-and-inheritance`).
    AbstractMemberNotImplemented {
        message: String,
        help: Option<String>,
        span: Span,
    },

    /// E4001: An annotation whose name is neither `Composable`, one the compiler ignores nor
    /// one of the library's (D8 of `kotlin-spellings`).
    UnresolvedAnnotation { name: String, span: Span },

    /// E4001: A bare name in a pattern that resolves to nothing. A bare name compares with a
    /// value; a binding needs `val` (D1 of `payload-patterns`).
    UnboundPatternName { name: String, span: Span },

    /// E4001: `this` used outside an extension function and every lambda with a receiver,
    /// where nothing binds it.
    ThisOutsideExtension { span: Span },

    /// E4001: `it` used where no closure binds it (D6 of `implicit-it`). `missing` says why the
    /// innermost enclosing closure has no implicit `it`.
    UnresolvedImplicitParameter {
        missing: MissingImplicitParameter,
        span: Span,
    },

    /// E4001: An output built-in (`print` or `println`) named without being called, which only
    /// a call can do (D15 of `codegen-core`).
    BuiltinFunctionAsValue { name: String, span: Span },

    /// E4002: Expression type is not assignable to the expected type.
    TypeMismatch {
        expected: Type,
        found: Type,
        span: Span,
        /// A fix to suggest, such as borrowing the value.
        help: Option<String>,
    },

    /// E4002: An operator that does not apply to its operands' types: the operator of a
    /// compound assignment (`s -= "a"`), with the target's type on the left (D7 of
    /// `compound-assignment`), an ordering (`false < true`), or any operator but a `null` test
    /// applied to a value of a type parameter (`a == b` for `a: T`, D5 of `generics`). `operator` is written as in the
    /// source (`-=`, `<`).
    OperatorMismatch {
        operator: String,
        left: Type,
        right: Type,
        span: Span,
        /// The operand types the operator accepts.
        help: Option<String>,
    },

    /// E4002: A struct or enum name used where a value is expected (`val u = User`).
    TypeNameAsValue { name: String, span: Span },

    /// E4002: `===` or `!==` with an operand typed as a value without identity: a `String` or
    /// a data class whose properties are all `val`s (D5 of `data-enum-sealed`), Kotlin's
    /// "identity equality ... is prohibited".
    IdentityOfValue {
        operator: String,
        left: Type,
        right: Type,
        span: Span,
        help: String,
    },

    /// E4003: Reassigning to an immutable `val` binding or mutating a `val` struct instance/field.
    ImmutabilityViolation {
        message: String,
        span: Span,
        /// A fix to suggest instead of the generic one (declaring a `var`).
        help: Option<String>,
    },

    /// E4004: Function invocation argument count or parameter type incompatibility.
    CallSignatureMismatch { message: String, span: Span },

    /// E4004: A value of a function type with a receiver called with one argument fewer than its
    /// parameters where the innermost `this` is missing or of another type (D5 of
    /// `receiver-lambdas`).
    MissingFunctionValueReceiver {
        /// The called value's name.
        callee: String,
        /// The receiver's type, after its reference.
        receiver: Type,
        /// Whether the receiver is mutable (`mut T.() -> R`).
        mutable: bool,
        /// The innermost `this`'s type after references, if there is one.
        innermost: Option<Type>,
        span: Span,
    },

    /// E4004: A closure declaring another number of parameters than its expected function type
    /// has, or none without a header where two or more are expected (D6 of `implicit-it`).
    ClosureParameterCount {
        /// The expected function type's parameter types.
        expected: Vec<Type>,
        /// How many parameters the closure declares.
        declared: usize,
        /// Whether the closure has a `->` header.
        has_header: bool,
        span: Span,
    },

    /// E4004: An argument's type is not assignable to its parameter's type (including struct
    /// constructor fields and enum payloads).
    ArgumentTypeMismatch {
        expected: Type,
        found: Type,
        span: Span,
        /// A fix to suggest, such as borrowing the value.
        help: Option<String>,
    },

    /// E4005: Returned expression type is incompatible with declared function return type.
    ReturnTypeMismatch {
        expected: Type,
        found: Type,
        span: Span,
        /// A fix to suggest, such as borrowing the value.
        help: Option<String>,
    },

    /// E4005: A `return` that names no lambda it can leave. Without a label inside a lambda it
    /// would have to leave the enclosing function, which no lambda can do until non-local
    /// returns exist (`written` is `None`); with a label, the label is not the innermost
    /// lambda's. `lambda` is the label of the innermost lambda around the `return`: the name of
    /// the function it is passed to, `None` for a lambda passed to no named function, or
    /// outside every lambda.
    ReturnInLambda {
        written: Option<String>,
        lambda: Option<String>,
        in_lambda: bool,
        span: Span,
    },

    /// E4006: Struct field not found or field access attempted on a non-struct type, or a method
    /// call `x.name()` with neither a field nor a visible extension function `name`.
    UnknownField {
        target_type: Type,
        field_name: String,
        span: Span,
        /// A fix to suggest, such as calling an extension with `?.` or `()`.
        help: Option<String>,
        /// The library modules declaring an extension `field_name` that this receiver could
        /// call, whose import would resolve it (D8 of `explicit-library`); empty when built.
        import_suggestions: Vec<String>,
    },

    /// E4007: Attempting to access a `package`-visible symbol from an external package.
    VisibilityViolation {
        symbol: String,
        defining_package: String,
        accessing_package: String,
        span: Span,
    },

    /// E4007: An `internal` declaration is used from the other origin: one of the bundled
    /// library from the workspace, or the reverse (D14 of `packages-and-imports`).
    InternalDeclaration {
        symbol: String,
        /// The declaring module.
        module: String,
        /// Whether the declaration is the bundled library's.
        in_library: bool,
        span: Span,
    },

    /// E4007: A field not visible in this file is read, written or borrowed, given by a
    /// construction, or named by a pattern or destructuring entry (D2 to D4 of
    /// `field-visibility`).
    HiddenField {
        field: String,
        struct_name: String,
        /// `Private`, `Package` or `Internal`.
        visibility: Visibility,
        /// Where the field is visible: the struct's module for a `private` field, its package
        /// for a `package` one, and for an `internal` one the struct's module, which stands
        /// for its origin.
        owner: String,
        usage: HiddenFieldUse,
        span: Span,
    },

    /// E4008: Invoking a composable function (`@Composable fun`) outside a composable context.
    /// `in_default` when the call is in a parameter's default value, which is never a
    /// composable context (D17 of `compose-transform`); `try_context` when the call is inside
    /// an outlined `try` or `catch`-under-`finally` region of a composable (D8 of
    /// `exceptions-surface`).
    InvalidComposeContext {
        callee: String,
        span: Span,
        in_default: bool,
        try_context: TryComposeContext,
    },

    /// E4030: Starting, recomposing or setting the content of a composition in a composable
    /// context, which always runs during a pass (D17 of `compose-transform`).
    CompositionInComposable { operation: String, span: Span },

    /// E4009: Non-exhaustive `when` expression in value position.
    NonExhaustiveWhen {
        message: String,
        /// A value no branch covers, as a pattern (D11 of `payload-patterns`); `None` for a
        /// `when` without a subject.
        witness: Option<String>,
        span: Span,
    },

    /// E4010: Declaring a duplicate symbol within the identical lexical scope.
    DuplicateSymbol { name: String, span: Span },
    /// A top-level declaration named like a built-in that a call always reaches (`Heap`), so it
    /// could never be used (D2 of `heap-boxes`).
    BuiltinNameDeclared { name: String, span: Span },

    /// E4010: An extension function that could never be called, because a member of its
    /// receiver type of the same name always takes precedence (a field, or the built-in
    /// `clone()` of a `Clone` type).
    UncallableExtension { message: String, span: Span },

    /// E4010: A type parameter declared twice in one list, or named like a built-in type the
    /// lowering fixes (D12 of `generics`).
    InvalidTypeParameterName { message: String, span: Span },

    /// E4011: A `public` or `package` function with an expression body omits its return type,
    /// which would otherwise come from the body (D4 of `unit-return-inference`); a block body
    /// without one returns `Unit`.
    MissingReturnType { function_name: String, span: Span },

    /// E4010: A function whose parameter types are those of an earlier function of its name
    /// (D1 of `overloads`): `declared` and `earlier` are the two, as `size(Int)`.
    DuplicateOverload {
        declared: String,
        earlier: String,
        /// Whether the earlier declaration is a struct's constructor.
        constructor: bool,
        span: Span,
    },

    /// E4010: A function that other files see, named like a private struct of its file: it
    /// overloads the struct's constructor, and its symbol is told from the constructor's by
    /// what an importer sees (D13 of `overloads`).
    MoreVisibleThanStruct { name: String, span: Span },

    /// E4041: A call that several overloads accept, none of them most specific, or an
    /// overloaded name read as a value that its expected type does not select (D6, D7 and D10
    /// of `overloads`). `candidates` are the functions left, as `mix(Int, Int?)`, at most
    /// four; `help` says what to write.
    AmbiguousOverload {
        name: String,
        candidates: Vec<String>,
        help: String,
        span: Span,
    },

    /// E4004, or E4002 for an operator use: a call that no overload of its name accepts (D16
    /// of `overloads`). `candidates` are at most four of them, each with what it refuses;
    /// `count` is how many the name has.
    NoMatchingOverload {
        name: String,
        count: usize,
        candidates: Vec<(String, String)>,
        operator: bool,
        span: Span,
    },

    /// E4012: A name used by the file is exported by more than one of its imports.
    AmbiguousImport {
        name: String,
        modules: Vec<String>,
        span: Span,
    },

    /// E4013: A type cannot be inferred and must be written: a closure parameter with no expected
    /// function type, a declaration whose inferred type depends on itself, or a type argument
    /// of a generic call (D8 of `generics`). `help` replaces the generic fix when set.
    CannotInferType {
        message: String,
        span: Span,
        help: Option<String>,
    },

    /// E4014: A member of a struct or enum (a field, a variant, its constructor) is used, but the
    /// module defining the type is not a direct import of the file.
    MemberOfUnimportedType {
        type_name: String,
        module: String,
        span: Span,
    },

    /// E4015: A `break` or `continue` has no enclosing loop in its function or closure body.
    BreakOutsideLoop { keyword: &'static str, span: Span },

    /// A `: Copy` or `: Clone` declaration has a field or payload whose type is not `Copy` (or
    /// not `Clone`). `member` describes it: "field 'name'" or "payload 1 of variant 'Text'".
    InvalidMarkerDeclaration {
        marker: TypeMarker,
        type_name: String,
        member: String,
        member_type: Type,
        /// Whether the member's type is `Clone`, so `: Clone` would be accepted instead of `: Copy`.
        member_is_clone: bool,
        span: Span,
    },

    /// `clone()` is called on a value whose type is not `Clone`.
    NotCloneable { ty: Type, span: Span },

    /// E4017: A non-`Copy` value is moved out of a field, a safe navigation, an index, a top-level
    /// `val` or a borrow. `source` describes it ("field 'name' of 'u'", "borrow 'u'"); `borrow`
    /// and `clone` are the fixes to suggest, `borrow` only when the source is not already a borrow
    /// and `clone` only when the type is `Clone`.
    CannotMoveOut {
        source: String,
        ty: Type,
        borrow: Option<String>,
        clone: Option<String>,
        /// For a field of a whole owned local, the destructuring declaration that takes it out
        /// (`val (name) = u`, D7 of `payload-patterns`).
        destructure: Option<String>,
        /// For the contents of a box, the call that moves them out (`h.unbox()`, D6 of
        /// `heap-boxes`).
        unbox: Option<String>,
        /// For an element of a list, the call that takes it out (`xs.removeAt(0)`, D7 of
        /// `collections`).
        remove: Option<String>,
        /// Whether the source is a capture of the closure being checked, which never gives away
        /// what it captures, whether it borrows or owns it (D15 of `escaping-closures`).
        captured: bool,
        span: Span,
    },

    /// E4017: A compound assignment through a `consuming` operator function whose target is not
    /// a whole variable (`xs[i] += t`, `h.t += t`), which the function would move out (D13 of
    /// `operator-conventions`). `source` describes the target ("an element of 'xs'"),
    /// `function` names the operator function (`Text.plus`).
    ConsumingCompoundTarget {
        source: String,
        function: String,
        operator: String,
        span: Span,
    },

    /// E4017: A pattern or destructuring declaration would take apart a value that is not a whole
    /// owned value (D6 of `payload-patterns`). `source` describes it, `help` the fix.
    CannotTakeApart {
        source: String,
        help: String,
        span: Span,
    },

    /// E4017: A binding that takes its part by value is moved in a guard, which may be false
    /// (D9 of `payload-patterns`).
    MoveInGuard { name: String, span: Span },

    /// E4019: `*` writes through a value that is not a reference (`*x = 1` for `x: Int`).
    NotAReference { ty: Type, span: Span },

    /// E4020: A generic type or call is given the wrong number of type arguments: a generic type
    /// written without them or with too many, type arguments for a callee or a type parameter
    /// that takes none. `owner` describes what takes them ("type 'Box'", "function 'id'").
    WrongTypeArgumentCount {
        owner: String,
        expected: usize,
        found: usize,
        span: Span,
    },

    /// E4021: A type argument does not satisfy the bound of its type parameter (`String` for
    /// `T : Copy`). `owner` describes the generic declaration ("function 'dup'").
    UnsatisfiedBound {
        argument: Type,
        parameter: String,
        bound: TypeMarker,
        owner: String,
        span: Span,
    },

    /// E4021: A type argument is not assignable to the type bounding its type parameter, with
    /// the arguments substituted (`Int` for `T : Entity`, D6 of `generic-classes`).
    UnsatisfiedTypeBound {
        argument: Type,
        parameter: String,
        bound: Type,
        owner: String,
        help: Option<String>,
        span: Span,
    },

    /// E4049: A type parameter declared `out` that occurs in an in-position of a member's
    /// declared type or of the supertype list, or one declared `in` in an out-position (D8 of
    /// `generic-classes`), reported at the occurrence in Kotlin's words.
    VarianceConflict {
        parameter: String,
        declared: &'static str,
        position: &'static str,
        ty: Type,
        help: Option<String>,
        span: Span,
    },

    /// E4050: A `throw` operand or `catch` parameter type is not a non-null subtype of
    /// `/prism/core/exceptions::Throwable`, or a `catch` names an erased type parameter or
    /// generic exception type argument (D2, D3 of `exceptions-surface`).
    NotAThrowable {
        found: Type,
        nullable_throwable: bool,
        is_catch: bool,
        erased: bool,
        help: Option<String>,
        span: Span,
    },

    /// E4048: A type argument of a class or interface, written or inferred, without a word
    /// form (D4 of `generic-classes`): a struct, an enum, a list, a function type, `Unit`, or a
    /// function's type parameter that is not a word. `help` says why and what to write.
    TypeArgumentNotAnObject {
        argument: Type,
        owner: String,
        help: Option<String>,
        span: Span,
    },

    /// E4022: A type argument, written or inferred, contains a reference outside a function type
    /// (D7 of `generics`). `owner` describes the generic declaration or type.
    BorrowInTypeArgument {
        argument: Type,
        owner: String,
        span: Span,
    },

    /// E4023: A struct or enum contains itself by value, so its values would have no finite
    /// size (D20 of `codegen-aggregates`). `path` names the member types leading back to it.
    InfinitelySizedType {
        type_name: String,
        path: String,
        span: Span,
    },

    /// E4024: A pattern that does not fit its subject's definition (D18 of `payload-patterns`):
    /// the wrong number of sub-patterns, a named sub-pattern of a variant, a field named twice,
    /// a positional sub-pattern after a named one, arguments of a payload-free variant, a
    /// constructor pattern naming a function, or a destructuring of something other than a
    /// struct. `help` suggests a fix when one applies.
    InvalidPattern {
        message: String,
        span: Span,
        help: Option<String>,
    },

    /// E4025: The patterns of one branch bind different names, or one name with different types
    /// or binding modes (D10 of `payload-patterns`). `message` names the binding.
    InconsistentAlternativeBindings { message: String, span: Span },

    /// E4026: A string template part, or with `printed` an argument of `print` or `println`,
    /// of type `ty` has no text form (D8 of `string-templates`, D9 of `standard-library`), for
    /// `reason`. `help` names the fixes, one per line of help.
    NoTextForm {
        ty: Type,
        reason: NoTextFormReason,
        help: Vec<String>,
        printed: bool,
        span: Span,
    },

    /// E4029: A declaration of the bundled library that breaks a rule of `external` or
    /// `intrinsic` declarations (D5 and D6 of `standard-library`): an external that is `public`,
    /// generic, an extension, `compose`, has defaults or returns a reference, or an intrinsic
    /// the catalog does not provide or provides with another signature.
    InvalidLibraryDeclaration {
        message: String,
        help: Option<String>,
        span: Span,
    },

    /// E4002: An operator use (`a * b`, `-a`, `a < b`, `a in b`, `a[i]`, `a(...)`, a `for`
    /// loop) whose receiver's type has no built-in meaning for it and no `operator` function
    /// serving it in scope (D3 and D4 of `operator-conventions`). `message` names the operator
    /// and the operand types, `receiver` and `function` the function to declare, which the
    /// library index may find in a library module (`import_suggestions`).
    MissingOperatorFunction {
        message: String,
        receiver: Type,
        function: String,
        help: Option<String>,
        span: Span,
        import_suggestions: Vec<String>,
    },

    /// E4035: An `operator` declaration that is not an extension named by an operator
    /// convention with its convention's shape: receiver modes, parameters and result, no
    /// `compose`, context parameter or default values but on `invoke`, and an `equals` declared
    /// with its non-generic type, in its file and with its visibility (D5 and D6 of
    /// `operator-conventions`). `message` names the convention and the rule broken.
    InvalidOperatorDeclaration {
        message: String,
        help: Option<String>,
        span: Span,
    },

    /// E4036: A call of a drop hook by name (`s.drop()`), through any reference, box or `?.`
    /// (D3 of `drop-and-clone-hooks`): the value would be dropped again where its scope ends.
    DropHookCalled { type_name: String, span: Span },

    /// E4017: A pattern or destructuring declaration that moves a part out of a value whose
    /// type has a drop hook, which would skip the hook (D5 of `drop-and-clone-hooks`).
    TakeApartWithDropHook {
        type_name: String,
        help: String,
        span: Span,
    },

    /// E4027: A generic function reaches a call of itself, or a generic struct or enum reaches
    /// itself through its fields or payloads, with a type argument that nests its own type
    /// parameter in another type, so it would need infinitely many instances (D8 and D9 of
    /// `monomorphization`). `message` names the growing argument, `cycle` the generics on the
    /// cycle (`'ping' -> 'pong' -> 'ping'`), and `is_type` whether they are types.
    PolymorphicRecursion {
        message: String,
        cycle: String,
        is_type: bool,
        span: Span,
    },

    /// E4028: A closure that owns its captures captures a binding it cannot take by value: a
    /// `var`, or a non-`Copy` capture of the enclosing closure or earlier parameter read in a
    /// default value (D5 of `escaping-closures`). `span` is the capture inside the closure, and
    /// `reason` why the closure owns it.
    CannotCaptureByValue {
        name: String,
        refusal: CaptureRefusal,
        reason: prism_typed_tree::OwnershipReason,
        help: String,
        span: Span,
    },

    /// E4037: A reference argument of a composable, or a capture of a closure the composition
    /// keeps, that may not outlive the composable (D5 and D7 of
    /// `composable-arguments-outlive`): neither a durable place, nor reached through an `Rc`,
    /// nor moved into the composition. `what` names the argument or capture, `owner` the
    /// composable or the composition, and the label the step that is not durable.
    ArgumentDoesNotOutliveComposable {
        what: String,
        owner: String,
        label: String,
        label_span: Span,
        help: String,
        span: Span,
    },

    /// E4037: An owning lambda captures a reference (`&T` or `&mut T`) or a place a reference
    /// lends (`shared-function-values` D5): such a lambda may be kept past the borrow.
    OwningLambdaCapturesReference {
        name: String,
        help: String,
        span: Span,
    },

    /// E4034: A call of a function with a context parameter, or a reference to one, where the
    /// context has no candidate of a type it is declared for (D10 of `receiver-lambdas`).
    /// `needed` holds the context types the function, or the extensions of its name on the
    /// receiver, are declared for; `found` describes the context the position has.
    MissingContext {
        function: String,
        needed: Vec<Type>,
        found: String,
        span: Span,
    },
}

/// The types `types`, quoted and joined: `'A'`, `'A' and 'B'`, `'A', 'B' and 'C'`.
/// How a message names an origin (D14 of `packages-and-imports`).
fn origin_name(in_library: bool) -> &'static str {
    if in_library {
        "the bundled library"
    } else {
        "the workspace"
    }
}

fn quoted_list(types: &[Type]) -> String {
    let quoted: Vec<String> = types.iter().map(|ty| format!("'{}'", ty)).collect();
    match quoted.split_last() {
        None => String::new(),
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} and {}", rest.join(", "), last),
    }
}

impl TypeError {
    /// The help of [`TypeError::MissingContext`]: where the call would find its context.
    /// `None` for every other error.
    pub fn missing_context_help(&self) -> Option<String> {
        let TypeError::MissingContext { needed, .. } = self else {
            return None;
        };
        let first = needed.first()?;
        Some(format!(
            "call it inside a lambda with a '{}' receiver, or declare the enclosing function 'context(scope: {})'",
            first, first
        ))
    }
}

/// Why a closure cannot take a binding by value (D5 of `escaping-closures`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureRefusal {
    /// The binding is a `var`, whose later writes the closure would not see.
    Variable,
    /// The binding is a capture of the enclosing closure, which may be called again.
    EnclosingClosure,
    /// The binding is an earlier parameter, or an earlier field of a struct's field default
    /// (D2 of `struct-field-defaults`), which a default value only borrows.
    DefaultValueInput,
}

/// What a [`TypeError::HiddenField`] tried to do with the hidden field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HiddenFieldUse {
    /// A read, write or borrow, also through a bare name in an extension body.
    Access,
    /// A construction of its struct, which gives every field.
    Construction,
    /// A construction of its struct with field defaults, which gives every field without a
    /// default (D3 of `struct-field-defaults`).
    ConstructionWithoutDefault,
    /// A construction giving it although it has a default, which its own file's generator
    /// makes when the construction leaves it out (D3 of `struct-field-defaults`).
    ConstructionGivingDefaulted,
    /// A positional struct pattern, which gives every field.
    PositionalPattern,
    /// A named sub-pattern naming it, or a positional one standing for it before named ones.
    NamedPattern,
    /// A destructuring entry naming it.
    Destructuring,
}

impl CaptureRefusal {
    /// The note explaining the refusal.
    pub fn note(self, name: &str) -> String {
        match self {
            CaptureRefusal::Variable => format!(
                "a closure that owns its captures would keep the value '{}' had when it was built, and not see later writes to the 'var'",
                name
            ),
            CaptureRefusal::EnclosingClosure => format!(
                "'{}' is captured by the enclosing closure, which may be called more than once, so it cannot give '{}' away",
                name, name
            ),
            CaptureRefusal::DefaultValueInput => format!(
                "a default value only borrows the earlier parameters or fields, so it cannot give '{}' away",
                name
            ),
        }
    }
}

/// Why the innermost closure around a use of `it` has no implicit parameter (D6 of
/// `implicit-it`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MissingImplicitParameter {
    /// The use is in no closure.
    OutsideClosures,
    /// The closure has a header, declaring these parameters (none for `{ -> }`).
    DeclaredParameters(Vec<String>),
    /// The closure has no expected function type.
    NoExpectedType,
    /// The closure's expected function type has no parameters besides, possibly, its receiver.
    NoExpectedParameters {
        /// The receiver's parameter type (`&T` or `&mut T`) when the expected function type has
        /// a receiver.
        receiver: Option<Type>,
        /// The expected function type when its return type is known, which the checker fills in
        /// only when it reports the error.
        function_type: Option<Type>,
    },
}

impl MissingImplicitParameter {
    /// The help for an unbound `it`.
    pub fn help(&self) -> String {
        const WHERE: &str = "only a closure without a header, passed where a function of one parameter is expected, has an implicit 'it'";
        match self {
            MissingImplicitParameter::OutsideClosures => format!(
                "'it' names the implicit parameter of a closure; {}",
                WHERE
            ),
            MissingImplicitParameter::DeclaredParameters(names) if names.is_empty() => {
                "this closure declares that it takes no parameters ('{ -> ... }'), so it has no implicit 'it'".to_string()
            }
            MissingImplicitParameter::DeclaredParameters(names) => {
                let names: Vec<String> = names.iter().map(|n| format!("'{}'", n)).collect();
                format!(
                    "this closure declares its parameters ({}), so it has no implicit 'it'",
                    names.join(", ")
                )
            }
            MissingImplicitParameter::NoExpectedType => format!(
                "this closure has no expected function type, so it has no implicit 'it'; {}",
                WHERE
            ),
            MissingImplicitParameter::NoExpectedParameters {
                function_type: Some(function_type),
                receiver,
            } => format!(
                "this closure's type '{}' has no parameters{}, so it has no implicit 'it'",
                function_type,
                if receiver.is_some() {
                    " besides its receiver 'this'"
                } else {
                    ""
                }
            ),
            MissingImplicitParameter::NoExpectedParameters {
                function_type: None,
                receiver: Some(_),
            } => {
                "this closure's expected function type has no parameters besides its receiver 'this', so it has no implicit 'it'".to_string()
            }
            MissingImplicitParameter::NoExpectedParameters {
                function_type: None,
                receiver: None,
            } => {
                "this closure's expected function type has no parameters, so it has no implicit 'it'".to_string()
            }
        }
    }
}

/// The names `a`, `b`, ... of `count` closure parameters, for a suggested header.
fn suggested_parameters(count: usize) -> String {
    let names: Vec<String> = (0..count)
        .map(|index| match u8::try_from(index) {
            Ok(index) if index < 26 => char::from(b'a' + index).to_string(),
            _ => format!("p{}", index + 1),
        })
        .collect();
    names.join(", ")
}

/// The help for a closure whose parameter count does not fit its expected type (D6 of
/// `implicit-it`).
pub fn closure_parameter_count_help(expected: usize, has_header: bool) -> String {
    match (expected, has_header) {
        (0, _) => "remove the header: the closure's expected function type has no parameters"
            .to_string(),
        (1, _) => "declare the parameter, as in '{ x -> ... }', or remove the header to use the implicit 'it'".to_string(),
        (count, false) => format!(
            "declare them in a header, as in '{{ {} -> ... }}'; only a closure expecting one parameter has an implicit 'it'",
            suggested_parameters(count)
        ),
        (count, true) => format!(
            "declare {} parameters, as in '{{ {} -> ... }}'",
            count,
            suggested_parameters(count)
        ),
    }
}

/// Why a string template part has no text form (D8 of `string-templates`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoTextFormReason {
    /// The part's type has no `toString()`: `Unit`, a function, a type parameter, or a struct or
    /// enum without a visible `toString()` member.
    NoToString,
    /// The part's `toString()` returns another type.
    ToStringReturns(Type),
    /// The part's `toString()` needs arguments.
    ToStringNeedsArguments,
    /// The part's `toString()` takes a `mut` (`true`) or `consuming` (`false`) receiver.
    ToStringReceiver { mutable: bool },
}

/// Why a type test or a cast cannot be checked (`E4039`, D9 of `uniform-words`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InvalidTypeTestReason {
    /// The operand, of this type, is neither an `Any` nor an `Any?`.
    OperandNotAWord(Type),
    /// The type named has no word form yet: a string, a struct, an enum, a list, a box,
    /// `Unit` or a reference.
    NoWordForm(Type),
    /// The type named may carry loans, which no `Any` holds: a function value or a keeper,
    /// or a share of one.
    MayHoldBorrows(Type),
    /// The type named is this type parameter, which does not exist when the program runs.
    TypeParameter(String),
    /// The test's type gives a class or an interface an argument that is neither `*` nor
    /// implied by the operand's type (D16 of `generic-classes`): the argument is erased.
    ErasedArgument { argument: Type, star: Type },
}

impl TypeError {
    /// Returns the diagnostic error code (e.g. "E4001").
    pub fn code(&self) -> &'static str {
        match self {
            TypeError::UnresolvedSymbol { .. } => "E4001",
            TypeError::UnresolvedTypeName { .. } => "E4001",
            TypeError::UnresolvedAnnotation { .. } => "E4001",
            TypeError::NotAConstant { .. } => "E4038",
            TypeError::InvalidTypeTest { .. } => "E4039",
            TypeError::SmartCastImpossible { .. } => "E4040",
            TypeError::InvalidClassDeclaration { .. } => "E4044",
            TypeError::InvalidSupertype { .. } => "E4045",
            TypeError::InvalidOverride { .. } => "E4046",
            TypeError::AbstractMemberNotImplemented { .. } => "E4047",
            TypeError::PropertyNotInitialized { .. } => "E4042",
            TypeError::TypeNotWritten { .. } => "E4043",
            TypeError::IncrementMismatch { .. } => "E4002",
            TypeError::UnboundPatternName { .. } => "E4001",
            TypeError::ThisOutsideExtension { .. } => "E4001",
            TypeError::UnresolvedImplicitParameter { .. } => "E4001",
            TypeError::BuiltinFunctionAsValue { .. } => "E4001",
            TypeError::TypeMismatch { .. } => "E4002",
            TypeError::OperatorMismatch { .. } => "E4002",
            TypeError::TypeNameAsValue { .. } => "E4002",
            TypeError::IdentityOfValue { .. } => "E4002",
            TypeError::ImmutabilityViolation { .. } => "E4003",
            TypeError::CallSignatureMismatch { .. } => "E4004",
            TypeError::MissingFunctionValueReceiver { .. } => "E4004",
            TypeError::ClosureParameterCount { .. } => "E4004",
            TypeError::ArgumentTypeMismatch { .. } => "E4004",
            TypeError::ReturnTypeMismatch { .. } => "E4005",
            TypeError::ReturnInLambda { .. } => "E4005",
            TypeError::UnknownField { .. } => "E4006",
            TypeError::VisibilityViolation { .. }
            | TypeError::InternalDeclaration { .. }
            | TypeError::HiddenMember { .. }
            | TypeError::PrivateToThis { .. }
            | TypeError::HiddenField { .. } => "E4007",
            TypeError::InvalidComposeContext { .. } => "E4008",
            TypeError::CompositionInComposable { .. } => "E4030",
            TypeError::NonExhaustiveWhen { .. } => "E4009",
            TypeError::DuplicateSymbol { .. } => "E4010",
            TypeError::DuplicateOverload { .. } => "E4010",
            TypeError::MoreVisibleThanStruct { .. } => "E4010",
            TypeError::AmbiguousOverload { .. } => "E4041",
            TypeError::NoMatchingOverload { operator: true, .. } => "E4002",
            TypeError::NoMatchingOverload { .. } => "E4004",
            TypeError::BuiltinNameDeclared { .. } => "E4010",
            TypeError::UncallableExtension { .. } => "E4010",
            TypeError::InvalidTypeParameterName { .. } => "E4010",
            TypeError::MissingReturnType { .. } => "E4011",
            TypeError::AmbiguousImport { .. } => "E4012",
            TypeError::CannotInferType { .. } => "E4013",
            TypeError::MemberOfUnimportedType { .. } => "E4014",
            TypeError::BreakOutsideLoop { .. } => "E4015",
            TypeError::InvalidMarkerDeclaration { .. } => "E4016",
            TypeError::CannotMoveOut { .. } => "E4017",
            TypeError::ConsumingCompoundTarget { .. } => "E4017",
            TypeError::CannotTakeApart { .. } => "E4017",
            TypeError::MoveInGuard { .. } => "E4017",
            TypeError::NotCloneable { .. } => "E4018",
            TypeError::NotAReference { .. } => "E4019",
            TypeError::WrongTypeArgumentCount { .. } => "E4020",
            TypeError::UnsatisfiedBound { .. } | TypeError::UnsatisfiedTypeBound { .. } => "E4021",
            TypeError::TypeArgumentNotAnObject { .. } => "E4048",
            TypeError::VarianceConflict { .. } => "E4049",
            TypeError::NotAThrowable { .. } => "E4050",
            TypeError::BorrowInTypeArgument { .. } => "E4022",
            TypeError::InfinitelySizedType { .. } => "E4023",
            TypeError::InvalidPattern { .. } => "E4024",
            TypeError::InconsistentAlternativeBindings { .. } => "E4025",
            TypeError::NoTextForm { .. } => "E4026",
            TypeError::InvalidLibraryDeclaration { .. } => "E4029",
            TypeError::InvalidOperatorDeclaration { .. } => "E4035",
            TypeError::DropHookCalled { .. } => "E4036",
            TypeError::TakeApartWithDropHook { .. } => "E4017",
            TypeError::MissingOperatorFunction { .. } => "E4002",
            TypeError::PolymorphicRecursion { .. } => "E4027",
            TypeError::CannotCaptureByValue { .. } => "E4028",
            TypeError::ArgumentDoesNotOutliveComposable { .. }
            | TypeError::OwningLambdaCapturesReference { .. } => "E4037",
            TypeError::MissingContext { .. } => "E4034",
        }
    }

    /// Primary source span associated with this error.
    pub fn span(&self) -> Span {
        match self {
            TypeError::UnresolvedSymbol { span, .. } => *span,
            TypeError::UnresolvedTypeName { span, .. } => *span,
            TypeError::UnresolvedAnnotation { span, .. } => *span,
            TypeError::NotAConstant { span, .. } => *span,
            TypeError::InvalidTypeTest { span, .. } => *span,
            TypeError::SmartCastImpossible { span, .. } => *span,
            TypeError::InvalidClassDeclaration { span, .. }
            | TypeError::InvalidSupertype { span, .. }
            | TypeError::InvalidOverride { span, .. }
            | TypeError::AbstractMemberNotImplemented { span, .. } => *span,
            TypeError::PropertyNotInitialized { span, .. } => *span,
            TypeError::HiddenMember { span, .. } => *span,
            TypeError::PrivateToThis { span, .. } => *span,
            TypeError::TypeNotWritten { span, .. } => *span,
            TypeError::IncrementMismatch { span, .. } => *span,
            TypeError::UnboundPatternName { span, .. } => *span,
            TypeError::CannotTakeApart { span, .. } => *span,
            TypeError::MoveInGuard { span, .. } => *span,
            TypeError::ThisOutsideExtension { span } => *span,
            TypeError::UnresolvedImplicitParameter { span, .. } => *span,
            TypeError::TypeMismatch { span, .. } => *span,
            TypeError::OperatorMismatch { span, .. } => *span,
            TypeError::TypeNameAsValue { span, .. } => *span,
            TypeError::IdentityOfValue { span, .. } => *span,
            TypeError::ImmutabilityViolation { span, .. } => *span,
            TypeError::CallSignatureMismatch { span, .. } => *span,
            TypeError::MissingFunctionValueReceiver { span, .. } => *span,
            TypeError::ClosureParameterCount { span, .. } => *span,
            TypeError::BuiltinFunctionAsValue { span, .. } => *span,
            TypeError::ArgumentTypeMismatch { span, .. } => *span,
            TypeError::ReturnTypeMismatch { span, .. } => *span,
            TypeError::ReturnInLambda { span, .. } => *span,
            TypeError::UnknownField { span, .. } => *span,
            TypeError::VisibilityViolation { span, .. }
            | TypeError::InternalDeclaration { span, .. }
            | TypeError::HiddenField { span, .. } => *span,
            TypeError::InvalidComposeContext { span, .. } => *span,
            TypeError::CompositionInComposable { span, .. } => *span,
            TypeError::NonExhaustiveWhen { span, .. } => *span,
            TypeError::DuplicateSymbol { span, .. } => *span,
            TypeError::DuplicateOverload { span, .. } => *span,
            TypeError::MoreVisibleThanStruct { span, .. } => *span,
            TypeError::AmbiguousOverload { span, .. } => *span,
            TypeError::NoMatchingOverload { span, .. } => *span,
            TypeError::BuiltinNameDeclared { span, .. } => *span,
            TypeError::UncallableExtension { span, .. } => *span,
            TypeError::InvalidTypeParameterName { span, .. } => *span,
            TypeError::MissingReturnType { span, .. } => *span,
            TypeError::AmbiguousImport { span, .. } => *span,
            TypeError::CannotInferType { span, .. } => *span,
            TypeError::MemberOfUnimportedType { span, .. } => *span,
            TypeError::BreakOutsideLoop { span, .. } => *span,
            TypeError::InvalidMarkerDeclaration { span, .. } => *span,
            TypeError::NotCloneable { span, .. } => *span,
            TypeError::CannotMoveOut { span, .. } => *span,
            TypeError::ConsumingCompoundTarget { span, .. } => *span,
            TypeError::NotAReference { span, .. } => *span,
            TypeError::WrongTypeArgumentCount { span, .. } => *span,
            TypeError::UnsatisfiedBound { span, .. }
            | TypeError::UnsatisfiedTypeBound { span, .. }
            | TypeError::TypeArgumentNotAnObject { span, .. }
            | TypeError::VarianceConflict { span, .. }
            | TypeError::NotAThrowable { span, .. } => *span,
            TypeError::BorrowInTypeArgument { span, .. } => *span,
            TypeError::InfinitelySizedType { span, .. } => *span,
            TypeError::InvalidPattern { span, .. } => *span,
            TypeError::InconsistentAlternativeBindings { span, .. } => *span,
            TypeError::NoTextForm { span, .. } => *span,
            TypeError::InvalidLibraryDeclaration { span, .. } => *span,
            TypeError::InvalidOperatorDeclaration { span, .. } => *span,
            TypeError::DropHookCalled { span, .. } => *span,
            TypeError::TakeApartWithDropHook { span, .. } => *span,
            TypeError::MissingOperatorFunction { span, .. } => *span,
            TypeError::PolymorphicRecursion { span, .. } => *span,
            TypeError::CannotCaptureByValue { span, .. } => *span,
            TypeError::ArgumentDoesNotOutliveComposable { span, .. }
            | TypeError::OwningLambdaCapturesReference { span, .. } => *span,
            TypeError::MissingContext { span, .. } => *span,
        }
    }

    /// User-facing descriptive error message.
    pub fn message(&self) -> String {
        match self {
            TypeError::UnresolvedSymbol { name, .. } => {
                format!("unresolved symbol '{}'", name)
            }
            TypeError::UnresolvedTypeName { name, .. } => {
                format!("unresolved type '{}'", name)
            }
            TypeError::UnresolvedAnnotation { name, .. } => {
                format!("unresolved annotation '@{}'", name)
            }
            TypeError::NotAConstant { message, .. } => message.clone(),
            TypeError::InvalidClassDeclaration { message, .. }
            | TypeError::InvalidSupertype { message, .. }
            | TypeError::InvalidOverride { message, .. }
            | TypeError::AbstractMemberNotImplemented { message, .. } => message.clone(),
            TypeError::PropertyNotInitialized {
                property,
                class,
                read,
                related,
                ..
            } => match (read, related) {
                (true, _) => format!(
                    "the property '{}' is read before it is initialized",
                    property
                ),
                (false, Some(_)) => format!(
                    "the property '{}' is not initialized on every path through the construction of '{}'",
                    property, class
                ),
                (false, None) => format!(
                    "the property '{}' is never initialized by the construction of '{}'",
                    property, class
                ),
            },
            TypeError::TypeNotWritten { member, class, .. } => format!(
                "'{}' of the class '{}' has no written type, so only its own file, '{}', can use it",
                member, class.name, class.module
            ),
            TypeError::PrivateToThis { member, class, .. } => format!(
                "'{}' is private to 'this' in the class '{}': its type uses a type parameter against the parameter's variance, so it is reached only through 'this'",
                member, class
            ),
            TypeError::HiddenMember {
                member,
                class,
                visibility,
                ..
            } => {
                let what = match member {
                    Some(member) => format!("'{}' is a {} member of the class '{}'", member, visibility, class),
                    None => format!("the constructor of the class '{}' is {}", class, visibility),
                };
                let where_visible = match visibility {
                    Visibility::Private => "it is visible in the body of the class only",
                    Visibility::Protected => {
                        "it is visible in the bodies of the class and of its subclasses only"
                    }
                    Visibility::Package => "it is visible in the class's package only",
                    _ => "it is visible in the class's own workspace or library only",
                };
                format!("{}: {}", what, where_visible)
            }
            TypeError::InvalidTypeTest {
                operator, reason, ..
            } => match reason {
                InvalidTypeTestReason::OperandNotAWord(found) => format!(
                    "'{}' cannot test or cast a '{}': only an 'Any', an object or the nullable of one is tested or cast",
                    operator, found
                ),
                InvalidTypeTestReason::NoWordForm(target) => format!(
                    "'{}' cannot check for '{}': no 'Any' holds a value of that type",
                    operator, target
                ),
                InvalidTypeTestReason::MayHoldBorrows(target) => format!(
                    "'{}' cannot check for '{}': no 'Any' holds a value that may hold borrows",
                    operator, target
                ),
                InvalidTypeTestReason::TypeParameter(name) => format!(
                    "'{}' cannot check for the type parameter '{}'",
                    operator, name
                ),
                InvalidTypeTestReason::ErasedArgument { argument, .. } => format!(
                    "'{}' cannot check the type argument '{}': a class's arguments are not known when the program runs",
                    operator, argument
                ),
            },
            TypeError::SmartCastImpossible {
                name,
                ty,
                obstacle,
                ..
            } => format!(
                "smart cast to '{}' is impossible: '{}' is assigned {}",
                ty,
                name,
                match obstacle {
                    SmartCastObstacle::Lambda => "in a lambda",
                    SmartCastObstacle::Loop => "by this loop",
                    SmartCastObstacle::Evaluation => "before it is read here",
                }
            ),
            TypeError::IncrementMismatch { operator, ty, .. } => {
                format!("operator '{}' cannot be applied to '{}'", operator, ty)
            }
            TypeError::MissingContext {
                function,
                needed,
                found,
                ..
            } => {
                if needed.len() == 1 {
                    format!(
                        "'{}' needs a context of type {}, and {}",
                        function,
                        quoted_list(needed),
                        found
                    )
                } else {
                    format!(
                        "'{}' is declared for the contexts {}, and {}",
                        function,
                        quoted_list(needed),
                        found
                    )
                }
            }
            TypeError::UnboundPatternName { name, .. } => {
                format!(
                    "unresolved symbol '{}': a bare name in a pattern is a value compared with the matched part",
                    name
                )
            }
            TypeError::CannotTakeApart { source, .. } => format!(
                "cannot take apart {}: a pattern that moves a part takes the whole value, which must be an owned local or a temporary",
                source
            ),
            TypeError::MoveInGuard { name, .. } => format!(
                "cannot move binding '{}' in a guard: the guard may be false, and the next branches must still find the subject whole",
                name
            ),
            TypeError::ThisOutsideExtension { .. } => {
                "'this' is only available in an extension function ('fun T.name()') or a lambda with a receiver".to_string()
            }
            TypeError::TypeMismatch {
                expected, found, ..
            } => {
                let (expected, found) = Type::render_pair(expected, found);
                format!("type mismatch: expected '{}', found '{}'", expected, found)
            }
            TypeError::OperatorMismatch {
                operator,
                left,
                right,
                ..
            } => {
                let (left, right) = Type::render_pair(left, right);
                format!(
                    "operator '{}' cannot be applied to '{}' and '{}'",
                    operator, left, right
                )
            }
            TypeError::ArgumentTypeMismatch {
                expected, found, ..
            } => {
                let (expected, found) = Type::render_pair(expected, found);
                format!(
                    "argument type mismatch: expected '{}', found '{}'",
                    expected, found
                )
            }
            TypeError::IdentityOfValue {
                operator,
                left,
                right,
                ..
            } => {
                let (left, right) = Type::render_pair(left, right);
                format!(
                    "identity equality '{}' for arguments of types '{}' and '{}' is prohibited",
                    operator, left, right
                )
            }
            TypeError::TypeNameAsValue { name, .. } => {
                format!(
                    "'{}' is a type, not a value; construct it with '{}(...)' or name an enum variant",
                    name, name
                )
            }
            TypeError::ImmutabilityViolation { message, .. } => message.clone(),
            TypeError::CallSignatureMismatch { message, .. } => message.clone(),
            TypeError::MissingFunctionValueReceiver {
                callee,
                receiver,
                innermost,
                ..
            } => format!(
                "'{}' takes a receiver of type '{}', and {}",
                callee,
                receiver,
                match innermost {
                    Some(innermost) => format!("the innermost 'this' has type '{}'", innermost),
                    None => "there is no 'this' here".to_string(),
                }
            ),
            TypeError::UnresolvedImplicitParameter { .. } => "unresolved symbol 'it'".to_string(),
            TypeError::ClosureParameterCount {
                expected, declared, ..
            } => {
                let expected_text = match expected.len() {
                    0 => "no parameters".to_string(),
                    count => {
                        let types: Vec<String> =
                            expected.iter().map(|ty| format!("'{}'", ty)).collect();
                        format!(
                            "{} parameter{} ({})",
                            count,
                            if count == 1 { "" } else { "s" },
                            types.join(", ")
                        )
                    }
                };
                let declared_text = match declared {
                    0 => "declares none".to_string(),
                    count => format!("declares {}", count),
                };
                format!("closure expected {}, but {}", expected_text, declared_text)
            }
            TypeError::BuiltinFunctionAsValue { name, .. } if name == "List" => {
                "the built-in type 'List' cannot be used as a value or called".to_string()
            }
            TypeError::BuiltinFunctionAsValue { name, .. } => {
                format!("built-in function '{}' cannot be used as a value", name)
            }
            TypeError::ReturnTypeMismatch {
                expected, found, ..
            } => {
                let (expected, found) = Type::render_pair(expected, found);
                format!(
                    "return type mismatch: expected '{}', found '{}'",
                    expected, found
                )
            }
            TypeError::ReturnInLambda { written: None, .. } => {
                "'return' without a label inside a lambda".to_string()
            }
            TypeError::ReturnInLambda {
                written: Some(written),
                in_lambda,
                ..
            } => {
                if *in_lambda {
                    format!(
                        "'return@{}' does not name the lambda it is written in",
                        written
                    )
                } else {
                    format!("'return@{}' is not inside a lambda", written)
                }
            }
            TypeError::UnknownField {
                target_type,
                field_name,
                ..
            } => {
                format!("unknown field '{}' on type '{}'", field_name, target_type)
            }
            TypeError::VisibilityViolation {
                symbol,
                defining_package,
                accessing_package,
                ..
            } => {
                format!(
                    "symbol '{}' in package '{}' has package visibility and cannot be accessed from package '{}'",
                    symbol, defining_package, accessing_package
                )
            }
            TypeError::InternalDeclaration {
                symbol,
                module,
                in_library,
                ..
            } => {
                format!(
                    "'{}' is internal to {}: '{}' declares it for {} alone",
                    symbol,
                    origin_name(*in_library),
                    module,
                    origin_name(*in_library)
                )
            }
            TypeError::HiddenField {
                field,
                struct_name,
                visibility,
                owner,
                usage,
                ..
            } => {
                let hidden = match visibility {
                    Visibility::Internal => format!(
                        "the field '{}' of '{}' is internal: only the files that are, like '{}', of the bundled library or of one workspace see it",
                        field, struct_name, owner
                    ),
                    Visibility::Package => format!(
                        "the field '{}' of '{}' is package-visible, in package '{}' only",
                        field, struct_name, owner
                    ),
                    _ => format!(
                        "the field '{}' of '{}' is private to '{}'",
                        field, struct_name, owner
                    ),
                };
                match usage {
                    HiddenFieldUse::Access => {
                        format!("{}, so it cannot be read, written or borrowed here", hidden)
                    }
                    HiddenFieldUse::Construction => format!(
                        "'{}' cannot be constructed here: a construction gives every field, and {}",
                        struct_name, hidden
                    ),
                    HiddenFieldUse::ConstructionWithoutDefault => format!(
                        "'{}' cannot be constructed here: a construction gives every field without a default value, and {}",
                        struct_name, hidden
                    ),
                    HiddenFieldUse::ConstructionGivingDefaulted => format!(
                        "'{}' cannot be constructed here with '{}' given: {}; leave it out to take its default value, naming the fields after it",
                        struct_name, field, hidden
                    ),
                    HiddenFieldUse::PositionalPattern => format!(
                        "a positional pattern of '{}' gives every field, and {}; name the fields to match instead",
                        struct_name, hidden
                    ),
                    HiddenFieldUse::NamedPattern => {
                        format!("{}, so a pattern here cannot match it", hidden)
                    }
                    HiddenFieldUse::Destructuring => {
                        format!("{}, so it cannot be destructured here", hidden)
                    }
                }
            }
            TypeError::InvalidComposeContext {
                callee,
                try_context: TryComposeContext::TryBlock,
                ..
            } => {
                format!(
                    "composable function '{}' cannot be invoked inside a 'try' block",
                    callee
                )
            }
            TypeError::InvalidComposeContext {
                callee,
                try_context: TryComposeContext::CatchUnderFinally,
                ..
            } => {
                format!(
                    "composable function '{}' cannot be invoked inside a 'catch' block of a 'try'/'finally'",
                    callee
                )
            }
            TypeError::InvalidComposeContext { callee, .. } => {
                format!(
                    "composable function '{}' can only be invoked within a composable context (inside a '@Composable' function, getter or lambda)",
                    callee
                )
            }
            TypeError::CompositionInComposable { operation, .. } => {
                format!(
                    "'{}' cannot be called in a composable context, which always runs during a pass of a composition",
                    operation
                )
            }
            TypeError::NonExhaustiveWhen { message, .. } => message.clone(),
            TypeError::InvalidPattern { message, .. } => message.clone(),
            TypeError::InconsistentAlternativeBindings { message, .. } => message.clone(),
            TypeError::NoTextForm {
                ty,
                reason,
                printed,
                ..
            } => {
                let place = if *printed {
                    "as a printed value"
                } else {
                    "in a string template"
                };
                match reason {
                    NoTextFormReason::NoToString => {
                        format!("'{}' has no text form {}", ty, place)
                    }
                    NoTextFormReason::ToStringReturns(returned) => {
                        format!("'toString()' of '{}' returns '{}', not 'String'", ty, returned)
                    }
                    NoTextFormReason::ToStringNeedsArguments => {
                        format!("'toString' of '{}' needs arguments", ty)
                    }
                    NoTextFormReason::ToStringReceiver { mutable } => format!(
                        "{} does not call the '{}' 'toString()' of '{}' implicitly",
                        if *printed {
                            "printing"
                        } else {
                            "a string template"
                        },
                        if *mutable { "mut" } else { "consuming" },
                        ty
                    ),
                }
            }
            TypeError::InvalidLibraryDeclaration { message, .. } => message.clone(),
            TypeError::InvalidOperatorDeclaration { message, .. } => message.clone(),
            TypeError::DropHookCalled { type_name, .. } => format!(
                "the drop hook of '{}' cannot be called by name: it runs where the value is dropped, and the value would be dropped again",
                type_name
            ),
            TypeError::TakeApartWithDropHook { type_name, .. } => format!(
                "cannot take apart a value of '{}': '{}' has a drop hook, which runs on the whole value, so its parts cannot be moved out",
                type_name, type_name
            ),
            TypeError::MissingOperatorFunction { message, .. } => message.clone(),
            TypeError::UncallableExtension { message, .. } => message.clone(),
            TypeError::InvalidTypeParameterName { message, .. } => message.clone(),
            TypeError::BuiltinNameDeclared { name, .. } => {
                format!("a top-level declaration named '{}' would hide the built-in '{}'", name, name)
            }
            TypeError::DuplicateSymbol { name, .. } => {
                format!("duplicate symbol declaration '{}' in the same scope", name)
            }
            TypeError::DuplicateOverload {
                declared,
                earlier,
                constructor,
                ..
            } => format!(
                "duplicate declaration '{}': '{}'{} is already declared, and overloads must differ in their parameter types",
                declared,
                earlier,
                if *constructor {
                    ", the struct's constructor,"
                } else {
                    ""
                }
            ),
            TypeError::MoreVisibleThanStruct { name, .. } => format!(
                "function '{}' is visible to other files, but the struct '{}' of this file is private: a function named like a struct overloads its constructor, so it cannot be more visible than the struct",
                name, name
            ),
            TypeError::AmbiguousOverload { name, .. } => format!(
                "ambiguous use of '{}': several functions of that name fit, and none is more specific than the others",
                name
            ),
            TypeError::NoMatchingOverload { name, count, .. } => format!(
                "none of the {} overloads of '{}' accepts these arguments",
                count, name
            ),
            TypeError::MissingReturnType { function_name, .. } => {
                format!(
                    "exported function '{}' must declare an explicit return type",
                    function_name
                )
            }
            TypeError::AmbiguousImport { name, modules, .. } => {
                // Sorted: which import comes first is not part of the meaning ("Reordering
                // imports changes only the key", `build-cache`).
                let mut modules: Vec<String> =
                    modules.iter().map(|m| format!("'/{}'", m)).collect();
                modules.sort();
                format!(
                    "'{}' is exported by more than one import ({}); remove one of the imports or rename the symbol",
                    name,
                    modules.join(", ")
                )
            }
            TypeError::CannotInferType { message, .. } => message.clone(),
            TypeError::MemberOfUnimportedType {
                type_name, module, ..
            } => format!(
                "'{}' is defined in module '{}', which this file does not import; add 'import /{}' to use the members of '{}'",
                type_name, module, module, type_name
            ),
            TypeError::BreakOutsideLoop { keyword, .. } => format!(
                "'{}' is only allowed inside a loop, and cannot leave a closure",
                keyword
            ),
            TypeError::InvalidMarkerDeclaration {
                marker,
                type_name,
                member,
                member_type,
                ..
            } => format!(
                "'{}' cannot be '{}': its {} has type '{}', which is not '{}'",
                type_name,
                marker.as_str(),
                member,
                member_type,
                marker.as_str()
            ),
            TypeError::NotCloneable { ty, .. } => {
                format!("'{}' is not 'Clone', so it cannot be cloned", ty)
            }
            TypeError::CannotMoveOut {
                source,
                ty,
                unbox: Some(_),
                ..
            } => format!(
                "cannot move out of {}: its type '{}' is not 'Copy', so it cannot be copied out of the box",
                source, ty
            ),
            TypeError::CannotMoveOut {
                source,
                ty,
                captured: true,
                ..
            } => format!(
                "cannot move out of {}: its type '{}' is not 'Copy', so it cannot be copied out of the closure",
                source, ty
            ),
            TypeError::CannotMoveOut {
                source,
                ty,
                borrow: None,
                ..
            } => format!(
                "cannot move out of {}: its type '{}' is not 'Copy', so it cannot be copied out of the borrow",
                source, ty
            ),
            TypeError::CannotMoveOut { source, ty, .. } => format!(
                "cannot move out of {}: its type '{}' is not 'Copy', and a move takes a whole value",
                source, ty
            ),
            TypeError::ConsumingCompoundTarget {
                source,
                function,
                operator,
                ..
            } => format!(
                "cannot use '{}=' on {}: the consuming '{}' would move it out, and only a whole variable can be moved and assigned back",
                operator, source, function
            ),
            TypeError::NotAReference { ty, .. } => format!(
                "cannot write through a value of type '{}': '*' needs a reference or a 'Heap'",
                ty
            ),
            TypeError::WrongTypeArgumentCount {
                owner,
                expected,
                found,
                ..
            } => format!(
                "{} takes {} type argument{}, but {} {} given",
                owner,
                expected,
                if *expected == 1 { "" } else { "s" },
                found,
                if *found == 1 { "was" } else { "were" }
            ),
            TypeError::UnsatisfiedBound {
                argument,
                parameter,
                bound,
                owner,
                ..
            } => format!(
                "type argument '{}' of {} does not satisfy the bound '{} : {}': '{}' is not '{}'",
                argument,
                owner,
                parameter,
                bound.as_str(),
                argument,
                bound.as_str()
            ),
            TypeError::UnsatisfiedTypeBound {
                argument,
                parameter,
                bound,
                owner,
                ..
            } => {
                let bound_text = bound.to_string();
                let article = if bound_text.starts_with(['A', 'E', 'I', 'O', 'U']) {
                    "an"
                } else {
                    "a"
                };
                format!(
                    "type argument '{}' of {} does not satisfy the bound '{} : {}': '{}' is not {} '{}'",
                    argument, owner, parameter, bound_text, argument, article, bound_text
                )
            }
            TypeError::VarianceConflict {
                parameter,
                declared,
                position,
                ty,
                ..
            } => format!(
                "type parameter '{}' is declared as '{}' but occurs in '{}' position in type '{}'",
                parameter, declared, position, ty
            ),
            TypeError::TypeArgumentNotAnObject {
                argument, owner, ..
            } => format!(
                "type argument '{}' of {} is not an object: a type argument of a class or an interface has a word form",
                argument, owner
            ),
            TypeError::BorrowInTypeArgument {
                argument, owner, ..
            } => format!(
                "type argument '{}' of {} contains a borrow, but type arguments must be borrow-free",
                argument, owner
            ),
            TypeError::InfinitelySizedType { type_name, .. } => format!(
                "'{}' has an infinite size: it contains itself by value",
                type_name
            ),
            TypeError::PolymorphicRecursion { message, .. } => {
                format!("polymorphic recursion: {}", message)
            }
            TypeError::CannotCaptureByValue {
                name,
                refusal: CaptureRefusal::Variable,
                ..
            } => format!("cannot capture the variable '{}' by value", name),
            TypeError::CannotCaptureByValue { name, .. } => {
                format!("cannot move '{}' into the closure", name)
            }
            TypeError::ArgumentDoesNotOutliveComposable { what, owner, .. } => {
                format!("{} may not outlive {}", what, owner)
            }
            TypeError::NotAThrowable {
                found,
                is_catch: true,
                erased: true,
                ..
            } => format!(
                "cannot catch '{}': type parameters and generic type arguments are erased at runtime",
                found
            ),
            TypeError::NotAThrowable {
                found,
                nullable_throwable: true,
                is_catch,
                ..
            } => {
                if *is_catch {
                    format!(
                        "cannot catch nullable type '{}': expected a non-null subtype of 'Throwable'",
                        found
                    )
                } else {
                    format!(
                        "cannot throw value of nullable type '{}': expected a non-null subtype of 'Throwable'",
                        found
                    )
                }
            }
            TypeError::NotAThrowable {
                found, is_catch, ..
            } => {
                // If the user declared their own `Throwable` outside `/prism/core/exceptions`,
                // qualify both sides so the message does not read like `Throwable` vs `Throwable`.
                let fake_throwable = match found {
                    Type::Class { id, .. }
                    | Type::Interface { id, .. }
                    | Type::Struct { id, .. }
                    | Type::Enum { id, .. }
                    | Type::EnumClass(id)
                        if id.name == "Throwable" && id.module != "prism/core/exceptions" =>
                    {
                        Some(format!("{}::{}", id.module, id.name))
                    }
                    _ => None,
                };
                let action = if *is_catch {
                    "cannot catch type"
                } else {
                    "cannot throw value of type"
                };
                if let Some(qualified) = fake_throwable {
                    format!(
                        "{} '{}': expected a subtype of '/prism/core/exceptions::Throwable'",
                        action, qualified
                    )
                } else {
                    format!(
                        "{} '{}': expected a subtype of 'Throwable'",
                        action, found
                    )
                }
            }
            TypeError::OwningLambdaCapturesReference { name, .. } => {
                format!("an owning lambda cannot capture the reference '{}'", name)
            }
        }
    }
}

impl fmt::Display for TypeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "error[{}]: {}", self.code(), self.message())
    }
}

impl std::error::Error for TypeError {}

impl TypeError {
    /// The help of [`TypeError::MissingFunctionValueReceiver`]: the two ways to pass the
    /// receiver, with a variable named after its type.
    pub fn missing_function_value_receiver_help(&self) -> Option<String> {
        let TypeError::MissingFunctionValueReceiver {
            callee,
            receiver,
            mutable,
            ..
        } = self
        else {
            return None;
        };
        let mut variable: String = receiver
            .to_string()
            .chars()
            .take_while(|c| c.is_alphanumeric())
            .collect();
        if variable.is_empty() {
            variable = "receiver".to_string();
        }
        if let Some(first) = variable.get_mut(..1) {
            first.make_ascii_lowercase();
        }
        Some(format!(
            "pass one, as in '{}({}{})' or '{}.{}()'",
            callee,
            if *mutable { "&mut " } else { "" },
            variable,
            variable,
            callee
        ))
    }
}
