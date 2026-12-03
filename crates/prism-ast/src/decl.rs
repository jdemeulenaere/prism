//! Declarations in Prism AST.

use crate::expr::Expr;
use crate::span::Span;
use crate::statement::Block;
use crate::types::{Type, TypeKind};
use std::fmt;

/// Declaration visibility modifier.
///
/// Single-file compilation unit invariant: default visibility is `private`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Visibility {
    /// Accessible only within the declaring source file (default when no keyword is provided).
    #[default]
    Private,
    /// Accessible to any file in the same package directory (`package`).
    Package,
    /// Accessible to any file of the same origin (`internal`): the whole workspace for a
    /// workspace file's declaration, the whole bundled library for a library file's (D14 of
    /// `packages-and-imports`).
    Internal,
    /// Accessible across any package via imports (`public`).
    Public,
    /// A member visible in the bodies of its class and of its subclasses (`protected`, D5 of
    /// `interfaces-and-inheritance`). Only members and constructors are protected.
    Protected,
}

impl Visibility {
    pub fn as_str(&self) -> &'static str {
        match self {
            Visibility::Private => "private",
            Visibility::Package => "package",
            Visibility::Internal => "internal",
            Visibility::Public => "public",
            Visibility::Protected => "protected",
        }
    }
}

impl fmt::Display for Visibility {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.as_str())
    }
}

/// Package declaration at the top of a file (e.g. `package demo.math`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PackageDecl {
    pub path: Vec<String>,
    pub span: Span,
}

impl PackageDecl {
    pub fn package_string(&self) -> String {
        self.path.join(".")
    }
}

/// Import declaration (e.g. `import /core/fmt` or `import doo`): one file. A grouped import
/// line (`import /core/{fmt, io}`) is one declaration per name (D2 of `grouped-imports`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ImportDecl {
    /// True if anchored to workspace root (`/`), e.g. `/core/fmt`.
    pub is_root: bool,
    /// The import path components, e.g. `["core", "fmt"]` or `["doo"]`.
    pub path: Vec<String>,
    /// The import line, or the name in a group.
    pub span: Span,
    /// The grouped import line this import was written in, from `import` to `}`; `None` for
    /// an import written on a line of its own. Only the formatter reads it.
    pub group: Option<Span>,
}

impl ImportDecl {
    pub fn path_string(&self) -> String {
        if self.is_root {
            format!("/{}", self.path.join("/"))
        } else {
            self.path.join("/")
        }
    }
}

/// The modifier written before a parameter of an `inline fun` (`shared-function-values` D4):
/// `noinline` or `crossinline`. Neither is part of a function type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum InlineModifier {
    #[default]
    None,
    /// `noinline`: an ordinary function parameter of an `inline fun` that may be kept.
    Noinline,
    /// `crossinline`: a function parameter of an `inline fun` that may also be called from a
    /// lambda or object expression; for representation it is an ordinary parameter.
    Crossinline,
}

impl InlineModifier {
    /// The modifier keyword as written, or `None` when no modifier is written.
    pub fn as_str(self) -> Option<&'static str> {
        match self {
            InlineModifier::None => None,
            InlineModifier::Noinline => Some("noinline"),
            InlineModifier::Crossinline => Some("crossinline"),
        }
    }
}

/// A function parameter.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Param {
    /// The annotations written before the parameter (`@Suppress("UNUSED_PARAMETER") x: Int`),
    /// in order.
    pub annotations: Vec<Annotation>,
    pub name: String,
    pub ty: Type,
    /// The `noinline` or `crossinline` modifier before a parameter of an `inline fun` (D4 of
    /// `shared-function-values`).
    pub inline_modifier: InlineModifier,
    pub default_value: Option<Expr>,
    /// Whether the parameter is written `vararg name: E` (D1 of `vararg`): its type `ty` is the
    /// element type, and the body sees a `List<E>`.
    pub is_vararg: bool,
    pub span: Span,
}

/// A function body: either a block `{ ... }` or single expression `= expr`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum FunctionBody {
    Block(Block),
    Expr(Expr),
}

/// How an extension function receives its receiver, written as a modifier before `fun`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ReceiverMode {
    /// `fun T.name()`: the receiver is borrowed shared, and `this` is a `&T`.
    #[default]
    Shared,
    /// `mut fun T.name()`: the receiver is borrowed mutably, and `this` is a `&mut T`.
    Mutable,
    /// `consuming fun T.name()`: the receiver is moved in, and `this` is a `T`.
    Consuming,
}

impl ReceiverMode {
    /// The modifier written before `fun`, empty for the shared mode.
    pub fn as_str(self) -> &'static str {
        match self {
            ReceiverMode::Shared => "",
            ReceiverMode::Mutable => "mut",
            ReceiverMode::Consuming => "consuming",
        }
    }
}

/// The receiver of an extension function (`User` and its mode in `mut fun User.rename()`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Receiver {
    pub ty: Type,
    pub mode: ReceiverMode,
    pub span: Span,
}

/// The context parameter of a function, `scope: RowScope` in
/// `context(scope: RowScope) fun Modifier.weight()`: the function is callable only where a
/// candidate of that type is in context, and `name` is a shared borrow of it in the body.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ContextParameter {
    pub name: String,
    pub ty: Type,
    /// From `context` to the closing `)`.
    pub span: Span,
}

/// A type parameter of a function, struct, enum, class or interface (`T` or `T : Copy` in
/// `fun <T : Copy> f()`, `out T : Entity` in `class Box<out T : Entity>`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TypeParameter {
    pub name: String,
    /// `out` or `in` before the name, written only on a class's or an interface's type
    /// parameter (D1 of `generic-classes`).
    pub variance: Variance,
    /// The marker bounding the parameter (`: Copy` or `: Clone`); only function type parameters
    /// may have one.
    pub bound: Option<TypeMarker>,
    /// The type bounding the parameter (`: Entity`, `: Comparable<T>`), on a function's, a
    /// class's or an interface's type parameter. A parameter has at most one bound, so this
    /// and [`Self::bound`] are never both set.
    pub upper_bound: Option<crate::types::Type>,
    pub span: Span,
}

/// The variance a class's or an interface's type parameter declares (D8 of `generic-classes`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, PartialOrd, Ord)]
pub enum Variance {
    #[default]
    Invariant,
    /// `out T`: `C<A>` is a `C<B>` when `A` is a `B`.
    Out,
    /// `in T`: `C<A>` is a `C<B>` when `B` is an `A`.
    In,
}

impl Variance {
    /// The word written before the parameter, if any.
    pub fn keyword(self) -> Option<&'static str> {
        match self {
            Variance::Invariant => None,
            Variance::Out => Some("out"),
            Variance::In => Some("in"),
        }
    }
}

/// What a library-only modifier says the compiler provides for a body-less declaration (D5,
/// D6 and D12 of `standard-library`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LibraryKind {
    /// `intrinsic`: calls are typed by the declaration and lowered by the compiler.
    Intrinsic,
    /// `external`: a runtime entry point, called by the C symbol equal to the name.
    External,
}

impl LibraryKind {
    /// The modifier as written.
    pub fn as_str(self) -> &'static str {
        match self {
            LibraryKind::Intrinsic => "intrinsic",
            LibraryKind::External => "external",
        }
    }
}

/// An `external` or `intrinsic` modifier, with its span, where diagnostics about it point.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LibraryModifier {
    pub kind: LibraryKind,
    pub span: Span,
}

/// An annotation in Kotlin's syntax (D4 and D5 of `kotlin-spellings`): `@Composable`,
/// `@Suppress("unused")`, `@file:JvmName("Utils")`. The tree keeps every annotation where it
/// is written, for the formatter; what one means is decided by its name alone
/// ([`COMPOSABLE_ANNOTATION`], [`is_library_annotation`], [`is_ignored_annotation`]).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Annotation {
    /// The use-site target written before the name (`file` in `@file:JvmName`).
    pub target: Option<String>,
    /// The name after `@`, or after the target's `:`.
    pub name: String,
    /// The text between the parentheses of the argument list, exactly as written; `None`
    /// without a list. It is kept, not parsed: no annotation that takes arguments means
    /// anything to the compiler yet.
    pub arguments: Option<String>,
    /// The span of the whole annotation, from `@` to the name or the closing `)`.
    pub span: Span,
}

impl Annotation {
    /// An annotation of the name `name` alone, as the compiler's own annotations are written.
    pub fn named(name: impl Into<String>, span: Span) -> Self {
        Self {
            target: None,
            name: name.into(),
            arguments: None,
            span,
        }
    }
}

impl fmt::Display for Annotation {
    /// The annotation as written.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "@")?;
        if let Some(target) = &self.target {
            write!(f, "{}:", target)?;
        }
        write!(f, "{}", self.name)?;
        match &self.arguments {
            Some(arguments) => write!(f, "({})", arguments),
            None => Ok(()),
        }
    }
}

/// `@Composable`: Kotlin's spelling of the `compose` modifier (D1 of `kotlin-spellings`). The
/// parser turns it into the `is_compose` flag of what it marks, which is all the later stages
/// read; the annotation stays in the tree so that the formatter prints the spelling written.
pub const COMPOSABLE_ANNOTATION: &str = "Composable";

/// `@Weak`: marks a nullable class or interface property or local binding whose reference does not
/// keep its target alive (`weak-references` D1, D5). Accepted in every file (not library-only).
pub const WEAK_ANNOTATION: &str = "Weak";

/// `@ExplicitGroupsComposable`: a composable of the library that starts no group of its own
/// (D5 of `compose-library-in-prism`).
pub const EXPLICIT_GROUPS_ANNOTATION: &str = "ExplicitGroupsComposable";

/// `@Keeper`: a struct of the library whose values hold the borrows of the arguments of the
/// calls that make or change them (D6 of `compose-library-in-prism`, D12 of
/// `composable-arguments-outlive`).
pub const KEEPER_ANNOTATION: &str = "Keeper";

/// `@DrivesComposition`: a function of the library that runs composition passes, which no
/// composable context may call (D6 of `compose-library-in-prism`).
pub const DRIVES_COMPOSITION_ANNOTATION: &str = "DrivesComposition";

/// `@Embedded`: a struct field of the library whose type a borrow of the struct converts to,
/// and whose type's members a lookup on the struct falls back to (D7 of `library-state`).
pub const EMBEDDED_ANNOTATION: &str = "Embedded";

/// `@TrackCaller`: a function, external or property of the library that receives its call's
/// location and reports its run-time errors there, Rust's `#[track_caller]` (D6 of
/// `library-state`).
pub const TRACK_CALLER_ANNOTATION: &str = "TrackCaller";

/// `@ObservableRead`: a property of the library whose getter lends a value that stays valid
/// until the compositions that read it have recomposed, so its result is durable for
/// composables (D13 of `library-state`).
pub const OBSERVABLE_READ_ANNOTATION: &str = "ObservableRead";

/// `@IterationList`: a member function of a final class of the library, without parameters,
/// returning the `ArrayList` that holds the class's elements: a `for` loop over an object of
/// the class walks that list in place of the class's iterator (`state-objects` D11).
pub const ITERATION_LIST_ANNOTATION: &str = "IterationList";

/// `@Asserts`: a function of the library whose return proves its first argument: a `Boolean`
/// that is true (`require`), or a nullable that is not `null` (`requireNotNull`), which
/// smart casts follow (D11 of `smart-casts`).
pub const ASSERTS_ANNOTATION: &str = "Asserts";

/// `@TrueForNull`: a function of the library that returns `true` whenever its first argument
/// is `null` (`isNullOrEmpty`), so that the argument is not `null` where it returned `false`
/// (D11 of `smart-casts`).
pub const TRUE_FOR_NULL_ANNOTATION: &str = "TrueForNull";

/// `@UnsafeVariance`: on a type in a member's declaration, exempts the type from the variance
/// check of the class's `out` and `in` parameters, as in Kotlin (D8 of `generic-classes`).
pub const UNSAFE_VARIANCE_ANNOTATION: &str = "UnsafeVariance";

/// Whether `annotations` hold one named `name`.
pub fn has_annotation(annotations: &[Annotation], name: &str) -> bool {
    annotations.iter().any(|annotation| annotation.name == name)
}

/// Whether `name` is one of the annotations only the bundled library may write, each with a
/// meaning to the compiler, no argument and a fixed place: before a top-level declaration or a
/// struct field (D8 of `kotlin-spellings`).
pub fn is_library_annotation(name: &str) -> bool {
    matches!(
        name,
        EXPLICIT_GROUPS_ANNOTATION
            | KEEPER_ANNOTATION
            | DRIVES_COMPOSITION_ANNOTATION
            | EMBEDDED_ANNOTATION
            | TRACK_CALLER_ANNOTATION
            | OBSERVABLE_READ_ANNOTATION
            | ITERATION_LIST_ANNOTATION
            | ASSERTS_ANNOTATION
            | TRUE_FOR_NULL_ANNOTATION
    )
}

/// The annotations Kotlin code carries that have no effect in Prism, besides the `@Jvm...`
/// family (D8 of `kotlin-spellings`).
pub const IGNORED_ANNOTATIONS: &[&str] = &[
    "OptIn",
    "Stable",
    "Immutable",
    "Preview",
    "Suppress",
    "Deprecated",
];

/// Whether `name` is an annotation every file may write and the compiler ignores, whatever
/// its arguments, its target and its place: one of [`IGNORED_ANNOTATIONS`], or `Jvm` followed
/// by a capitalized word (`JvmInline`, `JvmStatic`, `JvmName`), a family that grows with
/// Kotlin and can mean nothing without a JVM.
pub fn is_ignored_annotation(name: &str) -> bool {
    IGNORED_ANNOTATIONS.contains(&name)
        || name
            .strip_prefix("Jvm")
            .and_then(|rest| rest.chars().next())
            .is_some_and(|first| first.is_ascii_uppercase())
}

/// Function declaration.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FunctionDecl {
    /// The annotations written before the declaration, in order.
    pub annotations: Vec<Annotation>,
    /// The context parameter written before the declaration's modifiers
    /// (`context(scope: RowScope) fun Modifier.weight()`), at most one.
    pub context: Option<Box<ContextParameter>>,
    pub visibility: Visibility,
    /// Native `compose` modifier (`compose fun`) per the first-class compose invariant.
    pub is_compose: bool,
    /// The `inline` modifier (`inline fun`): unmarked function-typed parameters are called and
    /// not kept, and lambdas given directly to them borrow their captures (`shared-function-values`
    /// D4, D5).
    pub is_inline: bool,
    /// The `operator` modifier (`operator fun Vector2.plus(other: Vector2)`): operator syntax may
    /// call the function (D1 of `operator-conventions`).
    pub is_operator: bool,
    /// The receiver of an extension function (`fun T.name()`), the only kind of method; `None`
    /// for a plain function.
    pub receiver: Option<Box<Receiver>>,
    pub name: String,
    pub type_parameters: Vec<TypeParameter>,
    pub params: Vec<Param>,
    pub return_type: Option<Type>,
    /// The body; `None` exactly when `library` is set (the parser rejects every other case).
    pub body: Option<FunctionBody>,
    /// The `external` or `intrinsic` modifier of a body-less library declaration.
    pub library: Option<LibraryModifier>,
    pub span: Span,
}

impl FunctionDecl {
    /// Whether it is annotated `@TrackCaller`.
    pub fn tracks_caller(&self) -> bool {
        has_annotation(&self.annotations, TRACK_CALLER_ANNOTATION)
    }

    /// Whether it is annotated `@IterationList` (`state-objects` D11).
    pub fn gives_iteration_list(&self) -> bool {
        has_annotation(&self.annotations, ITERATION_LIST_ANNOTATION)
    }

    /// Whether it is annotated `@DrivesComposition`.
    pub fn drives_composition(&self) -> bool {
        has_annotation(&self.annotations, DRIVES_COMPOSITION_ANNOTATION)
    }

    /// Whether it is annotated `@Asserts`.
    pub fn asserts(&self) -> bool {
        has_annotation(&self.annotations, ASSERTS_ANNOTATION)
    }

    /// Whether it is annotated `@TrueForNull`.
    pub fn is_true_for_null(&self) -> bool {
        has_annotation(&self.annotations, TRUE_FOR_NULL_ANNOTATION)
    }

    /// Whether it is annotated `@ExplicitGroupsComposable`.
    pub fn has_explicit_groups(&self) -> bool {
        has_annotation(&self.annotations, EXPLICIT_GROUPS_ANNOTATION)
    }

    /// Whether the declaration is `intrinsic`.
    pub fn is_intrinsic(&self) -> bool {
        matches!(
            self.library,
            Some(LibraryModifier {
                kind: LibraryKind::Intrinsic,
                ..
            })
        )
    }

    /// Whether the declaration is `external`.
    pub fn is_external(&self) -> bool {
        matches!(
            self.library,
            Some(LibraryModifier {
                kind: LibraryKind::External,
                ..
            })
        )
    }
}

/// Struct field declaration.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StructField {
    /// The annotations written before the field (`@Embedded`), in order: only the bundled
    /// library may write them.
    pub annotations: Vec<Annotation>,
    /// The field's visibility modifier as written (`private val id: Int`), `None` when it has
    /// none: an unmarked field is visible wherever its struct is (D1 of `field-visibility`).
    pub visibility: Option<Visibility>,
    pub is_var: bool, // true for `var`, false for `val`
    pub name: String,
    pub ty: Type,
    /// The default value written after the type (`val count: Int = 0`), which a construction
    /// omitting the field evaluates (D1 of `struct-field-defaults`).
    pub default: Option<Expr>,
    /// The field from its modifiers to its type, or to its default when it has one.
    pub span: Span,
}

impl StructField {
    /// Whether it is annotated `@Embedded`.
    pub fn is_embedded(&self) -> bool {
        has_annotation(&self.annotations, EMBEDDED_ANNOTATION)
    }
}

/// The marker written after a struct or enum's name (`struct Point : Copy`): how its values may
/// be duplicated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TypeMarker {
    /// Duplicated implicitly by a bitwise copy. Implies `Clone`.
    Copy,
    /// Duplicated only by an explicit `.clone()`.
    Clone,
}

impl TypeMarker {
    pub fn as_str(self) -> &'static str {
        match self {
            TypeMarker::Copy => "Copy",
            TypeMarker::Clone => "Clone",
        }
    }
}

/// Struct declaration.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StructDecl {
    /// The annotations written before the declaration, in order.
    pub annotations: Vec<Annotation>,
    pub visibility: Visibility,
    pub name: String,
    /// The span of the name, where diagnostics about the declaration as a whole point.
    pub name_span: Span,
    pub type_parameters: Vec<TypeParameter>,
    pub marker: Option<TypeMarker>,
    pub fields: Vec<StructField>,
    pub span: Span,
}

impl StructDecl {
    /// Whether it is annotated `@Keeper`.
    pub fn is_keeper(&self) -> bool {
        has_annotation(&self.annotations, KEEPER_ANNOTATION)
    }
}

/// Enum variant payload.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EnumVariant {
    pub name: String,
    pub fields: Vec<Type>,
    pub span: Span,
}

/// Enum / Algebraic Data Type declaration.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EnumDecl {
    /// The annotations written before the declaration, in order.
    pub annotations: Vec<Annotation>,
    pub visibility: Visibility,
    pub name: String,
    /// The span of the name, where diagnostics about the declaration as a whole point.
    pub name_span: Span,
    pub type_parameters: Vec<TypeParameter>,
    pub marker: Option<TypeMarker>,
    pub variants: Vec<EnumVariant>,
    pub span: Span,
    /// The enum class this enum stands for, as written (D9 of `data-enum-sealed`): its values
    /// are then ordinals with a word form, and its members are the declarations that follow it
    /// ([`crate::ClassDecl::enum_class_declarations`]). `None` for a Prism enum.
    pub class_form: Option<Box<crate::class::ClassDecl>>,
}

impl EnumDecl {
    /// Whether the enum is a Kotlin enum class.
    pub fn is_class(&self) -> bool {
        self.class_form.is_some()
    }

    /// The enum's name qualified by the package of its file, as Kotlin prints it in messages
    /// (`probe.Plain`; `Plain` in a file without a package).
    pub fn qualified_name(&self, package: Option<&PackageDecl>) -> String {
        match package {
            Some(package) if !package.path.is_empty() => {
                format!("{}.{}", package.package_string(), self.name)
            }
            _ => self.name.clone(),
        }
    }
}

/// Top-level variable declaration. It is always a read-only `val`: a top-level `var` is rejected
/// by the parser, because top-level state is immutable.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TopLevelVarDecl {
    /// The annotations written before the declaration, in order.
    pub annotations: Vec<Annotation>,
    pub visibility: Visibility,
    /// Whether it is declared `const val`: its initializer is a constant expression (D9 of
    /// `kotlin-spellings`).
    pub is_const: bool,
    pub name: String,
    pub ty: Option<Type>,
    pub initializer: Expr,
    pub span: Span,
}

/// An extension property: `intrinsic val <T> List<T>.size: Int` of the bundled library, typed
/// by its declaration and lowered by the compiler (D6 of `standard-library`), or a property
/// with a getter, `val Int.dp: Dp get() = Dp(this)`, in any file (D5 of
/// `core-library-in-prism`), writable when declared `var` with a setter after its getter (D1 of
/// `writable-extension-properties`). Both are read without parentheses.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ExtensionPropertyDecl {
    /// The annotations written before the declaration, in order.
    pub annotations: Vec<Annotation>,
    pub visibility: Visibility,
    /// The `intrinsic` modifier; `None` for a property with a getter.
    pub library: Option<LibraryModifier>,
    pub type_parameters: Vec<TypeParameter>,
    /// The receiver type (`List<T>`).
    pub receiver: Type,
    pub name: String,
    pub ty: Type,
    /// Whether it is declared `var`, which can also be assigned: an `intrinsic var` (D4 of
    /// `state-handles`), or a property with a setter (D1 of `writable-extension-properties`).
    pub writable: bool,
    /// The getter, `get() = expression` or `get() { ... }`; `None` exactly for an intrinsic
    /// property.
    pub getter: Option<Getter>,
    /// The setter, `set(value) { ... }` or `set(value) = expression`; present exactly for a
    /// `var` property that is not intrinsic.
    pub setter: Option<Box<Setter>>,
    pub span: Span,
}

/// What the name of a setter's function adds to its property's name (D8 of
/// `writable-extension-properties`): `count#set`, which no source can name.
pub const SETTER_SUFFIX: &str = "#set";

/// The setter of a writable extension property: its parameter's name, the parameter's type
/// when written (`set(value: T)`), its body, and its span, from the `set` keyword to the end of
/// the body.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Setter {
    /// The annotations written before `set`, in order.
    pub annotations: Vec<Annotation>,
    pub parameter: String,
    pub parameter_span: Span,
    pub parameter_type: Option<Type>,
    pub body: FunctionBody,
    pub span: Span,
}

/// The getter of an extension property: its body, an expression or a block, and the span of
/// its `get` keyword.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Getter {
    /// The annotations written before `get`, in order.
    pub annotations: Vec<Annotation>,
    /// Whether the getter is composable, marked `@Composable get()`: a read of the property is
    /// then a composable call (D7 of `kotlin-spellings`).
    pub is_compose: bool,
    pub body: FunctionBody,
    pub span: Span,
}

impl ExtensionPropertyDecl {
    /// Whether it is annotated `@TrackCaller`.
    pub fn tracks_caller(&self) -> bool {
        has_annotation(&self.annotations, TRACK_CALLER_ANNOTATION)
    }

    /// The annotations of the property its getter (`getter`) or setter carries: `@TrackCaller`
    /// for both, `@ObservableRead` for the getter (D6 and D13 of `library-state`).
    fn accessor_annotations(&self, getter: bool) -> Vec<Annotation> {
        self.annotations
            .iter()
            .filter(|annotation| {
                annotation.name == TRACK_CALLER_ANNOTATION
                    || (getter && annotation.name == OBSERVABLE_READ_ANNOTATION)
            })
            .cloned()
            .collect()
    }

    /// Whether it is annotated `@ObservableRead`.
    pub fn is_observable_read(&self) -> bool {
        has_annotation(&self.annotations, OBSERVABLE_READ_ANNOTATION)
    }

    /// `var` for a writable property, `val` otherwise.
    pub fn keyword(&self) -> &'static str {
        if self.writable {
            "var"
        } else {
            "val"
        }
    }

    /// Whether the property is `intrinsic`.
    pub fn is_intrinsic(&self) -> bool {
        self.library.is_some()
    }

    /// The getter as the extension function it is checked and compiled as (D6 of
    /// `core-library-in-prism`): a function named like the property, with a shared receiver of
    /// the receiver type, the property's type parameters, no parameters and the property's
    /// type as its result, spanning the whole declaration. `None` for an intrinsic property.
    pub fn getter_function(&self) -> Option<FunctionDecl> {
        let getter = self.getter.as_ref()?;
        Some(FunctionDecl {
            annotations: self.accessor_annotations(true),
            context: None,
            visibility: self.visibility,
            is_compose: getter.is_compose,
            is_inline: false,
            is_operator: false,
            receiver: Some(Box::new(Receiver {
                ty: self.receiver.clone(),
                mode: ReceiverMode::Shared,
                span: self.receiver.span,
            })),
            name: self.name.clone(),
            type_parameters: self.type_parameters.clone(),
            params: Vec::new(),
            return_type: Some(self.ty.clone()),
            body: Some(getter.body.clone()),
            library: None,
            span: self.span,
        })
    }

    /// The type a setter's parameter has (D2 of `writable-extension-properties`): the
    /// property's type, or `T` for a property of type `&T`, whose setter replaces the value.
    pub fn setter_parameter_type(&self) -> Type {
        match &self.ty.kind {
            TypeKind::Reference {
                mutable: false,
                inner,
            } => (**inner).clone(),
            _ => self.ty.clone(),
        }
    }

    /// The setter as the extension function it is checked and compiled as (D3 and D8 of
    /// `writable-extension-properties`): a function named like the property with
    /// [`SETTER_SUFFIX`], with a shared receiver of the receiver type, the property's type
    /// parameters, one parameter of [`Self::setter_parameter_type`] and a `Unit` result,
    /// spanning the setter. `None` for a property without a setter.
    pub fn setter_function(&self) -> Option<FunctionDecl> {
        let setter = self.setter.as_ref()?;
        let mut parameter_type = self.setter_parameter_type();
        parameter_type.span = setter.parameter_span;
        Some(FunctionDecl {
            annotations: self.accessor_annotations(false),
            context: None,
            visibility: self.visibility,
            is_compose: false,
            is_inline: false,
            is_operator: false,
            receiver: Some(Box::new(Receiver {
                ty: self.receiver.clone(),
                mode: ReceiverMode::Shared,
                span: self.receiver.span,
            })),
            name: format!("{}{}", self.name, SETTER_SUFFIX),
            type_parameters: self.type_parameters.clone(),
            params: vec![Param {
                annotations: Vec::new(),
                name: setter.parameter.clone(),
                ty: parameter_type,
                inline_modifier: InlineModifier::None,
                default_value: None,
                is_vararg: false,
                span: setter.parameter_span,
            }],
            return_type: Some(Type::unit(setter.span)),
            body: Some(setter.body.clone()),
            library: None,
            span: setter.span,
        })
    }
}

/// Top-level declarations in a Prism file.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Declaration {
    Function(FunctionDecl),
    Struct(StructDecl),
    Enum(EnumDecl),
    Var(TopLevelVarDecl),
    ExtensionProperty(ExtensionPropertyDecl),
    Class(crate::class::ClassDecl),
}

impl Declaration {
    pub fn visibility(&self) -> Visibility {
        match self {
            Declaration::Function(f) => f.visibility,
            Declaration::Struct(s) => s.visibility,
            Declaration::Enum(e) => e.visibility,
            Declaration::Var(v) => v.visibility,
            Declaration::ExtensionProperty(p) => p.visibility,
            Declaration::Class(c) => c.visibility,
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Declaration::Function(f) => &f.name,
            Declaration::Struct(s) => &s.name,
            Declaration::Enum(e) => &e.name,
            Declaration::Var(v) => &v.name,
            Declaration::ExtensionProperty(p) => &p.name,
            Declaration::Class(c) => &c.name,
        }
    }

    pub fn span(&self) -> Span {
        match self {
            Declaration::Function(f) => f.span,
            Declaration::Struct(s) => s.span,
            Declaration::Enum(e) => e.span,
            Declaration::Var(v) => v.span,
            Declaration::ExtensionProperty(p) => p.span,
            Declaration::Class(c) => c.span,
        }
    }

    /// The annotations written before the declaration.
    pub fn annotations(&self) -> &[Annotation] {
        match self {
            Declaration::Function(f) => &f.annotations,
            Declaration::Struct(s) => &s.annotations,
            Declaration::Enum(e) => &e.annotations,
            Declaration::Var(v) => &v.annotations,
            Declaration::ExtensionProperty(p) => &p.annotations,
            Declaration::Class(c) => &c.annotations,
        }
    }

    /// Mutable access to the annotations written before the declaration.
    pub fn annotations_mut(&mut self) -> &mut Vec<Annotation> {
        match self {
            Declaration::Function(f) => &mut f.annotations,
            Declaration::Struct(s) => &mut s.annotations,
            Declaration::Enum(e) => &mut e.annotations,
            Declaration::Var(v) => &mut v.annotations,
            Declaration::ExtensionProperty(p) => &mut p.annotations,
            Declaration::Class(c) => &mut c.annotations,
        }
    }

    /// The `external` or `intrinsic` modifier of a library declaration, if it has one.
    pub fn library_modifier(&self) -> Option<LibraryModifier> {
        match self {
            Declaration::Function(f) => f.library,
            Declaration::ExtensionProperty(p) => p.library,
            Declaration::Struct(_)
            | Declaration::Enum(_)
            | Declaration::Var(_)
            | Declaration::Class(_) => None,
        }
    }
}
