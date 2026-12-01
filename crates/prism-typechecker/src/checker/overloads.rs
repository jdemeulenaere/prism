//! Overload resolution: which function, extension or constructor a call of an overloaded
//! name means (the `type-system` spec, "Calls Choose by Shape, Then by Types").
//!
//! A name declared once never comes here. For a name that binds a set, the candidates of
//! every level are filtered by the call's shape (D3 of `overloads`), then each written
//! argument is checked exactly once, in source order, on one of three roads (D4): against
//! the parameter type that every candidate still in the running gives it; alone, with no
//! expected type, its type then filtering the candidates (D5); or, for a lambda and `null`,
//! after the choice. The first level with a candidate left gives the call its candidates
//! (D8), and the most specific of them is chosen (D6), a lambda's result deciding between
//! candidates that give it the same parameter types (D7).
//!
//! The chosen candidate is then called by the path every call takes (`call_with_type`,
//! `call_extension`, `construct_struct`), which finds the nodes built here in two side
//! tables instead of checking the arguments again: `preinferred_arguments` for an argument
//! typed alone, which is fitted there, and `finished_arguments` for one already checked
//! against its parameter type.
//!
//! Candidates are borrowed from the scopes and the extension tables, so they are listed
//! again after each argument is checked rather than cloned for every call: a call of a name
//! with `k` candidates clones the chosen one only.

use super::arguments::vararg_element;
use super::closures::ClosureReturn;
use super::extensions::{Extension, ExtensionLookup, ReceiverKey};
use super::ownership::{is_reference_parameter, Coercion, Site};
use super::{Origin, TypeChecker};
use crate::error::TypeError;
use crate::inference::Unknowns;
use crate::scope::{Symbol, SymbolKind, OWN_LEVEL};
use crate::types::{Type, TypeRelations};
use prism_ast::expr::{CallArg, Expr, ExprKind, Literal};
use prism_ast::Span;
use prism_typed_tree::{BuiltinFunction, ExpressionId};
use std::borrow::Cow;

/// How many candidates an error lists (D16 of `overloads`).
const LISTED_CANDIDATES: usize = 4;

/// What an overloaded call names: a bare name, or an extension of a receiver type.
#[derive(Debug, Clone, Copy)]
pub(super) enum Source<'a> {
    Name(&'a str),
    /// The extensions `name` of the type `reached`; only those declared `operator` for an
    /// operator use (`operators`), which no other function serves.
    Extension {
        reached: &'a Type,
        name: &'a str,
        operators: bool,
    },
    /// The constructors of a class named `name`, for `C(...)`, `this(...)`, a supertype call
    /// and `super(...)` (D5 of `class-constructors-and-overloads`), with `arguments` given for
    /// its type parameters when they are written: those a call may name where it is.
    Constructors {
        class: &'a crate::types::NominalId,
        name: &'a str,
        arguments: &'a [Type],
    },
}

impl Source<'_> {
    /// The name errors give the set: `area`, or `User.tag` as `E4012` writes an extension.
    fn display(&self) -> String {
        match self {
            Source::Name(name) | Source::Constructors { name, .. } => name.to_string(),
            Source::Extension { reached, name, .. } => format!("{}.{}", reached, name),
        }
    }

    fn name(&self) -> &str {
        match self {
            Source::Name(name)
            | Source::Extension { name, .. }
            | Source::Constructors { name, .. } => name,
        }
    }
}

/// One candidate of an overloaded call, borrowed from where it is declared.
struct Candidate<'a> {
    /// The level that declares it, in the order names resolve (D8 of `overloads`).
    level: u8,
    module: &'a str,
    /// Its signature as a function symbol: a function's or an extension's own, or one made
    /// of a struct's fields for its constructor.
    symbol: Cow<'a, Symbol>,
    /// The struct, for its constructor.
    constructor: Option<&'a Symbol>,
    /// The extension, with whether it is the file's own.
    extension: Option<(&'a Extension, bool)>,
    /// Whether the candidate is an extension declared on another instance of the receiver's
    /// type constructor (`Box<Int>.inc` for a `Box<String>`), which is part of its shape.
    other_receiver: bool,
}

impl Candidate<'_> {
    fn parts(&self) -> Parts<'_> {
        match &self.symbol.kind {
            SymbolKind::Function {
                fn_type: Type::Fn { params, .. },
                param_names,
                defaults,
                vararg,
                ..
            } => (params, param_names, defaults, *vararg),
            _ => (&[], &[], &[], None),
        }
    }

    fn is_generic(&self) -> bool {
        !self.symbol.type_parameters().is_empty()
    }
}

/// A candidate's parameter types, their names and defaults, and the index of its `vararg`
/// parameter.
type Parts<'a> = (
    &'a [Type],
    &'a [String],
    &'a [Option<prism_ast::DefaultInputs>],
    Option<usize>,
);

/// The candidate an overloaded call chose, owned.
pub(super) enum Chosen {
    Function {
        symbol: Symbol,
        own: bool,
    },
    Constructor(Symbol),
    Extension {
        extension: Box<Extension>,
        own: bool,
    },
}

/// The parameter a written argument fills: its index, and whether the argument is one of the
/// elements of that parameter, a `vararg`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Slot {
    parameter: usize,
    element: bool,
}

/// The type the parameter of `slot` gives its argument.
fn slot_type(params: &[Type], slot: Slot) -> &Type {
    let ty = &params[slot.parameter];
    if slot.element {
        vararg_element(ty)
    } else {
        ty
    }
}

/// An overloaded call whose candidate is chosen, until the call is built.
pub(super) struct OverloadedCall {
    /// The position of the chosen candidate among the candidates of the call's source.
    pub(super) index: usize,
    /// Whether the candidate was the only one of the call's shape: what it then refuses is
    /// reported with the list of the overloads.
    by_shape: bool,
    errors_before: usize,
}

/// The outcome of [`TypeChecker::resolve_overload`].
pub(super) enum Resolution {
    /// The name has at most one candidate: the call takes the path of a name declared once.
    NotOverloaded,
    Chosen(OverloadedCall),
    /// No candidate, or several: reported. Holds the nodes of the arguments checked.
    Failed(Vec<ExpressionId>),
}

/// Whether an argument is checked after the choice, taking part in it by its shape only: a
/// lambda, `null` (D4 of `overloads`) or an integer literal expression, which takes its type
/// from the parameter it meets (D3 of `numeric-tower`).
fn is_deferred(expr: &Expr) -> bool {
    matches!(
        expr.kind,
        ExprKind::Closure { .. } | ExprKind::Literal(Literal::Null)
    ) || super::numbers::is_integer_literal_expression(expr)
}

/// How much an integer literal prefers a parameter of type `ty` (D3 of `numeric-tower`, D6 of
/// `overloads`): an `Int` first, then a `Long`, then the narrower integers.
fn literal_preference(ty: &Type) -> u8 {
    match super::ownership::peel_references(ty) {
        Type::Nullable(inner) => literal_preference(inner),
        Type::Int => 0,
        Type::Long => 1,
        _ => 2,
    }
}

/// Whether the integer literal expression `expr` can be given for a parameter of type `ty`:
/// an integer type its value fits; for an expression of several literals, the type its
/// literals and operations give alone, or a `Long` for an `Int` (rule 4 of D3 of
/// `numeric-tower`); a type parameter; or a type that type is given to (`Any?`).
fn literal_fits(expr: &Expr, ty: &Type) -> bool {
    let ty = super::ownership::peel_references(ty);
    if ty.mentions_parameter() {
        // A type parameter, or its nullable, may stand for the literal's type; a constructor
        // around one never does (`Iterable<T>` beside `T` for `xs + 4`).
        let payload = match ty {
            Type::Nullable(inner) => inner.as_ref(),
            other => other,
        };
        return matches!(payload, Type::Parameter(_));
    }
    let single = super::numbers::single_literal_value(expr);
    let alone = match single {
        Some(value) => super::numbers::integer_literal_type(value, None),
        None => super::numbers::literal_expression_type(expr),
    };
    match (super::numbers::expected_integer(Some(ty)), single) {
        (Some(integer), Some(value)) => super::numbers::fits(value, integer),
        (Some(integer), None) => {
            *integer == alone || (*integer == Type::Long && alone == Type::Int)
        }
        (None, _) => alone.is_assignable_to(ty),
    }
}

/// The function type a lambda passed for a parameter of type `ty` is checked against: `ty`
/// through a `?` and a reference.
fn function_type_of(ty: &Type) -> Option<&Type> {
    match ty {
        Type::Fn { .. } => Some(ty),
        Type::Nullable(inner) | Type::Reference { inner, .. } => function_type_of(inner),
        _ => None,
    }
}

/// Binds the written arguments `args` of a call to the parameters of `symbol`, a function
/// symbol, without checking any (D3 of `overloads`): for each argument, the parameter it
/// fills, or the first reason the function cannot be called this way. It mirrors the binding
/// of [`TypeChecker::check_call_arguments`], which reports the same call for a name declared
/// once.
fn bind_arguments(
    names: &[String],
    defaults: &[Option<prism_ast::DefaultInputs>],
    vararg: Option<usize>,
    count: usize,
    args: &[CallArg],
) -> Result<Vec<Slot>, String> {
    let describe = |index: usize| match names.get(index) {
        Some(name) if !name.is_empty() => format!("'{}'", name),
        _ => format!("parameter {}", index + 1),
    };
    let mut assigned = vec![false; count];
    let mut slots = Vec::with_capacity(args.len());
    let mut positional = 0;
    let (mut elements, mut spreads) = (0, 0);
    for arg in args {
        let slot = if arg.is_trailing_lambda {
            let Some(last) = count.checked_sub(1) else {
                return Err("takes no parameters, so no trailing lambda".to_string());
            };
            if vararg == Some(last) {
                return Err(format!(
                    "takes its elements {} inside the parentheses",
                    describe(last)
                ));
            }
            if assigned[last] {
                return Err(format!(
                    "is already given {}, which the trailing lambda would fill",
                    describe(last)
                ));
            }
            Slot {
                parameter: last,
                element: false,
            }
        } else if let Some(name) = &arg.name {
            let Some(index) = names.iter().position(|declared| declared == name) else {
                return Err(format!("has no parameter '{}'", name));
            };
            if assigned[index] {
                return Err(format!("is given {} twice", describe(index)));
            }
            if (vararg == Some(index)) != arg.is_spread {
                return Err(if arg.is_spread {
                    format!("has no 'vararg' parameter {} for a spread", describe(index))
                } else {
                    format!("takes {} by name as a spread only", describe(index))
                });
            }
            if arg.is_spread {
                spreads += 1;
            }
            Slot {
                parameter: index,
                element: false,
            }
        } else if let Some(index) = vararg.filter(|index| positional >= *index) {
            if arg.is_spread {
                spreads += 1;
            } else {
                elements += 1;
            }
            if spreads > 1 || (spreads == 1 && elements > 0) {
                return Err(format!(
                    "takes one spread or elements for {}, not both",
                    describe(index)
                ));
            }
            Slot {
                parameter: index,
                element: !arg.is_spread,
            }
        } else {
            if arg.is_spread {
                return Err("has no 'vararg' parameter here for a spread".to_string());
            }
            if positional >= count {
                return Err(match count {
                    0 => "takes no argument".to_string(),
                    1 => "takes one argument".to_string(),
                    count => format!("takes at most {} arguments", count),
                });
            }
            if assigned[positional] {
                return Err(format!("is given {} twice", describe(positional)));
            }
            positional += 1;
            Slot {
                parameter: positional - 1,
                element: false,
            }
        };
        assigned[slot.parameter] = true;
        slots.push(slot);
    }
    let missing = (0..count).find(|&index| {
        !assigned[index]
            && vararg != Some(index)
            && !defaults.get(index).is_some_and(Option::is_some)
    });
    match missing {
        Some(index) => Err(format!("needs an argument for {}", describe(index))),
        None => Ok(slots),
    }
}

/// Whether a value of type `found` has the shape of `pattern`, a parameter type that mentions
/// type parameters (D5 of `overloads`): the same constructors outside the type parameters,
/// through references as inference looks through them. Whether the type arguments are
/// consistent is the chosen candidate's inference to say.
fn has_shape(pattern: &Type, found: &Type) -> bool {
    use super::ownership::peel_references;
    let (pattern, found) = (peel_references(pattern), peel_references(found));
    if matches!(pattern, Type::Parameter(_)) || matches!(found, Type::Error | Type::Nothing) {
        return true;
    }
    if !pattern.mentions_parameter() {
        return found.is_assignable_to(pattern);
    }
    match (pattern, found) {
        (Type::Nullable(pattern), Type::Nullable(found)) => has_shape(pattern, found),
        (Type::Nullable(pattern), found) => has_shape(pattern, found),
        (Type::Heap(pattern), Type::Heap(found)) | (Type::Rc(pattern), Type::Rc(found)) => {
            has_shape(pattern, found)
        }
        // A box and a share lend their contents.
        (pattern, Type::Heap(found) | Type::Rc(found)) => has_shape(pattern, found),
        (
            Type::Struct { id, arguments } | Type::Enum { id, arguments },
            Type::Struct {
                id: found_id,
                arguments: found_arguments,
            }
            | Type::Enum {
                id: found_id,
                arguments: found_arguments,
            },
        ) => {
            id == found_id
                && arguments
                    .iter()
                    .zip(found_arguments)
                    .all(|(pattern, found)| has_shape(pattern, found))
        }
        // A class or interface: its arguments when the found value is of the same type;
        // another class or interface may be a subtype, which the candidate's inference
        // decides (`List<T>` given a `MutableList<Int>`, D11 of `kotlin-collections`).
        (
            Type::Class { id, arguments } | Type::Interface { id, arguments },
            Type::Class {
                id: found_id,
                arguments: found_arguments,
            }
            | Type::Interface {
                id: found_id,
                arguments: found_arguments,
            },
        ) => {
            id != found_id
                || arguments
                    .iter()
                    .zip(found_arguments)
                    .all(|(pattern, found)| has_shape(pattern, found))
        }
        (
            Type::Fn { params, .. },
            Type::Fn {
                params: found_params,
                ..
            },
        ) => params.len() == found_params.len(),
        _ => false,
    }
}

impl TypeChecker {
    /// The candidates of `source`, in the order names resolve: for a bare name, the functions
    /// and the struct constructors of every level; for an extension, those of every layer
    /// that the call's context picks (`extension-functions`, "Extensions Differing Only by
    /// Context"). A rule-typed intrinsic of the library (`print`, `println`, `remember`) is
    /// no candidate: it is resolved by name alone, before overloads.
    fn candidates<'a>(&'a self, source: &Source<'a>) -> Vec<Candidate<'a>> {
        match source {
            Source::Name(name) => self
                .env
                .callables(name)
                .into_iter()
                .filter_map(|callable| {
                    let module = callable.module.unwrap_or(self.module_path.as_str());
                    let (symbol, constructor) = match &callable.symbol.kind {
                        SymbolKind::Struct { .. } => (
                            Cow::Owned(self.constructor_signature(callable.symbol)?),
                            Some(callable.symbol),
                        ),
                        SymbolKind::Function {
                            module: declaring, ..
                        } => {
                            // Asked by name first: the lookup of an intrinsic builds its key.
                            let rule_typed = matches!(
                                callable.symbol.name.as_str(),
                                "print" | "println" | "remember"
                            ) && matches!(
                                self.intrinsic_function(declaring, &callable.symbol.name),
                                Some(
                                    BuiltinFunction::Print
                                        | BuiltinFunction::PrintLine
                                        | BuiltinFunction::Remember
                                )
                            );
                            if rule_typed {
                                return None;
                            }
                            (Cow::Borrowed(callable.symbol), None)
                        }
                        _ => return None,
                    };
                    Some(Candidate {
                        level: callable.level,
                        module,
                        symbol,
                        constructor,
                        extension: None,
                        other_receiver: false,
                    })
                })
                .collect(),
            Source::Constructors {
                class, arguments, ..
            } => self
                .visible_constructors(class)
                .into_iter()
                .map(|constructor| Candidate {
                    level: 0,
                    module: class.module.as_str(),
                    symbol: if arguments.is_empty() {
                        Cow::Borrowed(&constructor.symbol)
                    } else {
                        Cow::Owned(constructor.symbol.clone().with_class_arguments(arguments))
                    },
                    constructor: None,
                    extension: None,
                    other_receiver: false,
                })
                .collect(),
            Source::Extension {
                reached,
                name,
                operators,
            } => {
                // The member functions of a class or an interface are the first level, the
                // extensions the next ones (D3 of `class-constructors-and-overloads`).
                let mut candidates: Vec<Candidate<'a>> = Vec::new();
                if let Type::Class { id, .. } | Type::Interface { id, .. } = reached {
                    for (owner, key) in self.visible_member_functions(id, name) {
                        let Some(function) = self.member_function_with_key(&owner, &key) else {
                            continue;
                        };
                        if *operators
                            && !function.extension.is_operator
                            && !self.overrides_operator(&owner, &key)
                        {
                            continue;
                        }
                        let symbol = match self.member_arguments(reached, &owner) {
                            Some(arguments) => Cow::Owned(
                                function
                                    .extension
                                    .symbol
                                    .clone()
                                    .with_class_arguments(&arguments),
                            ),
                            None => Cow::Borrowed(&function.extension.symbol),
                        };
                        candidates.push(Candidate {
                            level: 0,
                            module: function.extension.module.as_str(),
                            symbol,
                            constructor: None,
                            extension: Some((&function.extension, false)),
                            other_receiver: false,
                        });
                    }
                }
                let shift = u8::from(!candidates.is_empty());
                let key = (ReceiverKey::of(reached), name.to_string());
                candidates.extend(
                    self.extension_candidates(&key)
                        .into_iter()
                        .filter(|(_, _, extension, _)| !*operators || extension.is_operator)
                        .map(|(level, module, extension, own)| Candidate {
                            level: level + shift,
                            module,
                            symbol: Cow::Borrowed(&extension.symbol),
                            constructor: None,
                            extension: Some((extension, own)),
                            other_receiver: !self.receiver_matches(extension, reached),
                        }),
                );
                candidates
            }
        }
    }

    /// The constructor of the struct `symbol` as a function symbol: its fields as parameters,
    /// with their defaults (D2 of `overloads`). `None` for a struct whose fields this file
    /// does not see.
    pub(super) fn constructor_signature(&self, symbol: &Symbol) -> Option<Symbol> {
        let SymbolKind::Struct {
            id,
            visibility,
            defining_package,
        } = &symbol.kind
        else {
            return None;
        };
        let fields = self.struct_fields(id)?;
        let type_parameters = self.types.parameters(id).to_vec();
        let defaults = match self.field_defaults.get(id) {
            Some(defaults) => defaults.clone(),
            None => vec![None; fields.len()],
        };
        let result = Type::Struct {
            id: id.clone(),
            arguments: type_parameters.iter().map(|p| p.as_type()).collect(),
        };
        let (names, types): (Vec<String>, Vec<Type>) =
            fields.into_iter().map(|(name, _, ty)| (name, ty)).unzip();
        Some(
            Symbol::function_with_defaults(
                symbol.name.clone(),
                Type::function(false, types, result),
                names,
                defaults,
                *visibility,
                defining_package.clone(),
                symbol.span,
            )
            .with_module(id.module.clone())
            .with_type_parameters(type_parameters),
        )
    }

    /// The candidate at `index` among those of `source`, owned.
    pub(super) fn chosen_candidate(&self, source: &Source, index: usize) -> Chosen {
        let candidates = self.candidates(source);
        let candidate = &candidates[index];
        match (candidate.constructor, candidate.extension) {
            (Some(constructor), _) => Chosen::Constructor(constructor.clone()),
            (_, Some((extension, own))) => Chosen::Extension {
                extension: Box::new(extension.clone()),
                own,
            },
            _ => Chosen::Function {
                symbol: candidate.symbol.as_ref().clone(),
                own: candidate.level == OWN_LEVEL && candidate.module == self.module_path,
            },
        }
    }

    /// Why `candidate` cannot be called with the shape of this call (D3 of `overloads`), or
    /// how its parameters take the written arguments.
    fn shape_of(
        &self,
        candidate: &Candidate,
        type_arguments: &[prism_ast::types::Type],
        args: &[CallArg],
    ) -> Result<Vec<Slot>, String> {
        if candidate.other_receiver {
            let receiver = candidate
                .extension
                .map(|(extension, _)| extension.receiver.to_string())
                .unwrap_or_default();
            return Err(format!("is declared on '{}'", receiver));
        }
        let (params, names, defaults, vararg) = candidate.parts();
        let type_parameters = candidate.symbol.type_parameters().len();
        if !type_arguments.is_empty() && type_arguments.len() != type_parameters {
            return Err(match type_parameters {
                0 => "takes no type argument".to_string(),
                1 => "takes one type argument".to_string(),
                count => format!("takes {} type arguments", count),
            });
        }
        let slots = bind_arguments(names, defaults, vararg, params.len(), args)?;
        for (arg, slot) in args.iter().zip(&slots) {
            let ty = slot_type(params, *slot);
            match &arg.value.kind {
                ExprKind::Closure {
                    params: written,
                    arrow,
                    ..
                } => {
                    if let Some(refusal) = self.lambda_refusal(ty, written, arrow.is_some()) {
                        return Err(refusal);
                    }
                }
                ExprKind::Literal(Literal::Null) => {
                    let nullable = match ty {
                        Type::Reference { inner, .. } => inner,
                        other => other,
                    };
                    if !matches!(nullable, Type::Nullable(_) | Type::Parameter(_)) {
                        return Err(format!("takes a '{}', which is never 'null'", ty));
                    }
                }
                _ if super::numbers::is_integer_literal_expression(&arg.value)
                    && !literal_fits(&arg.value, ty) =>
                {
                    return Err(format!(
                        "takes a '{}', which this integer literal is not",
                        ty
                    ));
                }
                _ => {}
            }
        }
        Ok(slots)
    }

    /// Why a lambda with the parameters `written` (after a header when `has_header`) cannot
    /// be passed for a parameter of type `ty`, by its shape alone (D3 of `overloads`): the
    /// parameter is no function type, or one of another number of parameters, or the lambda
    /// writes another type for one of them.
    fn lambda_refusal(
        &self,
        ty: &Type,
        written: &[prism_ast::ClosureParameter],
        has_header: bool,
    ) -> Option<String> {
        if matches!(super::ownership::peel_references(ty), Type::Parameter(_)) {
            return None;
        }
        // A lambda converts to a `fun interface` by the shape of its one abstract function
        // (D18 of `interfaces-and-inheritance`).
        let interface = match ty {
            Type::Nullable(inner) => inner.as_ref(),
            other => other,
        };
        let sam = match interface {
            Type::Interface { id, .. } => Some(
                self.sam_function_type(id)
                    .ok_or_else(|| format!("takes a '{}', which is no 'fun interface'", ty)),
            ),
            _ => None,
        };
        let sam = match sam {
            Some(Ok(sam)) => Some(sam),
            Some(Err(refusal)) => return Some(refusal),
            None => None,
        };
        let Some(Type::Fn {
            receiver, params, ..
        }) = sam.as_ref().or_else(|| function_type_of(ty))
        else {
            return Some(format!("takes a '{}', which is no function type", ty));
        };
        let others = if *receiver && !params.is_empty() {
            &params[1..]
        } else {
            &params[..]
        };
        let fits = if has_header {
            written.len() == others.len()
        } else {
            others.len() <= 1
        };
        if !fits {
            return Some(format!(
                "takes a function of {} for this lambda",
                match others.len() {
                    0 => "no parameter".to_string(),
                    1 => "one parameter".to_string(),
                    count => format!("{} parameters", count),
                }
            ));
        }
        written
            .iter()
            .zip(others)
            .find_map(|(parameter, expected)| {
                let written = self.lambda_parameter_type(parameter)?;
                (!expected.mentions_parameter() && &written != expected).then(|| {
                    format!(
                        "gives the lambda's parameter '{}' the type '{}', not '{}'",
                        parameter.name, expected, written
                    )
                })
            })
    }

    /// Chooses the candidate of `source` that the call with `type_arguments` and `args`
    /// means, checking each argument that is neither a lambda nor `null` once on the way and
    /// leaving its node where the chosen candidate's call finds it (D4 of `overloads`).
    /// `operator` says that the call is an operator use, whose failure is `E4002`.
    pub(super) fn resolve_overload(
        &mut self,
        source: &Source,
        type_arguments: &[prism_ast::types::Type],
        args: &[CallArg],
        operator: bool,
        span: Span,
    ) -> Resolution {
        let errors_before = self.errors.len();
        // The candidates of the call's shape, each with how it takes the arguments, and why
        // each other one does not.
        let (mut alive, mut refusals, total) = {
            let candidates = self.candidates(source);
            if candidates.len() < 2 {
                return Resolution::NotOverloaded;
            }
            let mut alive: Vec<(usize, Vec<Slot>)> = Vec::new();
            let mut refusals: Vec<Option<String>> = vec![None; candidates.len()];
            for (index, candidate) in candidates.iter().enumerate() {
                match self.shape_of(candidate, type_arguments, args) {
                    Ok(slots) => alive.push((index, slots)),
                    Err(refusal) => refusals[index] = Some(refusal),
                }
            }
            (alive, refusals, candidates.len())
        };
        self.watch_arguments(args);
        if alive.is_empty() {
            return self.no_overload(source, total, &refusals, args, 0, operator, span);
        }
        if let [(index, _)] = alive.as_slice() {
            return Resolution::Chosen(OverloadedCall {
                index: *index,
                by_shape: true,
                errors_before,
            });
        }
        // The roads of D4, in source order. The candidates left after each argument typed
        // alone are those its type fits, so a later argument is checked against the type
        // they agree on.
        let mut unknown_argument = false;
        let mut last: Option<Vec<Type>> = None;
        for (position, arg) in args.iter().enumerate() {
            if is_deferred(&arg.value) {
                continue;
            }
            // Once one candidate is left, its parameter types are kept, so that the
            // candidates are not listed again for each of the arguments that follow.
            if let ([(index, _)], None) = (alive.as_slice(), &last) {
                let candidates = self.candidates(source);
                last = Some(candidates[*index].parts().0.to_vec());
            }
            let (agreed, lends_nullable) = match (&last, alive.as_slice()) {
                (Some(params), [(_, slots)]) => {
                    let ty = slot_type(params, slots[position]);
                    let lends_nullable = matches!(
                        ty,
                        Type::Reference { inner, .. } if matches!(**inner, Type::Nullable(_))
                    );
                    (
                        (!ty.mentions_parameter()).then(|| ty.clone()),
                        lends_nullable,
                    )
                }
                _ => {
                    let candidates = self.candidates(source);
                    let mut types = alive.iter().map(|(index, slots)| {
                        slot_type(candidates[*index].parts().0, slots[position])
                    });
                    let first = types.next().expect("a candidate is left");
                    let agreed = (!first.mentions_parameter() && types.all(|ty| ty == first))
                        .then(|| first.clone());
                    let lends_nullable = alive.iter().any(|(index, slots)| {
                        matches!(
                            slot_type(candidates[*index].parts().0, slots[position]),
                            Type::Reference { inner, .. } if matches!(**inner, Type::Nullable(_))
                        )
                    });
                    (agreed, lends_nullable)
                }
            };
            let key = &arg.value as *const Expr as usize;
            if let Some(ty) = agreed {
                if !self.is_preinferred(&arg.value) {
                    let node = self.check_argument(&arg.value, &ty, Origin::Argument);
                    self.finished_arguments.insert(key, node);
                }
                continue;
            }
            let (node, is_place) = match self.preinferred_arguments.get(&key) {
                Some(operand) => *operand,
                None => {
                    let reported = self.errors.len();
                    let operand = if lends_nullable && self.is_place(&arg.value) {
                        let node =
                            self.with_origin(Origin::Value, |c| c.infer_declared_read(&arg.value));
                        (node, true)
                    } else {
                        self.infer_operator_operand(&arg.value)
                    };
                    self.explain_alone_argument(source, reported, arg.value.span);
                    self.preinferred_arguments.insert(key, operand);
                    operand
                }
            };
            let found = self.ty(node);
            unknown_argument |= found == Type::Error;
            let before = alive.len();
            {
                let candidates = self.candidates(source);
                alive.retain(|(index, slots)| {
                    let candidate = &candidates[*index];
                    let ty = slot_type(candidate.parts().0, slots[position]);
                    // A parameter that is a generic extension's bare type parameter is what the
                    // receiver fixes, as for a lambda's parameters below: `T` is an `Int` for
                    // `xs + listOf(5)` on a `List<Int>`, so `plus(T)` does not take a list.
                    // Only a bare one: Kotlin may widen `T` where it is a type argument (an
                    // `Iterable<T>` of a `List<List<Int>>` takes a `List<Int>` as an
                    // `Iterable<Any>`), which the call then leaves ambiguous rather than
                    // choosing otherwise.
                    let bare = match ty {
                        Type::Nullable(inner) => inner.as_ref(),
                        other => other,
                    };
                    let solved = match (candidate.extension, source) {
                        (Some((extension, _)), Source::Extension { reached, .. })
                            if candidate.is_generic() && matches!(bare, Type::Parameter(_)) =>
                        {
                            let mut unknowns =
                                Unknowns::new(candidate.symbol.type_parameters().len());
                            unknowns.match_exact(&extension.receiver, reached);
                            Some(Self::with_parameters_solved(ty, &unknowns.partial()))
                        }
                        _ => None,
                    };
                    let ty = solved.as_ref().unwrap_or(ty);
                    let accepted = self.accepts(ty, &found, is_place);
                    if !accepted {
                        refusals[*index] = Some(format!(
                            "expects '{}' where '{}' is '{}'",
                            ty, arg.value, found
                        ));
                    }
                    accepted
                });
            }
            if alive.is_empty() && before > 0 {
                return self.no_overload(
                    source,
                    total,
                    &refusals,
                    args,
                    position + 1,
                    operator,
                    span,
                );
            }
        }
        if let [(index, _)] = alive.as_slice() {
            return Resolution::Chosen(OverloadedCall {
                index: *index,
                by_shape: false,
                errors_before,
            });
        }
        match self.most_specific(source, &alive, args, span) {
            Ok(index) => Resolution::Chosen(OverloadedCall {
                index,
                by_shape: false,
                errors_before,
            }),
            Err(error) => {
                // An argument whose own error left it without a type fits every candidate:
                // that error is the call's.
                if !unknown_argument {
                    self.errors.push(error);
                }
                Resolution::Failed(self.abandon_arguments(args, args.len()))
            }
        }
    }

    /// Whether a parameter of type `ty` accepts an argument typed alone as `found`, a place
    /// when `is_place` (D5 of `overloads`): the test [`Self::fit`] applies after the choice
    /// for a type that mentions no type parameter, and the type's shape otherwise.
    fn accepts(&self, ty: &Type, found: &Type, is_place: bool) -> bool {
        if matches!(found, Type::Error) {
            return true;
        }
        if ty.mentions_parameter() {
            return has_shape(ty, found);
        }
        let site = if is_reference_parameter(ty) {
            Site::Argument { is_place }
        } else {
            Site::Value
        };
        !matches!(self.coerce(found, ty, site), Coercion::NoFit)
    }

    /// Says, for an `E4013` reported since `reported` for the argument at `argument`, typed
    /// alone, that the overloads give the argument no single type (D4 and D16 of
    /// `overloads`). An `E4013` inside the argument keeps its own help: no expected type of
    /// the call would have reached it.
    fn explain_alone_argument(&mut self, source: &Source, reported: usize, argument: Span) {
        let name = source.name().to_string();
        for error in &mut self.errors[reported..] {
            if error.span() != argument {
                continue;
            }
            if let TypeError::CannotInferType { help, .. } = error {
                *help = Some(format!(
                    "the overloads of '{}' give this argument no single type to be checked against: write its type arguments, or bind it to a 'val' with its type first",
                    name
                ));
            }
        }
    }

    /// Whether the candidate `first` is at least as specific as `second` for the written
    /// arguments (D6 of `overloads`): each of its parameter types is the other's, assignable
    /// to it, or met by a type parameter of the other. The parameter of an argument checked
    /// after the choice counts as any other, as in Kotlin: `null` by its type, and a lambda
    /// by the parameter types its function type gives the lambda, which are at least as
    /// specific when they take whatever the other's take. The result of that function type
    /// is left to the lambda's own result (D7). Leaving these parameters out would choose,
    /// by its other parameters, a function that Kotlin calls ambiguous.
    fn at_least_as_specific(
        first: (&Candidate, &[Slot]),
        second: (&Candidate, &[Slot]),
        args: &[CallArg],
        hierarchy: &dyn prism_typed_tree::hierarchy::Hierarchy,
        sam: &dyn Fn(&Type) -> Option<Type>,
    ) -> bool {
        args.iter().enumerate().all(|(position, arg)| {
            let ours = slot_type(first.0.parts().0, first.1[position]);
            let theirs = slot_type(second.0.parts().0, second.1[position]);
            if ours == theirs || theirs.mentions_parameter() {
                return true;
            }
            // An integer literal prefers an `Int`, then a `Long` (D3 of `numeric-tower`).
            if super::numbers::is_integer_literal_expression(&arg.value) {
                return !ours.mentions_parameter()
                    && (literal_preference(ours) < literal_preference(theirs)
                        || ours.is_assignable_in(theirs, hierarchy));
            }
            if !matches!(arg.value.kind, ExprKind::Closure { .. }) {
                // A class is more specific than its supertypes, as Kotlin's `f(Dog)` is
                // than `f(Animal)`.
                return !ours.mentions_parameter() && ours.is_assignable_in(theirs, hierarchy);
            }
            // A `fun interface` takes a lambda as its function's type does: a lambda for `F`
            // and for `(Int) -> Int` is as specific in both, and another argument, or the
            // tie-breaker of D9 of `class-constructors-and-overloads`, decides, as in Kotlin.
            let ours_function = function_type_of(ours).cloned().or_else(|| sam(ours));
            let theirs_function = function_type_of(theirs).cloned().or_else(|| sam(theirs));
            match (ours_function.as_ref(), theirs_function.as_ref()) {
                (
                    Some(Type::Fn {
                        receiver, params, ..
                    }),
                    Some(Type::Fn {
                        receiver: their_receiver,
                        params: their_params,
                        ..
                    }),
                ) => {
                    receiver == their_receiver
                        && params.len() == their_params.len()
                        && params.iter().zip(their_params).all(|(ours, theirs)| {
                            ours == theirs
                                || (!ours.mentions_parameter()
                                    && !theirs.mentions_parameter()
                                    && theirs.is_assignable_in(ours, hierarchy))
                        })
                }
                _ => false,
            }
        })
    }

    /// What breaks a tie between candidates equally specific (D6 of `overloads`), smaller
    /// first: a candidate that is not generic, the fewest parameters left to their defaults,
    /// no `vararg` filled.
    fn tie_breaker(candidate: &Candidate, slots: &[Slot]) -> (bool, usize, bool) {
        let (params, _, _, vararg) = candidate.parts();
        let mut given = vec![false; params.len()];
        for slot in slots {
            given[slot.parameter] = true;
        }
        let defaulted = given
            .iter()
            .enumerate()
            .filter(|(index, given)| !**given && vararg != Some(*index))
            .count();
        (candidate.is_generic(), defaulted, vararg.is_some())
    }

    /// The most specific of the candidates `alive` of the first level that has one (D6 and
    /// D8 of `overloads`), a lambda's result deciding between candidates that tie (D7); or
    /// the error of a call none of them wins: `E4012` for functions of equal parameter types
    /// in two files, `E4041` otherwise.
    #[allow(clippy::result_large_err)]
    fn most_specific(
        &mut self,
        source: &Source,
        alive: &[(usize, Vec<Slot>)],
        args: &[CallArg],
        call_span: Span,
    ) -> Result<usize, TypeError> {
        let tied: Vec<usize> = {
            let candidates = self.candidates(source);
            let hierarchy = &self.types;
            // The function type of a `fun interface` parameter, its type arguments given.
            let sam = |ty: &Type| -> Option<Type> {
                let ty = match ty {
                    Type::Nullable(inner) => inner.as_ref(),
                    other => other,
                };
                match ty {
                    Type::Interface { id, arguments } => self
                        .sam_function_type(id)
                        .map(|function| function.substitute(arguments)),
                    _ => None,
                }
            };
            let level = alive
                .iter()
                .map(|(index, _)| candidates[*index].level)
                .min()
                .expect("a candidate is left");
            let of_level: Vec<&(usize, Vec<Slot>)> = alive
                .iter()
                .filter(|(index, _)| candidates[*index].level == level)
                .collect();
            let beats = |a: &(usize, Vec<Slot>), b: &(usize, Vec<Slot>)| -> bool {
                let (first, second) = (
                    (&candidates[a.0], a.1.as_slice()),
                    (&candidates[b.0], b.1.as_slice()),
                );
                Self::at_least_as_specific(first, second, args, hierarchy, &sam)
                    && (!Self::at_least_as_specific(second, first, args, hierarchy, &sam)
                        || Self::tie_breaker(first.0, first.1)
                            < Self::tie_breaker(second.0, second.1))
            };
            // One scan finds the best candidate, and a second holds it against the others.
            let most = |set: &[&(usize, Vec<Slot>)]| -> Vec<usize> {
                let mut best = set[0];
                for candidate in &set[1..] {
                    if beats(candidate, best) {
                        best = candidate;
                    }
                }
                let mut tied = vec![best.0];
                tied.extend(
                    set.iter()
                        .filter(|other| other.0 != best.0 && !beats(best, other))
                        .map(|other| other.0),
                );
                tied
            };
            let tied = most(&of_level);
            // When no candidate is most specific, those that are not generic are preferred
            // to the generic ones whatever their parameter types, as in Kotlin (the
            // `generics` spec, "Generic Candidates").
            let plain: Vec<&(usize, Vec<Slot>)> = of_level
                .iter()
                .copied()
                .filter(|(index, _)| !candidates[*index].is_generic())
                .collect();
            if tied.len() > 1 && !plain.is_empty() && plain.len() < of_level.len() {
                most(&plain)
            } else {
                tied
            }
        };
        if let [winner] = tied.as_slice() {
            return Ok(*winner);
        }
        // The lambda's result may choose among candidates that give it the same parameters.
        let tied = match self.choose_by_lambda(source, alive, &tied, args) {
            Ok(winner) => return Ok(winner),
            Err(tied) => tied,
        };
        let candidates = self.candidates(source);
        // Functions of equal parameter types in two files of one level (`E4012`).
        let first = &candidates[tied[0]];
        // Members whose parameter types became equal when a receiver's type arguments were
        // substituted (`remove(element: E)` and `remove(index: Int)` on a `Box<Int>`) are two
        // declarations, and the call is ambiguous, as in Kotlin (D3 of
        // `class-constructors-and-overloads`): neither shortcut below applies.
        // (A struct's constructor is built from its declaration, not substituted.)
        let substituted = tied.iter().any(|index| {
            let candidate = &candidates[*index];
            candidate.constructor.is_none() && matches!(candidate.symbol, Cow::Owned(_))
        });
        // In one file they are a function and the struct's constructor it duplicates, which
        // is reported where it is declared (`E4010`): the first declared is meant.
        if !substituted
            && tied.iter().all(|index| {
                let other = &candidates[*index];
                other.module == first.module && other.symbol.same_parameter_types(&first.symbol)
            })
        {
            return Ok(tied[0]);
        }
        let duplicated: Vec<String> = tied
            .iter()
            .map(|index| &candidates[*index])
            .filter(|other| other.symbol.same_parameter_types(&first.symbol))
            .map(|other| other.module.to_string())
            .collect();
        let mut modules = duplicated.clone();
        modules.dedup();
        if !substituted && duplicated.len() == tied.len() && modules.len() > 1 {
            return Err(TypeError::AmbiguousImport {
                name: source.display(),
                modules: duplicated,
                span: call_span,
            });
        }
        let lambda = args.iter().find_map(|arg| match &arg.value.kind {
            ExprKind::Closure { params, .. } => Some(params),
            _ => None,
        });
        let help = match lambda {
            Some(parameters) => {
                let slots = &alive
                    .iter()
                    .find(|(index, _)| *index == tied[0])
                    .expect("a tied candidate is alive")
                    .1;
                let position = args
                    .iter()
                    .position(|arg| matches!(arg.value.kind, ExprKind::Closure { .. }))
                    .expect("found above");
                let expected = function_type_of(slot_type(first.parts().0, slots[position]));
                let example = match expected {
                    Some(Type::Fn {
                        receiver, params, ..
                    }) => {
                        let others = if *receiver && !params.is_empty() {
                            &params[1..]
                        } else {
                            &params[..]
                        };
                        let written: Vec<String> = others
                            .iter()
                            .enumerate()
                            .map(|(index, ty)| {
                                let name = parameters
                                    .get(index)
                                    .map_or("it", |parameter| parameter.name.as_str());
                                format!("{}: {}", name, ty)
                            })
                            .collect();
                        match written.as_slice() {
                            [] => "{ -> ... }".to_string(),
                            written => format!("{{ {} -> ... }}", written.join(", ")),
                        }
                    }
                    _ => "{ x: Int -> ... }".to_string(),
                };
                format!(
                    "these functions differ in what they give the lambda: write the types of its parameters, as in '{}', or a type argument",
                    example
                )
            }
            None => "pass an argument by name that only one of them has, write a type argument, or convert an argument to the parameter type of the one meant".to_string(),
        };
        Err(TypeError::AmbiguousOverload {
            name: source.name().to_string(),
            candidates: tied
                .iter()
                .take(LISTED_CANDIDATES)
                .map(|index| candidates[*index].symbol.overload_text())
                .collect(),
            help,
            span: call_span,
        })
    }

    /// Among the candidates `tied`, equally specific without the call's lambdas, the one that
    /// the result of the call's first lambda chooses (D7 of `overloads`): when they all give
    /// that lambda the same parameter types, it is checked once with them and no expected
    /// result, and the candidates whose parameter's result type accepts its result compete
    /// again by that type. `Err` holds the candidates still tied.
    fn choose_by_lambda(
        &mut self,
        source: &Source,
        alive: &[(usize, Vec<Slot>)],
        tied: &[usize],
        args: &[CallArg],
    ) -> Result<usize, Vec<usize>> {
        let unchanged = || Err(tied.to_vec());
        let Some(position) = args
            .iter()
            .position(|arg| matches!(arg.value.kind, ExprKind::Closure { .. }))
        else {
            return unchanged();
        };
        let slots_of = |index: usize| -> &[Slot] {
            &alive
                .iter()
                .find(|(alive, _)| *alive == index)
                .expect("a tied candidate is alive")
                .1
        };
        // A candidate that takes the lambda as a function type is more specific than one that
        // converts it to a `fun interface`, as in Kotlin (D9 of
        // `class-constructors-and-overloads`).
        let narrowed: Vec<usize> = {
            let candidates = self.candidates(source);
            let lambda_slot = |index: usize| {
                let candidate = &candidates[index];
                slot_type(candidate.parts().0, slots_of(index)[position]).clone()
            };
            let is_fun_interface = |ty: &Type| match ty {
                Type::Interface { id, .. } => self
                    .types
                    .interface(id)
                    .is_some_and(|interface| interface.is_fun),
                Type::Nullable(inner) => matches!(inner.as_ref(), Type::Interface { id, .. }
                    if self.types.interface(id).is_some_and(|interface| interface.is_fun)),
                _ => false,
            };
            let functions: Vec<usize> = tied
                .iter()
                .copied()
                .filter(|index| function_type_of(&lambda_slot(*index)).is_some())
                .collect();
            let all_others_convert = tied
                .iter()
                .filter(|index| !functions.contains(index))
                .all(|index| is_fun_interface(&lambda_slot(*index)));
            if !functions.is_empty() && functions.len() < tied.len() && all_others_convert {
                functions
            } else {
                tied.to_vec()
            }
        };
        if let [only] = narrowed.as_slice() {
            return Ok(*only);
        }
        let tied: &[usize] = &narrowed;
        // The lambda's function type in each candidate, its type parameters replaced by what
        // the receiver fixes.
        let signature = {
            let candidates = self.candidates(source);
            let mut signatures = tied.iter().map(|index| {
                let candidate = &candidates[*index];
                let ty = slot_type(candidate.parts().0, slots_of(*index)[position]);
                let ty = function_type_of(ty)?;
                let ty = match (candidate.extension, source) {
                    (Some((extension, _)), Source::Extension { reached, .. })
                        if candidate.is_generic() =>
                    {
                        let mut unknowns = Unknowns::new(candidate.symbol.type_parameters().len());
                        unknowns.match_exact(&extension.receiver, reached);
                        if unknowns.mentions_inexact(&Type::function(
                            false,
                            Self::function_parameters(ty).to_vec(),
                            Type::Unit,
                        )) {
                            return None;
                        }
                        Self::with_parameters_solved(ty, &unknowns.partial())
                    }
                    _ => ty.clone(),
                };
                let Type::Fn {
                    is_compose,
                    receiver,
                    params,
                    kinds,
                    ret,
                } = ty
                else {
                    return None;
                };
                if params.iter().any(Type::mentions_parameter) {
                    return None;
                }
                Some((is_compose, receiver, params, kinds, *ret))
            });
            let Some(Some(first)) = signatures.next() else {
                return unchanged();
            };
            let mut results = vec![first.4.clone()];
            for other in signatures {
                match other {
                    Some(other)
                        if other.0 == first.0 && other.1 == first.1 && other.2 == first.2 =>
                    {
                        results.push(other.4)
                    }
                    _ => return unchanged(),
                }
            }
            (first.0, first.1, first.2, first.3, results)
        };
        let (is_compose, receiver, params, kinds, results) = signature;
        let expr = &args[position].value;
        let ExprKind::Closure {
            params: written,
            arrow,
            body,
        } = &expr.kind
        else {
            return unchanged();
        };
        let node = self.counted(expr, |c| {
            c.check_closure(
                written,
                arrow.is_some(),
                body,
                is_compose,
                receiver,
                &params,
                &kinds,
                ClosureReturn::Inferred,
                expr.span,
            )
        });
        self.preinferred_arguments
            .insert(expr as *const Expr as usize, (node, false));
        let found = match self.ty(node) {
            Type::Fn { ret, .. } => *ret,
            _ => return unchanged(),
        };
        // The candidates whose result type accepts the lambda's, the most specific first.
        let accepting: Vec<(usize, &Type)> = tied
            .iter()
            .zip(&results)
            .filter(|(_, result)| {
                result.mentions_parameter()
                    || !matches!(self.coerce(&found, result, Site::Value), Coercion::NoFit)
            })
            .map(|(index, result)| (*index, result))
            .collect();
        let narrower = |a: &Type, b: &Type| {
            a != b && !a.mentions_parameter() && a.is_assignable_in(b, &self.types)
        };
        let best: Vec<usize> = accepting
            .iter()
            .filter(|(_, result)| !accepting.iter().any(|(_, other)| narrower(other, result)))
            .map(|(index, _)| *index)
            .collect();
        match best.as_slice() {
            [winner] => Ok(*winner),
            [] => unchanged(),
            _ => Err(best),
        }
    }

    /// The parameter types of the function type `ty`.
    fn function_parameters(ty: &Type) -> &[Type] {
        match ty {
            Type::Fn { params, .. } => params,
            _ => &[],
        }
    }

    /// The function type `ty` with its type parameters replaced by `solution`, where solved.
    fn with_parameters_solved(ty: &Type, solution: &[Type]) -> Type {
        ty.substitute(solution)
    }

    /// Reports a call that no candidate of `source` accepts (`E4004`, or `E4002` for an
    /// operator use), listing up to four of them with what each refuses (D16 of `overloads`),
    /// and gives up on the call: the arguments from `unchecked` on are still checked, alone.
    #[allow(clippy::too_many_arguments)]
    fn no_overload(
        &mut self,
        source: &Source,
        total: usize,
        refusals: &[Option<String>],
        args: &[CallArg],
        unchecked: usize,
        operator: bool,
        span: Span,
    ) -> Resolution {
        let listed = {
            let candidates = self.candidates(source);
            candidates
                .iter()
                .zip(refusals)
                .take(LISTED_CANDIDATES)
                .map(|(candidate, refusal)| {
                    (
                        candidate.symbol.overload_text(),
                        refusal.clone().unwrap_or_default(),
                    )
                })
                .collect()
        };
        self.errors.push(TypeError::NoMatchingOverload {
            name: source.name().to_string(),
            count: total,
            candidates: listed,
            operator,
            span,
        });
        Resolution::Failed(self.abandon_arguments(args, unchecked))
    }

    /// The nodes of the arguments of a call that chose no candidate: those checked so far,
    /// taken from where they were left, and the arguments from `unchecked` on, checked alone.
    /// A lambda is not checked: nothing gives its parameters a type.
    fn abandon_arguments(&mut self, args: &[CallArg], unchecked: usize) -> Vec<ExpressionId> {
        self.bound_spreads.insert(args.as_ptr() as usize);
        let mut children = Vec::new();
        for (position, arg) in args.iter().enumerate() {
            let key = &arg.value as *const Expr as usize;
            if let Some(node) = self.finished_arguments.remove(&key) {
                children.push(node);
            } else if let Some((node, _)) = self.preinferred_arguments.remove(&key) {
                children.push(node);
            } else if position >= unchecked && !matches!(arg.value.kind, ExprKind::Closure { .. }) {
                children.push(self.with_origin(Origin::Value, |c| c.infer_expr(&arg.value)));
            }
        }
        self.unwatch_arguments(args);
        children
    }

    /// Leaves nothing of the arguments `args` of a call in the side tables, which are keyed
    /// by the addresses of their expressions: an entry that outlived its call would be
    /// taken for the next expression at its address.
    pub(super) fn forget_arguments(&mut self, args: &[CallArg]) {
        for arg in args {
            let key = &arg.value as *const Expr as usize;
            self.finished_arguments.remove(&key);
            self.preinferred_arguments.remove(&key);
        }
        self.unwatch_arguments(args);
    }

    /// Ends the overloaded call `call` of `source`, once the chosen candidate's call is
    /// built: what the only candidate of the call's shape refused becomes the error that
    /// lists the overloads (`E4004`, D16 of `overloads`), and nothing of the call is left in
    /// the side tables.
    pub(super) fn finish_overloaded_call(
        &mut self,
        source: &Source,
        call: &OverloadedCall,
        type_arguments: &[prism_ast::types::Type],
        args: &[CallArg],
        operator: bool,
        span: Span,
    ) {
        self.forget_arguments(args);
        if !call.by_shape || self.errors.len() == call.errors_before {
            return;
        }
        // The first error of the call itself: an argument its parameter refuses, or a call
        // that does not bind. An argument that is itself a call reports its own binding at
        // its own span, which is the argument's when it is passed by position: that error
        // is the inner call's, and stays as it is.
        let reports_no_binding = |value: &Expr| {
            matches!(
                value.kind,
                ExprKind::Ident(_)
                    | ExprKind::Literal(_)
                    | ExprKind::This
                    | ExprKind::MemberAccess { .. }
            )
        };
        let own = self.errors[call.errors_before..].iter().position(|error| {
            let at = error.span();
            match error {
                TypeError::ArgumentTypeMismatch { .. } => {
                    args.iter().any(|arg| arg.value.span == at)
                }
                TypeError::CallSignatureMismatch { .. } => {
                    at == span
                        || args.iter().any(|arg| {
                            arg.span == at
                                && (arg.span != arg.value.span || reports_no_binding(&arg.value))
                        })
                }
                _ => false,
            }
        });
        let Some(own) = own else {
            return;
        };
        let own = call.errors_before + own;
        let (count, listed) = {
            let candidates = self.candidates(source);
            // The chosen candidate is among those the source lists again; when it is not (a
            // member a supertype declares beside the receiver's own), the error stays as the
            // candidate's check reported it.
            if call.index >= candidates.len() {
                return;
            }
            let refusal = match &self.errors[own] {
                TypeError::ArgumentTypeMismatch {
                    expected, found, ..
                } => format!("expects '{}' where the argument is '{}'", expected, found),
                TypeError::CallSignatureMismatch { message, .. } => message.clone(),
                other => other.to_string(),
            };
            let mut listed: Vec<(String, String)> =
                vec![(candidates[call.index].symbol.overload_text(), refusal)];
            listed.extend(
                candidates
                    .iter()
                    .enumerate()
                    .filter(|(index, _)| *index != call.index)
                    .take(LISTED_CANDIDATES - 1)
                    .map(|(_, candidate)| {
                        let refusal = self
                            .shape_of(candidate, type_arguments, args)
                            .err()
                            .unwrap_or_default();
                        (candidate.symbol.overload_text(), refusal)
                    }),
            );
            (candidates.len(), listed)
        };
        self.errors[own] = TypeError::NoMatchingOverload {
            name: source.name().to_string(),
            count,
            candidates: listed,
            operator,
            span: self.errors[own].span(),
        };
    }

    /// Chooses among the overloads an extension lookup found for the call
    /// `reached.name<type_arguments>(args)`: `Ok` holds the lookup of the chosen extension,
    /// with the overloaded call to finish once it is built, or `lookup` itself when it found
    /// no set; `Err` holds the nodes of the arguments of a call that chose none, reported.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn choose_extension(
        &mut self,
        lookup: ExtensionLookup,
        reached: &Type,
        name: &str,
        type_arguments: &[prism_ast::types::Type],
        args: &[CallArg],
        operator: bool,
        span: Span,
    ) -> Result<(ExtensionLookup, Option<OverloadedCall>), Vec<ExpressionId>> {
        if !matches!(lookup, ExtensionLookup::Overloaded) {
            return Ok((lookup, None));
        }
        let source = Source::Extension {
            reached,
            name,
            operators: operator,
        };
        match self.resolve_overload(&source, type_arguments, args, operator, span) {
            // One operator function among functions of the name that are not: it is the
            // one an operator use means. None: the caller says that they are not marked.
            Resolution::NotOverloaded => {
                let lookup = match self.candidates(&source).as_slice() {
                    [Candidate {
                        extension: Some((extension, own)),
                        ..
                    }] => ExtensionLookup::Found {
                        extension: Box::new((*extension).clone()),
                        own: *own,
                    },
                    _ => ExtensionLookup::None,
                };
                Ok((lookup, None))
            }
            Resolution::Failed(children) => Err(children),
            Resolution::Chosen(call) => match self.chosen_candidate(&source, call.index) {
                Chosen::Extension { extension, own } => {
                    Ok((ExtensionLookup::Found { extension, own }, Some(call)))
                }
                _ => Ok((ExtensionLookup::None, None)),
            },
        }
    }

    /// Chooses the function or constructor a call `name<type_arguments>(args)` of an
    /// overloaded bare name means; see [`Self::resolve_overload`].
    pub(super) fn choose_callable(
        &mut self,
        name: &str,
        type_arguments: &[prism_ast::types::Type],
        args: &[CallArg],
        span: Span,
    ) -> Resolution {
        self.resolve_overload(&Source::Name(name), type_arguments, args, false, span)
    }

    /// The extension named `name` (a table name) on `reached` whose parameter types are
    /// `parameters`, among the overloads the call's context leaves: the `mut` accessor that
    /// pairs with a shared one, which is chosen by its indices (D9 of `overloads`).
    pub(super) fn overload_with_parameters(
        &self,
        reached: &Type,
        name: &str,
        parameters: &[Type],
    ) -> Option<Extension> {
        self.candidates(&Source::Extension {
            reached,
            name,
            operators: true,
        })
        .into_iter()
        .find(|candidate| !candidate.other_receiver && candidate.parts().0 == parameters)
        .and_then(|candidate| candidate.extension)
        .map(|(extension, _)| extension.clone())
    }

    /// The function a read of the overloaded name `name` as a value means (D10 of
    /// `overloads`): the one, in the first level that has one, whose type is `expected` or
    /// converts to it in place. `Err` is `E4041`, with no expected function type or when
    /// none or several functions fit it.
    #[allow(clippy::result_large_err)]
    pub(super) fn overloaded_value(
        &self,
        name: &str,
        expected: Option<&Type>,
        span: Span,
    ) -> Result<Symbol, TypeError> {
        let candidates = self.candidates(&Source::Name(name));
        let functions: Vec<&Candidate> = candidates
            .iter()
            .filter(|candidate| candidate.constructor.is_none())
            .collect();
        let expected = expected.and_then(function_type_of);
        let fitting: Vec<&Candidate> = match expected {
            Some(expected) => {
                let fits = |candidate: &&&Candidate| {
                    !candidate.is_generic() && {
                        let ty = candidate.symbol.ty();
                        &ty == expected || ty.converts_in_place(expected)
                    }
                };
                let level = functions.iter().filter(fits).map(|c| c.level).min();
                functions
                    .iter()
                    .filter(|candidate| Some(candidate.level) == level)
                    .filter(fits)
                    .copied()
                    .collect()
            }
            None => Vec::new(),
        };
        if let [only] = fitting.as_slice() {
            return Ok(only.symbol.as_ref().clone());
        }
        let listed = if fitting.is_empty() {
            &functions
        } else {
            &fitting
        };
        Err(TypeError::AmbiguousOverload {
            name: name.to_string(),
            candidates: listed
                .iter()
                .take(LISTED_CANDIDATES)
                .map(|candidate| candidate.symbol.overload_text())
                .collect(),
            help: match expected {
                Some(expected) if fitting.is_empty() => format!(
                    "none of these functions has the type '{}' expected here",
                    expected
                ),
                _ => format!(
                    "'{}' names several functions: write the function type of the one meant, as in 'val f: (Int) -> Int = {}', or call it in a lambda",
                    name, name
                ),
            },
            span,
        })
    }

    /// Whether a read of `name` as a value must choose among several functions (D10 of
    /// `overloads`): the name binds a set with at least two functions, and no value of its
    /// own (a struct's companion value is what the name means where a value is read).
    pub(super) fn names_overloaded_value(&self, name: &str) -> bool {
        if !self.env.is_overloaded(name) {
            return false;
        }
        if matches!(
            self.env.lookup(name).map(|symbol| &symbol.kind),
            Some(SymbolKind::Variable { .. })
        ) {
            return false;
        }
        self.candidates(&Source::Name(name))
            .iter()
            .filter(|candidate| candidate.constructor.is_none())
            .count()
            > 1
    }

    /// Starts counting the checks of each argument of an overloaded call (debug builds):
    /// [`Self::counted`] panics when one is checked twice.
    fn watch_arguments(&mut self, args: &[CallArg]) {
        #[cfg(debug_assertions)]
        for arg in args {
            self.watched_arguments
                .insert(&arg.value as *const Expr as usize, (0, 0));
            self.overload_argument_checks.0 += 1;
        }
        #[cfg(not(debug_assertions))]
        let _ = args;
    }

    /// Stops counting the checks of the arguments of an overloaded call.
    fn unwatch_arguments(&mut self, args: &[CallArg]) {
        #[cfg(debug_assertions)]
        for arg in args {
            self.watched_arguments
                .remove(&(&arg.value as *const Expr as usize));
        }
        #[cfg(not(debug_assertions))]
        let _ = args;
    }

    /// Runs `check`, which checks `expr`, counting it when `expr` is an argument of an
    /// overloaded call being resolved: each such argument is checked once, whatever the
    /// number of candidates (the `type-system` spec, "Each Argument Is Checked Once"). The
    /// count exists in debug builds only, where a second check panics; a check of the
    /// expression nested in its own check (a checked expression that is inferred, then
    /// fitted) is the same check.
    #[inline(always)]
    pub(super) fn counted<T>(&mut self, expr: &Expr, check: impl FnOnce(&mut Self) -> T) -> T {
        #[cfg(debug_assertions)]
        let watched = {
            let key = expr as *const Expr as usize;
            match self.watched_arguments.get_mut(&key) {
                Some((count, depth)) => {
                    if *depth == 0 {
                        *count += 1;
                        self.overload_argument_checks.1 += 1;
                        assert!(
                            *count <= 1,
                            "the argument '{}' of an overloaded call is checked twice",
                            expr
                        );
                    }
                    *depth += 1;
                    Some(key)
                }
                None => None,
            }
        };
        #[cfg(not(debug_assertions))]
        let _ = expr;
        let result = check(self);
        #[cfg(debug_assertions)]
        if let Some((_, depth)) = watched.and_then(|key| self.watched_arguments.get_mut(&key)) {
            *depth -= 1;
        }
        result
    }
}
