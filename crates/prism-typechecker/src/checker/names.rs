//! Names: how an identifier, a written type and a member of a built-in type are resolved.
//!
//! Value names resolve through the scopes of [`crate::scope::ScopeStack`] (locals, the module,
//! then the import layer) to typed-tree nodes; written types are lowered by binding each name
//! they mention; the members of the built-in types come from the file's imports, then from
//! the member modules. This module also reports the names a file may not use: hidden
//! (`E4007`), exported by several imports (`E4012`) or defined in a module the file does not
//! import (`E4014`), with their help; and it binds the locals of the body being checked.

use super::extensions::{Extension, ExtensionLookup, ReceiverKey};
use super::ownership::{peel_indirection, peel_references, HEAP, RC};
use super::{TypeChecker, IMPLICIT_PARAMETER, THIS};
use crate::error::{MissingImplicitParameter, TypeError};
use crate::scope::{is_type_symbol, ImportLookup, Mutability, Symbol, SymbolKind};
use crate::types::{NominalId, Type, TypeParameter, BUILTIN_MODULE};
use prism_abi::AbiType;
use prism_ast::expr::{Expr, ExprKind};
use prism_ast::{Span, Visibility};
use prism_typed_tree::{
    BuiltinFunction, DeclarationPath, ExpressionId, ExpressionKind, Local, LocalKind,
};

impl TypeChecker {
    /// The intrinsic member named `name` of the type constructor of `receiver`, declared or
    /// imported by the file, else of the member modules (D2 of `explicit-library`).
    pub(super) fn member(&self, receiver: &Type, name: &str) -> Option<&Extension> {
        // A member function or a written accessor of a class, when it is visible here (D9
        // and D14 of `classes`).
        if let Type::Class { id, .. } | Type::Interface { id, .. } = receiver {
            // The type's own, then one it inherits (D6 of `interfaces-and-inheritance`).
            return self.class_member_extension(id, name).or_else(|| {
                let owner = self.inherited_owner(id, name)?;
                self.class_member_extension(&owner, name)
            });
        }
        let key = (ReceiverKey::of(receiver), name.to_string());
        self.members
            .get(&key)
            .or_else(|| self.member_scope.as_ref()?.member(&key))
    }

    /// Whether `receiver` has a member property named `name` (`length` of `String`, `size`
    /// and `indices` of `List<T>`), which reads like a field.
    pub(super) fn has_member_property(&self, receiver: &Type, name: &str) -> bool {
        self.member(receiver, name)
            .is_some_and(|member| member.property)
    }

    /// Whether `receiver` has a member function named `name`, intrinsic or written in Prism.
    fn has_member_function(&self, receiver: &Type, name: &str) -> bool {
        self.member(receiver, name)
            .is_some_and(|member| !member.property)
    }

    /// The built-in a call of the plain function `module::name` lowers to, when that function
    /// is an intrinsic the file declares or imports.
    pub(super) fn intrinsic_function(&self, module: &str, name: &str) -> Option<BuiltinFunction> {
        let key = (module.to_string(), name.to_string());
        self.intrinsic_functions.get(&key).copied()
    }

    /// Whether the plain function `path` is an external function the file declares or imports.
    pub(super) fn is_external(&self, path: &DeclarationPath) -> bool {
        self.externals.contains(path)
    }

    /// The built-in a bare callee names when it resolves to an intrinsic function, the file's
    /// own or an import's, found as any name is, so a local or parameter of the name shadows
    /// it.
    pub(super) fn intrinsic_callee(&self, callee: &Expr) -> Option<BuiltinFunction> {
        let ExprKind::Ident(name) = &callee.kind else {
            return None;
        };
        match &self.env.lookup(name)?.kind {
            SymbolKind::Function { module, .. } => self.intrinsic_function(module, name),
            _ => None,
        }
    }

    /// Binds a type name in the current scope: a declared or imported struct or enum gives its
    /// identity, and `Range` with no user declaration gives the built-in range type.
    /// An ambiguous imported type name gives the error type (`E4012` is reported by
    /// [`Self::check_annotation_names`]).
    fn bind_type_name(&self, name: &str) -> Option<Type> {
        // A class nested in a class around the body being checked, by its own name, or
        // `Outer.Inner` (D15 of `classes`).
        if !self.class_scope.is_empty() || name.contains('.') {
            if let Some(id) = self.class_type_named(name) {
                return Some(self.object_type(&id));
            }
        }
        if let Some(sym) = self.env.lookup_type(name) {
            // A type this file may not use is reported by `check_annotation_names` (`E4007`);
            // the error type avoids an `E4006` for each use of a value annotated with it,
            // whose fields the file does not see.
            return Some(match self.visibility_error(sym, Span::dummy()) {
                Some(_) => Type::Error,
                None => sym.ty(),
            });
        }
        match self.env.lookup_import(name, is_type_symbol) {
            ImportLookup::Ambiguous(_) => Some(Type::Error),
            _ if name == "Range" => Some(Type::plain_struct(NominalId::builtin_range())),
            // Reported as `E4014` by `check_annotation_names`; `Error` avoids a follow-on `E4006`.
            _ if self.unimported_type_named(name).is_some() => Some(Type::Error),
            _ => None,
        }
    }

    // Also ownership: the reference, `Heap<T>` and `Rc<T>` forms of a written type.
    /// Lowers an annotation to a semantic type, binding each name where the annotation appears:
    /// first to a type parameter in scope, then to a declared or imported struct or enum, with
    /// its type arguments (D12 of `generics`). Names with no declaration stay opaque, and
    /// [`Self::check_annotation_names`] records them (D15 of `explicit-library`). A type
    /// written with the wrong number of type arguments is the error type; that and the other
    /// annotation errors are reported once, by [`Self::check_annotation_names`].
    pub fn lower_type(&self, ast_ty: &prism_ast::types::Type) -> Type {
        use prism_ast::types::TypeKind;
        match &ast_ty.kind {
            TypeKind::Named { name, type_args } => {
                // A name a class the checker writes declares a parameter with (D18 of
                // `interfaces-and-inheritance`).
                if let Some(ty) = self.synthesized_type(name) {
                    return ty;
                }
                if let Some(parameter) = self.scoped_type_parameter(name) {
                    return if type_args.is_empty() {
                        parameter.as_type()
                    } else {
                        Type::Error
                    };
                }
                match name.as_str() {
                    "Byte" => return Type::Byte,
                    "Short" => return Type::Short,
                    "Int" => return Type::Int,
                    "Long" => return Type::Long,
                    "Float" => return Type::Float,
                    "Double" => return Type::Double,
                    "Bool" | "Boolean" => return Type::Bool,
                    "Char" => return Type::Char,
                    "String" => return Type::String,
                    "Unit" => return Type::Unit,
                    "Nothing" => return Type::Nothing,
                    "Any" => return Type::Any,
                    // The runtime's arrays exist in the bundled library only (D3 of
                    // `kotlin-collections`): elsewhere the names are unknown.
                    "WordArray" if self.in_library && type_args.is_empty() => {
                        return Type::WordArray
                    }
                    "IntArray" if self.in_library && type_args.is_empty() => return Type::IntArray,
                    "Heap" => {
                        return match type_args.as_slice() {
                            [inner] => Type::Heap(Box::new(self.lower_type(inner))),
                            _ => Type::Error,
                        }
                    }
                    // `List` is Kotlin's interface, a name of the member file `list` (D11 of
                    // `kotlin-collections`), bound as any type name below.
                    RC => {
                        return match type_args.as_slice() {
                            [inner] => Type::Rc(Box::new(self.lower_type(inner))),
                            _ => Type::Error,
                        }
                    }
                    _ => {}
                }
                let arguments: Vec<Type> = type_args.iter().map(|a| self.lower_type(a)).collect();
                match self.bind_type_name(name) {
                    Some(Type::Struct { id, .. }) => {
                        if self.types.parameters(&id).len() != arguments.len() {
                            return Type::Error;
                        }
                        Type::Struct { id, arguments }
                    }
                    Some(Type::Enum { id, .. }) => {
                        if self.types.parameters(&id).len() != arguments.len() {
                            return Type::Error;
                        }
                        Type::Enum { id, arguments }
                    }
                    Some(Type::EnumClass(id)) => {
                        if !arguments.is_empty() {
                            return Type::Error;
                        }
                        Type::EnumClass(id)
                    }
                    // A class or an interface with its written arguments (D6 of
                    // `generic-classes`); a wrong count is reported by
                    // `check_annotation_names` (`E4020`).
                    Some(Type::Class { id, .. }) => {
                        if self.types.nominal_parameters(&id).len() != arguments.len() {
                            return Type::Error;
                        }
                        Type::Class { id, arguments }
                    }
                    Some(Type::Interface { id, .. }) => {
                        if self.types.nominal_parameters(&id).len() != arguments.len() {
                            return Type::Error;
                        }
                        Type::Interface { id, arguments }
                    }
                    Some(other) => other,
                    None => Type::Opaque(name.clone()),
                }
            }
            TypeKind::Nullable(inner) => Type::Nullable(Box::new(self.lower_type(inner))),
            TypeKind::Reference { mutable, inner } => Type::Reference {
                mutable: *mutable,
                inner: Box::new(self.lower_type(inner)),
            },
            TypeKind::Unit => Type::Unit,
            TypeKind::Star => Type::star(),
            TypeKind::Function {
                is_compose,
                receiver,
                params,
                return_type,
            } => {
                // The receiver is the first parameter, a borrow of its type.
                let mut lowered = Vec::with_capacity(params.len() + 1);
                if let Some(receiver) = receiver {
                    lowered.push(Type::Reference {
                        mutable: receiver.mutable,
                        inner: Box::new(self.lower_type(&receiver.ty)),
                    });
                }
                lowered.extend(params.iter().map(|p| self.lower_type(p)));
                Type::Fn {
                    is_compose: *is_compose,
                    receiver: receiver.is_some(),
                    params: lowered,
                    ret: Box::new(self.lower_type(return_type)),
                }
            }
        }
    }

    /// [`Self::lower_type`] with `parameters` as the type parameters in scope.
    pub(super) fn lower_type_with_parameters(
        &self,
        ast_ty: &prism_ast::types::Type,
        parameters: &[TypeParameter],
    ) -> Type {
        // The scope is read through `&self`: lowering with a temporary scope needs a copy of
        // the checker's only for the types that name a parameter, which a bound always does.
        let mut lowered = self.lower_type(ast_ty);
        replace_opaque_parameters(&mut lowered, parameters);
        lowered
    }

    /// The type parameter named `name` in scope, if any: the declaration's own, else those of
    /// the class or interface whose body is being checked (D6 of `generic-classes`). A nested
    /// class does not see the type parameters of the class around it; an object expression's
    /// body sees those of the class it is written in.
    pub(super) fn scoped_type_parameter(&self, name: &str) -> Option<&TypeParameter> {
        if let Some(parameter) = self.type_parameter_scope.iter().find(|p| p.name == name) {
            return Some(parameter);
        }
        for class in self.class_scope.iter().rev() {
            if let Some(parameter) = self
                .types
                .nominal_parameters(class)
                .iter()
                .find(|p| p.name == name)
            {
                return Some(parameter);
            }
            if !self.is_object_class(class) {
                break;
            }
        }
        None
    }

    /// Runs `f` with `parameters` as the type parameters in scope, restoring the outer scope
    /// afterwards. Generic declarations do not nest, so the scope is replaced, not extended.
    pub(super) fn with_type_parameters<T>(
        &mut self,
        parameters: Vec<TypeParameter>,
        f: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let outer = std::mem::replace(&mut self.type_parameter_scope, parameters);
        let result = f(self);
        self.type_parameter_scope = outer;
        result
    }

    /// Resolves an identifier, reporting `E4001` when it is unknown and `E4007` when it names a
    /// `package` symbol of another package.
    pub(super) fn resolve_ident(&mut self, name: &str, span: Span) -> Option<Symbol> {
        match self.env.resolve(name, span) {
            Ok(sym) => {
                let sym = sym.clone();
                self.check_visibility(&sym, span);
                Some(sym)
            }
            Err(TypeError::UnresolvedSymbol { .. }) if name == HEAP || name == RC => {
                // The box constructor can only be called.
                self.errors.push(TypeError::BuiltinFunctionAsValue {
                    name: name.to_string(),
                    span,
                });
                None
            }
            Err(TypeError::UnresolvedSymbol { .. }) if name == IMPLICIT_PARAMETER => {
                // No closure around this use binds `it`: say why the innermost one has none (D6
                // of `implicit-it`).
                let missing = match self
                    .missing_implicit_parameter
                    .clone()
                    .unwrap_or(MissingImplicitParameter::OutsideClosures)
                {
                    // Name the closure's type, from the return type and compose flag its body is
                    // checked with, rather than keep it for every closure.
                    MissingImplicitParameter::NoExpectedParameters {
                        receiver,
                        function_type: None,
                    } => {
                        let function_type = self.current_expected_return.clone().map(|ret| {
                            let params: Vec<Type> = receiver.iter().cloned().collect();
                            Type::Fn {
                                is_compose: self.is_in_compose(),
                                receiver: receiver.is_some(),
                                params,
                                ret: Box::new(ret),
                            }
                        });
                        MissingImplicitParameter::NoExpectedParameters {
                            receiver,
                            function_type,
                        }
                    }
                    other => other,
                };
                self.errors
                    .push(TypeError::UnresolvedImplicitParameter { missing, span });
                None
            }
            Err(TypeError::UnresolvedSymbol { .. })
                if self.hidden_receiver_field(name, span).is_some() =>
            {
                // Nothing else resolves a bare name that a hidden field of the receiver has (D3
                // of `field-visibility`).
                let error = self
                    .hidden_receiver_field(name, span)
                    .expect("checked above");
                self.errors.push(error);
                None
            }
            Err(TypeError::UnresolvedSymbol { .. })
                if self.hidden_receiver_member(name, span).is_some() =>
            {
                // A member of a receiver's class that is hidden here takes no part in
                // resolving the name, and nothing else has it: say that it is hidden rather
                // than unknown (D14 of `classes`).
                let error = self
                    .hidden_receiver_member(name, span)
                    .expect("checked above");
                self.errors.push(error);
                None
            }
            Err(TypeError::UnresolvedSymbol { .. })
                if self.unimported_type_named(name).is_some() =>
            {
                // The name is a type that reached this file through an import's signature: to
                // construct it or name its variants, the file must import its module.
                let id = self.unimported_type_named(name).expect("checked above");
                self.errors.push(TypeError::MemberOfUnimportedType {
                    type_name: id.name,
                    module: id.module,
                    span,
                });
                None
            }
            // The name may be an extension of the implicit receiver that a file not imported
            // declares: the error carries the receiver for the help of its import.
            Err(TypeError::UnresolvedSymbol {
                name,
                span,
                import_suggestions,
                ..
            }) => {
                self.errors.push(TypeError::UnresolvedSymbol {
                    name,
                    span,
                    import_suggestions,
                    receiver: self.implicit_receiver_type(),
                });
                None
            }
            Err(err) => {
                self.errors.push(err);
                None
            }
        }
    }

    /// Records every struct and enum `ty` names, so `E4014` can name types that reached this
    /// file through an import's signature.
    /// Records `id` among the nominal types known by the name `name`, after those known
    /// before it. A shared table's entry that already lists it is not copied (D26 of
    /// `kotlin-collections`).
    pub(super) fn note_seen_nominal(&mut self, name: &str, id: &NominalId) {
        if self
            .seen_nominals
            .get(name)
            .is_some_and(|ids| ids.contains(id))
        {
            return;
        }
        self.seen_nominals
            .get_or_insert_with(name.to_string(), Vec::new)
            .push(id.clone());
    }

    pub(super) fn record_nominals(&mut self, ty: &AbiType) {
        match ty {
            AbiType::Nominal {
                module,
                name,
                args,
                marker,
                marker_parameters,
                ..
            } => {
                let id = NominalId::new(module.clone(), name.clone());
                self.types
                    .insert_marker(id.clone(), *marker, marker_parameters.clone());
                self.note_seen_nominal(name, &id);
                args.iter().for_each(|a| self.record_nominals(a));
            }
            AbiType::Unbound { args, .. } => args.iter().for_each(|a| self.record_nominals(a)),
            AbiType::Nullable(inner)
            | AbiType::Heap(inner)
            | AbiType::Rc(inner)
            | AbiType::Ref { inner, .. } => self.record_nominals(inner),
            AbiType::Fn { params, ret, .. } => {
                params.iter().for_each(|p| self.record_nominals(p));
                self.record_nominals(ret);
            }
            AbiType::Prim(_)
            | AbiType::Unit
            | AbiType::Range
            | AbiType::Star
            | AbiType::Parameter { .. } => {}
        }
    }

    /// Whether the module defining `id` is out of this file's reach: neither the file itself,
    /// the built-in module, nor a direct import (D9 of `typechecker-soundness`).
    pub(super) fn is_unimported(&self, id: &NominalId) -> bool {
        id.module != self.module_path
            && id.module != BUILTIN_MODULE
            && !self.direct_imports.contains(&id.module)
    }

    /// The help clause pointing at the module of `ty`, a struct or enum read through its `&`,
    /// `&mut` and `Heap<T>` layers, when the file does not import that module, whose operator
    /// functions it then cannot see (D3 of `operator-conventions`): `'Vector2' is defined in
    /// module 'geometry/vector', which this file does not import: add 'import /geometry/vector'`.
    /// Computed on error paths only.
    pub(super) fn unimported_module_help(&self, ty: &Type) -> Option<String> {
        match peel_indirection(ty) {
            Type::Struct { id, .. } | Type::Enum { id, .. } | Type::Class { id, .. }
                if self.is_unimported(id) =>
            {
                Some(format!(
                    "'{}' is defined in module '{}', which this file does not import: add 'import /{}'",
                    id.name, id.module, id.module
                ))
            }
            _ => None,
        }
    }

    /// The single type named `name` that reached this file through an import's signature but is
    /// defined in a module the file does not import.
    pub(super) fn unimported_type_named(&self, name: &str) -> Option<NominalId> {
        let ids: Vec<&NominalId> = self
            .seen_nominals
            .get(name)?
            .iter()
            .filter(|id| self.is_unimported(id))
            .collect();
        match ids.as_slice() {
            [id] => Some((*id).clone()),
            _ => None,
        }
    }

    /// Reports `E4014` and returns `true` if `ty` is a struct, enum, class or interface whose
    /// defining module is not a direct import, so its members cannot be used.
    pub(super) fn reject_unimported_members(&mut self, ty: &Type, span: Span) -> bool {
        match ty {
            Type::Struct { id, .. }
            | Type::Enum { id, .. }
            | Type::Class { id, .. }
            | Type::Interface { id, .. }
                if self.is_unimported(id) =>
            {
                self.errors.push(TypeError::MemberOfUnimportedType {
                    type_name: id.name.clone(),
                    module: id.module.clone(),
                    span,
                });
                true
            }
            _ => false,
        }
    }

    /// The receiver through which `member`, used on the node `receiver`, is reached when the
    /// receiver's class or interface is one whose file this one does not import: the members a
    /// type inherits come with the import of the type's own file (owner's decision 6 of
    /// `kotlin-collections`), and otherwise with the import of the file that declares them, as
    /// before. `Ok(None)` when nothing changes (an imported type, an upcast receiver, a member of
    /// `Any`, a nearest declaration whose file is imported, or no such member); `Ok(Some(upcast))`
    /// when the nearest declaration's file is not imported but a farther supertype's is, the
    /// receiver upcast to that supertype; `Err(())` after reporting `E4014` naming the receiver's
    /// type when no file declaring the member is imported.
    pub(super) fn receiver_through_imports(
        &mut self,
        receiver: ExpressionId,
        member: &str,
        span: Span,
    ) -> Result<Option<ExpressionId>, ()> {
        if self.inherited_receivers.contains(&receiver) {
            return Ok(None);
        }
        let ty = self.ty(receiver);
        let reached = match peel_references(&ty) {
            Type::Nullable(inner) => peel_indirection(inner).clone(),
            other => peel_indirection(other).clone(),
        };
        let (Type::Class { id, .. } | Type::Interface { id, .. }) = &reached else {
            return Ok(None);
        };
        if !self.is_unimported(id) || self.member(&Type::Any, member).is_some() {
            return Ok(None);
        }
        let nearest = if self.class_member(id, member).is_some() {
            Some(id.clone())
        } else {
            self.inherited_owner(id, member)
        };
        let Some(nearest) = nearest else {
            return Ok(None);
        };
        if !self.is_unimported(&nearest) {
            return Ok(None);
        }
        let imported = self.types.ancestors(id).into_iter().find(|ancestor| {
            !self.is_unimported(ancestor) && self.class_member(ancestor, member).is_some()
        });
        match imported {
            Some(owner) => Ok(Some(self.receiver_upcast_to(receiver, &owner))),
            None => {
                self.reject_unimported_members(&reached, span);
                Err(())
            }
        }
    }

    /// Whether the module `module` is of this file's origin: the workspace, or the bundled
    /// library (D14 of `packages-and-imports`).
    pub(super) fn same_origin(&self, module: &str) -> bool {
        module.is_empty()
            || module == self.module_path
            || self.library_modules.contains(module) == self.in_library
    }

    /// Reports `E4007` if `sym` has `package` visibility and is defined in another package
    /// (single-file compilation unit invariant), or `internal` visibility and is defined on the
    /// other side of the workspace and the bundled library. Returns whether the symbol is
    /// visible.
    pub(super) fn check_visibility(&mut self, sym: &Symbol, span: Span) -> bool {
        match self.visibility_error(sym, span) {
            Some(error) => {
                self.errors.push(error);
                false
            }
            None => true,
        }
    }

    /// The `E4007` of a use of `sym` at `span`, when this file may not use it.
    pub(super) fn visibility_error(&self, sym: &Symbol, span: Span) -> Option<TypeError> {
        if sym.visibility() == Visibility::Internal {
            let module = match &sym.kind {
                SymbolKind::Struct { id, .. }
                | SymbolKind::Enum { id, .. }
                | SymbolKind::Class { id, .. } => Some(&id.module),
                SymbolKind::Function { module, .. } => Some(module),
                SymbolKind::Variable { module, .. } => module.as_ref(),
            };
            if let Some(module) = module.filter(|module| !self.same_origin(module)) {
                return Some(TypeError::InternalDeclaration {
                    symbol: sym.name.clone(),
                    module: module.clone(),
                    in_library: !self.in_library,
                    span,
                });
            }
        }
        if sym.visibility() == Visibility::Package {
            let def_pkg = sym.defining_package().unwrap_or("");
            let curr_pkg = self.current_package.as_deref().unwrap_or("");
            if def_pkg != curr_pkg {
                return Some(TypeError::VisibilityViolation {
                    symbol: sym.name.clone(),
                    defining_package: def_pkg.to_string(),
                    accessing_package: curr_pkg.to_string(),
                    span,
                });
            }
        }
        None
    }

    /// Reports the errors of an annotation, which [`Self::lower_type`] lowers silently: `E4012`
    /// for every nominal type name that several imports export, `E4007` for every one that has
    /// `package` visibility in another package, `E4014` for one only an import's signature
    /// names, `E4020` for a generic type, `Heap` or type parameter written with the wrong number
    /// of type arguments, and `E4022` for a type argument holding a borrow (D7 of `generics`).
    /// A name nothing declares is recorded in [`Self::unknown_type_names`].
    pub(super) fn check_annotation_names(&mut self, ast_ty: &prism_ast::types::Type) {
        use prism_ast::types::TypeKind;
        match &ast_ty.kind {
            TypeKind::Named { name, .. } if self.synthesized_type(name).is_some() => {}
            TypeKind::Named { name, type_args } => {
                let expected_arguments = if self.scoped_type_parameter(name).is_some() {
                    Some((format!("type parameter '{}'", name), 0))
                } else if name == "Heap" {
                    Some(("'Heap'".to_string(), 1))
                } else if name == RC {
                    Some(("'Rc'".to_string(), 1))
                } else if is_primitive_name(name) {
                    None
                } else {
                    if let Some(sym) = self.env.lookup_type(name).cloned() {
                        self.check_visibility(&sym, ast_ty.span);
                    } else if let ImportLookup::Ambiguous(modules) =
                        self.env.lookup_import(name, is_type_symbol)
                    {
                        self.errors.push(TypeError::AmbiguousImport {
                            name: name.clone(),
                            modules,
                            span: ast_ty.span,
                        });
                    } else if let Some(id) = self.unimported_type_named(name) {
                        // The name is a type this file only knows through an import's
                        // signature: naming it requires importing its module, like using its
                        // members.
                        self.errors.push(TypeError::MemberOfUnimportedType {
                            type_name: id.name,
                            module: id.module,
                            span: ast_ty.span,
                        });
                    } else if self.bind_type_name(name).is_none() {
                        // Neither built in, declared, imported nor seen in an import's
                        // signature: an opaque type, unless the driver finds a library type of
                        // that name, named without its import (D15 of `explicit-library`).
                        self.unknown_type_names.push((name.clone(), ast_ty.span));
                    }
                    match self.bind_type_name(name) {
                        Some(Type::Struct { id, .. }) | Some(Type::Enum { id, .. }) => {
                            Some((format!("type '{}'", name), self.types.parameters(&id).len()))
                        }
                        Some(Type::Class { id, .. }) | Some(Type::Interface { id, .. }) => Some((
                            format!("type '{}'", name),
                            self.types.nominal_parameters(&id).len(),
                        )),
                        _ => None,
                    }
                };
                if let Some((owner, expected)) = expected_arguments {
                    if expected != type_args.len() {
                        self.errors.push(TypeError::WrongTypeArgumentCount {
                            owner,
                            expected,
                            found: type_args.len(),
                            span: ast_ty.span,
                        });
                    } else if let Some(Type::Class { id, .. } | Type::Interface { id, .. }) =
                        self.bind_type_name(name)
                    {
                        self.check_object_type_arguments(&id, type_args);
                    } else {
                        for arg in type_args {
                            self.check_borrow_free_annotation(arg, name);
                        }
                    }
                }
                for arg in type_args {
                    self.check_annotation_names(arg);
                }
            }
            TypeKind::Nullable(inner) | TypeKind::Reference { inner, .. } => {
                self.check_annotation_names(inner)
            }
            TypeKind::Function {
                receiver,
                params,
                return_type,
                ..
            } => {
                if let Some(receiver) = receiver {
                    self.check_annotation_names(&receiver.ty);
                }
                for param in params {
                    self.check_annotation_names(param);
                }
                self.check_annotation_names(return_type);
            }
            TypeKind::Unit | TypeKind::Star => {}
        }
    }

    /// Returns the struct or enum symbol `expr` names, if `expr` is an identifier whose innermost
    /// binding is a type declaration rather than a value.
    pub(super) fn type_name_symbol(&self, expr: &Expr) -> Option<Symbol> {
        if let ExprKind::Ident(name) = &expr.kind {
            if let Some(sym) = self.env.lookup(name) {
                if matches!(
                    sym.kind,
                    SymbolKind::Struct { .. } | SymbolKind::Enum { .. }
                ) {
                    return Some(sym.clone());
                }
            }
        }
        None
    }

    /// Adds a binding to the body being built, returning the symbol that resolves to it.
    pub(super) fn bind_local(
        &mut self,
        name: &str,
        ty: Type,
        mutability: Mutability,
        kind: LocalKind,
        span: Span,
    ) -> Symbol {
        self.bind_local_weak(name, ty, mutability, kind, false, span)
    }

    /// Adds a binding to the body being built, optionally marked `@Weak` (`weak-references` D2).
    pub(super) fn bind_local_weak(
        &mut self,
        name: &str,
        ty: Type,
        mutability: Mutability,
        kind: LocalKind,
        is_weak: bool,
        span: Span,
    ) -> Symbol {
        let local = self.builder.add_local(Local {
            name: name.to_string(),
            ty: ty.clone(),
            mutable: mutability == Mutability::Var,
            is_cell: false,
            is_weak,
            kind,
            is_inline_parameter: false,
            span,
        });
        Symbol::variable(name, ty, mutability, span)
            .with_local(local)
            .with_weak(is_weak)
    }

    /// Defines `symbol` in the current scope, reporting a duplicate (`E4010`).
    pub(super) fn define_local(&mut self, symbol: Symbol) {
        if let Err(err) = self.env.define(symbol) {
            self.errors.push(err);
        }
    }

    /// The binding a local symbol resolves to.
    pub(super) fn local_of(symbol: &Symbol) -> Option<prism_typed_tree::LocalId> {
        match &symbol.kind {
            SymbolKind::Variable { local, .. } => *local,
            _ => None,
        }
    }

    /// Types an identifier read as a value. A name that several functions share is the one
    /// its expected function type selects (D10 of `overloads`), so with none it is `E4041`.
    pub(super) fn infer_ident(&mut self, name: &str, span: Span) -> ExpressionId {
        // An object, or the companion of a class, named as a value (D10 of
        // `data-enum-sealed`).
        if let Some(node) = self.object_named(name, span) {
            return node;
        }
        match self.resolve_ident(name, span) {
            // Only a name that resolves to a function may be one of several: a local, a
            // value or a type pays nothing for overloading.
            Some(sym)
                if matches!(sym.kind, SymbolKind::Function { .. })
                    && self.names_overloaded_value(name) =>
            {
                self.overloaded_value_node(name, None, span)
            }
            Some(sym) => self.symbol_node(&sym, name, span),
            None => self.error_node(Vec::new(), span),
        }
    }

    /// The node of the overloaded name `name` read as a value where `expected` is expected:
    /// a reference of the function that type selects, or an error node after `E4041` (D10 of
    /// `overloads`).
    pub(super) fn overloaded_value_node(
        &mut self,
        name: &str,
        expected: Option<&Type>,
        span: Span,
    ) -> ExpressionId {
        match self.overloaded_value(name, expected, span) {
            Ok(symbol) => {
                if !self.check_visibility(&symbol, span) {
                    return self.error_node(Vec::new(), span);
                }
                if symbol.module_is(&self.module_path) {
                    let key = super::bodies::InferenceKey::Declaration(
                        name.to_string(),
                        symbol.span.start,
                    );
                    self.ensure_key_inferred(&key, span);
                }
                let symbol = match self
                    .env
                    .own_functions(name)
                    .find(|own| symbol.module_is(&self.module_path) && own.span == symbol.span)
                {
                    Some(own) => own.clone(),
                    None => symbol,
                };
                let declared = symbol.name.clone();
                self.symbol_node(&symbol, &declared, span)
            }
            Err(error) => {
                self.errors.push(error);
                self.error_node(Vec::new(), span)
            }
        }
    }

    /// The node of a name that resolved to `sym` (D4 of `typed-tree`): a binding of the body, a
    /// top-level value or function by its path, or a variant of an enum.
    pub(super) fn symbol_node(&mut self, sym: &Symbol, name: &str, span: Span) -> ExpressionId {
        let generic_callee = std::mem::take(&mut self.generic_callee);
        let intrinsic_call = std::mem::take(&mut self.intrinsic_call);
        // An intrinsic has no code to name: its calls are lowered where they are written (D6
        // of `standard-library`).
        if let SymbolKind::Function { module, .. } = &sym.kind {
            if self.intrinsic_function(module, name).is_some() && !intrinsic_call {
                self.errors.push(TypeError::CannotInferType {
                    help: Some(format!(
                        "call it, or wrap the call in a closure, as in '{{ x -> {}(x) }}'",
                        name
                    )),
                    message: format!(
                        "the intrinsic '{}' of '/{}' cannot be used as a value: it can only be called",
                        name, module
                    ),
                    span,
                });
                return self.error_node(Vec::new(), span);
            }
        }
        if !generic_callee && !sym.type_parameters().is_empty() {
            // A generic function or variant constructor named outside a call: nothing gives its
            // type arguments (D8 of `generics`).
            self.errors.push(TypeError::CannotInferType {
                help: Some(format!(
                    "call it, or wrap the call in a closure, as in '{{ x -> {}(x) }}'",
                    name
                )),
                message: format!(
                    "cannot infer the type arguments of the generic '{}' used as a value",
                    name
                ),
                span,
            });
            return self.error_node(Vec::new(), span);
        }
        match &sym.kind {
            SymbolKind::Struct { .. } | SymbolKind::Enum { .. } | SymbolKind::Class { .. } => {
                self.errors.push(TypeError::TypeNameAsValue {
                    name: name.to_string(),
                    span,
                });
                self.error_node(Vec::new(), span)
            }
            SymbolKind::Variable {
                delegated: Some(delegated_index),
                ..
            } => self.emit_delegated_local_read(*delegated_index, span),
            SymbolKind::Variable {
                ty,
                local: Some(local),
                is_weak: true,
                ..
            } => {
                self.builder.use_local(*local, span);
                let storage = self.add(ExpressionKind::Local(*local), ty.clone(), span);
                self.builder.weak_read_spans.insert(span, name.to_string());
                self.add(ExpressionKind::WeakRead { storage }, ty.clone(), span)
            }
            SymbolKind::Variable {
                ty,
                local: Some(local),
                ..
            } => {
                self.builder.use_local(*local, span);
                self.add(ExpressionKind::Local(*local), ty.clone(), span)
            }
            SymbolKind::Variable { ty, module, .. } => {
                if self.variant_owners.contains_key(name) {
                    if ty.mentions_parameter() {
                        return self.uninferred_unit_variant(name, span);
                    }
                    return self.variant_node(ty, name, ty.clone(), span);
                }
                let module = module.clone().unwrap_or_else(|| self.module_path.clone());
                let path = DeclarationPath::new(module, name);
                self.add(ExpressionKind::TopLevelValue(path), ty.clone(), span)
            }
            SymbolKind::Function {
                context: Some(context),
                ..
            } if !generic_callee => {
                // Its value would need its context (D10 of `receiver-lambdas`).
                self.errors.push(TypeError::MissingContext {
                    function: name.to_string(),
                    needed: vec![context.clone()],
                    found: "a function with a context parameter can only be called, not used as a value".to_string(),
                    span,
                });
                self.error_node(Vec::new(), span)
            }
            SymbolKind::Function {
                fn_type, module, ..
            } => {
                if self.variant_owners.contains_key(name) {
                    if let Type::Fn { ret, .. } = fn_type {
                        return self.variant_node(ret, name, fn_type.clone(), span);
                    }
                }
                let path =
                    DeclarationPath::new(module.clone(), name).with_signature(sym.signature());
                self.add(
                    ExpressionKind::FunctionReference(path),
                    fn_type.clone(),
                    span,
                )
            }
        }
    }

    /// In an extension body, the member access `this.name` that a bare name `name` stands for:
    /// a name that is no local or parameter, and that names a field of the receiver's struct (D5
    /// of `extension-methods`), a member property of a built-in type or an extension property
    /// of the receiver's type (D6 of `core-library-in-prism`).
    pub(super) fn implicit_this_field(&self, expr: &Expr) -> Option<Expr> {
        let ExprKind::Ident(name) = &expr.kind else {
            return None;
        };
        if self.env.resolves_to_local(name) {
            return None;
        }
        // In an accessor of a class's property, `field` is the backing field (D11 of
        // `classes`).
        if name == "field" && self.current_receiver().is_some() {
            if let Some(member) = self.backing_field_name() {
                return Some(this_member(&member, expr.span));
            }
        }
        // Every enclosing receiver is tried, innermost first (D10 of `classes`). An extension
        // property of a receiver reads like a field (D6 of `core-library-in-prism`). A name
        // that no field, member or extension has is looked for on none: the usual case of a
        // name nested in receivers costs one probe.
        if !self.is_receiver_name(name) {
            return None;
        }
        self.receiver_types()
            .enumerate()
            .find_map(|(position, receiver)| {
                (self.has_field(receiver, name) || self.names_extension_property(receiver, name))
                    .then(|| receiver_member(position, name, expr.span))
            })
            // In an object expression's body, a member of a receiver it captured (D18 of
            // `interfaces-and-inheritance`).
            .or_else(|| self.outer_receiver_member(name, expr.span))
    }

    /// The `E4007` for a bare name `name` at `span` that nothing resolves, when a class among
    /// the receivers in scope, innermost first, has a member of that name hidden here: in an
    /// extension on the class or a lambda with it as receiver, written outside its body.
    fn hidden_receiver_member(&self, name: &str, span: Span) -> Option<TypeError> {
        self.receiver_types().find_map(|receiver| {
            let Type::Class { id, .. } = receiver else {
                return None;
            };
            let visibility = self.hidden_class_member(id, name)?;
            Some(self.hidden_member_error(id, name, visibility, span))
        })
    }

    /// The types of the receivers in scope, innermost first, references peeled.
    pub(super) fn receiver_types(&self) -> impl Iterator<Item = &Type> + '_ {
        self.env
            .receivers()
            .filter_map(|symbol| match &symbol.kind {
                SymbolKind::Variable { ty, .. } => Some(peel_references(ty)),
                _ => None,
            })
    }

    /// In an extension body, the member access `this.name` that the callee `name` of a call
    /// stands for: a name that is no local or parameter, and that names a field of the
    /// receiver's struct or an extension on the receiver's type (D5 of `extension-methods`).
    pub(super) fn implicit_this_callee(&self, callee: &Expr) -> Option<Expr> {
        if let Some(field) = self.implicit_this_field(callee) {
            return Some(field);
        }
        let ExprKind::Ident(name) = &callee.kind else {
            return None;
        };
        if self.env.resolves_to_local(name) {
            return None;
        }
        // An intrinsic member wins over declared extensions (D7 of `standard-library`), so a
        // bare call of one in an extension on its receiver type is a call on `this` too. The
        // first enclosing receiver that has the name is the one called (D10 of `classes`).
        // A name that no member and no extension has is a call of none: the usual case of
        // a call nested in receivers (`Column { Row { Text("...") } }`) costs one probe.
        if !self.is_receiver_name(name) {
            return None;
        }
        self.receiver_types()
            .enumerate()
            .find_map(|(position, receiver)| {
                // A member of `Any` (`toString()`, `hashCode()`) is a member of every object
                // (D9 and D16 of `classes`).
                let found = self.has_member_function(receiver, name)
                    || (receiver.is_object_type() && self.member(&Type::Any, name).is_some())
                    || !matches!(self.find_extension(receiver, name), ExtensionLookup::None);
                found.then(|| receiver_member(position, name, callee.span))
            })
            .or_else(|| self.outer_receiver_member(name, callee.span))
    }

    /// The receiver type `T` of the extension whose body is being checked, where `this` is a
    /// `&T`, `&mut T` or `T`.
    pub(super) fn current_receiver(&self) -> Option<Type> {
        match &self.env.lookup(THIS)?.kind {
            SymbolKind::Variable { ty, .. } => Some(peel_references(ty).clone()),
            _ => None,
        }
    }
}

/// The binding `expr` names: a variable for an identifier, the receiver for `this`.
pub(super) fn binding_name(expr: &Expr) -> Option<&str> {
    match &expr.kind {
        ExprKind::Ident(name) => Some(name),
        ExprKind::This => Some(THIS),
        _ => None,
    }
}

/// `receiver.member` for the receiver at `position` among those in scope, innermost first:
/// `this.member` for the innermost, and the enclosing receiver's own binding for another
/// (D10 of `classes`).
fn receiver_member(position: usize, member: &str, span: Span) -> Expr {
    if position == 0 {
        return this_member(member, span);
    }
    Expr::new(
        ExprKind::MemberAccess {
            target: Box::new(Expr::new(
                ExprKind::Ident(crate::scope::receiver_name(position)),
                span,
            )),
            member: member.to_string(),
            is_safe_nav: false,
        },
        span,
    )
}

/// `this.member`, the member access an implicit `this` stands for (D5 of `extension-methods`).
fn this_member(member: &str, span: Span) -> Expr {
    Expr::new(
        ExprKind::MemberAccess {
            target: Box::new(Expr::new(ExprKind::This, span)),
            member: member.to_string(),
            is_safe_nav: false,
        },
        span,
    )
}

/// Whether `name` is a built-in type name the lowering fixes, which takes no type arguments.
fn is_primitive_name(name: &str) -> bool {
    matches!(
        name,
        "Byte"
            | "Short"
            | "Int"
            | "Long"
            | "Float"
            | "Double"
            | "Bool"
            | "Boolean"
            | "Char"
            | "String"
            | "Unit"
            | "Nothing"
            | "Any"
    )
}

/// Whether `ty` is one of the built-in types, whose members `/prism/core` declares (D3 of
/// `core-library-in-prism`): the scalars, `String`, `Unit`, `List<T>`, `Heap<T>` and `Range`.
pub(crate) fn is_built_in_type(ty: &Type) -> bool {
    match ty {
        Type::Byte
        | Type::Short
        | Type::Int
        | Type::Long
        | Type::Float
        | Type::Double
        | Type::Bool
        | Type::Char
        | Type::String
        | Type::Unit
        | Type::Heap(_)
        | Type::Any => true,
        Type::Struct { id, .. } => *id == NominalId::builtin_range(),
        _ => false,
    }
}

/// Replaces each opaque type named like one of `parameters` in `ty` by that parameter: a type
/// lowered before its declaration's parameters were in scope (a bound that names them).
fn replace_opaque_parameters(ty: &mut Type, parameters: &[TypeParameter]) {
    match ty {
        Type::Opaque(name) => {
            if let Some(parameter) = parameters.iter().find(|p| &p.name == name) {
                *ty = parameter.as_type();
            }
        }
        Type::Reference { inner, .. }
        | Type::Nullable(inner)
        | Type::Heap(inner)
        | Type::Rc(inner) => replace_opaque_parameters(inner, parameters),
        Type::Struct { arguments, .. }
        | Type::Enum { arguments, .. }
        | Type::Class { arguments, .. }
        | Type::Interface { arguments, .. } => {
            for argument in arguments {
                replace_opaque_parameters(argument, parameters);
            }
        }
        Type::Fn { params, ret, .. } => {
            for param in params {
                replace_opaque_parameters(param, parameters);
            }
            replace_opaque_parameters(ret, parameters);
        }
        _ => {}
    }
}
