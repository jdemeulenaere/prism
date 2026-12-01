//! Operator functions in the type checker (D3, D5, D6, D9 and D11 of `operator-conventions`).
//!
//! An `operator` function is an extension whose name is one of Kotlin's conventions; operator
//! syntax calls it where the built-in operator does not apply. This module holds the table of
//! conventions, the checks of an `operator` declaration against its convention's shape
//! (`E4035`), the rejection of operator functions a built-in operator always shadows (`E4010`),
//! and the names under which the `mut` accessors (`get`, `next`) are kept beside the shared
//! ones. Each check is a fixed amount of work per declaration.

use super::extensions::ReceiverKey;
use super::TypeChecker;
use crate::error::TypeError;
use crate::scope::SymbolKind;
use crate::types::Type;
use prism_ast::decl::{FunctionBody, FunctionDecl, ReceiverMode};
use prism_ast::Visibility;

/// An operator convention: what a function of its name serves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Convention {
    /// `plus`, `minus`, `times`, `div`, `rem`: a binary arithmetic operator.
    Arithmetic,
    /// `unaryMinus`, `not`: a prefix operator.
    Unary,
    /// `compareTo`: the four ordering operators.
    CompareTo,
    /// `equals`: `==` and `!=`, part of its type (D6).
    Equals,
    /// `contains`: `in` and `!in`.
    Contains,
    /// `get`: indexing, shared or `mut` (D9).
    Get,
    /// `set`: a whole-element indexed write (D10).
    Set,
    /// `invoke`: a call of a value (D12).
    Invoke,
    /// `iterator`, `hasNext`, `next`: the cursor protocol of `for` (D11).
    Iterator,
    HasNext,
    Next,
    /// `componentN`: destructuring (D7 of `data-enum-sealed`).
    Component,
    /// `getValue`: delegated property read (`by`, D2 of `property-delegation`).
    GetValue,
    /// `setValue`: delegated property write (`by`, D2 of `property-delegation`).
    SetValue,
}

/// The convention of a function named `name`, if it names one.
pub(crate) fn convention(name: &str) -> Option<Convention> {
    Some(match name {
        "plus" | "minus" | "times" | "div" | "rem" => Convention::Arithmetic,
        "unaryMinus" | "not" => Convention::Unary,
        "compareTo" => Convention::CompareTo,
        "equals" => Convention::Equals,
        "contains" => Convention::Contains,
        "get" => Convention::Get,
        "set" => Convention::Set,
        "invoke" => Convention::Invoke,
        "iterator" => Convention::Iterator,
        "hasNext" => Convention::HasNext,
        "next" => Convention::Next,
        "getValue" => Convention::GetValue,
        "setValue" => Convention::SetValue,
        name if super::classes::is_component_name(name) => Convention::Component,
        _ => return None,
    })
}

/// The operator a convention serves, as a diagnostic names it.
pub(super) fn served(name: &str) -> &'static str {
    match name {
        "plus" => "'+'",
        "minus" => "'-'",
        "times" => "'*'",
        "div" => "'/'",
        "rem" => "'%'",
        "unaryMinus" => "prefix '-'",
        "not" => "prefix '!'",
        "compareTo" => "'<', '<=', '>' and '>='",
        "equals" => "'==' and '!='",
        "contains" => "'in' and '!in'",
        "get" => "indexing 'a[i]'",
        "set" => "indexed assignment 'a[i] = v'",
        "invoke" => "calls 'a(...)'",
        "iterator" | "hasNext" | "next" => "'for' loops",
        "getValue" | "setValue" => "property delegation ('by')",
        name if super::classes::is_component_name(name) => "destructuring 'val (a, b) = x'",
        _ => "no operator",
    }
}

/// The names of every convention, for the help of an unknown one.
const CONVENTION_NAMES: &str = "plus, minus, times, div, rem, unaryMinus, not, compareTo, equals, contains, get, set, invoke, iterator, hasNext, next, componentN, getValue, setValue, and the hooks drop and clone";

/// A drop or clone hook (D1 of `drop-and-clone-hooks`): an `operator` extension that the
/// language calls when a value of its type is dropped or cloned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Hook {
    /// `operator mut fun T.drop()`.
    Drop,
    /// `operator fun T.clone(): T`.
    Clone,
}

impl Hook {
    /// The hook a function named `name` would be.
    pub(crate) fn named(name: &str) -> Option<Hook> {
        match name {
            "drop" => Some(Hook::Drop),
            "clone" => Some(Hook::Clone),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Hook::Drop => "drop",
            Hook::Clone => "clone",
        }
    }

    /// The hook's declaration for a receiver written `receiver`, as diagnostics show it.
    fn declaration(self, receiver: &str) -> String {
        match self {
            Hook::Drop => format!("operator mut fun {}.drop()", receiver),
            Hook::Clone => format!("operator fun {r}.clone(): {r}", r = receiver),
        }
    }

    /// What a hook of this kind is, for a receiver written `receiver`.
    fn shape(self, receiver: &str) -> String {
        match self {
            Hook::Drop => format!(
                "a drop hook is '{}' declared without a visibility modifier in the file of a struct or enum: a mutable borrow of its value, with no parameter, returning 'Unit'",
                self.declaration(receiver)
            ),
            Hook::Clone => format!(
                "a clone hook is '{}' declared without a visibility modifier in the file of a 'Clone' struct or enum: a shared borrow of its value, with no parameter, returning the clone",
                self.declaration(receiver)
            ),
        }
    }
}

/// The suffix of the extension-table name and declaration path name of a `mut` accessor
/// (`operator mut fun Bag.get`, `operator mut fun Bag.next`), which a type may declare beside a
/// shared one of the same receiver, name and context (D9 and D11).
pub(crate) const MUTABLE_ACCESSOR_SUFFIX: &str = "#mut";

/// Whether an extension named `name`, with receiver `mode` and operator flag `is_operator`, is a
/// `mut` accessor, kept under its own name.
pub(crate) fn is_mutable_accessor(name: &str, mode: ReceiverMode, is_operator: bool) -> bool {
    is_operator && mode == ReceiverMode::Mutable && (name == "get" || name == "next")
}

/// The name an extension is kept and named by: its own, or with
/// [`MUTABLE_ACCESSOR_SUFFIX`] for a `mut` accessor.
pub(crate) fn extension_name(name: &str, mode: ReceiverMode, is_operator: bool) -> String {
    if is_mutable_accessor(name, mode, is_operator) {
        format!("{}{}", name, MUTABLE_ACCESSOR_SUFFIX)
    } else {
        name.to_string()
    }
}

/// The table name of the `mut` accessor named `name` (`get` or `next`).
pub(crate) fn mutable_accessor_name(name: &str) -> String {
    format!("{}{}", name, MUTABLE_ACCESSOR_SUFFIX)
}

impl TypeChecker {
    /// Reports `E4035` for the `operator` function `f` when it is not an extension named by a
    /// convention with its convention's shape (D5): receiver modes, parameters and, when the
    /// result is written, the result (an inferred one is checked once inferred, by
    /// [`Self::check_operator_result`]). `receiver` is the lowered receiver type of an
    /// extension, `None` for a plain function. `member` is set for a member function of a
    /// class or an interface, whose receiver is the object: `compareTo` and `contains` take it
    /// as every member does (D13 of `generic-classes`). Gives whether the declaration is valid.
    pub(super) fn check_operator_declaration(
        &mut self,
        f: &FunctionDecl,
        receiver: Option<&Type>,
        member: bool,
    ) -> bool {
        let report = |checker: &mut Self, message: String, help: Option<String>| {
            checker.errors.push(TypeError::InvalidOperatorDeclaration {
                message,
                help,
                span: f.span,
            });
            false
        };
        // Drop and clone hooks are conventions of their type, with their own rules (D3 of
        // `drop-and-clone-hooks`).
        if let Some(hook) = Hook::named(&f.name) {
            return self.check_hook_declaration(f, receiver, hook);
        }
        let Some(receiver_ty) = receiver else {
            return report(
                self,
                format!(
                    "an operator function needs a receiver: '{}' must be declared as an extension of the operand operator syntax calls it on",
                    f.name
                ),
                Some(format!(
                    "declare it on the type of the left operand, as in 'operator fun Vector2.plus(other: Vector2): Vector2'; operator conventions are {}",
                    CONVENTION_NAMES
                )),
            );
        };
        let Some(convention) = convention(&f.name) else {
            return report(
                self,
                format!("'{}' is no operator convention", f.name),
                Some(format!(
                    "the operator conventions are {}; remove 'operator' to declare an ordinary extension",
                    CONVENTION_NAMES
                )),
            );
        };
        let mode = f
            .receiver
            .as_ref()
            .map_or(ReceiverMode::Shared, |receiver| receiver.mode);
        if f.is_compose {
            return report(
                self,
                format!(
                    "'{}' cannot be a '@Composable fun': operators are not composable",
                    f.name
                ),
                None,
            );
        }
        if f.context.is_some() {
            return report(
                self,
                format!(
                    "'{}' cannot have a context parameter: operator syntax gives no context",
                    f.name
                ),
                None,
            );
        }
        if convention != Convention::Invoke
            && f.params
                .iter()
                .any(|parameter| parameter.default_value.is_some())
        {
            return report(
                self,
                format!(
                    "'{}' cannot have default values: only 'invoke' may have default values",
                    f.name
                ),
                None,
            );
        }
        // As in Kotlin, only the indices of `get` and `set` and the arguments of `invoke` may
        // be a vararg: every other convention takes its one operand as a parameter, and `set`
        // takes the value last (D3 of `vararg`).
        let vararg = f.params.iter().position(|parameter| parameter.is_vararg);
        let vararg_ok = match convention {
            Convention::Get | Convention::Invoke => true,
            Convention::Set => vararg.is_none_or(|index| index + 1 < f.params.len()),
            _ => vararg.is_none(),
        };
        if !vararg_ok {
            let message = if convention == Convention::Set {
                format!(
                    "the value parameter of '{}' cannot be a vararg: only its indices may be",
                    f.name
                )
            } else {
                format!(
                    "'{}' cannot have a vararg parameter: only 'get', 'set' and 'invoke' may have one",
                    f.name
                )
            };
            return report(self, message, None);
        }
        let parameters: Vec<Type> = {
            let type_parameters = self.function_type_parameters(f);
            self.with_type_parameters(type_parameters, |c| {
                f.params.iter().map(|p| c.parameter_type(p)).collect()
            })
        };
        let count = parameters.len();
        let shape = |rule: &str| format!("'{}' serves {}, so it {}", f.name, served(&f.name), rule);
        // Receiver modes.
        let mode_ok = match convention {
            Convention::Arithmetic | Convention::Unary => mode != ReceiverMode::Mutable,
            // A member's receiver is the object, as every member's is (D13 of `generic-classes`,
            // D7 of `kotlin-collections`).
            _ if member => true,
            // An extension on a class or interface takes the object, whatever its mode (an
            // extension on a class takes no receiver mode, `E4044`).
            _ if f.receiver.as_ref().is_some_and(|receiver| {
                matches!(
                    self.lower_type(&receiver.ty),
                    Type::Class { .. } | Type::Interface { .. }
                )
            }) =>
            {
                true
            }
            Convention::CompareTo
            | Convention::Equals
            | Convention::Contains
            | Convention::Iterator
            | Convention::HasNext
            | Convention::GetValue
            | Convention::SetValue => mode == ReceiverMode::Shared,
            // A shared `set` serves types that change through `var` fields, as a state list
            // does (`library-state` D15).
            Convention::Get | Convention::Next | Convention::Set => mode != ReceiverMode::Consuming,
            Convention::Invoke | Convention::Component => true,
        };
        if !mode_ok {
            let required = match convention {
                Convention::Arithmetic | Convention::Unary => {
                    "has a shared or consuming receiver ('fun' or 'consuming fun')"
                }
                Convention::Get | Convention::Next | Convention::Set => {
                    "has a shared or 'mut' receiver ('fun' or 'mut fun')"
                }
                _ => "has a shared receiver ('fun')",
            };
            return report(self, shape(required), None);
        }
        // Parameters.
        let parameters_ok = match convention {
            Convention::Arithmetic | Convention::CompareTo | Convention::Contains => count == 1,
            Convention::Unary | Convention::Iterator | Convention::Component => count == 0,
            Convention::Get => count >= 1,
            Convention::Set => count >= 2,
            Convention::Invoke => true,
            Convention::Equals => {
                count == 1
                    && parameters[0]
                        == Type::Reference {
                            mutable: false,
                            inner: Box::new(receiver_ty.clone()),
                        }
            }
            // Kotlin's protocol takes no parameter (D6 of `kotlin-collections`); the cursor
            // protocol takes the cursor.
            Convention::HasNext => {
                count == 0
                    || count == 1 && matches!(parameters[0], Type::Reference { mutable: false, .. })
            }
            Convention::Next => {
                count == 0
                    || count == 1 && matches!(parameters[0], Type::Reference { mutable: true, .. })
            }
            Convention::GetValue => count == 2,
            Convention::SetValue => count == 3,
        };
        if !parameters_ok {
            let required = match convention {
                Convention::Arithmetic | Convention::CompareTo | Convention::Contains => {
                    "takes one parameter".to_string()
                }
                Convention::Unary | Convention::Component => "takes no parameter".to_string(),
                Convention::Iterator => {
                    "takes no parameter: it returns the initial cursor".to_string()
                }
                Convention::Get => "takes one or more parameters, the indices".to_string(),
                Convention::Set => {
                    "takes the indices and then the value, two or more parameters".to_string()
                }
                Convention::Equals => format!(
                    "takes one parameter of type '&{}', as in 'operator fun {}.equals(other: &{}): Boolean'",
                    receiver_ty, receiver_ty, receiver_ty
                ),
                Convention::HasNext => {
                    "takes no parameter, as in 'hasNext()', or the cursor as a shared borrow, as in 'hasNext(cursor: &Int)'"
                        .to_string()
                }
                Convention::Next => {
                    "takes no parameter, as in 'next()', or the cursor as a mutable borrow, as in 'next(cursor: &mut Int)'"
                        .to_string()
                }
                Convention::GetValue => {
                    "takes two parameters, '(thisRef, property: KProperty<*>)'".to_string()
                }
                Convention::SetValue => {
                    "takes three parameters, '(thisRef, property: KProperty<*>, value)'".to_string()
                }
                Convention::Invoke => unreachable!("invoke takes any parameters"),
            };
            return report(self, shape(&required), None);
        }
        if matches!(convention, Convention::GetValue | Convention::SetValue) {
            let property_param = &parameters[1];
            let unresolved_kproperty = matches!(property_param, Type::Error | Type::Opaque(_));
            if !unresolved_kproperty
                && !crate::types::TypeRelations::is_assignable_in(
                    &Type::k_property_star(),
                    property_param,
                    &self.types,
                )
            {
                return report(
                    self,
                    shape(&format!(
                        "takes 'KProperty<*>' or a supertype ('Any', 'Any?') as its second parameter, not '{}'",
                        property_param
                    )),
                    Some(
                        "import '/prism/core/k_property' and write 'property: KProperty<*>' (or 'property: Any?')".to_string(),
                    ),
                );
            }
        }
        if convention == Convention::Equals && !self.check_equality_operator(f, receiver_ty) {
            return false;
        }
        // A member `set` may give a value, as `MutableList.set` gives the element it replaced
        // (D7 of `kotlin-collections`); indexed assignment discards it.
        if member && convention == Convention::Set {
            return true;
        }
        match &f.return_type {
            Some(annotation) => {
                let type_parameters = self.function_type_parameters(f);
                let result =
                    self.with_type_parameters(type_parameters, |c| c.lower_type(annotation));
                self.check_operator_result(f, &result)
            }
            None if matches!(f.body, Some(FunctionBody::Block(_)) | None) => {
                self.check_operator_result(f, &Type::Unit)
            }
            // An inferred result is checked once inferred.
            None => true,
        }
    }

    /// Reports `E4035` when the result `result` of the `operator` function `f` breaks its
    /// convention: `compareTo` returns `Int`, `equals`, `contains` and `hasNext` return `Bool`,
    /// `set` returns `Unit`, `iterator` a cursor holding no reference, and a `mut` `get` or
    /// `next` a mutable borrow. Gives whether it is valid.
    pub(super) fn check_operator_result(&mut self, f: &FunctionDecl, result: &Type) -> bool {
        if let Some(hook) = Hook::named(&f.name) {
            return self.check_hook_result(f, hook, result);
        }
        let Some(convention) = convention(&f.name) else {
            return true;
        };
        if f.receiver.is_none() || result == &Type::Error {
            return true;
        }
        let mode = f
            .receiver
            .as_ref()
            .map_or(ReceiverMode::Shared, |receiver| receiver.mode);
        let required = match convention {
            Convention::CompareTo if result != &Type::Int => {
                Some("returns 'Int', compared with 0".to_string())
            }
            Convention::Equals | Convention::Contains | Convention::HasNext
                if result != &Type::Bool =>
            {
                Some("returns 'Boolean'".to_string())
            }
            Convention::Set if result != &Type::Unit => Some("returns 'Unit'".to_string()),
            Convention::Iterator => result.reference_outside_functions().map(|_| {
                format!(
                    "returns a cursor holding no reference, such as an index, not '{}': the collection is borrowed for the loop and passed to 'hasNext' and 'next'",
                    result
                )
            }),
            Convention::Get | Convention::Next
                if mode == ReceiverMode::Mutable
                    && !matches!(result, Type::Reference { mutable: true, .. }) =>
            {
                Some(format!(
                    "returns, with a 'mut' receiver, a mutable borrow '&mut E' of the element, not '{}'",
                    result
                ))
            }
            _ => None,
        };
        match required {
            Some(required) => {
                self.errors.push(TypeError::InvalidOperatorDeclaration {
                    message: format!(
                        "'{}' serves {}, so it {}",
                        f.name,
                        served(&f.name),
                        required
                    ),
                    help: None,
                    span: f.span,
                });
                false
            }
            None => true,
        }
    }

    /// The rules of an `equals` operator beyond its shape (D6): declared in the file of its
    /// type, a non-generic struct or enum, with that type's visibility. Reports `E4035` and
    /// gives whether they hold.
    fn check_equality_operator(&mut self, f: &FunctionDecl, receiver_ty: &Type) -> bool {
        let own = |id: &prism_typed_tree::NominalId| id.module == self.module_path;
        let (id, generic) = match receiver_ty {
            Type::Struct { id, arguments } | Type::Enum { id, arguments } if own(id) => (
                id.clone(),
                !arguments.is_empty() || !self.types.parameters(id).is_empty(),
            ),
            _ => {
                self.errors.push(TypeError::InvalidOperatorDeclaration {
                    message: format!(
                        "an equality operator of '{}' cannot be declared here: a type's 'equals' is declared in the type's own file",
                        receiver_ty
                    ),
                    help: Some(
                        "'==' calls a type's 'equals' wherever its values are compared, so it belongs to the type's declaration; a built-in type keeps its equality".to_string(),
                    ),
                    span: f.span,
                });
                return false;
            }
        };
        if generic {
            self.errors.push(TypeError::InvalidOperatorDeclaration {
                message: format!(
                    "'{}' is generic, and an equality operator is declared only for a non-generic struct or enum",
                    id.name
                ),
                help: None,
                span: f.span,
            });
            return false;
        }
        let visibility = match self.env.lookup(&id.name).map(|symbol| &symbol.kind) {
            Some(SymbolKind::Struct { visibility, .. } | SymbolKind::Enum { visibility, .. }) => {
                *visibility
            }
            _ => f.visibility,
        };
        if visibility != f.visibility {
            let written = |v: Visibility| match v {
                Visibility::Private => "private (no modifier)".to_string(),
                other => format!("'{}'", other.as_str()),
            };
            self.errors.push(TypeError::InvalidOperatorDeclaration {
                message: format!(
                    "the equality operator of '{}' is {}, but '{}' is {}: a type's 'equals' has the type's visibility",
                    id.name,
                    written(f.visibility),
                    id.name,
                    written(visibility)
                ),
                help: None,
                span: f.span,
            });
            return false;
        }
        true
    }

    /// Reports `E4035` when the drop or clone hook `f` breaks the rules of D3, D4 and D6 of
    /// `drop-and-clone-hooks`: an extension of a struct or enum of this file that is not
    /// intrinsic, without a visibility modifier, `compose`, context or default values, with a
    /// `mut` receiver for `drop` and a shared one for `clone`, no parameter, the type's own type
    /// parameters in order (unbounded, or bounded by `Clone` for a marker parameter of a clone
    /// hook) and the result `Unit` or the type; no drop hook on a `Copy` type, a clone hook beside
    /// the drop hook of a `Clone` type, and clone hooks only on `Clone` types that are not `Copy`.
    /// A fixed amount of work. Gives whether the declaration is valid.
    fn check_hook_declaration(
        &mut self,
        f: &FunctionDecl,
        receiver: Option<&Type>,
        hook: Hook,
    ) -> bool {
        let report = |checker: &mut Self, message: String, help: Option<String>| {
            checker.errors.push(TypeError::InvalidOperatorDeclaration {
                message,
                help,
                span: f.span,
            });
            false
        };
        // The receiver as written in the type's own file (`Pair<A, B>`), or `T`.
        let written = |checker: &Self, ty: Option<&Type>| -> String {
            match ty {
                Some(Type::Struct { id, .. } | Type::Enum { id, .. }) => {
                    let parameters = checker.types.parameters(id);
                    if parameters.is_empty() {
                        id.name.clone()
                    } else {
                        let names: Vec<&str> = parameters.iter().map(|p| p.name.as_str()).collect();
                        format!("{}<{}>", id.name, names.join(", "))
                    }
                }
                _ => "T".to_string(),
            }
        };
        let Some(receiver_ty) = receiver else {
            return report(self, hook.shape("T"), None);
        };
        let (id, arguments) = match receiver_ty {
            Type::Struct { id, arguments } | Type::Enum { id, arguments }
                if *id != prism_typed_tree::NominalId::builtin_range() =>
            {
                (id.clone(), arguments.clone())
            }
            _ => return report(self, hook.shape("T"), None),
        };
        let receiver_name = written(self, Some(receiver_ty));
        if id.module != self.module_path {
            return report(
                self,
                format!(
                    "a {} hook of '{}' cannot be declared here: a {} hook belongs to the file declaring '{}'",
                    hook.name(),
                    id.name,
                    hook.name(),
                    id.name
                ),
                Some(format!(
                    "a type's hooks run wherever its values are {}, so they are declared beside the type, as '{}'",
                    match hook {
                        Hook::Drop => "dropped",
                        Hook::Clone => "cloned",
                    },
                    hook.declaration(&receiver_name)
                )),
            );
        }
        let mode = f
            .receiver
            .as_ref()
            .map_or(ReceiverMode::Shared, |receiver| receiver.mode);
        let mode_ok = match hook {
            Hook::Drop => mode == ReceiverMode::Mutable,
            Hook::Clone => mode == ReceiverMode::Shared,
        };
        let defaults = f.params.iter().any(|p| p.default_value.is_some());
        if f.visibility != Visibility::Private
            || !mode_ok
            || !f.params.is_empty()
            || f.is_compose
            || f.context.is_some()
            || defaults
        {
            return report(self, hook.shape(&receiver_name), None);
        }
        // The type's own type parameters, in order: a hook serves every instantiation.
        let parameter_count = self.types.parameters(&id).len();
        let marker_parameters = self.types.marker_parameters(&id).to_vec();
        let own_parameters = self.types.parameters(&id);
        let in_order = f.type_parameters.len() == parameter_count
            && arguments.len() == parameter_count
            && arguments.iter().enumerate().all(|(index, argument)| {
                matches!(argument, Type::Parameter(parameter) if parameter.index as usize == index)
            })
            && f
                .type_parameters
                .iter()
                .zip(own_parameters)
                .all(|(written, own)| written.name == own.name);
        let bounds_ok = f
            .type_parameters
            .iter()
            .enumerate()
            .all(|(index, parameter)| match (hook, parameter.bound) {
                (_, None) => true,
                (Hook::Clone, Some(prism_ast::TypeMarker::Clone)) => {
                    marker_parameters.contains(&(index as u32))
                }
                _ => false,
            });
        if !in_order || !bounds_ok {
            let rule = match hook {
                Hook::Drop => "with its type parameters in order and unbounded",
                Hook::Clone => {
                    "with its type parameters in order, each unbounded or, for a parameter the marker depends on, bounded by 'Clone'"
                }
            };
            return report(
                self,
                format!(
                    "a {} hook of '{}' is declared for every '{}', {}",
                    hook.name(),
                    id.name,
                    receiver_name,
                    rule
                ),
                Some(format!("declare it as '{}'", {
                    let parameters: Vec<String> = self
                        .types
                        .parameters(&id)
                        .iter()
                        .map(|p| p.name.clone())
                        .collect();
                    let list = if parameters.is_empty() {
                        String::new()
                    } else {
                        format!("<{}> ", parameters.join(", "))
                    };
                    hook.declaration(&receiver_name)
                        .replacen("fun ", &format!("fun {}", list), 1)
                })),
            );
        }
        // Markers (D4 and D6).
        let marker = self.types.marker(&id);
        match hook {
            Hook::Drop if marker == Some(prism_ast::TypeMarker::Copy) => {
                return report(
                    self,
                    format!(
                        "'{}' is ': Copy', so it cannot have a drop hook: a 'Copy' value is copied bitwise wherever it is read, so a hook would run once per copy",
                        id.name
                    ),
                    Some(format!("remove ': Copy' from '{}'", id.name)),
                );
            }
            Hook::Drop
                if marker == Some(prism_ast::TypeMarker::Clone)
                    && !self.types.has_clone_hook(&id) =>
            {
                return report(
                    self,
                    format!(
                        "'{}' is ': Clone' and has a drop hook, so it needs a clone hook: a field-by-field clone would duplicate what its drop hook releases",
                        id.name
                    ),
                    Some(format!(
                        "declare '{}', building a value that owns its own resources",
                        Hook::Clone.declaration(&receiver_name)
                    )),
                );
            }
            Hook::Clone if marker == Some(prism_ast::TypeMarker::Copy) => {
                return report(
                    self,
                    format!(
                        "'{}' is ': Copy', so it cannot have a clone hook: a 'Copy' value is copied bitwise, and cloning it is a copy",
                        id.name
                    ),
                    None,
                );
            }
            Hook::Clone if marker.is_none() => {
                return report(
                    self,
                    format!(
                        "'{}' is not ': Clone', so it cannot have a clone hook",
                        id.name
                    ),
                    Some(format!(
                        "declare '{}' with the marker, as in 'struct {} : Clone'",
                        id.name, id.name
                    )),
                );
            }
            _ => {}
        }
        match &f.return_type {
            Some(annotation) => {
                let type_parameters = self.function_type_parameters(f);
                let result =
                    self.with_type_parameters(type_parameters, |c| c.lower_type(annotation));
                self.check_hook_result(f, hook, &result)
            }
            None if matches!(f.body, Some(FunctionBody::Block(_)) | None) => {
                self.check_hook_result(f, hook, &Type::Unit)
            }
            // An inferred result is checked once inferred.
            None => true,
        }
    }

    /// Reports `E4035` when the hook `f` does not return what its kind returns: `Unit` for a
    /// drop hook, its receiver's type for a clone hook. Gives whether it is valid.
    fn check_hook_result(&mut self, f: &FunctionDecl, hook: Hook, result: &Type) -> bool {
        let Some(receiver) = f.receiver.as_ref() else {
            return true;
        };
        if result == &Type::Error {
            return true;
        }
        let type_parameters = self.function_type_parameters(f);
        let receiver_ty =
            self.with_type_parameters(type_parameters, |c| c.lower_type(&receiver.ty));
        let expected = match hook {
            Hook::Drop => Type::Unit,
            Hook::Clone => receiver_ty.clone(),
        };
        if *result == expected || receiver_ty == Type::Error {
            return true;
        }
        let written = match &receiver_ty {
            Type::Struct { id, .. } | Type::Enum { id, .. } => {
                let parameters = self.types.parameters(id);
                if parameters.is_empty() {
                    id.name.clone()
                } else {
                    let names: Vec<&str> = parameters.iter().map(|p| p.name.as_str()).collect();
                    format!("{}<{}>", id.name, names.join(", "))
                }
            }
            _ => "T".to_string(),
        };
        self.errors.push(TypeError::InvalidOperatorDeclaration {
            message: hook.shape(&written),
            help: None,
            span: f.span,
        });
        false
    }

    /// Reports `E4010` for the operator function `f` on `receiver_ty` with parameter types
    /// `parameters` when a built-in operator always serves its uses (D3): arithmetic, unary and
    /// ordering operators on `Int`, `Double`, `Char`, `Bool` and `String` for operand types the
    /// built-in accepts, and the indexing, iteration and membership conventions on `List` and
    /// `Range` (`get` and `set` on `String`). Gives whether it reported.
    pub(super) fn check_builtin_operator_clash(
        &mut self,
        f: &FunctionDecl,
        receiver_ty: &Type,
        parameters: &[Type],
    ) -> bool {
        // A built-in operator reads its operands through their `&`, `&mut` and `Heap<T>`
        // layers, so it shadows functions on and for such layers too.
        let operand = |ty: &Type| super::ownership::peel_indirection(ty).clone();
        let receiver_ty = super::ownership::peel_indirection(receiver_ty);
        let range = matches!(receiver_ty, Type::Struct { id, .. } if *id == prism_typed_tree::NominalId::builtin_range());
        let clash = match (f.name.as_str(), receiver_ty) {
            ("plus" | "minus" | "times" | "div" | "rem", ty)
                if ty.is_number() || matches!(ty, Type::String | Type::Char) =>
            {
                parameters.len() == 1 && {
                    let op = match f.name.as_str() {
                        "plus" => prism_ast::BinaryOp::Add,
                        "minus" => prism_ast::BinaryOp::Sub,
                        "times" => prism_ast::BinaryOp::Mul,
                        "div" => prism_ast::BinaryOp::Div,
                        _ => prism_ast::BinaryOp::Mod,
                    };
                    super::expressions::arithmetic_result(op, receiver_ty, &operand(&parameters[0]))
                        .is_some()
                }
            }
            ("unaryMinus", ty) if ty.is_number() => parameters.is_empty(),
            ("not", Type::Bool) => parameters.is_empty(),
            ("compareTo", ty) if ty.is_number() || *ty == Type::Char => {
                parameters.len() == 1
                    && super::expressions::ordering_type(receiver_ty, &operand(&parameters[0]))
                        .is_some()
            }
            ("get" | "set" | "iterator" | "hasNext" | "next" | "contains", _) if range => true,
            ("get" | "set", Type::String) => true,
            _ => false,
        };
        if clash {
            let constructor = receiver_ty.to_string();
            self.errors.push(TypeError::UncallableExtension {
                message: format!(
                    "operator '{}.{}' can never be called: the built-in operator always takes precedence for {}",
                    constructor,
                    f.name,
                    served(&f.name)
                ),
                span: f.span,
            });
        }
        clash
    }

    /// Reports `E4035` when the file declares both a shared and a `mut` accessor `f` (`get` or
    /// `next`) of one receiver and of the same parameter types whose element types disagree
    /// (D9): the shared one's result is `&E` or `E`, the `mut` one's `&mut E`. Accessors
    /// overloaded on their indices pair by their parameter types (D1 of `overloads`); a
    /// `mut` one that no shared one pairs with is reported once every accessor is
    /// registered ([`Self::check_unpaired_accessors`]).
    pub(super) fn check_accessor_pair(
        &mut self,
        f: &FunctionDecl,
        key: &(ReceiverKey, String),
        context: &Option<Type>,
        signature: &Type,
    ) {
        if !f.is_operator || !(f.name == "get" || f.name == "next") {
            return;
        }
        let mode = f
            .receiver
            .as_ref()
            .map_or(ReceiverMode::Shared, |receiver| receiver.mode);
        let other_name = if mode == ReceiverMode::Mutable {
            f.name.clone()
        } else {
            mutable_accessor_name(&f.name)
        };
        let other_key = (key.0.clone(), other_name);
        let Type::Fn { params, .. } = signature else {
            return;
        };
        let Some(other) = self
            .own_extensions
            .get(&other_key)
            .and_then(|extensions| {
                extensions
                    .of_context(context)
                    .iter()
                    .map(|(_, extension)| extension)
                    .find(|extension| {
                        extension.is_operator
                            && matches!(
                                &extension.symbol.kind,
                                SymbolKind::Function {
                                    fn_type: Type::Fn { params: other, .. },
                                    ..
                                } if other == params
                            )
                    })
            })
            .cloned()
        else {
            return;
        };
        let SymbolKind::Function {
            fn_type: other_fn, ..
        } = &other.symbol.kind
        else {
            return;
        };
        let (shared, mutable) = if mode == ReceiverMode::Mutable {
            (other_fn, signature)
        } else {
            (signature, other_fn)
        };
        let (
            Type::Fn {
                params: shared_params,
                ret: shared_ret,
                ..
            },
            Type::Fn {
                params: mutable_params,
                ret: mutable_ret,
                ..
            },
        ) = (shared, mutable)
        else {
            return;
        };
        if **shared_ret == Type::Error || **mutable_ret == Type::Error {
            return;
        }
        let shared_element = match shared_ret.as_ref() {
            Type::Reference {
                mutable: false,
                inner,
            } => inner.as_ref(),
            other => other,
        };
        let mutable_element = match mutable_ret.as_ref() {
            Type::Reference {
                mutable: true,
                inner,
            } => inner.as_ref(),
            other => other,
        };
        debug_assert_eq!(
            shared_params, mutable_params,
            "paired by their parameter types"
        );
        if shared_element != mutable_element {
            self.errors.push(TypeError::InvalidOperatorDeclaration {
                message: format!(
                    "the shared and the 'mut' '{}' of one type must take the same parameters and reach the same element type: one returns '{}', the other '{}'",
                    f.name, shared_ret, mutable_ret
                ),
                help: Some(format!(
                    "declare the pair as 'operator fun T.{}(...): &E' and 'operator mut fun T.{}(...): &mut E'",
                    f.name, f.name
                )),
                span: f.span,
            });
        }
    }

    /// Reports `E4035` for each `mut` accessor (`get` or `next`) of the file that no shared
    /// accessor of its receiver, context and parameter types pairs with, when the receiver
    /// has shared ones: a read of the same indices would find no function to call. Run once
    /// every extension of the file is registered, so that the order of the declarations
    /// does not matter. A type that declares only `mut` accessors is left alone.
    pub(super) fn check_unpaired_accessors(&mut self) {
        let mut unpaired = Vec::new();
        for (key, extensions) in &self.own_extensions {
            let Some(name) = key.1.strip_suffix(MUTABLE_ACCESSOR_SUFFIX) else {
                continue;
            };
            let Some(shared) = self.own_extensions.get(&(key.0.clone(), name.to_string())) else {
                continue;
            };
            for context in extensions.declared_contexts() {
                let shared = shared.of_context(context);
                if !shared.iter().any(|(_, extension)| extension.is_operator) {
                    continue;
                }
                for (_, mutable) in extensions.of_context(context) {
                    let paired = shared.iter().any(|(_, extension)| {
                        extension.is_operator
                            && extension.symbol.same_parameter_types(&mutable.symbol)
                    });
                    if mutable.is_operator && !paired {
                        unpaired.push((
                            name.to_string(),
                            mutable.symbol.overload_text(),
                            mutable.symbol.span,
                        ));
                    }
                }
            }
        }
        // In source order, whatever the order of the table.
        unpaired.sort_by_key(|(_, _, span)| span.start);
        for (name, declared, span) in unpaired {
            self.errors.push(TypeError::InvalidOperatorDeclaration {
                message: format!(
                    "the shared and the 'mut' '{}' of one type must take the same parameters and reach the same element type: no shared '{}' takes the parameters of '{}'",
                    name, name, declared
                ),
                help: Some(format!(
                    "declare the pair as 'operator fun T.{}(...): &E' and 'operator mut fun T.{}(...): &mut E'",
                    name, name
                )),
                span,
            });
        }
    }
}
