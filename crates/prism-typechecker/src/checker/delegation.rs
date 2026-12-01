//! Property delegation (`val`/`var x by e`, D2 and D3 of `property-delegation`).
//!
//! A delegated local evaluates its delegate expression once into a hidden `val` local and resolves
//! `operator fun getValue(thisRef, property)` (and `operator fun setValue(thisRef, property, value)`
//! for `var`) once at `by`, checking class/interface members before file extensions before imported
//! extensions. Every read lowers to a call to the resolved `getValue` passing a static
//! `KProperty<*>` descriptor, and every write (including compound assignments and `++`/`--`) lowers
//! to `setValue`. Because reads and writes refer directly to the hidden `val` delegate local,
//! lambdas capture the delegate by value/share with no mutable cell and no `E4028`, and delegated
//! locals are never smart cast.

use super::bodies::InferenceKey;
use super::classes::Member;
use super::extensions::{Extension, ReceiverKey};
use super::method_calls::{FoundExtension, MethodCall};
use super::ownership::{peel_indirection, peel_references, Coercion, Layer, Site};
use super::{TypeChecker, THIS};
use crate::error::TypeError;
use crate::inference::Unknowns;
use crate::scope::{Mutability, Symbol, SymbolKind};
use crate::types::{NominalId, Type, TypeParameter, TypeRelations};
use prism_ast::decl::{ReceiverMode, SETTER_SUFFIX};
use prism_ast::expr::{BinaryOp, CallArg, Expr, ExprKind, Literal};
use prism_ast::{ClassDecl, PropertyDecl, Span, Visibility};
use prism_typed_tree::{
    DeclarationPath, ExpressionId, ExpressionKind, FunctionItem, Item, Local, LocalId, LocalKind,
    ParameterKind, StatementId, StatementKind as TreeStatementKind,
};

/// Which delegation operator is being resolved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DelegateOpKind {
    GetValue,
    SetValue,
}

impl DelegateOpKind {
    pub(super) fn name(self) -> &'static str {
        match self {
            DelegateOpKind::GetValue => "getValue",
            DelegateOpKind::SetValue => "setValue",
        }
    }

    fn arity(self) -> usize {
        match self {
            DelegateOpKind::GetValue => 2,
            DelegateOpKind::SetValue => 3,
        }
    }
}

/// A resolved `getValue` or `setValue` operator, chosen once at `by` (D2 of
/// `property-delegation`).
#[derive(Debug, Clone)]
pub(crate) struct ResolvedDelegateOperator {
    pub(crate) extension: Box<Extension>,
    pub(crate) own: bool,
    /// The type the operator was found on (e.g. `State<Int>` when delegating to
    /// `MutableState<Int>`).
    pub(crate) reached: Type,
    /// Indirection layers peeled from the delegate type to reach `reached` (empty when
    /// `needs_upcast` is true).
    pub(crate) layers: Vec<Layer>,
    /// Whether the delegate receiver must be upcast to `reached` (an inherited member or an
    /// extension on a supertype such as `State<T>.getValue` on `MutableState<Int>`).
    pub(crate) needs_upcast: bool,
    /// Instantiated parameter types `(thisRef, property[, value])`.
    pub(crate) param_types: Vec<Type>,
    /// Instantiated return type of the operator.
    pub(crate) return_type: Type,
}

impl ResolvedDelegateOperator {
    /// Remaps type parameters inside this resolved operator (used when an object expression in a
    /// generic function lifts enclosing function type parameters onto the object's class).
    pub(super) fn map_parameters(&mut self, f: &impl Fn(&TypeParameter) -> Option<Type>) {
        self.reached = self.reached.map_parameters(f);
        for param in &mut self.param_types {
            *param = param.map_parameters(f);
        }
        self.return_type = self.return_type.map_parameters(f);
    }
}

/// A delegated local binding (`val`/`var name[: T] by expr`) recorded on the active
/// [`crate::builder::BodyBuilder`].
#[derive(Debug, Clone)]
pub(crate) struct DelegatedLocal {
    pub(crate) name: String,
    pub(crate) property_id: u32,
    pub(crate) delegate_local: LocalId,
    pub(crate) delegate_ty: Type,
    pub(crate) property_ty: Type,
    pub(crate) is_var: bool,
    pub(crate) getter: Option<ResolvedDelegateOperator>,
    pub(crate) setter: Option<ResolvedDelegateOperator>,
}

/// Resolved delegation metadata for a delegated class property (`val`/`var name[: T] by expr`),
/// or for a synthetic private delegated property on an object class capturing a delegated local.
#[derive(Debug, Clone)]
pub(crate) struct DelegatedPropertyInfo {
    pub(crate) property_id: u32,
    pub(crate) kproperty_name: String,
    pub(crate) field_name: String,
    pub(crate) local_this_ref: bool,
    pub(crate) delegate_ty: Type,
    pub(crate) property_ty: Type,
    pub(crate) is_var: bool,
    pub(crate) getter: Option<ResolvedDelegateOperator>,
    pub(crate) setter: Option<ResolvedDelegateOperator>,
}

/// The name of the hidden stored field that holds the delegate of the delegated class property
/// `name` (D2 of `property-delegation`). MIR strips `#delegate` when reporting an early read.
pub(crate) fn delegate_field_name(name: &str) -> String {
    format!("{}#delegate", name)
}

/// A raw candidate operator discovered on the delegate type before argument/type-parameter
/// checking.
struct RawCandidate {
    level: u8,
    module: String,
    extension: Extension,
    own: bool,
    reached: Type,
    layers: Vec<Layer>,
    needs_upcast: bool,
    member_owner: Option<NominalId>,
    member_visibility: Option<Visibility>,
}

/// Why a candidate failed to fit the delegation site, kept for clear diagnostics when no
/// candidate succeeds.
enum CandidateReject {
    ReturnMismatch(Box<(Type, Type)>),
    SignatureMismatch,
    Visibility,
}

struct EvaluatedCandidate {
    level: u8,
    module: String,
    is_member: bool,
    resolved: ResolvedDelegateOperator,
}

impl TypeChecker {
    /// Allocates the next per-file static `KProperty` id (D4 of `property-delegation`).
    pub(super) fn alloc_property_id(&mut self) -> u32 {
        let id = self.next_property_id;
        self.next_property_id += 1;
        id
    }

    /// Typechecks a delegated local declaration `val`/`var name[: ty] by initializer` (D2 and D3
    /// of `property-delegation`).
    pub(super) fn check_delegated_local(
        &mut self,
        is_var: bool,
        name: &str,
        ty: Option<&prism_ast::Type>,
        initializer: &Expr,
        by_span: Span,
        span: Span,
    ) -> StatementId {
        let written_ty = ty.map(|annotation| self.lower_type(annotation));
        let delegate_expr = self.with_consuming(true, |c| c.infer_expr(initializer));
        let delegate_ty = self.ty(delegate_expr);

        let property_id = self.alloc_property_id();
        let delegate_local = self.builder.add_local(Local {
            name: format!("$delegate_{}", name),
            ty: delegate_ty.clone(),
            mutable: false,
            is_cell: false,
            kind: LocalKind::Let,
            parameter_kind: ParameterKind::Plain,
            is_inline_parameter: false,
            span,
        });

        let this_ref_ty = Type::Nothing.nullable();
        let (getter, property_ty) = if delegate_ty == Type::Error {
            (None, written_ty.clone().unwrap_or(Type::Error))
        } else {
            match self.resolve_delegate_operator(
                DelegateOpKind::GetValue,
                name,
                &delegate_ty,
                &this_ref_ty,
                None,
                written_ty.as_ref(),
                by_span,
            ) {
                Some(resolved) => {
                    let prop_ty = written_ty
                        .clone()
                        .unwrap_or_else(|| resolved.return_type.clone());
                    (Some(resolved), prop_ty)
                }
                None => (None, written_ty.clone().unwrap_or(Type::Error)),
            }
        };

        let setter = if is_var && delegate_ty != Type::Error && property_ty != Type::Error {
            self.resolve_delegate_operator(
                DelegateOpKind::SetValue,
                name,
                &delegate_ty,
                &this_ref_ty,
                Some(&property_ty),
                None,
                by_span,
            )
        } else {
            None
        };

        let delegated_index = self.builder.delegated_locals.len() as u32;
        self.builder.delegated_locals.push(DelegatedLocal {
            name: name.to_string(),
            property_id,
            delegate_local,
            delegate_ty,
            property_ty: property_ty.clone(),
            is_var,
            getter,
            setter,
        });

        let mutability = if is_var {
            Mutability::Var
        } else {
            Mutability::Val
        };
        let sym = Symbol::delegated_local(name, property_ty, mutability, delegated_index, span);
        self.define_local(sym);

        self.builder.add_statement(
            TreeStatementKind::Let {
                local: delegate_local,
                initializer: delegate_expr,
            },
            span,
        )
    }

    /// Resolves `getValue` or `setValue` once at `by_span` for a delegated local or class
    /// property (D2 of `property-delegation`), reporting `E4002` at `by_span` on any miss.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn resolve_delegate_operator(
        &mut self,
        op_kind: DelegateOpKind,
        property_name: &str,
        delegate_ty: &Type,
        this_ref_ty: &Type,
        value_ty: Option<&Type>,
        expected_return: Option<&Type>,
        by_span: Span,
    ) -> Option<ResolvedDelegateOperator> {
        let op_name = op_kind.name();
        if *delegate_ty == Type::Error {
            return None;
        }
        let peeled_ref = peel_references(delegate_ty);
        if let Type::Nullable(payload) = peeled_ref {
            let sig = self.expected_delegate_signature(
                op_kind,
                payload,
                this_ref_ty,
                value_ty,
                expected_return,
            );
            self.errors.push(TypeError::MissingOperatorFunction {
                message: format!(
                    "cannot delegate '{}' to nullable type '{}': unwrap the delegate before 'by'",
                    property_name, delegate_ty
                ),
                receiver: peeled_ref.clone(),
                function: op_name.to_string(),
                help: Some(format!("unwrap the nullable delegate or declare '{}'", sig)),
                span: by_span,
                import_suggestions: Vec::new(),
            });
            return None;
        }

        let (raw_candidates, saw_unmarked) =
            self.collect_delegate_candidates(delegate_ty, op_name, by_span);

        let mut fitting: Vec<EvaluatedCandidate> = Vec::new();
        let mut return_mismatch: Option<(Type, Type)> = None;
        let mut saw_signature_mismatch = false;
        let mut visibility_error_candidate: Option<RawCandidate> = None;

        for raw in raw_candidates {
            match self.evaluate_delegate_candidate(
                &raw,
                op_kind,
                this_ref_ty,
                value_ty,
                expected_return,
                by_span,
            ) {
                Ok(evaluated) => fitting.push(evaluated),
                Err(CandidateReject::ReturnMismatch(pair)) => {
                    if return_mismatch.is_none() {
                        return_mismatch = Some(*pair);
                    }
                }
                Err(CandidateReject::SignatureMismatch) => {
                    saw_signature_mismatch = true;
                }
                Err(CandidateReject::Visibility) => {
                    if visibility_error_candidate.is_none() {
                        visibility_error_candidate = Some(raw);
                    }
                }
            }
        }

        if let Some(best_level) = fitting.iter().map(|c| c.level).min() {
            let mut at_level: Vec<EvaluatedCandidate> = fitting
                .into_iter()
                .filter(|c| c.level == best_level)
                .collect();
            if at_level.len() == 1 {
                let winner = at_level.pop().expect("single candidate");
                // If this is a member of a class whose defining file is not imported, report E4014.
                if winner.is_member
                    && self.reject_unimported_members(&winner.resolved.reached, by_span)
                {
                    return None;
                }
                return Some(winner.resolved);
            }
            // Check ambiguity across distinct imported modules.
            let first_module = at_level[0].module.clone();
            if !at_level[0].is_member && at_level.iter().any(|c| c.module != first_module) {
                let mut modules: Vec<String> = at_level.iter().map(|c| c.module.clone()).collect();
                modules.sort();
                modules.dedup();
                self.errors.push(TypeError::AmbiguousImport {
                    name: format!("{}.{}", at_level[0].resolved.reached, op_name),
                    modules,
                    span: by_span,
                });
                return None;
            }
            // Pick the most specific overload by parameter types (thisRef, then value).
            if let Some(index) = self.most_specific_delegate(&at_level) {
                let winner = at_level.swap_remove(index);
                if winner.is_member
                    && self.reject_unimported_members(&winner.resolved.reached, by_span)
                {
                    return None;
                }
                return Some(winner.resolved);
            }
            let sig = self.expected_delegate_signature(
                op_kind,
                peel_indirection(delegate_ty),
                this_ref_ty,
                value_ty,
                expected_return,
            );
            self.errors.push(TypeError::MissingOperatorFunction {
                message: format!(
                    "ambiguous '{}' operator for delegating '{}' to '{}'",
                    op_name, property_name, delegate_ty
                ),
                receiver: peel_indirection(delegate_ty).clone(),
                function: op_name.to_string(),
                help: Some(format!("expected a single match for '{}'", sig)),
                span: by_span,
                import_suggestions: Vec::new(),
            });
            return None;
        }

        // If the only matching candidate was inaccessible, report its visibility error (`E4007`).
        if let Some(raw) = visibility_error_candidate {
            if let (Some(owner), Some(visibility)) = (&raw.member_owner, raw.member_visibility) {
                self.errors
                    .push(self.hidden_member_error(owner, op_name, visibility, by_span));
            } else {
                self.check_visibility(&raw.extension.symbol, by_span);
            }
            return None;
        }

        let receiver = peel_indirection(delegate_ty).clone();
        let sig = self.expected_delegate_signature(
            op_kind,
            &receiver,
            this_ref_ty,
            value_ty,
            expected_return,
        );
        if let Some((found, expected)) = return_mismatch {
            self.errors.push(TypeError::MissingOperatorFunction {
                message: format!(
                    "cannot delegate '{}' to '{}': '{}' returns '{}', which is not compatible with declared type '{}'",
                    property_name, delegate_ty, op_name, found, expected
                ),
                receiver,
                function: op_name.to_string(),
                help: Some(format!(
                    "change the declared type of '{}' to '{}', or provide '{}'",
                    property_name, found, sig
                )),
                span: by_span,
                import_suggestions: Vec::new(),
            });
            return None;
        }
        if saw_unmarked && !saw_signature_mismatch {
            self.errors.push(TypeError::MissingOperatorFunction {
                message: format!(
                    "cannot delegate '{}' to '{}': '{}' is not declared 'operator'",
                    property_name, delegate_ty, op_name
                ),
                receiver,
                function: op_name.to_string(),
                help: Some(format!(
                    "mark '{}' with 'operator', as in '{}'",
                    op_name, sig
                )),
                span: by_span,
                import_suggestions: Vec::new(),
            });
            return None;
        }
        let message = if saw_signature_mismatch {
            format!(
                "cannot delegate '{}' to '{}': no matching 'operator fun {}' for '{}'",
                property_name, delegate_ty, op_name, sig
            )
        } else {
            format!(
                "cannot delegate '{}' to '{}': no 'operator fun {}' found",
                property_name, delegate_ty, op_name
            )
        };
        let help = match self.unimported_module_help(&receiver) {
            Some(import) => format!(
                "{} if it declares '{}', or declare '{}'",
                import, op_name, sig
            ),
            None => format!("declare '{}'", sig),
        };
        self.errors.push(TypeError::MissingOperatorFunction {
            message,
            receiver,
            function: op_name.to_string(),
            help: Some(help),
            span: by_span,
            import_suggestions: Vec::new(),
        });
        None
    }

    /// Formats the expected `operator fun getValue/setValue` signature for diagnostics.
    fn expected_delegate_signature(
        &self,
        op_kind: DelegateOpKind,
        receiver: &Type,
        this_ref_ty: &Type,
        value_ty: Option<&Type>,
        expected_return: Option<&Type>,
    ) -> String {
        let this_ref_hint = match this_ref_ty {
            Type::Nullable(inner) if **inner == Type::Nothing => "Any?".to_string(),
            other => other.to_string(),
        };
        match op_kind {
            DelegateOpKind::GetValue => {
                let ret = expected_return
                    .filter(|ty| **ty != Type::Error)
                    .map_or_else(|| "T".to_string(), |ty| ty.to_string());
                format!(
                    "operator fun {}.getValue(thisRef: {}, property: KProperty<*>): {}",
                    receiver, this_ref_hint, ret
                )
            }
            DelegateOpKind::SetValue => {
                let val = value_ty
                    .filter(|ty| **ty != Type::Error)
                    .map_or_else(|| "T".to_string(), |ty| ty.to_string());
                format!(
                    "operator fun {}.setValue(thisRef: {}, property: KProperty<*>, value: {})",
                    receiver, this_ref_hint, val
                )
            }
        }
    }

    /// Collects operator candidates for `op_name` on `delegate_ty` across indirection layers,
    /// ordered by priority: class/interface members (level 0), file extensions (level 1),
    /// imported extensions (level 2), ancestor extensions (levels 3–4).
    fn collect_delegate_candidates(
        &mut self,
        delegate_ty: &Type,
        op_name: &str,
        span: Span,
    ) -> (Vec<RawCandidate>, bool) {
        let mut out = Vec::new();
        let mut saw_unmarked = false;
        let mut layers = Vec::new();
        let mut current = delegate_ty.clone();
        let mut from_bound = false;

        loop {
            let mut found_at_layer = false;

            if let Type::Parameter(parameter) = &current {
                if let Some(bound) = parameter.upper_bound.as_deref() {
                    if matches!(bound, Type::Class { .. } | Type::Interface { .. }) {
                        current = bound.clone();
                        layers.clear();
                        from_bound = true;
                    }
                }
            }

            // Level 0: Class or interface member functions (including inherited members; hidden
            // members are kept so an inaccessible `private operator fun getValue` emits E4007).
            if let Type::Class { id, .. } | Type::Interface { id, .. } = &current {
                let id = id.clone();
                let members: Vec<(NominalId, String)> =
                    self.member_functions(&id, op_name).to_vec();
                for (owner, key) in members {
                    // Refine own member return type if unannotated.
                    if self.classes.get(&owner).is_some_and(|info| info.own) {
                        if let Some(member_fn) = self.member_function_with_key(&owner, &key) {
                            if !member_fn.written {
                                let inf_key = InferenceKey::Extension {
                                    receiver: ReceiverKey::Nominal(owner.clone()),
                                    name: op_name.to_string(),
                                    context: None,
                                    at: member_fn.span.start,
                                };
                                self.ensure_key_inferred(&inf_key, span);
                            }
                        }
                    }
                    let Some(member_fn) = self.member_function_with_key(&owner, &key).cloned()
                    else {
                        continue;
                    };
                    let is_op =
                        member_fn.extension.is_operator || self.overrides_operator(&owner, &key);
                    if !is_op {
                        if self.class_member_visible(&owner, member_fn.visibility) {
                            saw_unmarked = true;
                        }
                        continue;
                    }
                    let (reached, needs_upcast) = if owner == id {
                        (current.clone(), false)
                    } else {
                        let owner_ty = self.object_type(&owner);
                        match self.owner_target(&current, &owner_ty) {
                            Some(target) => (target, true),
                            None => (current.clone(), false),
                        }
                    };
                    let cand_layers = if needs_upcast || from_bound {
                        Vec::new()
                    } else {
                        layers.clone()
                    };
                    let member_visibility = Some(member_fn.visibility);
                    out.push(RawCandidate {
                        level: 0,
                        module: member_fn.extension.module.clone(),
                        extension: member_fn.extension,
                        own: false,
                        reached,
                        layers: cand_layers,
                        needs_upcast: needs_upcast || from_bound,
                        member_owner: Some(owner),
                        member_visibility,
                    });
                    found_at_layer = true;
                }
            }

            // Levels 1 & 2: File extensions (1) and imported extensions (2) directly on `current`.
            let ext_key = (ReceiverKey::of(&current), op_name.to_string());
            let direct_exts: Vec<(u8, String, Extension, bool)> = self
                .extension_candidates(&ext_key)
                .into_iter()
                .map(|(level, module, ext, own)| (level, module.to_string(), ext.clone(), own))
                .collect();
            for (ext_level, module, ext, own) in direct_exts {
                if !self.receiver_matches(&ext, &current) {
                    continue;
                }
                if !ext.is_operator {
                    saw_unmarked = true;
                    continue;
                }
                let ext = if own {
                    let table_name = ext.table_name(op_name);
                    *self.inferred_own_extension(Box::new(ext), &current, &table_name, span)
                } else {
                    ext
                };
                out.push(RawCandidate {
                    level: 1 + ext_level,
                    module,
                    extension: ext,
                    own,
                    reached: current.clone(),
                    layers: if from_bound {
                        Vec::new()
                    } else {
                        layers.clone()
                    },
                    needs_upcast: from_bound,
                    member_owner: None,
                    member_visibility: None,
                });
                found_at_layer = true;
            }

            // Levels 3 & 4: Extensions on supertypes (e.g. `State<T>.getValue` on `MutableState<Int>`).
            if let Type::Class { id, .. } | Type::Interface { id, .. } = &current {
                let ancestors: Vec<NominalId> = self.types.ancestors(id).to_vec();
                for ancestor in ancestors {
                    let arguments = if self.types.nominal_parameters(&ancestor).is_empty() {
                        Vec::new()
                    } else {
                        match self.arguments_toward(&current, &ancestor) {
                            Some(args) => args,
                            None => continue,
                        }
                    };
                    let ancestor_ty = match self.object_type(&ancestor) {
                        Type::Class { id, .. } => Type::Class { id, arguments },
                        Type::Interface { id, .. } => Type::Interface { id, arguments },
                        _ => continue,
                    };
                    let anc_key = (ReceiverKey::of(&ancestor_ty), op_name.to_string());
                    let anc_exts: Vec<(u8, String, Extension, bool)> = self
                        .extension_candidates(&anc_key)
                        .into_iter()
                        .map(|(level, module, ext, own)| {
                            (level, module.to_string(), ext.clone(), own)
                        })
                        .collect();
                    for (ext_level, module, ext, own) in anc_exts {
                        if !self.receiver_matches(&ext, &ancestor_ty) {
                            continue;
                        }
                        if !ext.is_operator {
                            saw_unmarked = true;
                            continue;
                        }
                        let ext = if own {
                            let table_name = ext.table_name(op_name);
                            *self.inferred_own_extension(
                                Box::new(ext),
                                &ancestor_ty,
                                &table_name,
                                span,
                            )
                        } else {
                            ext
                        };
                        out.push(RawCandidate {
                            level: 3 + ext_level,
                            module,
                            extension: ext,
                            own,
                            reached: ancestor_ty.clone(),
                            layers: Vec::new(),
                            needs_upcast: true,
                            member_owner: None,
                            member_visibility: None,
                        });
                        found_at_layer = true;
                    }
                }
            }

            if found_at_layer {
                break;
            }

            match current {
                Type::Reference { mutable, inner } => {
                    layers.push(Layer::Reference { mutable });
                    current = *inner;
                }
                Type::Heap(inner) => {
                    layers.push(Layer::Heap);
                    current = *inner;
                }
                Type::Rc(inner) => {
                    layers.push(Layer::Rc);
                    current = *inner;
                }
                _ => break,
            }
        }

        (out, saw_unmarked)
    }

    /// Evaluates one candidate `getValue` or `setValue` operator purely on types, solving any
    /// function type parameters and checking `thisRef`, `KProperty<*>`, `value` and return type.
    fn evaluate_delegate_candidate(
        &self,
        raw: &RawCandidate,
        op_kind: DelegateOpKind,
        this_ref_ty: &Type,
        value_ty: Option<&Type>,
        expected_return: Option<&Type>,
        span: Span,
    ) -> Result<EvaluatedCandidate, CandidateReject> {
        // Hidden delegate is an immutable `val`, so a `mut` receiver extension cannot apply.
        if raw.extension.mode == ReceiverMode::Mutable
            && !matches!(raw.reached, Type::Class { .. } | Type::Interface { .. })
        {
            return Err(CandidateReject::SignatureMismatch);
        }

        let symbol = match &raw.member_owner {
            Some(owner) => match self.member_arguments(&raw.reached, owner) {
                Some(args) => raw.extension.symbol.clone().with_class_arguments(&args),
                None => raw.extension.symbol.clone(),
            },
            None => raw.extension.symbol.clone(),
        };

        let SymbolKind::Function {
            fn_type: Type::Fn { params, ret, .. },
            type_parameters,
            ..
        } = &symbol.kind
        else {
            return Err(CandidateReject::SignatureMismatch);
        };

        if params.len() != op_kind.arity() {
            return Err(CandidateReject::SignatureMismatch);
        }

        let kprop_ty = Type::k_property_star();
        let (inst_params, inst_ret) = if type_parameters.is_empty() {
            (params.clone(), ret.as_ref().clone())
        } else {
            let mut unknowns = Unknowns::new(type_parameters.len());
            unknowns.match_exact(&raw.extension.receiver, &raw.reached);
            unknowns.match_lower(&params[0], this_ref_ty, span);
            unknowns.match_lower(&params[1], &kprop_ty, span);
            if let Some(val_ty) = value_ty {
                unknowns.match_lower(&params[2], val_ty, span);
            }
            if op_kind == DelegateOpKind::GetValue {
                if let Some(expected) = expected_return.filter(|ty| **ty != Type::Error) {
                    if unknowns.mentions_unsolved(ret) {
                        unknowns.match_exact(ret, expected);
                    }
                }
            }
            let (solutions, unsolved, conflict) = unknowns.solve_in(&self.types);
            if unsolved.is_some() || conflict.is_some() {
                return Err(CandidateReject::SignatureMismatch);
            }
            for (parameter, argument) in type_parameters.iter().zip(&solutions) {
                if argument.reference_outside_functions().is_some() {
                    return Err(CandidateReject::SignatureMismatch);
                }
                let marker_ok = match parameter.bound {
                    None => true,
                    Some(prism_ast::TypeMarker::Copy) => self.is_copy(argument),
                    Some(prism_ast::TypeMarker::Clone) => self.is_clone(argument),
                };
                if !marker_ok {
                    return Err(CandidateReject::SignatureMismatch);
                }
                if parameter.is_word
                    && !parameter.is_class_parameter()
                    && *argument != Type::Error
                    && *argument != Type::Nothing
                    && !self.types.has_word_form(argument)
                    && !matches!(argument, Type::Nullable(inner) if **inner == Type::Nothing)
                {
                    return Err(CandidateReject::SignatureMismatch);
                }
                if let Some(bound) = &parameter.upper_bound {
                    let bound = bound.substitute(&solutions);
                    if *argument != Type::Error
                        && !TypeRelations::is_assignable_in(argument, &bound, &self.types)
                    {
                        return Err(CandidateReject::SignatureMismatch);
                    }
                }
            }
            let inst_params = params.iter().map(|p| p.substitute(&solutions)).collect();
            let inst_ret = ret.substitute(&solutions);
            (inst_params, inst_ret)
        };

        // Check `thisRef`, `property`, and (for `setValue`) `value`.
        let arg_site = Site::Argument { is_place: false };
        if !matches!(
            self.coerce(this_ref_ty, &inst_params[0], arg_site),
            Coercion::Fits(_)
        ) {
            return Err(CandidateReject::SignatureMismatch);
        }
        if !matches!(
            self.coerce(&kprop_ty, &inst_params[1], arg_site),
            Coercion::Fits(_)
        ) {
            return Err(CandidateReject::SignatureMismatch);
        }
        if let Some(val_ty) = value_ty {
            if !matches!(
                self.coerce(val_ty, &inst_params[2], arg_site),
                Coercion::Fits(_)
            ) {
                return Err(CandidateReject::SignatureMismatch);
            }
        }

        // Check visibility without emitting diagnostics yet.
        if let (Some(owner), Some(visibility)) = (&raw.member_owner, raw.member_visibility) {
            if !self.class_member_visible(owner, visibility) {
                return Err(CandidateReject::Visibility);
            }
        }
        if self.visibility_error(&raw.extension.symbol, span).is_some() {
            return Err(CandidateReject::Visibility);
        }

        // Check `getValue`'s return type against the explicit annotation when written.
        if op_kind == DelegateOpKind::GetValue {
            if let Some(expected) = expected_return.filter(|ty| **ty != Type::Error) {
                if !matches!(
                    self.coerce(&inst_ret, expected, Site::Value),
                    Coercion::Fits(_)
                ) {
                    return Err(CandidateReject::ReturnMismatch(Box::new((
                        inst_ret,
                        expected.clone(),
                    ))));
                }
            }
        }

        Ok(EvaluatedCandidate {
            level: raw.level,
            module: raw.module.clone(),
            is_member: raw.member_owner.is_some(),
            resolved: ResolvedDelegateOperator {
                extension: Box::new(raw.extension.clone()),
                own: raw.own,
                reached: raw.reached.clone(),
                layers: raw.layers.clone(),
                needs_upcast: raw.needs_upcast,
                param_types: inst_params,
                return_type: inst_ret,
            },
        })
    }

    /// Picks the uniquely most specific candidate among overloads at one priority level, if one
    /// exists (every parameter type is at least as specific as every other candidate's).
    fn most_specific_delegate(&self, candidates: &[EvaluatedCandidate]) -> Option<usize> {
        let mut best: Option<usize> = None;
        for (i, cand) in candidates.iter().enumerate() {
            let dominates_all = candidates.iter().enumerate().all(|(j, other)| {
                if i == j {
                    return true;
                }
                let at_least_as_specific = cand
                    .resolved
                    .param_types
                    .iter()
                    .zip(&other.resolved.param_types)
                    .all(|(a, b)| a.is_assignable_in(b, &self.types));
                let strictly_more_specific = cand
                    .resolved
                    .param_types
                    .iter()
                    .zip(&other.resolved.param_types)
                    .any(|(a, b)| a != b && !b.is_assignable_in(a, &self.types));
                at_least_as_specific && strictly_more_specific
            });
            if dominates_all {
                if best.is_some() {
                    return None;
                }
                best = Some(i);
            }
        }
        best
    }

    /// Emits a read of the delegated local `delegated_index`: calls its pre-resolved `getValue`
    /// with `(null, kproperty(name))`, recording a use of the hidden delegate local so enclosing
    /// lambdas capture the delegate directly (D2 and D3 of `property-delegation`).
    pub(super) fn emit_delegated_local_read(
        &mut self,
        delegated_index: u32,
        span: Span,
    ) -> ExpressionId {
        let Some(info) = self
            .builder
            .delegated_locals
            .get(delegated_index as usize)
            .cloned()
        else {
            return self.error_node(Vec::new(), span);
        };
        let Some(getter) = &info.getter else {
            return self.error_node(Vec::new(), span);
        };
        self.builder.use_local(info.delegate_local, span);
        let receiver = self.add(
            ExpressionKind::Local(info.delegate_local),
            info.delegate_ty.clone(),
            span,
        );
        let call = self.emit_resolved_delegate_call(
            DelegateOpKind::GetValue,
            getter,
            receiver,
            true,
            None,
            info.property_id,
            &info.name,
            None,
            Some(&info.property_ty),
            span,
        );
        let result = if self.ty(call) != info.property_ty
            && info.property_ty != Type::Error
            && self.ty(call) != Type::Error
        {
            self.coerce_to(call, &info.property_ty)
        } else {
            call
        };
        self.builder
            .delegated_read_spans
            .insert(span, info.name.clone());
        result
    }

    /// Handles `name = value` or `name op= value` when `name` is a delegated local. Returns `None`
    /// if `name` is not a delegated local.
    pub(super) fn check_delegated_local_write(
        &mut self,
        target: &Expr,
        compound: Option<BinaryOp>,
        value: &Expr,
        span: Span,
    ) -> Option<StatementId> {
        let ExprKind::Ident(name) = &target.kind else {
            return None;
        };
        let sym = self.env.lookup(name)?.clone();
        let SymbolKind::Variable {
            delegated: Some(delegated_index),
            ..
        } = &sym.kind
        else {
            return None;
        };
        let info = self
            .builder
            .delegated_locals
            .get(*delegated_index as usize)?
            .clone();

        if !info.is_var {
            self.errors.push(TypeError::ImmutabilityViolation {
                message: format!("cannot reassign to immutable 'val' binding '{}'", info.name),
                span,
                help: None,
            });
            let checked = if let Some(op) = compound {
                let combined = Expr::new(
                    ExprKind::Binary {
                        op,
                        left: Box::new(target.clone()),
                        right: Box::new(value.clone()),
                    },
                    span,
                );
                self.with_consuming(true, |c| c.check_expr(&combined, &info.property_ty))
            } else {
                self.with_consuming(true, |c| c.check_expr(value, &info.property_ty))
            };
            let err = self.error_node(vec![checked], span);
            return Some(
                self.builder
                    .add_statement(TreeStatementKind::Expression { value: err }, span),
            );
        }

        let Some(setter) = &info.setter else {
            // `setValue` error was already reported at `by`; still typecheck the RHS.
            let checked = self.with_consuming(true, |c| c.infer_expr(value));
            let err = self.error_node(vec![checked], span);
            return Some(
                self.builder
                    .add_statement(TreeStatementKind::Expression { value: err }, span),
            );
        };

        let rhs_expr = match compound {
            Some(op) => Expr::new(
                ExprKind::Binary {
                    op,
                    left: Box::new(target.clone()),
                    right: Box::new(value.clone()),
                },
                span,
            ),
            None => value.clone(),
        };

        let checked_val = self.with_consuming(true, |c| c.check_expr(&rhs_expr, &info.property_ty));
        self.builder.use_local(info.delegate_local, span);
        let receiver = self.add(
            ExpressionKind::Local(info.delegate_local),
            info.delegate_ty.clone(),
            span,
        );
        let call = self.emit_resolved_delegate_call(
            DelegateOpKind::SetValue,
            setter,
            receiver,
            true,
            None,
            info.property_id,
            &info.name,
            Some(checked_val),
            None,
            span,
        );
        Some(
            self.builder
                .add_statement(TreeStatementKind::Expression { value: call }, span),
        )
    }

    /// Emits a call to a pre-resolved `getValue` or `setValue` operator on `receiver`.
    ///
    /// When `this_ref` is `None`, passes `null` (for delegated locals); when `Some(expr_id)`,
    /// passes that expression (for delegated class properties, passing `this`).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn emit_resolved_delegate_call(
        &mut self,
        op_kind: DelegateOpKind,
        resolved: &ResolvedDelegateOperator,
        mut receiver: ExpressionId,
        mut is_place: bool,
        this_ref: Option<ExpressionId>,
        property_id: u32,
        property_name: &str,
        value_arg: Option<ExpressionId>,
        expected: Option<&Type>,
        span: Span,
    ) -> ExpressionId {
        let mut receiver_ty = self.ty(receiver);
        let mut reached = resolved.reached.clone();
        if let Some(bounded) = self.bound_receiver(receiver) {
            receiver = bounded;
            receiver_ty = self.ty(receiver);
            is_place = false;
        }
        if resolved.needs_upcast && peel_references(&receiver_ty) != &resolved.reached {
            let value_type = peel_references(&receiver_ty).clone();
            if let Some((upcast, target)) =
                self.upcast_to_owner(receiver, &value_type, &resolved.reached)
            {
                receiver = upcast;
                receiver_ty = self.ty(receiver);
                reached = target;
                is_place = false;
            }
        }

        let prop_id = self.add(
            ExpressionKind::PropertyDescriptor {
                module: self.module_path.clone(),
                id: property_id,
                name: property_name.to_string(),
            },
            Type::k_property_star(),
            span,
        );

        let this_ref_expr = Expr::new(ExprKind::Literal(Literal::Null), span);
        let prop_expr = Expr::new(ExprKind::Ident(format!("$kprop_{}", property_name)), span);
        let value_expr = Expr::new(ExprKind::Ident("$delegate_value".to_string()), span);

        let mut args = vec![
            CallArg {
                name: None,
                span,
                value: this_ref_expr,
                is_trailing_lambda: false,
                is_spread: false,
            },
            CallArg {
                name: None,
                span,
                value: prop_expr,
                is_trailing_lambda: false,
                is_spread: false,
            },
        ];
        if value_arg.is_some() {
            args.push(CallArg {
                name: None,
                span,
                value: value_expr,
                is_trailing_lambda: false,
                is_spread: false,
            });
        }

        let mut preinferred_keys = Vec::new();
        if let Some(this_id) = this_ref {
            let key = &args[0].value as *const Expr as usize;
            self.preinferred_arguments.insert(key, (this_id, false));
            preinferred_keys.push(key);
        }
        {
            let key = &args[1].value as *const Expr as usize;
            self.preinferred_arguments.insert(key, (prop_id, false));
            preinferred_keys.push(key);
        }
        if let Some(val_id) = value_arg {
            let key = &args[2].value as *const Expr as usize;
            self.preinferred_arguments.insert(key, (val_id, false));
            preinferred_keys.push(key);
        }

        let member = op_kind.name();
        let callee = Expr::new(ExprKind::Ident(member.to_string()), span);
        let target = Expr::new(
            ExprKind::Ident(format!("$delegate_{}", property_name)),
            span,
        );
        let call = self.call_found_extension(
            MethodCall {
                callee: &callee,
                target: &target,
                member,
                is_safe_nav: false,
                type_arguments: &[],
                args: &args,
                expected,
            },
            FoundExtension {
                extension: resolved.extension.clone(),
                own: resolved.own,
                reached,
                receiver,
                receiver_ty,
                is_place,
                writable: false,
                layers: &resolved.layers,
                through_nullable: false,
            },
            span,
        );

        for key in preinferred_keys {
            self.preinferred_arguments.remove(&key);
        }
        call
    }

    /// The receiver type `this` has inside the class `id`: `Class<T, ...>` with the class's own
    /// type parameters, or `Class` when non-generic.
    pub(super) fn class_this_type(&self, id: &NominalId) -> Type {
        let params = self.types.nominal_parameters(id);
        if params.is_empty() {
            Type::plain_class(id.clone())
        } else {
            Type::Class {
                id: id.clone(),
                arguments: params.iter().map(TypeParameter::as_type).collect(),
            }
        }
    }

    /// Resolves `getValue` (and `setValue` for `var`) once for a delegated class property,
    /// updates its hidden delegate backing field (`<name>#delegate`, always checked for early
    /// reads) and synthesizes its getter/setter extensions if the property had no written type.
    /// Idempotent per `(id, property_name)` so `infer_property_type` and multiple constructors
    /// never resolve or report errors twice (D2 of `property-delegation`).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn resolve_delegated_property(
        &mut self,
        id: &NominalId,
        property_name: &str,
        is_var: bool,
        written_ty: Option<&Type>,
        delegate_ty: &Type,
        by_span: Span,
    ) -> DelegatedPropertyInfo {
        let key = (id.clone(), property_name.to_string());
        if let Some(existing) = self.delegated_properties.get(&key) {
            return existing.clone();
        }
        let property_id = self.alloc_property_id();
        let this_ty = self.class_this_type(id);
        let (getter, property_ty) = if *delegate_ty == Type::Error {
            (None, written_ty.cloned().unwrap_or(Type::Error))
        } else {
            match self.resolve_delegate_operator(
                DelegateOpKind::GetValue,
                property_name,
                delegate_ty,
                &this_ty,
                None,
                written_ty,
                by_span,
            ) {
                Some(resolved) => {
                    let prop_ty = written_ty
                        .cloned()
                        .unwrap_or_else(|| resolved.return_type.clone());
                    (Some(resolved), prop_ty)
                }
                None => (None, written_ty.cloned().unwrap_or(Type::Error)),
            }
        };

        let setter = if is_var && *delegate_ty != Type::Error && property_ty != Type::Error {
            self.resolve_delegate_operator(
                DelegateOpKind::SetValue,
                property_name,
                delegate_ty,
                &this_ty,
                Some(&property_ty),
                None,
                by_span,
            )
        } else {
            None
        };

        // Update the hidden delegate field storage to `delegate_ty?` (checked so an indirect early
        // read raises `UninitializedPropertyAccessException` naming `property_name`), including
        // bounded class type-parameter delegates whose zero word means uninitialized.
        let field_index = self
            .classes
            .get(id)
            .and_then(|info| info.members.get(property_name))
            .and_then(|member| match member {
                Member::Property(prop) => prop.field,
                _ => None,
            });
        if let Some(index) = field_index {
            let checked = !matches!(
                delegate_ty,
                Type::Nullable(_) | Type::Error | Type::Nothing | Type::Unit
            );
            let storage = if checked {
                delegate_ty.clone().nullable()
            } else {
                delegate_ty.clone()
            };
            self.types.set_class_property(id, index, storage, checked);
        }

        // Update the property's type and install synthesized getter/setter extensions when the
        // property was declared without an explicit type annotation.
        let (visibility, setter_visibility, span, need_getter, need_setter) = match self
            .classes
            .get(id)
            .and_then(|info| info.members.get(property_name))
        {
            Some(Member::Property(prop)) => (
                prop.visibility,
                prop.setter_visibility,
                prop.span,
                prop.getter.is_none(),
                is_var && prop.setter.is_none(),
            ),
            _ => (
                Visibility::Public,
                Visibility::Public,
                by_span,
                false,
                false,
            ),
        };
        let new_getter = need_getter.then(|| {
            let sym = Symbol::function_with_defaults(
                property_name.to_string(),
                Type::function(false, Vec::new(), property_ty.clone()),
                Vec::new(),
                Vec::new(),
                visibility,
                self.current_package.clone(),
                span,
            )
            .with_module(self.module_path.clone());
            Extension {
                mode: ReceiverMode::Consuming,
                receiver: this_ty.clone(),
                module: self.module_path.clone(),
                symbol: sym,
                builtin: None,
                property: true,
                context: None,
                is_operator: false,
            }
        });
        let new_setter = need_setter.then(|| {
            let sym = Symbol::function_with_defaults(
                format!("{}{}", property_name, SETTER_SUFFIX),
                Type::function(false, vec![property_ty.clone()], Type::Unit),
                vec!["value".to_string()],
                vec![None],
                setter_visibility,
                self.current_package.clone(),
                by_span,
            )
            .with_module(self.module_path.clone());
            Extension {
                mode: ReceiverMode::Consuming,
                receiver: this_ty.clone(),
                module: self.module_path.clone(),
                symbol: sym,
                builtin: None,
                property: false,
                context: None,
                is_operator: false,
            }
        });
        if let Some(Member::Property(prop)) = self
            .classes
            .get_mut(id)
            .and_then(|info| info.members.get_mut(property_name))
        {
            prop.ty = Some(property_ty.clone());
            if let Some(g) = new_getter {
                prop.getter = Some(g);
            }
            if let Some(s) = new_setter {
                prop.setter = Some(s);
            }
        }
        if is_var {
            self.setter_names.insert(property_name.to_string());
        }
        self.inference.insert(
            InferenceKey::Property(id.clone(), property_name.to_string()),
            super::bodies::Inference::Done,
        );

        let info = DelegatedPropertyInfo {
            property_id,
            kproperty_name: property_name.to_string(),
            field_name: delegate_field_name(property_name),
            local_this_ref: false,
            delegate_ty: delegate_ty.clone(),
            property_ty,
            is_var,
            getter,
            setter,
        };
        self.delegated_properties.insert(key, info.clone());
        info
    }

    /// Synthesizes the getter (and setter for `var`) bodies of the delegated class property
    /// `property` on class `id` (D2 of `property-delegation`).
    pub(super) fn check_delegated_property_accessors(
        &mut self,
        _class: &ClassDecl,
        id: &NominalId,
        property: &PropertyDecl,
    ) {
        let Some(delegate) = &property.delegate else {
            return;
        };
        if property.modifiers.is_abstract {
            return;
        }
        // Ensure delegation metadata exists even if the class had no constructor body running
        // initializers (e.g. an error or unusual constructor shape).
        let key = (id.clone(), property.name.clone());
        if !self.delegated_properties.contains_key(&key) {
            self.ensure_property_inferred(id, &property.name, property.span);
        }
        let Some(info) = self.delegated_properties.get(&key).cloned() else {
            return;
        };
        let Some((field_index, visibility, setter_visibility)) = self
            .classes
            .get(id)
            .and_then(|c| c.members.get(&property.name))
            .and_then(|m| match m {
                Member::Property(p) => Some((p.field?, p.visibility, p.setter_visibility)),
                _ => None,
            })
        else {
            return;
        };
        let getter_item = self.synthesize_delegated_property_accessor(
            id,
            &property.name,
            field_index,
            &info,
            false,
            visibility,
            property.span,
        );
        self.file.items.entry(property.span).or_insert(getter_item);
        if property.is_var {
            let setter_item = self.synthesize_delegated_property_accessor(
                id,
                &property.name,
                field_index,
                &info,
                true,
                setter_visibility,
                delegate.by_span,
            );
            self.file
                .items
                .entry(delegate.by_span)
                .or_insert(setter_item);
        }
    }

    /// Synthesizes the private getter (and setter for `var`) bodies of a captured delegated local
    /// on an object-expression / SAM class `id` (`<name>@capture` backed by
    /// `<name>#delegate@capture`), passing `null` as `thisRef` and preserving the original local's
    /// static `KProperty<*>`.
    pub(super) fn check_captured_delegated_property_accessors(
        &mut self,
        id: &NominalId,
        alias_name: &str,
        span: Span,
    ) {
        let key = (id.clone(), alias_name.to_string());
        let Some(info) = self.delegated_properties.get(&key).cloned() else {
            return;
        };
        let Some((field_index, visibility, setter_visibility)) = self
            .classes
            .get(id)
            .and_then(|c| c.members.get(alias_name))
            .and_then(|m| match m {
                Member::Property(p) => Some((p.field?, p.visibility, p.setter_visibility)),
                _ => None,
            })
        else {
            return;
        };
        let getter_item = self.synthesize_delegated_property_accessor(
            id,
            alias_name,
            field_index,
            &info,
            false,
            visibility,
            span,
        );
        self.object_delegated_items
            .entry(id.clone())
            .or_default()
            .push(getter_item);
        if info.is_var {
            let setter_item = self.synthesize_delegated_property_accessor(
                id,
                alias_name,
                field_index,
                &info,
                true,
                setter_visibility,
                span,
            );
            self.object_delegated_items
                .entry(id.clone())
                .or_default()
                .push(setter_item);
        }
    }

    /// Synthesizes one accessor body (getter when `!is_setter`, setter when `is_setter`) for a
    /// delegated class property (or captured delegated local on an object class): reads the
    /// hidden delegate field `this.<info.field_name>`, passes `this` (or `null` when
    /// `info.local_this_ref`) as `thisRef` and the static `KProperty<*>` descriptor, and invokes
    /// the pre-resolved `getValue`/`setValue`.
    #[allow(clippy::too_many_arguments)]
    fn synthesize_delegated_property_accessor(
        &mut self,
        id: &NominalId,
        property_name: &str,
        field_index: usize,
        info: &DelegatedPropertyInfo,
        is_setter: bool,
        visibility: Visibility,
        item_span: Span,
    ) -> Item {
        let accessor_name = if is_setter {
            format!("{}{}", property_name, SETTER_SUFFIX)
        } else {
            property_name.to_string()
        };
        let plain_class = Type::plain_class(id.clone());
        let this_ty = self.class_this_type(id);
        let path = DeclarationPath::extension(
            self.module_path.clone(),
            plain_class.clone(),
            &accessor_name,
        );
        if self.member_tracks_caller(id, &accessor_name) {
            self.track_caller.insert(path.clone());
        }

        let previous = self.start_body(path.clone());
        let prev_in_func = std::mem::replace(&mut self.in_function, true);
        let chain = self.class_chain(id);
        let outer_class_scope = std::mem::replace(&mut self.class_scope, chain);
        let outer_constructing = self.constructing.take();
        let outer_accessor = self.accessor.take();
        let outer_candidates = std::mem::take(&mut self.context_candidates);
        self.env.enter_scope();
        self.push_compose_context(false);

        let this_sym = self.bind_local(
            THIS,
            this_ty.clone(),
            Mutability::Val,
            LocalKind::Receiver,
            item_span,
        );
        let this_local = Self::local_of(&this_sym).expect("bound receiver");
        self.builder.body_mut().parameters.push(this_local);
        self.define_local(this_sym);

        // Respect word-convention overrides on generic superclasses/interfaces (D9 of
        // `generic-classes`), matching `check_function_body`.
        let convention = self.written_views.get(&path).and_then(|_| {
            self.classes
                .get(id)
                .and_then(|c| c.members.get(property_name))
                .and_then(|m| match m {
                    Member::Property(p) => {
                        if is_setter {
                            p.setter.as_ref().map(|e| e.symbol.ty())
                        } else {
                            p.getter.as_ref().map(|e| e.symbol.ty())
                        }
                    }
                    _ => None,
                })
        });
        let (conventional_param, conventional_ret) = match convention {
            Some(Type::Fn { params, ret, .. }) => (params.first().cloned(), Some(*ret)),
            _ => (None, None),
        };

        let mut parameters = Vec::new();
        let mut prologue_statements = Vec::new();
        let mut value_local: Option<LocalId> = None;
        if is_setter {
            let word_param = conventional_param
                .filter(|conv| super::generic_members::crosses_word(conv, &info.property_ty));
            if let Some(word) = word_param {
                let word_sym = self.bind_local(
                    "value#word",
                    word.clone(),
                    Mutability::Val,
                    LocalKind::Parameter,
                    item_span,
                );
                let word_local = Self::local_of(&word_sym).expect("bound word parameter");
                self.builder.body_mut().parameters.push(word_local);
                self.builder.body_mut().defaults.push(None);
                parameters.push(("value".to_string(), word));

                self.builder.use_local(word_local, item_span);
                let read = self.add(
                    ExpressionKind::Local(word_local),
                    super::generic_members::nullable_any(),
                    item_span,
                );
                let unboxed = if super::generic_members::is_class_word(&info.property_ty) {
                    let moved = self.add(
                        ExpressionKind::Move { place: read },
                        super::generic_members::nullable_any(),
                        item_span,
                    );
                    self.add(
                        ExpressionKind::Coerce {
                            value: moved,
                            kind: prism_typed_tree::CoercionKind::Upcast,
                        },
                        info.property_ty.clone(),
                        item_span,
                    )
                } else {
                    self.read_word(read, &info.property_ty, true, item_span)
                };
                let val_sym = self.bind_local(
                    "value",
                    info.property_ty.clone(),
                    Mutability::Val,
                    LocalKind::Let,
                    item_span,
                );
                let val_local = Self::local_of(&val_sym).expect("bound value");
                self.define_local(val_sym);
                prologue_statements.push(self.builder.add_statement(
                    TreeStatementKind::Let {
                        local: val_local,
                        initializer: unboxed,
                    },
                    item_span,
                ));
                value_local = Some(val_local);
            } else {
                let val_sym = self.bind_local(
                    "value",
                    info.property_ty.clone(),
                    Mutability::Val,
                    LocalKind::Parameter,
                    item_span,
                );
                let val_local = Self::local_of(&val_sym).expect("bound value parameter");
                self.builder.body_mut().parameters.push(val_local);
                self.builder.body_mut().defaults.push(None);
                self.define_local(val_sym);
                parameters.push(("value".to_string(), info.property_ty.clone()));
                value_local = Some(val_local);
            }
        }

        let word_return = !is_setter
            && conventional_ret
                .as_ref()
                .is_some_and(|conv| super::generic_members::crosses_word(conv, &info.property_ty));

        // Build `this.<name>#delegate` (checked `PropertyPayload`, so any indirect early read or
        // write raises `UninitializedPropertyAccessException: '<name>' of <class> ...`).
        let body_value = if (is_setter && info.setter.is_none())
            || (!is_setter && info.getter.is_none())
            || info.delegate_ty == Type::Error
        {
            self.error_node(Vec::new(), item_span)
        } else {
            self.builder.use_local(this_local, item_span);
            let obj = self.add(
                ExpressionKind::Local(this_local),
                this_ty.clone(),
                item_span,
            );
            let contents_ty = match &this_ty {
                Type::Class { arguments, .. } => Type::Struct {
                    id: id.clone(),
                    arguments: arguments.clone(),
                },
                _ => Type::Struct {
                    id: id.clone(),
                    arguments: Vec::new(),
                },
            };
            let contents = self.add(
                ExpressionKind::Deref { pointer: obj },
                contents_ty,
                item_span,
            );
            let storage_ty = self
                .types
                .instantiated_field(id, &[], field_index)
                .unwrap_or(Type::Error);
            let field = self.add(
                ExpressionKind::Field {
                    base: contents,
                    index: field_index,
                    name: info.field_name.clone(),
                },
                storage_ty,
                item_span,
            );
            let delegate_place = if self.types.is_checked_property(id, field_index) {
                self.add(
                    ExpressionKind::PropertyPayload {
                        storage: field,
                        checked: true,
                    },
                    info.delegate_ty.clone(),
                    item_span,
                )
            } else {
                field
            };

            let this_ref_arg = if info.local_this_ref {
                None
            } else {
                self.builder.use_local(this_local, item_span);
                let this_read = self.add(
                    ExpressionKind::Local(this_local),
                    this_ty.clone(),
                    item_span,
                );
                Some(self.add(
                    ExpressionKind::Share { place: this_read },
                    this_ty.clone(),
                    item_span,
                ))
            };

            if is_setter {
                let setter = info.setter.as_ref().expect("checked above");
                let val_local = value_local.expect("setter value local");
                self.builder.use_local(val_local, item_span);
                let val_read = self.add(
                    ExpressionKind::Local(val_local),
                    info.property_ty.clone(),
                    item_span,
                );
                let val_consumed = self.consume(val_read);
                let call = self.emit_resolved_delegate_call(
                    DelegateOpKind::SetValue,
                    setter,
                    delegate_place,
                    true,
                    this_ref_arg,
                    info.property_id,
                    &info.kproperty_name,
                    Some(val_consumed),
                    None,
                    item_span,
                );
                let call_stmt = self
                    .builder
                    .add_statement(TreeStatementKind::Expression { value: call }, item_span);
                prologue_statements.push(call_stmt);
                self.add(
                    ExpressionKind::Block {
                        statements: std::mem::take(&mut prologue_statements),
                        tail: None,
                        close_brace: item_span,
                    },
                    Type::Unit,
                    item_span,
                )
            } else {
                let getter = info.getter.as_ref().expect("checked above");
                let call = self.emit_resolved_delegate_call(
                    DelegateOpKind::GetValue,
                    getter,
                    delegate_place,
                    true,
                    this_ref_arg,
                    info.property_id,
                    &info.kproperty_name,
                    None,
                    Some(&info.property_ty),
                    item_span,
                );
                let mut result = if self.ty(call) != info.property_ty
                    && info.property_ty != Type::Error
                    && self.ty(call) != Type::Error
                {
                    self.coerce_to(call, &info.property_ty)
                } else {
                    call
                };
                if word_return {
                    result = self.word_of(result);
                }
                result
            }
        };

        let return_type = if is_setter {
            Type::Unit
        } else if word_return {
            super::generic_members::nullable_any()
        } else {
            info.property_ty.clone()
        };

        let final_value = if prologue_statements.is_empty() {
            body_value
        } else {
            let ty = self.ty(body_value);
            self.add(
                ExpressionKind::Block {
                    statements: prologue_statements,
                    tail: Some(body_value),
                    close_brace: item_span,
                },
                ty,
                item_span,
            )
        };
        self.builder.body_mut().value = Some(final_value);

        self.pop_compose_context();
        self.env.exit_scope();
        self.context_candidates = outer_candidates;
        self.accessor = outer_accessor;
        self.constructing = outer_constructing;
        self.class_scope = outer_class_scope;
        self.in_function = prev_in_func;

        let default_inputs = vec![prism_ast::DefaultInputs::ALL; parameters.len()];
        self.finish_body_item(
            previous,
            crate::captures::BodyKind::Function,
            false,
            |body| {
                Item::Function(FunctionItem {
                    path,
                    visibility,
                    is_compose: false,
                    explicit_groups: false,
                    type_parameters: Vec::new(),
                    receiver: Some((ReceiverMode::Consuming, this_ty)),
                    context: None,
                    parameters,
                    default_inputs,
                    return_type,
                    body,
                    span: item_span,
                })
            },
        )
    }
}
