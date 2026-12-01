//! The structural invariants of a typed tree (D14 of `typed-tree`), checked over every fixture
//! and example.

use crate::arena::{ExpressionId, LocalId, StatementId};
use crate::tree::{
    Argument, BindingMode, Body, BorrowOrigin, BuiltinFunction, Call, Callee, CaptureMode,
    CoercionKind, ConstructKind, DeclarationPath, ExpressionKind, ForIteration, FunctionItem, Item,
    LocalKind, Pattern, StatementKind, StructItem, TemplatePart, TypedFile, UnaryOperator,
};
use crate::types::{NominalId, Type, TypeParameter, TypeTable};
use prism_ast::ReceiverMode;
use std::collections::{HashMap, HashSet};

impl TypedFile {
    /// Returns the violations of the tree's structural invariants, empty for a well-formed tree.
    ///
    /// Always checked: every node is reached from at most one parent; the operand of a move,
    /// copy, borrow, field or index, and an assignment's target, is a place; a payload
    /// projection appears only inside a chain; every binding belongs to its body; every named
    /// loop target encloses its jump. With `error_free` (the file has no type error), also: every
    /// node is reached exactly once, there is no error node and no error type, every jump names
    /// its loop, every child's type equals the type its slot expects (also a returned value, a
    /// closure body, a `when` pattern, an operand and a coercion's value), a block whose value
    /// is discarded has no tail of another type, a closure's captures are exactly the bindings
    /// its body uses from outside, and a call, construction or field of the file's own
    /// declarations repeats their signature or fields.
    pub fn validate(&self, error_free: bool) -> Vec<String> {
        let mut violations = Vec::new();
        let mut functions = HashMap::new();
        let mut structs = HashMap::new();
        for item in &self.items {
            match item {
                Item::Function(f) => {
                    functions.insert(&f.path, f);
                }
                Item::Struct(s) => {
                    structs.insert(&s.id, s);
                }
                Item::Enum(_) | Item::Value(_) | Item::Class(_) => {}
            }
        }
        for item in &self.items {
            // A struct's or enum's member types mention its own type parameters only.
            let members: Vec<(&[TypeParameter], &Type, String)> = match item {
                Item::Struct(s) => s
                    .fields
                    .iter()
                    .map(|(name, _, ty)| {
                        (
                            &s.type_parameters[..],
                            ty,
                            format!("{}.{}", s.id.name, name),
                        )
                    })
                    .collect(),
                Item::Enum(e) => e
                    .variants
                    .iter()
                    .flat_map(|(name, payloads)| {
                        payloads.iter().map(move |ty| {
                            (
                                &e.type_parameters[..],
                                ty,
                                format!("{}.{}", e.id.name, name),
                            )
                        })
                    })
                    .collect(),
                _ => Vec::new(),
            };
            for (parameters, ty, member) in members {
                for parameter in foreign_parameters(ty, parameters) {
                    violations.push(format!(
                        "{}: mentions type parameter {}, which its declaration does not declare",
                        member, parameter
                    ));
                }
            }
        }
        // A struct's field defaults are the parameter defaults of its constructor (D2 of
        // `struct-field-defaults`).
        let constructors: Vec<Item> = self
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Struct(s) => s.defaults_function().map(Item::Function),
                _ => None,
            })
            .collect();
        for item in self.items.iter().chain(&constructors) {
            let (body_id, owner, type_parameters) = match item {
                Item::Function(f) => (f.body, f.path.to_string(), &f.type_parameters[..]),
                Item::Value(v) => (v.body, v.path.to_string(), &[][..]),
                Item::Struct(_) | Item::Enum(_) | Item::Class(_) => continue,
            };
            let Some(body) = self.bodies.get(body_id) else {
                violations.push(format!("{}: body {} does not exist", owner, body_id.0));
                continue;
            };
            let mut validator = Validator {
                body,
                owner: &owner,
                error_free,
                expression_parents: vec![0; body.expressions.len()],
                statement_parents: vec![0; body.statements.len()],
                chain_depth: 0,
                loops: Vec::new(),
                returns: Vec::new(),
                functions: &functions,
                structs: &structs,
                type_parameters,
                types: &self.types,
                violations: Vec::new(),
                composable: Vec::new(),
            };
            validator.body_roots(item);
            violations.extend(validator.violations);
        }
        violations
    }
}

struct Validator<'a> {
    body: &'a Body,
    owner: &'a str,
    error_free: bool,
    expression_parents: Vec<usize>,
    statement_parents: Vec<usize>,
    /// The number of chains enclosing the current node.
    chain_depth: usize,
    /// The loops enclosing the current node, innermost last; a closure starts a new list.
    loops: Vec<StatementId>,
    /// The return type of the function or closure enclosing the current node, innermost last.
    returns: Vec<Type>,
    /// The file's own functions and structs, whose signatures and fields calls, constructions
    /// and field accesses must repeat.
    functions: &'a HashMap<&'a DeclarationPath, &'a FunctionItem>,
    structs: &'a HashMap<&'a NominalId, &'a StructItem>,
    /// The type parameters of the item whose body this is, the only ones its types may mention.
    type_parameters: &'a [TypeParameter],
    /// The file's type table, against which patterns are checked.
    types: &'a TypeTable,
    violations: Vec<String>,
    /// Whether each enclosing body or closure is a composable context, innermost last.
    composable: Vec<bool>,
}

impl Validator<'_> {
    fn report(&mut self, message: String) {
        self.violations.push(format!("{}: {}", self.owner, message));
    }

    fn body_roots(&mut self, item: &Item) {
        for (_, local) in self.body.locals.iter() {
            if self.error_free && contains_error(&local.ty) {
                let message = format!("binding '{}' has the error type", local.name);
                self.report(message);
            }
            let what = format!("binding '{}'", local.name);
            self.check_type_parameters_of(&local.ty, &what);
            if local.parameter_kind.keeps()
                && (!matches!(
                    local.kind,
                    LocalKind::Parameter
                        | LocalKind::ClosureParameter
                        | LocalKind::ImplicitClosureParameter
                ) || !(local.ty.is_function_value() || local.ty == Type::Error))
            {
                let message = format!(
                    "binding '{}' is {} but is not a parameter of function type",
                    local.name,
                    local.parameter_kind.to_string().trim_end()
                );
                self.report(message);
            }
            if has_misshapen_escaping_flags(&local.ty) {
                let message = format!(
                    "binding '{}' has a function type whose escaping flags do not match its parameters",
                    local.name
                );
                self.report(message);
            }
        }
        for (id, expression) in self.body.expressions.iter() {
            if has_misshapen_escaping_flags(&expression.ty) {
                let message = format!(
                    "node {} has a function type whose escaping flags do not match its parameters",
                    id.0
                );
                self.report(message);
            }
        }
        for parameter in self.body.parameters.clone() {
            self.check_local(parameter);
        }
        match item {
            Item::Function(f) => {
                if self.body.defaults.len() != f.parameters.len() {
                    let message = format!(
                        "{} default slots for {} parameters",
                        self.body.defaults.len(),
                        f.parameters.len()
                    );
                    self.report(message);
                }
                // A default value is never a composable context (D17 of `compose-transform`).
                self.composable.push(false);
                for ((name, ty), default) in f.parameters.iter().zip(&self.body.defaults) {
                    if let Some(default) = default {
                        self.expression(*default);
                        self.expect_type(*default, ty, &format!("default of '{}'", name));
                    }
                }
                self.composable.pop();
                if let Some(value) = self.body.value {
                    self.composable.push(f.is_compose);
                    self.returns.push(f.return_type.clone());
                    self.expression(value);
                    self.returns.pop();
                    self.composable.pop();
                    self.expect_type(value, &f.return_type, "function body");
                }
            }
            Item::Value(v) => match self.body.value {
                Some(value) => {
                    self.expression(value);
                    self.expect_type(value, &v.ty, "initializer");
                }
                None => self.report("a top-level value without initializer".to_string()),
            },
            Item::Struct(_) | Item::Enum(_) | Item::Class(_) => {}
        }
        if self.error_free {
            for (index, &count) in self.expression_parents.iter().enumerate() {
                if count == 0 {
                    self.violations.push(format!(
                        "{}: expression {} is not reached from the body",
                        self.owner, index
                    ));
                }
            }
            for (index, &count) in self.statement_parents.iter().enumerate() {
                if count == 0 {
                    self.violations.push(format!(
                        "{}: statement {} is not reached from the body",
                        self.owner, index
                    ));
                }
            }
        }
    }

    fn check_local(&mut self, local: LocalId) {
        if !self.body.locals.contains(local) {
            self.report(format!("binding {} does not belong to the body", local));
        }
    }

    fn type_of(&self, id: ExpressionId) -> Option<&Type> {
        self.body.expressions.get(id).map(|e| &e.ty)
    }

    fn kind(&self, id: ExpressionId) -> Option<&ExpressionKind> {
        self.body.expressions.get(id).map(|e| &e.kind)
    }

    /// Reports every type parameter `ty` mentions that is not one of the item's own, with the
    /// same index, name and bound (D9 of `generics`).
    fn check_type_parameters_of(&mut self, ty: &Type, what: &str) {
        for parameter in foreign_parameters(ty, self.type_parameters) {
            let message = format!(
                "{} mentions type parameter {}, which {} does not declare",
                what, parameter, self.owner
            );
            self.report(message);
        }
    }

    /// Reports a child whose type differs from its slot's, in a tree without type errors.
    fn expect_type(&mut self, id: ExpressionId, expected: &Type, slot: &str) {
        if !self.error_free {
            return;
        }
        if let Some(found) = self.type_of(id) {
            if !same_erased(found, expected) {
                let message = format!(
                    "{} (node {}) has type {}, but its slot expects {}",
                    slot, id.0, found, expected
                );
                self.report(message);
            }
        }
    }

    /// Reports `id` when it is not a place. The payload of a nullable is a place only when the
    /// nullable is one, and a smart cast only when its operand is.
    fn expect_place(&mut self, id: ExpressionId, role: &str) {
        if let Some(expression) = self.body.expressions.get(id) {
            match &expression.kind {
                ExpressionKind::NonNullPayload { nullable } => {
                    let nullable = *nullable;
                    self.expect_place(nullable, role);
                }
                ExpressionKind::SmartCast { place } => {
                    let place = *place;
                    self.expect_place(place, role);
                }
                ExpressionKind::PropertyPayload { storage, .. } => {
                    let storage = *storage;
                    self.expect_place(storage, role);
                }
                kind if !kind.is_place() => {
                    let message = format!("{} (node {}) is not a place", role, id.0);
                    self.report(message);
                }
                _ => {}
            }
        }
    }

    fn statement(&mut self, id: StatementId) {
        let Some(statement) = self.body.statements.get(id) else {
            self.report(format!("statement {} does not exist", id.0));
            return;
        };
        self.statement_parents[id.0 as usize] += 1;
        if self.statement_parents[id.0 as usize] > 1 {
            self.report(format!(
                "statement {} is reached from several parents",
                id.0
            ));
            return;
        }
        match &statement.kind {
            StatementKind::Let { local, initializer } => {
                self.check_local(*local);
                self.expression(*initializer);
                if let Some(local) = self.body.locals.get(*local) {
                    let ty = local.ty.clone();
                    self.expect_type(*initializer, &ty, "initializer");
                }
            }
            StatementKind::Assign { target, value, .. } => {
                self.expression(*target);
                self.expression(*value);
                self.expect_place(*target, "assignment target");
                if let Some(ty) = self.type_of(*target).cloned() {
                    self.expect_type(*value, &ty, "assigned value");
                }
            }
            StatementKind::CompoundAssign {
                operator,
                target,
                value,
                function,
            } => {
                self.expression(*target);
                self.expression(*value);
                self.expect_place(*target, "compound assignment target");
                if !operator.is_arithmetic() {
                    self.report(format!(
                        "statement {} is a compound assignment with the non-arithmetic operator '{}'",
                        id.0,
                        operator.as_str()
                    ));
                }
                // The operator's result has the target's type (D3 of `compound-assignment`);
                // an operator function's value has its parameter's type (D13 of
                // `operator-conventions`).
                match function
                    .as_ref()
                    .and_then(|function| function.parameter_type(1))
                {
                    Some(parameter) => {
                        self.expect_type(*value, &parameter, "compound assignment argument")
                    }
                    None => {
                        // `s += x` appends the text form of any `x` to a string (D15 of
                        // `strings-as-objects`): the value is a template part.
                        let appended = self.type_of(*target) == Some(&Type::String)
                            && self.type_of(*value).is_some_and(|ty| *ty != Type::String);
                        if let Some(ty) = self.type_of(*target).cloned().filter(|_| !appended) {
                            self.expect_type(*value, &ty, "compound assignment value");
                        }
                    }
                }
            }
            StatementKind::Expression { value } => self.expression(*value),
            StatementKind::While { condition, body } => {
                self.expression(*condition);
                self.expect_type(*condition, &Type::Bool, "condition");
                self.loops.push(id);
                self.expression(*body);
                self.loops.pop();
            }
            StatementKind::DoWhile { body, condition } => {
                self.loops.push(id);
                self.expression(*body);
                self.loops.pop();
                self.expression(*condition);
                self.expect_type(*condition, &Type::Bool, "condition");
            }
            StatementKind::Destructure { pattern, value } => {
                self.expression(*value);
                match (pattern, self.type_of(*value).cloned()) {
                    (Pattern::Struct { .. }, Some(ty)) => {
                        let ty = match ty {
                            Type::Reference { inner, .. } => *inner,
                            ty => ty,
                        };
                        self.pattern(pattern, &ty, ExpressionId(0));
                    }
                    _ if self.error_free => self.report(format!(
                        "destructuring statement {} has no struct pattern",
                        id.0
                    )),
                    _ => {}
                }
                if pattern.moves() {
                    self.expect_whole_value(*value, "destructured value");
                }
            }
            StatementKind::For {
                variable,
                iterable,
                iteration,
                body,
            } => {
                self.check_local(*variable);
                self.expression(*iterable);
                let variable_ty = self
                    .body
                    .locals
                    .get(*variable)
                    .map(|local| local.ty.clone());
                match iteration {
                    ForIteration::Range => {
                        self.expect_type(
                            *iterable,
                            &Type::plain_struct(NominalId::builtin_range()),
                            "loop range",
                        );
                        if self.error_free && variable_ty.is_some_and(|ty| ty != Type::Int) {
                            self.report(format!("range loop {} binds a non-Int variable", id.0));
                        }
                    }
                    // D16 of `strings-as-objects`: the loop holds the string, binding each
                    // unit.
                    ForIteration::String => {
                        self.expect_type(*iterable, &Type::String, "loop string");
                        if self.error_free && variable_ty.is_some_and(|ty| ty != Type::Char) {
                            self.report(format!("string loop {} binds a non-Char variable", id.0));
                        }
                    }
                    // D11 of `operator-conventions`: a borrow by the loop, in its mode, and a
                    // variable of `next`'s result type.
                    ForIteration::Cursor(protocol) => {
                        let borrows = matches!(
                            self.kind(*iterable),
                            Some(ExpressionKind::Borrow {
                                mutable,
                                origin: BorrowOrigin::Iteration,
                                ..
                            }) if *mutable == protocol.mutable
                        );
                        if self.error_free && !borrows {
                            self.report(format!(
                                "cursor loop {} does not iterate a borrow of the iterable by the loop",
                                id.0
                            ));
                        }
                        if self.error_free && variable_ty != Some(protocol.element.clone()) {
                            self.report(format!(
                                "cursor loop {} binds a variable that is not a {}",
                                id.0, protocol.element
                            ));
                        }
                        let cursor = |mutable: bool| Type::Reference {
                            mutable,
                            inner: Box::new(protocol.cursor.clone()),
                        };
                        if self.error_free
                            && (protocol.has_next.parameter_type(1) != Some(cursor(false))
                                || protocol.next.parameter_type(1) != Some(cursor(true)))
                        {
                            self.report(format!(
                                "cursor loop {} passes its cursor to a protocol function of another type",
                                id.0
                            ));
                        }
                    }
                    // D6 of `kotlin-collections`: the loop's two locals, the protocol's calls,
                    // a `Boolean` `hasNext` and a variable of `next`'s result type.
                    ForIteration::Protocol(protocol) => {
                        for local in protocol.locals() {
                            self.check_local(local);
                        }
                        for expression in protocol.expressions() {
                            self.expression(expression);
                        }
                        if self.error_free {
                            if self.type_of(protocol.has_next) != Some(&Type::Bool) {
                                self.report(format!(
                                    "protocol loop {} tests a 'hasNext' that is not a Boolean",
                                    id.0
                                ));
                            }
                            let index_form_differs =
                                protocol.array_list.as_ref().is_some_and(|array_list| {
                                    self.type_of(array_list.element) != Some(&protocol.element)
                                });
                            if variable_ty != Some(protocol.element.clone())
                                || self.type_of(protocol.next) != Some(&protocol.element)
                                || index_form_differs
                            {
                                self.report(format!(
                                    "protocol loop {} binds a variable that is not a {}",
                                    id.0, protocol.element
                                ));
                            }
                        }
                    }
                }
                self.loops.push(id);
                self.expression(*body);
                self.loops.pop();
            }
        }
    }

    fn expression(&mut self, id: ExpressionId) {
        let Some(expression) = self.body.expressions.get(id) else {
            self.report(format!("expression {} does not exist", id.0));
            return;
        };
        self.expression_parents[id.0 as usize] += 1;
        if self.expression_parents[id.0 as usize] > 1 {
            self.report(format!(
                "expression {} is reached from several parents",
                id.0
            ));
            return;
        }
        let ty = expression.ty.clone();
        if self.error_free && contains_error(&ty) {
            self.report(format!("expression {} has the error type", id.0));
        }
        self.check_type_parameters_of(&ty, &format!("expression {}", id.0));
        match &expression.kind {
            ExpressionKind::Literal(_)
            | ExpressionKind::PropertyDescriptor { .. }
            | ExpressionKind::TopLevelValue(_)
            | ExpressionKind::FunctionReference(_)
            | ExpressionKind::VariantConstructor { .. } => {}
            ExpressionKind::Local(local) => self.check_local(*local),
            ExpressionKind::Field { base, index, name } => {
                self.expression(*base);
                self.expect_place(*base, "field base");
                if let Some(Type::Struct {
                    id: struct_id,
                    arguments,
                }) = self.type_of(*base).cloned()
                {
                    if let Some(item) = self.structs.get(&struct_id) {
                        match item.fields.get(*index) {
                            Some((field_name, _, field_ty)) if field_name == name => {
                                // The declared type, with the struct's type arguments.
                                let field_ty = field_ty.substitute(&arguments);
                                self.expect_type_of_node(id, &field_ty, "field");
                            }
                            _ => {
                                let message = format!(
                                    "field {} names field {} '{}', which {} does not declare",
                                    id.0, index, name, struct_id.name
                                );
                                self.report(message);
                            }
                        }
                    }
                }
            }
            ExpressionKind::Deref { pointer } => {
                self.expression(*pointer);
                if let Some(pointer_ty) = self.type_of(*pointer).cloned() {
                    let referent = match pointer_ty {
                        Type::Reference { inner, .. } | Type::Heap(inner) | Type::Rc(inner) => {
                            Some(*inner)
                        }
                        // An object's contents (D2 of `classes`).
                        class @ Type::Class { .. } => class.shared_contents(),
                        Type::Error => None,
                        other => {
                            let message =
                                format!("dereference of node {} of type {}", pointer.0, other);
                            self.report(message);
                            None
                        }
                    };
                    if let Some(referent) = referent {
                        self.expect_type_of_node(id, &referent, "dereference");
                    }
                }
            }
            ExpressionKind::NonNullPayload { nullable } => {
                if self.chain_depth == 0 {
                    self.report(format!("payload {} outside a chain", id.0));
                }
                self.expression(*nullable);
            }
            ExpressionKind::SmartCast { place } => {
                // A smart cast needs no chain around it: the checker proved its fact (D3 of
                // `smart-casts`). Its operand is the nullable place it reads the payload of.
                self.expression(*place);
                self.expect_place(*place, "smart cast operand");
                // A temporary holds a value, not a place a fact was proved about.
                if matches!(self.kind(*place), Some(ExpressionKind::Temporary { .. })) {
                    self.report(format!("smart cast {} of a temporary", id.0));
                }
                if matches!(ty, Type::Nullable(_)) {
                    self.report(format!("smart cast {} to a nullable type", id.0));
                }
                self.expect_type(*place, &ty.clone().nullable(), "smart cast operand");
            }
            ExpressionKind::PropertyPayload { storage, .. } => {
                // The payload of a checked property's storage (D13 of `classes`): a field of
                // an object's contents, of the nullable of the property's type.
                self.expression(*storage);
                self.expect_place(*storage, "property storage");
                if !matches!(
                    self.kind(*storage),
                    Some(ExpressionKind::Field { .. } | ExpressionKind::Error { .. })
                ) {
                    self.report(format!("property payload {} of no field", id.0));
                }
                self.expect_type(*storage, &ty.clone().nullable(), "property storage");
            }
            ExpressionKind::Share { place } => {
                // A share is taken of a place of class or string type or of its nullable (D3 of
                // `classes`, D10 of `strings-as-objects`).
                self.expression(*place);
                self.expect_place(*place, "shared operand");
                self.expect_type(*place, &ty, "shared place");
                // And of a word read out of a type-parameter position (D3 of
                // `generic-classes`).
                if !ty.is_shared_value()
                    && ty != Type::Error
                    && !ty.is_word()
                    && !is_class_word(&ty)
                {
                    self.report(format!(
                        "share {} of a {}, which is no class value",
                        id.0, ty
                    ));
                }
            }
            ExpressionKind::Temporary { value } => {
                self.expression(*value);
                self.expect_type(*value, &ty, "temporary value");
            }
            ExpressionKind::Move { place } | ExpressionKind::Copy { place } => {
                self.expression(*place);
                self.expect_place(*place, "moved or copied operand");
                self.expect_type(*place, &ty, "moved or copied place");
            }
            ExpressionKind::Borrow { mutable, place, .. } => {
                self.expression(*place);
                self.expect_place(*place, "borrowed operand");
                if let Some(place_ty) = self.type_of(*place).cloned() {
                    let reference = Type::Reference {
                        mutable: *mutable,
                        inner: Box::new(place_ty),
                    };
                    self.expect_type_of_node(id, &reference, "borrow");
                }
            }
            ExpressionKind::SafeNavigation { chain, .. } => {
                self.chain_depth += 1;
                self.expression(*chain);
                self.chain_depth -= 1;
                if let Some(chain_ty) = self.type_of(*chain).cloned() {
                    self.expect_type_of_node(id, &chain_ty.nullable(), "chain");
                }
            }
            ExpressionKind::Coerce { value, kind } => {
                self.expression(*value);
                if self.error_free && self.type_of(*value) == Some(&ty) {
                    self.report(format!("coercion {} does not change the type", id.0));
                }
                let value_ty = self.type_of(*value).cloned();
                match kind {
                    CoercionKind::WrapNullable => match &ty {
                        Type::Nullable(inner) => {
                            let inner = inner.as_ref().clone();
                            self.expect_type(*value, &inner, "wrapped value");
                        }
                        _ if self.error_free => {
                            self.report(format!("coercion {} wraps into a non-nullable", id.0));
                        }
                        _ => {}
                    },
                    CoercionKind::Diverge => {
                        if value_ty.is_some_and(|t| t != Type::Nothing) {
                            self.expect_type(*value, &Type::Nothing, "diverging value");
                        }
                    }
                    CoercionKind::Subtype => {}
                    // A number conversion is between two number types.
                    CoercionKind::Number => {
                        let convertible = |ty: &Type| ty.is_number() || *ty == Type::Char;
                        let numbers =
                            value_ty.as_ref().is_some_and(convertible) && convertible(&ty);
                        if self.error_free && !numbers {
                            self.report(format!(
                                "coercion {} converts {} to {}",
                                id.0,
                                value_ty.map_or_else(|| "?".to_string(), |t| t.to_string()),
                                ty
                            ));
                        }
                    }
                    // Up a hierarchy (D2 of `interfaces-and-inheritance`).
                    CoercionKind::Upcast => {
                        if self.error_free {
                            let payload = |ty: &Type| match ty {
                                Type::Nullable(inner) => inner.as_ref().clone(),
                                other => other.clone(),
                            };
                            let up = value_ty.as_ref().is_some_and(|found| {
                                use crate::hierarchy::Hierarchy;
                                matches!(found, Type::Nullable(_))
                                    == matches!(ty, Type::Nullable(_))
                                    && match (payload(found), payload(&ty)) {
                                        (
                                            Type::Class { id: from, .. }
                                            | Type::Interface { id: from, .. },
                                            Type::Class { id: to, .. }
                                            | Type::Interface { id: to, .. },
                                        ) => self.types.is_nominal_subtype(&from, &to),
                                        (Type::Interface { .. }, Type::Any) => true,
                                        _ => false,
                                    }
                            }) || value_ty.as_ref().is_some_and(|found| {
                                // A class's type parameter is the word it holds (D11 of
                                // `generic-classes`), so upcasting it to a word or interface
                                // supertype keeps the word.
                                (is_class_word(found)
                                    && (ty.is_word()
                                        || (matches!(payload(&ty), Type::Interface { .. })
                                            && !(matches!(found, Type::Nullable(_))
                                                && !matches!(ty, Type::Nullable(_))))))
                                    || (found.is_word() && is_class_word(&ty))
                                    || (*found == Type::Nullable(Box::new(Type::Any))
                                        && ty == Type::Any)
                            });
                            if !up {
                                let message = format!(
                                    "coercion {} upcasts {} to {}, which is no supertype",
                                    id.0,
                                    value_ty.map_or_else(|| "?".to_string(), |t| t.to_string()),
                                    ty
                                );
                                self.report(message);
                            }
                        }
                    }
                    // A box gives a word from a value that has a word form and is not one
                    // already; `null` alone needs none (D6 of `uniform-words`). A class value
                    // boxed to an interface is its reference (D2 of
                    // `interfaces-and-inheritance`).
                    CoercionKind::Box => {
                        if self.error_free {
                            let boxes = value_ty.as_ref().is_some_and(|found| {
                                !found.is_word()
                                    && self.types.has_word_form(found)
                                    && !(matches!(found, Type::Nullable(_)) && ty == Type::Any)
                            });
                            let target_word = ty.is_word()
                                || match &ty {
                                    Type::Nullable(inner) => inner.is_interface(),
                                    other => other.is_interface(),
                                };
                            if !target_word || !boxes {
                                let message = format!(
                                    "coercion {} boxes {} into {}",
                                    id.0,
                                    value_ty.map_or_else(|| "?".to_string(), |t| t.to_string()),
                                    ty
                                );
                                self.report(message);
                            }
                        }
                    }
                    // An unbox reads a word: in place when its result is `Copy`, consumed
                    // otherwise (D7 of `uniform-words`).
                    CoercionKind::Unbox | CoercionKind::UnboxOrNull => {
                        if self.error_free {
                            let safe = *kind == CoercionKind::UnboxOrNull;
                            // An object of a class or an interface is unboxed as the word
                            // that refers to it (D16 of `interfaces-and-inheritance`).
                            let object = |ty: &Type| {
                                let inner = match ty {
                                    Type::Nullable(inner) => inner.as_ref(),
                                    other => other,
                                };
                                matches!(inner, Type::Class { .. } | Type::Interface { .. })
                            };
                            if !value_ty
                                .as_ref()
                                .is_some_and(|value| value.is_word() || object(value))
                                || !(self.types.has_word_form(&ty) || object(&ty))
                                || (safe && !matches!(ty, Type::Nullable(_)))
                            {
                                let message = format!(
                                    "coercion {} unboxes {} into {}",
                                    id.0,
                                    value_ty.map_or_else(|| "?".to_string(), |t| t.to_string()),
                                    ty
                                );
                                self.report(message);
                            }
                            let consumed =
                                matches!(self.kind(*value), Some(ExpressionKind::Move { .. }))
                                    || self.kind(*value).is_some_and(|kind| !kind.is_place());
                            if self.types.is_copy(&ty) {
                                if matches!(self.kind(*value), Some(ExpressionKind::Move { .. })) {
                                    self.report(format!(
                                        "coercion {} moves the word it reads a {} from",
                                        id.0, ty
                                    ));
                                }
                            } else if !consumed
                                && !matches!(&ty, Type::Parameter(_))
                                && !matches!(&ty, Type::Nullable(inner) if matches!(inner.as_ref(), Type::Parameter(_)))
                            {
                                // A word read into a type parameter (or its nullable) is read in
                                // place in every instance (D3 of `generic-classes`).
                                self.report(format!(
                                    "coercion {} does not consume the word it casts to {}",
                                    id.0, ty
                                ));
                            }
                        }
                    }
                }
            }
            ExpressionKind::TypeTest { value, target, .. } => {
                self.expression(*value);
                self.expect_type_of_node(id, &Type::Bool, "type test");
                if self.error_free {
                    // An object of a class or an interface is tested as the word that
                    // refers to it (D16 of `interfaces-and-inheritance`).
                    let object = |ty: &Type| {
                        let mut inner = ty;
                        while let Type::Reference {
                            inner: referent, ..
                        } = inner
                        {
                            inner = referent;
                        }
                        let inner = match inner {
                            Type::Nullable(inner) => inner.as_ref(),
                            other => other,
                        };
                        matches!(inner, Type::Class { .. } | Type::Interface { .. })
                    };
                    if !self
                        .type_of(*value)
                        .is_some_and(|ty| ty.is_word() || object(ty))
                    {
                        self.report(format!("type test {} of a value that is no word", id.0));
                    }
                    if !self.types.has_word_form(target) && !object(target) {
                        self.report(format!("type test {} for {}", id.0, target));
                    }
                    // The operand is read in place: never moved.
                    if matches!(self.kind(*value), Some(ExpressionKind::Move { .. })) {
                        self.report(format!("type test {} moves its operand", id.0));
                    }
                    self.check_type_parameters_of(target, "a type test");
                }
            }
            ExpressionKind::Call(call) => {
                if let Callee::Value(callee) = &call.callee {
                    self.expression(*callee);
                    if let Some(Type::Fn { params, .. }) = self.type_of(*callee).cloned() {
                        if params.len() != call.parameters.len() {
                            let message = format!(
                                "call {} has {} parameters, but its callee takes {}",
                                id.0,
                                call.parameters.len(),
                                params.len()
                            );
                            self.report(message);
                        }
                    }
                }
                if call.arguments.len() != call.parameters.len() {
                    let message = format!(
                        "call {} has {} arguments for {} parameters",
                        id.0,
                        call.arguments.len(),
                        call.parameters.len()
                    );
                    self.report(message);
                }
                for &index in &call.evaluation_order {
                    if !matches!(call.arguments.get(index), Some(Argument::Written(_))) {
                        let message = format!(
                            "call {} evaluates argument {}, which is not written",
                            id.0, index
                        );
                        self.report(message);
                    }
                }
                let written = call
                    .arguments
                    .iter()
                    .filter(|a| matches!(a, Argument::Written(_)))
                    .count();
                if written != call.evaluation_order.len() {
                    let message = format!(
                        "call {} evaluates {} of its {} written arguments",
                        id.0,
                        call.evaluation_order.len(),
                        written
                    );
                    self.report(message);
                }
                if let Callee::Function(path) = &call.callee {
                    if let Some(function) = self.functions.get(path) {
                        let declared = declared_parameters(function);
                        let erased_equal = declared.len() == call.parameters.len()
                            && declared.iter().zip(&call.parameters).all(
                                |((declared_name, declared), (name, recorded))| {
                                    declared_name == name && same_erased(declared, recorded)
                                },
                            );
                        if self.error_free
                            && (!erased_equal
                                || function.is_compose != call.is_compose
                                || function.receiver.is_some() != call.has_receiver
                                || function.context.is_some() != call.has_context)
                        {
                            let message =
                                format!("call {} of {} does not repeat its signature", id.0, path);
                            self.report(message);
                        }
                        if function.type_parameters.len() != call.type_arguments.len() {
                            let message = format!(
                                "call {} of {} has {} type arguments for {} type parameters",
                                id.0,
                                path,
                                call.type_arguments.len(),
                                function.type_parameters.len()
                            );
                            self.report(message);
                        }
                        let return_type = function.return_type.substitute(&call.type_arguments);
                        self.expect_type_of_node(id, &return_type, "call");
                    }
                }
                if let Callee::Builtin(builtin) = &call.callee {
                    self.builtin_call(id, *builtin, call);
                }
                for argument in &call.type_arguments {
                    self.check_type_parameters_of(argument, &format!("call {}", id.0));
                }
                for (index, argument) in call.arguments.iter().enumerate() {
                    if let Argument::Written(value) = argument {
                        self.expression(*value);
                        // The slot has the declared type with the call's type arguments.
                        if let Some(parameter_ty) = call.parameter_type(index) {
                            self.expect_type(*value, &parameter_ty, "argument");
                        }
                    }
                }
            }
            ExpressionKind::Construct {
                kind,
                fields,
                evaluation_order,
            } => {
                if let ConstructKind::Struct(struct_id) = kind {
                    if let Some(item) = self.structs.get(struct_id) {
                        let declared = item
                            .fields
                            .iter()
                            .map(|(name, _, ty)| (Some(name.clone()), ty.clone()));
                        let constructed = fields.iter().map(|f| (f.name.clone(), f.ty.clone()));
                        if self.error_free && !declared.eq(constructed) {
                            let message = format!(
                                "construction {} does not repeat the fields of {}",
                                id.0, struct_id.name
                            );
                            self.report(message);
                        }
                    }
                }
                // The order lists each written field once; a field left out takes its default
                // after them (D2 of `struct-field-defaults`).
                let written: Vec<usize> = (0..fields.len())
                    .filter(|&index| matches!(fields[index].value, Argument::Written(_)))
                    .collect();
                let mut ordered = evaluation_order.clone();
                ordered.sort_unstable();
                if ordered != written {
                    self.report(format!("construction {} has a bad evaluation order", id.0));
                }
                if fields
                    .iter()
                    .any(|f| matches!(f.value, Argument::Default(_)))
                    && !matches!(kind, ConstructKind::Struct(_))
                {
                    self.report(format!("construction {} leaves out a payload", id.0));
                }
                // A field's value has its declared type with the construction's type arguments.
                let arguments = match &ty {
                    Type::Struct { arguments, .. } | Type::Enum { arguments, .. } => {
                        arguments.clone()
                    }
                    _ => Vec::new(),
                };
                for field in fields.clone() {
                    let Argument::Written(value) = field.value else {
                        continue;
                    };
                    self.expression(value);
                    self.expect_type(value, &field.ty.substitute(&arguments), "field value");
                }
            }
            ExpressionKind::Range { start, end, .. } => {
                self.expression(*start);
                self.expression(*end);
                self.expect_type(*start, &Type::Int, "range start");
                self.expect_type(*end, &Type::Int, "range end");
            }
            ExpressionKind::Binary {
                operator,
                left,
                right,
            } => {
                self.expression(*left);
                self.expression(*right);
                // Both operands are at one type (D20): the result's for arithmetic.
                if let Some(left_ty) = self.type_of(*left).cloned() {
                    self.expect_type(*right, &left_ty, "right operand");
                    let result = if operator.is_arithmetic() {
                        left_ty
                    } else {
                        Type::Bool
                    };
                    self.expect_type_of_node(id, &result, "binary operator");
                }
            }
            ExpressionKind::Unary { operator, operand } => {
                self.expression(*operand);
                match operator {
                    UnaryOperator::Not => self.expect_type(*operand, &Type::Bool, "operand"),
                    UnaryOperator::Negate => self.expect_type(*operand, &ty, "operand"),
                }
            }
            ExpressionKind::Logical { left, right, .. } => {
                self.expression(*left);
                self.expression(*right);
                self.expect_type(*left, &Type::Bool, "logical operand");
                self.expect_type(*right, &Type::Bool, "logical operand");
            }
            ExpressionKind::Elvis { nullable, fallback } => {
                self.expression(*nullable);
                self.expression(*fallback);
                self.expect_type(*fallback, &ty, "fallback");
                if self.error_free {
                    if let Some(nullable_ty) = self.type_of(*nullable) {
                        if nullable_ty != &ty && nullable_ty != &ty.clone().nullable() {
                            let message =
                                format!("elvis {} over a {} gives a {}", id.0, nullable_ty, ty);
                            self.report(message);
                        }
                    }
                }
            }
            ExpressionKind::Template { parts } => {
                self.expect_type_of_node(id, &Type::String, "template");
                for part in parts.clone() {
                    let TemplatePart::Value(value) = part else {
                        continue;
                    };
                    self.expression(value);
                    // A part is a value with a text form, read in place: a string is a place
                    // (a computed one a temporary), never moved (D9 of `string-templates`).
                    match self.type_of(value).cloned() {
                        Some(Type::String) => self.expect_place(value, "string template part"),
                        Some(ty) if ty.is_scalar() => {}
                        Some(other) if self.error_free => {
                            let message = format!(
                                "template {} has a part (node {}) of type {}, which has no text form",
                                id.0, value.0, other
                            );
                            self.report(message);
                        }
                        _ => {}
                    }
                }
            }
            ExpressionKind::Block {
                statements, tail, ..
            } => {
                for statement in statements.clone() {
                    self.statement(statement);
                }
                if let Some(tail) = tail {
                    self.expression(*tail);
                    self.expect_type(*tail, &ty, "block tail");
                }
            }
            ExpressionKind::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.expression(*condition);
                self.expect_type(*condition, &Type::Bool, "condition");
                self.expression(*then_branch);
                if let Some(else_branch) = else_branch {
                    self.expression(*else_branch);
                    if ty != Type::Unit {
                        self.expect_type(*then_branch, &ty, "then branch");
                        self.expect_type(*else_branch, &ty, "else branch");
                    } else {
                        // A `Unit` `if`/`else` is a statement, or checked against `Unit`:
                        // either way its branches' values are discarded, as a `when`'s are.
                        self.expect_discarded(*then_branch, "then branch");
                        self.expect_discarded(*else_branch, "else branch");
                    }
                } else {
                    // Without `else`, the branch's value is discarded.
                    self.expect_discarded(*then_branch, "then branch");
                }
            }
            ExpressionKind::When {
                subject, branches, ..
            } => {
                if let Some(subject) = subject {
                    self.expression(*subject);
                }
                let subject_ty = subject.and_then(|s| self.type_of(s).cloned());
                for branch in branches.clone() {
                    for pattern in &branch.patterns {
                        match (pattern, &subject_ty) {
                            (Pattern::Else, _) => {}
                            // A condition of a `when` with a subject is Kotlin's `is T` or
                            // `in e`, which reads the subject itself (D12 of
                            // `data-enum-sealed`).
                            (Pattern::Condition(condition), _) => {
                                self.expression(*condition);
                                self.expect_type(*condition, &Type::Bool, "condition");
                            }

                            (pattern, Some(subject_ty)) => {
                                self.pattern(pattern, subject_ty, id);
                            }
                            (_, None) => self.report(format!(
                                "when {} without a subject has a pattern that is not a condition",
                                id.0
                            )),
                        }
                    }
                    self.alternatives_bind_alike(&branch.patterns, id);
                    if branch.patterns.iter().any(Pattern::moves) {
                        if let Some(subject) = subject {
                            self.expect_whole_value(*subject, "when subject");
                        }
                    }
                    if let Some(guard) = branch.guard {
                        self.expression(guard);
                        self.expect_type(guard, &Type::Bool, "guard");
                    }
                    self.expression(branch.body);
                    if ty != Type::Unit {
                        self.expect_type(branch.body, &ty, "when branch");
                    } else {
                        // A `Unit` `when` is a statement, or checked against `Unit`: either way
                        // its branches' values are discarded.
                        self.expect_discarded(branch.body, "when branch");
                    }
                }
            }
            ExpressionKind::Return { value } => {
                let expected = self.returns.last().cloned();
                match (value, expected) {
                    (Some(value), expected) => {
                        self.expression(*value);
                        if let Some(expected) = expected {
                            self.expect_type(*value, &expected, "returned value");
                        }
                    }
                    (None, Some(expected)) if self.error_free && expected != Type::Unit => {
                        self.report(format!("return {} has no value for {}", id.0, expected));
                    }
                    (None, _) => {}
                }
            }
            ExpressionKind::Throw { value } => {
                self.expression(*value);
                if self.error_free {
                    let found = &self.body.expressions[*value].ty;
                    let valid = *found == Type::Nothing || self.types.is_throwable_type(found);
                    if !valid {
                        self.report(format!(
                            "throw {} operand {} has non-Throwable type {}",
                            id.0, value.0, found
                        ));
                    }
                }
            }
            ExpressionKind::Try {
                body,
                catches,
                finally,
            } => {
                if self.error_free && catches.is_empty() && finally.is_none() {
                    self.report(format!("try {} has neither catch nor finally", id.0));
                }
                self.expression(*body);
                if ty == Type::Unit
                    || (ty == Type::Nothing
                        && finally.is_some()
                        && self.type_of(*body) == Some(&Type::Unit))
                {
                    self.expect_discarded(*body, "try body");
                } else {
                    self.expect_type(*body, &ty, "try body");
                }
                for clause in catches.clone() {
                    self.check_local(clause.local);
                    if self.error_free {
                        if let Some(local) = self.body.locals.get(clause.local) {
                            if local.mutable {
                                self.report(format!(
                                    "try {} catch parameter {} is mutable",
                                    id.0, clause.local
                                ));
                            }
                            if local.ty != clause.ty {
                                self.report(format!(
                                    "try {} catch parameter {} has type {}, expected {}",
                                    id.0, clause.local, local.ty, clause.ty
                                ));
                            }
                        }
                        if matches!(clause.ty, Type::Parameter(_))
                            || !self.types.is_throwable_type(&clause.ty)
                        {
                            self.report(format!(
                                "try {} catch parameter {} has non-Throwable type {}",
                                id.0, clause.local, clause.ty
                            ));
                        }
                    }
                    self.expression(clause.body);
                    if ty == Type::Unit
                        || (ty == Type::Nothing
                            && finally.is_some()
                            && self.type_of(clause.body) == Some(&Type::Unit))
                    {
                        self.expect_discarded(clause.body, "catch body");
                    } else {
                        self.expect_type(clause.body, &ty, "catch body");
                    }
                }
                if let Some(finally) = *finally {
                    self.expression(finally);
                    self.expect_discarded(finally, "finally body");
                }
            }
            ExpressionKind::Break { target } | ExpressionKind::Continue { target } => {
                match target {
                    Some(target) if !self.loops.contains(target) => {
                        self.report(format!(
                            "jump {} names {}, which does not enclose it",
                            id.0, target
                        ));
                    }
                    None if self.error_free => {
                        self.report(format!("jump {} names no loop", id.0));
                    }
                    _ => {}
                }
            }
            ExpressionKind::Closure {
                parameters,
                body,
                is_borrowing,
                is_part,
                captures,
                ownership_reason,
                ..
            } => {
                for parameter in parameters.clone() {
                    self.check_local(parameter);
                }
                for capture in captures.clone() {
                    self.check_local(capture.local);
                    let Some(local) = self.body.locals.get(capture.local) else {
                        continue;
                    };
                    let path = capture.path_text(&local.name, &local.ty, self.types);
                    let Some(path_type) = capture.path_type(&local.ty, self.types) else {
                        let message = format!(
                            "closure {} captures '{}', which the type {} has no such path of",
                            id.0, path, local.ty
                        );
                        self.report(message);
                        continue;
                    };
                    if capture.mode == CaptureMode::Copied && !self.types.is_copy(&path_type) {
                        let message = format!(
                            "closure {} copies '{}', whose type {} is not Copy",
                            id.0, path, path_type
                        );
                        self.report(message);
                    }
                    if capture.mode == CaptureMode::Moved && !capture.projections.is_empty() {
                        let message =
                            format!("closure {} moves the path '{}' out alone", id.0, path);
                        self.report(message);
                    }
                    // A pointer is taken only by a closure the composition keeps, or owns as
                    // its content (D7 and D13 of `composable-arguments-outlive`).
                    if capture.mode == CaptureMode::Pointer {
                        let kept = matches!(
                            ownership_reason,
                            Some(crate::tree::OwnershipReason {
                                kind: crate::tree::OwnershipReasonKind::KeptByComposition
                                    | crate::tree::OwnershipReasonKind::ContentOfComposition,
                                ..
                            })
                        );
                        if !kept {
                            let message = format!(
                                "closure {} captures '{}' as a pointer, but the composition does not keep it",
                                id.0, path
                            );
                            self.report(message);
                        }
                    }
                    // A share is of an `Rc` (D4 of `shared-references`) or of a class value (D4
                    // of `classes`).
                    if capture.mode == CaptureMode::Share
                        && !matches!(path_type, Type::Rc(_) | Type::Error)
                        && !path_type.is_shared_value()
                    {
                        let message = format!(
                            "closure {} shares '{}', whose type {} is neither an Rc nor a class",
                            id.0, path, path_type
                        );
                        self.report(message);
                    }
                    if capture.mode == CaptureMode::Cell {
                        if !capture.projections.is_empty() {
                            let message =
                                format!("closure {} captures the path '{}' as a cell", id.0, path);
                            self.report(message);
                        }
                        if !local.is_cell {
                            let message = format!(
                                "closure {} captures '{}' as a cell, but it is not marked as a cell",
                                id.0, path
                            );
                            self.report(message);
                        }
                    }
                    let widens = capture.mode.is_owned()
                        && !matches!(
                            capture.mode,
                            CaptureMode::Pointer | CaptureMode::Share | CaptureMode::Cell
                        )
                        && capture.projections.is_empty();
                    if capture.widened.is_some() && !widens {
                        let message = format!(
                            "closure {} records a widening for '{}', which is not an owned binding",
                            id.0, path
                        );
                        self.report(message);
                    }
                }
                if *is_part {
                    if *is_borrowing {
                        self.report(format!(
                            "closure {} is both a part closure and borrowing",
                            id.0
                        ));
                    }
                    let valid_owner = captures.first().is_some_and(|first| {
                        first.projections.is_empty()
                            && first.mode == CaptureMode::Share
                            && self.body.locals.get(first.local).is_some_and(|local| {
                                matches!(
                                    local.ty,
                                    Type::Class { .. }
                                        | Type::Interface { .. }
                                        | Type::Rc(_)
                                        | Type::Any
                                        | Type::Error
                                )
                            })
                    });
                    if !valid_owner {
                        self.report(format!(
                            "part closure {} must capture its class or interface owner by share at index 0",
                            id.0
                        ));
                    }
                }
                let owns = captures.iter().any(|c| c.mode.is_owned());
                if owns != ownership_reason.is_some() {
                    let message = if owns {
                        format!("closure {} owns captures but records no reason", id.0)
                    } else {
                        format!("closure {} records a reason but owns no capture", id.0)
                    };
                    self.report(message);
                }
                let ret = match &ty {
                    Type::Fn { params, ret, .. } => {
                        let declared: Vec<Type> = parameters
                            .iter()
                            .filter_map(|p| self.body.locals.get(*p).map(|l| l.ty.clone()))
                            .collect();
                        if self.error_free && &declared != params {
                            let message =
                                format!("closure {} binds parameters of other types", id.0);
                            self.report(message);
                        }
                        Some(ret.as_ref().clone())
                    }
                    _ => None,
                };
                let loops = std::mem::take(&mut self.loops);
                let chain_depth = std::mem::replace(&mut self.chain_depth, 0);
                self.returns.extend(ret.clone());
                let is_compose = matches!(
                    &ty,
                    Type::Fn {
                        is_compose: true,
                        ..
                    }
                );
                self.composable.push(is_compose);
                self.expression(*body);
                self.composable.pop();
                if let Some(ret) = ret {
                    self.returns.pop();
                    self.expect_type(*body, &ret, "closure body");
                }
                self.loops = loops;
                self.chain_depth = chain_depth;
                self.check_captures(id, parameters, *body, captures);
            }
            ExpressionKind::Error { children } => {
                if self.error_free {
                    self.report(format!("error node {}", id.0));
                }
                for child in children.clone() {
                    self.expression(child);
                }
            }
        }
    }

    /// Reports a block in a position whose value is discarded that still has a value: its last
    /// expression must be a statement (D9).
    fn expect_discarded(&mut self, id: ExpressionId, slot: &str) {
        if !self.error_free {
            return;
        }
        if let Some(expression) = self.body.expressions.get(id) {
            if let ExpressionKind::Block { tail: Some(_), .. } = expression.kind {
                if expression.ty != Type::Unit {
                    let message = format!(
                        "{} (node {}) is discarded, but its block has a {} tail",
                        slot, id.0, expression.ty
                    );
                    self.report(message);
                }
            }
        }
    }

    /// Reports a closure whose captures are not exactly the bindings its body uses and does not
    /// declare (D11), each once.
    fn check_captures(
        &mut self,
        id: ExpressionId,
        parameters: &[LocalId],
        body: ExpressionId,
        captures: &[crate::tree::Capture],
    ) {
        if !self.error_free {
            return;
        }
        let mut declared: HashSet<LocalId> = parameters.iter().copied().collect();
        let mut used = Vec::new();
        self.collect_bindings(body, &mut declared, &mut used);
        used.retain(|(local, _)| !declared.contains(local));
        let expected: HashSet<LocalId> = used.iter().map(|(local, _)| *local).collect();
        let recorded: HashSet<LocalId> = captures.iter().map(|c| c.local).collect();
        // Per binding, its captured paths: none a prefix of another, and one a prefix of each
        // use (D2 of `path-captures`).
        let mut paths: HashMap<LocalId, Vec<&[crate::tree::CaptureProjection]>> = HashMap::new();
        for capture in captures {
            paths
                .entry(capture.local)
                .or_default()
                .push(&capture.projections);
        }
        for (local, list) in &paths {
            for (i, a) in list.iter().enumerate() {
                for b in &list[i + 1..] {
                    if a.starts_with(b) || b.starts_with(a) {
                        let message =
                            format!("closure {} captures overlapping paths of {}", id.0, local);
                        self.report(message);
                    }
                }
            }
        }
        for (local, projections) in &used {
            let covered = paths
                .get(local)
                .is_some_and(|list| list.iter().any(|path| projections.starts_with(path)));
            if !covered && recorded.contains(local) {
                let message = format!(
                    "closure {} uses a path of {} that no capture covers",
                    id.0, local
                );
                self.report(message);
            }
        }
        if recorded != expected {
            let mut expected: Vec<_> = expected.into_iter().map(|l| l.to_string()).collect();
            expected.sort();
            let message = format!(
                "closure {} records captures {:?}, but its body uses [{}] from outside",
                id.0,
                captures
                    .iter()
                    .map(|c| c.local.to_string())
                    .collect::<Vec<_>>(),
                expected.join(", ")
            );
            self.report(message);
        }
    }

    /// Checks `pattern` against a matched part of type `part` (D14 of `payload-patterns`):
    /// sub-pattern counts follow the definitions, bindings are pattern bindings whose types fit
    /// their modes, and values and ranges have the part's type. `when` names the `when` node in
    /// messages.
    fn pattern(&mut self, pattern: &Pattern, part: &Type, when: ExpressionId) {
        match pattern {
            Pattern::Variant {
                enum_id,
                index,
                arguments,
                fields,
                ..
            } => {
                // An entry of an enum class has no payloads (D9 of `data-enum-sealed`).
                if matches!(part, Type::EnumClass(id) if id == enum_id) {
                    if !fields.is_empty() && self.error_free {
                        self.report(format!(
                            "when {} matches an entry of {} with sub-patterns",
                            when.0, enum_id.name
                        ));
                    }
                    return;
                }
                let matches = matches!(part, Type::Enum { id, arguments: a } if id == enum_id && a == arguments);
                if !matches {
                    if self.error_free {
                        self.report(format!(
                            "when {} matches a variant of {} against a {}",
                            when.0, enum_id.name, part
                        ));
                    }
                    return;
                }
                let payloads = self
                    .types
                    .instantiated_variants(enum_id, arguments)
                    .and_then(|variants| variants.get(*index).map(|(_, p)| p.clone()));
                self.sub_patterns(fields, payloads, when, &enum_id.name);
            }
            Pattern::Struct {
                id,
                arguments,
                fields,
            } => {
                let matches = matches!(part, Type::Struct { id: s, arguments: a } if s == id && a == arguments);
                if !matches {
                    if self.error_free {
                        self.report(format!(
                            "when {} matches struct {} against a {}",
                            when.0, id.name, part
                        ));
                    }
                    return;
                }
                let field_types = self
                    .types
                    .instantiated_fields(id, arguments)
                    .map(|fields| fields.into_iter().map(|(_, _, ty)| ty).collect());
                self.sub_patterns(fields, field_types, when, &id.name);
            }
            Pattern::Deref(inner) => match part {
                Type::Heap(contents)
                | Type::Rc(contents)
                | Type::Reference {
                    inner: contents, ..
                } => self.pattern(inner, contents, when),
                _ if self.error_free => self.report(format!(
                    "when {} matches the contents of a box against a {}",
                    when.0, part
                )),
                _ => {}
            },
            Pattern::NonNull(inner) => match part {
                Type::Nullable(payload) => self.pattern(inner, payload, when),
                _ if self.error_free => self.report(format!(
                    "when {} matches a non-null pattern against a {}",
                    when.0, part
                )),
                _ => {}
            },
            Pattern::Wildcard => {}
            Pattern::Binding { local, mode } => {
                self.check_local(*local);
                let Some(binding) = self.body.locals.get(*local) else {
                    return;
                };
                if binding.kind != LocalKind::PatternBinding {
                    self.report(format!(
                        "pattern binding {} is not a pattern binding",
                        local
                    ));
                }
                if !self.error_free {
                    return;
                }
                let expected = mode.binding_type(part);
                if binding.ty != expected {
                    let message = format!(
                        "pattern binding {} ({}) has type {}, but its part is a {}",
                        local,
                        mode.as_str(),
                        binding.ty,
                        part
                    );
                    self.report(message);
                }
                if *mode == BindingMode::Copy && !self.types.is_copy(part) {
                    self.report(format!(
                        "pattern binding {} copies a {}, which is not Copy",
                        local, part
                    ));
                }
            }
            Pattern::Value(value) => {
                self.expression(*value);
                self.expect_type(*value, part, "pattern value");
            }
            Pattern::Range { start, end, .. } => {
                self.expression(*start);
                self.expression(*end);
                self.expect_type(*start, part, "pattern range start");
                self.expect_type(*end, part, "pattern range end");
            }
            Pattern::Condition(condition) => {
                self.expression(*condition);
                self.report(format!("when {} has a condition with a subject", when.0));
            }
            Pattern::Else => self.report(format!("when {} has a nested else pattern", when.0)),
        }
    }

    /// Checks one sub-pattern per part of `parts`, the part types of a variant or struct named
    /// `owner`, when its definition is known.
    fn sub_patterns(
        &mut self,
        fields: &[Pattern],
        parts: Option<Vec<Type>>,
        when: ExpressionId,
        owner: &str,
    ) {
        let Some(parts) = parts else {
            if self.error_free {
                self.report(format!(
                    "when {} matches {}, which has no definition",
                    when.0, owner
                ));
            }
            return;
        };
        if parts.len() != fields.len() {
            self.report(format!(
                "when {} matches {} with {} sub-patterns for {} parts",
                when.0,
                owner,
                fields.len(),
                parts.len()
            ));
            return;
        }
        for (field, part) in fields.iter().zip(&parts) {
            self.pattern(field, part, when);
        }
    }

    /// Reports alternatives of one branch that do not bind the same bindings.
    fn alternatives_bind_alike(&mut self, patterns: &[Pattern], when: ExpressionId) {
        if !self.error_free {
            return;
        }
        let mut sets = patterns
            .iter()
            .filter(|p| !matches!(p, Pattern::Else))
            .map(|pattern| {
                let mut locals: Vec<LocalId> =
                    pattern.bindings().into_iter().map(|(l, _)| l).collect();
                locals.sort();
                locals
            });
        if let Some(first) = sets.next() {
            if sets.any(|other| other != first) {
                self.report(format!(
                    "when {} has alternatives binding different bindings",
                    when.0
                ));
            }
        }
    }

    /// Reports a value that a moving binding takes apart and that is not a whole binding or a
    /// temporary (D6 of `payload-patterns`). A narrowed binding is its whole payload: taking
    /// it apart moves the binding (D28 of `smart-casts`).
    fn expect_whole_value(&mut self, id: ExpressionId, role: &str) {
        if !self.error_free {
            return;
        }
        let whole = self.body.expressions.get(id).is_some_and(|e| match e.kind {
            ExpressionKind::Local(_) | ExpressionKind::Temporary { .. } => true,
            ExpressionKind::SmartCast { place } => self
                .body
                .expressions
                .get(place)
                .is_some_and(|narrowed| matches!(narrowed.kind, ExpressionKind::Local(_))),
            _ => false,
        });
        if !whole {
            self.report(format!(
                "{} (node {}) is taken apart but is not a whole binding or a temporary",
                role, id.0
            ));
        }
    }

    /// Collects the bindings that the subtree of `id` declares and those it uses.
    fn collect_bindings(
        &self,
        id: ExpressionId,
        declared: &mut HashSet<LocalId>,
        used: &mut Vec<(LocalId, Vec<crate::tree::CaptureProjection>)>,
    ) {
        let Some(expression) = self.body.expressions.get(id) else {
            return;
        };
        if let ExpressionKind::Local(local) = expression.kind {
            used.push((local, Vec::new()));
        }
        // A chain of fields and dereferences down to a binding is one use of the path it
        // spells out.
        if matches!(
            expression.kind,
            ExpressionKind::Field { .. } | ExpressionKind::Deref { .. }
        ) {
            let mut projections = Vec::new();
            let mut current = id;
            loop {
                match self.body.expressions.get(current).map(|e| &e.kind) {
                    Some(ExpressionKind::Field { base, index, .. }) => {
                        projections.push(crate::tree::CaptureProjection::Field(*index));
                        current = *base;
                    }
                    Some(ExpressionKind::Deref { pointer }) => {
                        projections.push(crate::tree::CaptureProjection::Deref);
                        current = *pointer;
                    }
                    _ => break,
                }
            }
            if let Some(ExpressionKind::Local(local)) =
                self.body.expressions.get(current).map(|e| &e.kind)
            {
                projections.reverse();
                used.push((*local, projections));
                return;
            }
            return self.collect_bindings(current, declared, used);
        }
        if let ExpressionKind::Closure { parameters, .. } = &expression.kind {
            declared.extend(parameters.iter().copied());
        }
        if let ExpressionKind::When { branches, .. } = &expression.kind {
            for branch in branches {
                for pattern in &branch.patterns {
                    declared.extend(pattern.bindings().into_iter().map(|(local, _)| local));
                }
            }
        }
        if let ExpressionKind::Try { catches, .. } = &expression.kind {
            for clause in catches {
                declared.insert(clause.local);
            }
        }
        let mut statements = Vec::new();
        for child in expression.kind.children(&mut statements) {
            self.collect_bindings(child, declared, used);
        }
        while let Some(statement) = statements.pop() {
            let Some(statement) = self.body.statements.get(statement) else {
                continue;
            };
            let expressions = match &statement.kind {
                StatementKind::Let { local, initializer } => {
                    declared.insert(*local);
                    vec![*initializer]
                }
                StatementKind::Assign { target, value, .. }
                | StatementKind::CompoundAssign { target, value, .. } => vec![*target, *value],
                StatementKind::Expression { value } => vec![*value],
                StatementKind::While { condition, body }
                | StatementKind::DoWhile { body, condition } => vec![*condition, *body],
                StatementKind::For {
                    variable,
                    iteration,
                    ..
                } => {
                    declared.insert(*variable);
                    if let ForIteration::Protocol(protocol) = iteration {
                        declared.extend(protocol.locals());
                    }
                    statement.kind.children()
                }
                StatementKind::Destructure { pattern, value } => {
                    declared.extend(pattern.bindings().into_iter().map(|(local, _)| local));
                    vec![*value]
                }
            };
            for child in expressions {
                self.collect_bindings(child, declared, used);
            }
        }
    }

    /// Reports a node whose own type differs from the one its kind implies.
    fn expect_type_of_node(&mut self, id: ExpressionId, expected: &Type, what: &str) {
        if !self.error_free {
            return;
        }
        if let Some(found) = self.type_of(id) {
            if !same_erased(found, expected) {
                let message = format!(
                    "{} {} has type {}, but its operand implies {}",
                    what, id.0, found, expected
                );
                self.report(message);
            }
        }
    }

    /// Checks the shape of a call of the box built-ins (D10 of `heap-boxes`): `Heap` takes one
    /// argument of its declared parameter `T`, with one type argument, and has type `Heap<T>`;
    /// `unbox` takes one box that is moved, not borrowed, and has the type of its contents.
    fn builtin_call(&mut self, id: ExpressionId, builtin: BuiltinFunction, call: &Call) {
        match builtin {
            BuiltinFunction::HeapAllocate
            | BuiltinFunction::RcAllocate
            | BuiltinFunction::CellAllocate => {
                let parameter = BuiltinFunction::heap_contents_parameter().as_type();
                let shape = call.parameters.len() == 1
                    && call.parameters[0].1 == parameter
                    && call.type_arguments.len() == 1
                    && !call.has_receiver;
                if !shape {
                    self.report(format!(
                        "call {} of builtin {} is malformed",
                        id.0,
                        builtin.name()
                    ));
                    return;
                }
                let contents = Box::new(call.type_arguments[0].clone());
                let boxed = match builtin {
                    BuiltinFunction::RcAllocate | BuiltinFunction::CellAllocate => {
                        Type::Rc(contents)
                    }
                    _ => Type::Heap(contents),
                };
                self.expect_type_of_node(id, &boxed, "call");
            }
            BuiltinFunction::Unbox => {
                let receiver = match call.arguments.as_slice() {
                    [Argument::Written(receiver)] if call.has_receiver => *receiver,
                    _ => {
                        self.report(format!("call {} of builtin unbox is malformed", id.0));
                        return;
                    }
                };
                if matches!(self.kind(receiver), Some(ExpressionKind::Borrow { .. })) {
                    self.report(format!("call {} unboxes a borrow", id.0));
                }
                match self.type_of(receiver).cloned() {
                    Some(Type::Heap(contents)) => {
                        self.expect_type_of_node(id, &contents, "call");
                    }
                    Some(Type::Error) | None => {}
                    Some(other) => {
                        self.report(format!("call {} unboxes a {}", id.0, other));
                    }
                }
            }
            // D12 of `kotlin-collections`: one word per element, the result `List<T>`.
            BuiltinFunction::VarargList => {
                let word = Type::Nullable(Box::new(Type::Any));
                let shape = call.type_arguments.len() == 1
                    && !call.has_receiver
                    && call.parameters.iter().all(|(_, ty)| *ty == word);
                if !shape {
                    self.report(format!("call {} of builtin varargList is malformed", id.0));
                    return;
                }
                let list = Type::list_of(call.type_arguments[0].clone());
                self.expect_type_of_node(id, &list, "call");
            }
            // A spread's copy: one collection, the result `List<T>`.
            BuiltinFunction::VarargSpread => {
                if call.type_arguments.len() != 1 || call.parameters.len() != 1 {
                    self.report(format!(
                        "call {} of builtin varargSpread is malformed",
                        id.0
                    ));
                    return;
                }
                let list = Type::list_of(call.type_arguments[0].clone());
                self.expect_type_of_node(id, &list, "call");
            }
            _ => {}
        }
    }
}

/// The type parameters `ty` mentions that are not among `declared`, as they are declared.
/// Whether `ty` is a class's or an interface's type parameter or its nullable: the word `Any?`
/// in the bodies compiled once (D11 of `generic-classes`).
fn is_class_word(ty: &Type) -> bool {
    match ty {
        Type::Parameter(parameter) => parameter.is_class_parameter(),
        Type::Nullable(inner) => is_class_word(inner),
        _ => false,
    }
}

/// Whether `a` and `b` are the same type once a class's arguments and a class's type
/// parameters are erased (D2 and D11 of `generic-classes`): what the stages after the type
/// checker see of both.
fn same_erased(a: &Type, b: &Type) -> bool {
    a == b || erased(a) == erased(b)
}

/// `ty` with every class's or interface's arguments dropped and every class's type parameter
/// the word `Any?`.
fn erased(ty: &Type) -> Type {
    match ty {
        Type::Class { id, .. } => Type::plain_class(id.clone()),
        Type::Interface { id, .. } => Type::plain_interface(id.clone()),
        Type::Struct { id, arguments } if arguments.iter().any(Type::mentions_class) => {
            Type::Struct {
                id: id.clone(),
                arguments: Vec::new(),
            }
        }
        Type::Parameter(parameter) if parameter.is_class_parameter() => {
            Type::Nullable(Box::new(Type::Any))
        }
        Type::Nullable(inner) => erased(inner).nullable(),
        Type::Reference { mutable, inner } => Type::Reference {
            mutable: *mutable,
            inner: Box::new(erased(inner)),
        },
        Type::Heap(inner) => Type::Heap(Box::new(erased(inner))),
        Type::Rc(inner) => Type::Rc(Box::new(erased(inner))),
        Type::Fn {
            is_compose,
            receiver,
            params,
            kinds,
            ret,
        } => Type::Fn {
            is_compose: *is_compose,
            receiver: *receiver,
            params: params.iter().map(erased).collect(),
            kinds: kinds.clone(),
            ret: Box::new(erased(ret)),
        },
        other => other.clone(),
    }
}

pub fn foreign_parameters(ty: &Type, declared: &[TypeParameter]) -> Vec<TypeParameter> {
    let mut foreign = Vec::new();
    collect_foreign_parameters(ty, declared, &mut foreign);
    foreign
}

fn collect_foreign_parameters(ty: &Type, declared: &[TypeParameter], out: &mut Vec<TypeParameter>) {
    match ty {
        // A class's or an interface's parameter is the word in the bodies compiled once (D11 of
        // `generic-classes`), never instantiated.
        // And a star projection, an unknown argument of a class (D8 of `generic-classes`).
        Type::Parameter(parameter) if parameter.is_class_parameter() || parameter.is_star() => {}
        Type::Parameter(parameter) => {
            if declared.get(parameter.index as usize) != Some(parameter) {
                out.push(parameter.clone());
            }
        }
        Type::Reference { inner, .. }
        | Type::Nullable(inner)
        | Type::Heap(inner)
        | Type::Rc(inner) => collect_foreign_parameters(inner, declared, out),
        Type::Struct { arguments, .. } | Type::Enum { arguments, .. } => {
            for argument in arguments {
                collect_foreign_parameters(argument, declared, out);
            }
        }
        Type::Fn { params, ret, .. } => {
            for param in params {
                collect_foreign_parameters(param, declared, out);
            }
            collect_foreign_parameters(ret, declared, out);
        }
        _ => {}
    }
}

/// The parameters a call of `function` passes, as [`crate::tree::Call::parameters`] records
/// them: `this` first for an extension, of the type its receiver mode passes.
fn declared_parameters(function: &FunctionItem) -> Vec<(Option<String>, Type)> {
    let receiver = function.receiver.as_ref().map(|(mode, ty)| {
        let ty = match mode {
            ReceiverMode::Shared => Type::Reference {
                mutable: false,
                inner: Box::new(ty.clone()),
            },
            ReceiverMode::Mutable => Type::Reference {
                mutable: true,
                inner: Box::new(ty.clone()),
            },
            ReceiverMode::Consuming => ty.clone(),
        };
        (Some("this".to_string()), ty)
    });
    let context = function.context.as_deref().map(|(_, ty)| {
        (
            Some("context".to_string()),
            Type::Reference {
                mutable: false,
                inner: Box::new(ty.clone()),
            },
        )
    });
    context
        .into_iter()
        .chain(receiver)
        .chain(
            function
                .parameters
                .iter()
                .map(|(name, ty)| (Some(name.clone()), ty.clone())),
        )
        .collect()
}

/// Whether `ty` is or contains the error type.
/// Whether a function type in `ty` has a different number of `escaping` flags than parameters.
fn has_misshapen_escaping_flags(ty: &Type) -> bool {
    match ty {
        Type::Reference { inner, .. }
        | Type::Nullable(inner)
        | Type::Heap(inner)
        | Type::Rc(inner) => has_misshapen_escaping_flags(inner),
        Type::Struct { arguments, .. } | Type::Enum { arguments, .. } => {
            arguments.iter().any(has_misshapen_escaping_flags)
        }
        Type::Fn {
            params, kinds, ret, ..
        } => {
            params.len() != kinds.len()
                || params.iter().any(has_misshapen_escaping_flags)
                || has_misshapen_escaping_flags(ret)
        }
        _ => false,
    }
}

fn contains_error(ty: &Type) -> bool {
    match ty {
        Type::Error => true,
        Type::Reference { inner, .. }
        | Type::Nullable(inner)
        | Type::Heap(inner)
        | Type::Rc(inner) => contains_error(inner),
        Type::Fn { params, ret, .. } => params.iter().any(contains_error) || contains_error(ret),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use crate::arena::{ExpressionId, LocalId, StatementId};
    use crate::tree::*;
    use crate::types::{ParameterKind, Type};
    use prism_ast::{Literal, Span};

    fn file() -> TypedFile {
        crate::dump::tests::addition_file()
    }

    fn body(file: &mut TypedFile) -> &mut Body {
        let id = match &file.items[0] {
            Item::Function(f) => f.body,
            _ => unreachable!(),
        };
        &mut file.bodies[id]
    }

    fn add(body: &mut Body, kind: ExpressionKind, ty: Type) -> ExpressionId {
        body.expressions.alloc(Expression {
            kind,
            ty,
            span: Span::dummy(),
        })
    }

    fn violations(file: &TypedFile) -> Vec<String> {
        file.validate(true)
    }

    #[test]
    fn a_well_formed_tree_has_no_violation() {
        assert_eq!(violations(&file()), Vec::<String>::new());
    }

    #[test]
    fn a_node_reached_twice_is_reported() {
        let mut file = file();
        let body = body(&mut file);
        let a = ExpressionId(0);
        let sum = add(
            body,
            ExpressionKind::Binary {
                operator: BinaryOperator::Add,
                left: a,
                right: a,
            },
            Type::Int,
        );
        body.value = Some(sum);
        let found = violations(&file);
        assert!(
            found.iter().any(|v| v.contains("several parents")),
            "{:?}",
            found
        );
        assert!(
            found.iter().any(|v| v.contains("not reached")),
            "{:?}",
            found
        );
    }

    #[test]
    fn a_move_of_a_value_is_reported() {
        let mut file = file();
        let body = body(&mut file);
        let sum = body.value.unwrap();
        let moved = add(body, ExpressionKind::Move { place: sum }, Type::Int);
        body.value = Some(moved);
        let found = violations(&file);
        assert!(
            found.iter().any(|v| v.contains("is not a place")),
            "{:?}",
            found
        );
    }

    /// The body of `addition_file` with a nullable parameter `s: Int?`, returning the binding
    /// and a read of it.
    fn nullable_parameter(body: &mut Body) -> (LocalId, ExpressionId) {
        let local = body.locals.alloc(Local {
            name: "s".to_string(),
            ty: Type::Int.nullable(),
            mutable: false,
            is_cell: false,
            kind: LocalKind::Let,
            parameter_kind: ParameterKind::Plain,
            is_inline_parameter: false,
            span: Span::dummy(),
        });
        let read = add(body, ExpressionKind::Local(local), Type::Int.nullable());
        (local, read)
    }

    /// Replaces the body's value by a block declaring `s` and having `value` as its tail.
    fn block_with_local(body: &mut Body, local: LocalId, value: ExpressionId) {
        let initializer = add(
            body,
            ExpressionKind::Literal(Literal::Null),
            Type::Int.nullable(),
        );
        let statement = body.statements.alloc(Statement {
            kind: StatementKind::Let { local, initializer },
            span: Span::dummy(),
        });
        let discarded = body.value.unwrap();
        let old = body.statements.alloc(Statement {
            kind: StatementKind::Expression { value: discarded },
            span: Span::dummy(),
        });
        let block = add(
            body,
            ExpressionKind::Block {
                statements: vec![statement, old],
                tail: Some(value),
                close_brace: Span::dummy(),
            },
            Type::Int,
        );
        body.value = Some(block);
    }

    #[test]
    fn a_well_formed_smart_cast_has_no_violation() {
        let mut file = file();
        let body = body(&mut file);
        let (local, read) = nullable_parameter(body);
        // No chain is open around it.
        let cast = add(body, ExpressionKind::SmartCast { place: read }, Type::Int);
        let copy = add(body, ExpressionKind::Copy { place: cast }, Type::Int);
        block_with_local(body, local, copy);
        assert_eq!(violations(&file), Vec::<String>::new());
    }

    #[test]
    fn a_smart_cast_of_a_value_is_reported() {
        let mut file = file();
        let body = body(&mut file);
        let (local, _unused) = nullable_parameter(body);
        let null = add(
            body,
            ExpressionKind::Literal(Literal::Null),
            Type::Int.nullable(),
        );
        let cast = add(body, ExpressionKind::SmartCast { place: null }, Type::Int);
        let copy = add(body, ExpressionKind::Copy { place: cast }, Type::Int);
        block_with_local(body, local, copy);
        let found = violations(&file);
        assert!(
            found
                .iter()
                .any(|v| v.contains("smart cast operand") && v.contains("is not a place")),
            "{:?}",
            found
        );
    }

    #[test]
    fn a_smart_cast_whose_types_do_not_relate_is_reported() {
        let mut file = file();
        let body = body(&mut file);
        let (local, read) = nullable_parameter(body);
        // An `Int?` read as a `String`.
        let cast = add(
            body,
            ExpressionKind::SmartCast { place: read },
            Type::String,
        );
        let zero = add(body, ExpressionKind::Literal(Literal::Int(0)), Type::Int);
        let statement = body.statements.alloc(Statement {
            kind: StatementKind::Expression { value: cast },
            span: Span::dummy(),
        });
        let block = add(
            body,
            ExpressionKind::Block {
                statements: vec![statement],
                tail: Some(zero),
                close_brace: Span::dummy(),
            },
            Type::Int,
        );
        block_with_local(body, local, block);
        let found = violations(&file);
        assert!(
            found
                .iter()
                .any(|v| v.contains("smart cast operand") && v.contains("slot expects String?")),
            "{:?}",
            found
        );

        // And one that does not narrow at all.
        let mut file = self::file();
        let body = self::body(&mut file);
        let (local, read) = nullable_parameter(body);
        let cast = add(
            body,
            ExpressionKind::SmartCast { place: read },
            Type::Int.nullable(),
        );
        let statement = body.statements.alloc(Statement {
            kind: StatementKind::Expression { value: cast },
            span: Span::dummy(),
        });
        let zero = add(body, ExpressionKind::Literal(Literal::Int(0)), Type::Int);
        let block = add(
            body,
            ExpressionKind::Block {
                statements: vec![statement],
                tail: Some(zero),
                close_brace: Span::dummy(),
            },
            Type::Int,
        );
        block_with_local(body, local, block);
        let found = violations(&file);
        assert!(
            found.iter().any(|v| v.contains("to a nullable type")),
            "{:?}",
            found
        );
    }

    #[test]
    fn a_payload_outside_a_chain_is_reported() {
        let mut file = file();
        let body = body(&mut file);
        let null = add(
            body,
            ExpressionKind::Literal(Literal::Null),
            Type::Nothing.nullable(),
        );
        let payload = add(
            body,
            ExpressionKind::NonNullPayload { nullable: null },
            Type::Nothing,
        );
        let statement = body.statements.alloc(Statement {
            kind: StatementKind::Expression { value: payload },
            span: Span::dummy(),
        });
        let tail = body.value.unwrap();
        let block = add(
            body,
            ExpressionKind::Block {
                statements: vec![statement],
                tail: Some(tail),
                close_brace: Span::dummy(),
            },
            Type::Int,
        );
        body.value = Some(block);
        let found = violations(&file);
        assert!(
            found.iter().any(|v| v.contains("outside a chain")),
            "{:?}",
            found
        );
    }

    #[test]
    fn an_ill_typed_compound_assignment_is_reported() {
        let mut file = file();
        let body = body(&mut file);
        let parameter = body.parameters[0];
        let target = add(body, ExpressionKind::Local(parameter), Type::Int);
        let value = add(
            body,
            ExpressionKind::Literal(Literal::String("a".to_string())),
            Type::String,
        );
        let statement = body.statements.alloc(Statement {
            kind: StatementKind::CompoundAssign {
                operator: BinaryOperator::Equal,
                target,
                value,
                function: None,
            },
            span: Span::dummy(),
        });
        let tail = body.value.unwrap();
        let block = add(
            body,
            ExpressionKind::Block {
                statements: vec![statement],
                tail: Some(tail),
                close_brace: Span::dummy(),
            },
            Type::Int,
        );
        body.value = Some(block);
        let found = violations(&file);
        assert!(
            found
                .iter()
                .any(|v| v.contains("non-arithmetic operator '=='")),
            "{:?}",
            found
        );
        assert!(
            found
                .iter()
                .any(|v| v.contains("compound assignment value")),
            "{:?}",
            found
        );
    }

    #[test]
    fn a_foreign_binding_and_a_stray_jump_are_reported() {
        let mut file = file();
        let body = body(&mut file);
        let stray = add(body, ExpressionKind::Local(LocalId(7)), Type::Int);
        let jump = add(
            body,
            ExpressionKind::Break {
                target: Some(StatementId(0)),
            },
            Type::Nothing,
        );
        let statements = [stray, jump].map(|value| {
            body.statements.alloc(Statement {
                kind: StatementKind::Expression { value },
                span: Span::dummy(),
            })
        });
        let tail = body.value.unwrap();
        let block = add(
            body,
            ExpressionKind::Block {
                statements: statements.to_vec(),
                tail: Some(tail),
                close_brace: Span::dummy(),
            },
            Type::Int,
        );
        body.value = Some(block);
        let found = violations(&file);
        assert!(
            found.iter().any(|v| v.contains("does not belong")),
            "{:?}",
            found
        );
        assert!(
            found.iter().any(|v| v.contains("does not enclose")),
            "{:?}",
            found
        );
    }

    #[test]
    fn a_slot_type_mismatch_and_an_error_node_are_reported() {
        let mut file = file();
        let body = body(&mut file);
        let text = add(
            body,
            ExpressionKind::Literal(Literal::String("x".to_string())),
            Type::String,
        );
        let error = add(
            body,
            ExpressionKind::Error {
                children: vec![text],
            },
            Type::Error,
        );
        let sum = body.value.unwrap();
        let statement = body.statements.alloc(Statement {
            kind: StatementKind::Expression { value: error },
            span: Span::dummy(),
        });
        let block = add(
            body,
            ExpressionKind::Block {
                statements: vec![statement],
                tail: Some(sum),
                close_brace: Span::dummy(),
            },
            Type::String,
        );
        body.value = Some(block);
        let found = violations(&file);
        assert!(
            found.iter().any(|v| v.contains("error node")),
            "{:?}",
            found
        );
        assert!(
            found.iter().any(|v| v.contains("slot expects")),
            "{:?}",
            found
        );
        // A tree with type errors may hold error nodes.
        let found = file.validate(false);
        assert!(
            !found.iter().any(|v| v.contains("error node")),
            "{:?}",
            found
        );
    }

    #[test]
    fn a_closure_missing_a_capture_is_reported() {
        let mut file = file();
        let body = body(&mut file);
        // `{ a + 1 }` reads the parameter `a`, but records no capture.
        let sum = body.value.unwrap();
        let fn_ty = Type::function(false, vec![], Type::Int);
        let closure = add(
            body,
            ExpressionKind::Closure {
                parameters: vec![],
                body: sum,
                is_compose: false,
                is_borrowing: false,
                is_part: false,
                captures: vec![],
                ownership_reason: None,
            },
            fn_ty,
        );
        let call = add(
            body,
            ExpressionKind::Call(Call {
                callee: Callee::Value(closure),
                arguments: vec![],
                parameters: vec![],
                parameter_kinds: vec![],
                inline_parameters: InlineParameters::NONE,
                type_arguments: vec![],
                evaluation_order: vec![],
                has_receiver: false,
                has_context: false,
                is_compose: false,
                operator: None,
                keeps: Vec::new(),
            }),
            Type::Int,
        );
        body.value = Some(call);
        let found = violations(&file);
        assert!(
            found.iter().any(|v| v.contains("records captures")),
            "{:?}",
            found
        );
    }

    #[test]
    fn a_discarded_branch_with_a_value_and_a_mistyped_return_are_reported() {
        let mut file = file();
        let body = body(&mut file);
        // `{ if (true) { a + 1 }; return "x" }`: the `if` has no `else`, so its branch is
        // discarded and must hold its tail as a statement; and `f` returns an `Int`.
        let sum = body.value.unwrap();
        let condition = add(
            body,
            ExpressionKind::Literal(Literal::Bool(true)),
            Type::Bool,
        );
        let branch = add(
            body,
            ExpressionKind::Block {
                statements: vec![],
                tail: Some(sum),
                close_brace: Span::dummy(),
            },
            Type::Int,
        );
        let if_node = add(
            body,
            ExpressionKind::If {
                condition,
                then_branch: branch,
                else_branch: None,
            },
            Type::Unit,
        );
        let text = add(
            body,
            ExpressionKind::Literal(Literal::String("x".to_string())),
            Type::String,
        );
        let ret = add(
            body,
            ExpressionKind::Return { value: Some(text) },
            Type::Nothing,
        );
        let diverge = add(
            body,
            ExpressionKind::Coerce {
                value: ret,
                kind: CoercionKind::Diverge,
            },
            Type::Int,
        );
        let statement = body.statements.alloc(Statement {
            kind: StatementKind::Expression { value: if_node },
            span: Span::dummy(),
        });
        let block = add(
            body,
            ExpressionKind::Block {
                statements: vec![statement],
                tail: Some(diverge),
                close_brace: Span::dummy(),
            },
            Type::Int,
        );
        body.value = Some(block);
        let found = violations(&file);
        assert!(
            found.iter().any(|v| v.contains("is discarded")),
            "{:?}",
            found
        );
        assert!(
            found.iter().any(|v| v.contains("returned value")),
            "{:?}",
            found
        );
    }

    #[test]
    fn a_call_with_missing_arguments_is_reported() {
        let mut file = file();
        let body = body(&mut file);
        let call = add(
            body,
            ExpressionKind::Call(Call {
                callee: Callee::Function(DeclarationPath::new("main", "g")),
                arguments: vec![],
                parameters: vec![(Some("a".to_string()), Type::Int)],
                parameter_kinds: vec![ParameterKind::Plain],
                inline_parameters: InlineParameters::NONE,
                type_arguments: vec![],
                evaluation_order: vec![],
                has_receiver: false,
                has_context: false,
                is_compose: false,
                operator: None,
                keeps: Vec::new(),
            }),
            Type::Int,
        );
        let old = body.value.replace(call).unwrap();
        let statement = body.statements.alloc(Statement {
            kind: StatementKind::Expression { value: old },
            span: Span::dummy(),
        });
        let block = add(
            body,
            ExpressionKind::Block {
                statements: vec![statement],
                tail: Some(call),
                close_brace: Span::dummy(),
            },
            Type::Int,
        );
        body.value = Some(block);
        let found = violations(&file);
        assert!(
            found
                .iter()
                .any(|v| v.contains("0 arguments for 1 parameters")),
            "{:?}",
            found
        );
    }

    /// `unbox(Heap(a + 1))` as the body of `f`, with the box typed `boxed` and the call of
    /// `unbox` typed `contents`.
    fn box_round_trip(boxed: Type, contents: Type) -> TypedFile {
        let mut file = file();
        let body = body(&mut file);
        let sum = body.value.unwrap();
        let heap = add(
            body,
            ExpressionKind::Call(Call {
                callee: Callee::Builtin(BuiltinFunction::HeapAllocate),
                arguments: vec![Argument::Written(sum)],
                parameters: vec![(
                    Some("value".to_string()),
                    BuiltinFunction::heap_contents_parameter().as_type(),
                )],
                parameter_kinds: vec![ParameterKind::Plain],
                inline_parameters: InlineParameters::NONE,
                type_arguments: vec![Type::Int],
                evaluation_order: vec![0],
                has_receiver: false,
                has_context: false,
                is_compose: false,
                operator: None,
                keeps: Vec::new(),
            }),
            boxed.clone(),
        );
        let unbox = add(
            body,
            ExpressionKind::Call(Call {
                callee: Callee::Builtin(BuiltinFunction::Unbox),
                arguments: vec![Argument::Written(heap)],
                parameters: vec![(Some("this".to_string()), boxed)],
                parameter_kinds: vec![ParameterKind::Plain],
                inline_parameters: InlineParameters::NONE,
                type_arguments: vec![],
                evaluation_order: vec![0],
                has_receiver: true,
                has_context: false,
                is_compose: false,
                operator: None,
                keeps: Vec::new(),
            }),
            contents,
        );
        body.value = Some(unbox);
        file
    }

    #[test]
    fn well_formed_box_built_ins_have_no_violation() {
        let file = box_round_trip(Type::Heap(Box::new(Type::Int)), Type::Int);
        assert_eq!(violations(&file), Vec::<String>::new());
    }

    #[test]
    fn mistyped_box_built_ins_are_reported() {
        let file = box_round_trip(Type::Heap(Box::new(Type::Bool)), Type::Bool);
        let found = violations(&file);
        assert!(
            found
                .iter()
                .any(|v| v.contains("has type Heap<Boolean>, but its operand implies Heap<Int>")),
            "{:?}",
            found
        );
        let file = box_round_trip(Type::Int, Type::Int);
        let found = violations(&file);
        assert!(
            found.iter().any(|v| v.contains("unboxes a Int")),
            "{:?}",
            found
        );
    }

    fn parameter_t() -> Type {
        Type::Parameter(crate::types::TypeParameter {
            index: 0,
            name: "T".to_string(),
            bound: None,
            ..Default::default()
        })
    }

    #[test]
    fn a_mistyped_substituted_slot_is_reported() {
        // `g<String>(1)` for `fun <T> g(x: T)`: the slot is `T` with `T = String`.
        let mut file = file();
        let body = body(&mut file);
        let one = add(body, ExpressionKind::Literal(Literal::Int(1)), Type::Int);
        let call = add(
            body,
            ExpressionKind::Call(Call {
                callee: Callee::Function(DeclarationPath::new("main", "g")),
                arguments: vec![Argument::Written(one)],
                parameters: vec![(Some("x".to_string()), parameter_t())],
                parameter_kinds: vec![ParameterKind::Plain],
                inline_parameters: InlineParameters::NONE,
                type_arguments: vec![Type::String],
                evaluation_order: vec![0],
                has_receiver: false,
                has_context: false,
                is_compose: false,
                operator: None,
                keeps: Vec::new(),
            }),
            Type::Int,
        );
        let old = body.value.replace(call).unwrap();
        let statement = body.statements.alloc(Statement {
            kind: StatementKind::Expression { value: old },
            span: Span::dummy(),
        });
        let block = add(
            body,
            ExpressionKind::Block {
                statements: vec![statement],
                tail: Some(call),
                close_brace: Span::dummy(),
            },
            Type::Int,
        );
        body.value = Some(block);
        let found = violations(&file);
        assert!(
            found
                .iter()
                .any(|v| v.contains("has type Int, but its slot expects String")),
            "{:?}",
            found
        );
    }

    #[test]
    fn a_foreign_type_parameter_is_reported() {
        let mut file = file();
        let body = body(&mut file);
        body.locals[LocalId(0)].ty = parameter_t();
        let found = violations(&file);
        assert!(
            found.iter().any(|v| v
                .contains("binding 'a' mentions type parameter T, which main::f does not declare")),
            "{:?}",
            found
        );
    }

    /// `enum Box { Of(Int, String) }` and `fun f(b: Box): Int = when (b) { Box.Of(<pattern>) ->
    /// n }`, built by hand with the sub-patterns `fields`, whose binding `n` has type `n_type`.
    /// The nodes of the original body are left unreached.
    fn when_file(fields: impl FnOnce(LocalId) -> Vec<Pattern>, n_type: Type) -> TypedFile {
        use crate::types::{NominalId, TypeDef};
        let mut file = file();
        let id = NominalId::new("main", "Box");
        file.types.insert_definition(
            id.clone(),
            TypeDef::Enum {
                parameters: Vec::new(),
                variants: vec![("Of".to_string(), vec![Type::Int, Type::String])],
            },
        );
        let enum_type = Type::Enum {
            id: id.clone(),
            arguments: Vec::new(),
        };
        let body = body(&mut file);
        let b = body.parameters[0];
        body.locals[b].ty = enum_type.clone();
        let n = body.locals.alloc(Local {
            name: "n".to_string(),
            ty: n_type,
            mutable: false,
            is_cell: false,
            kind: LocalKind::PatternBinding,
            parameter_kind: ParameterKind::Plain,
            is_inline_parameter: false,
            span: Span::dummy(),
        });
        let subject = ExpressionId(0);
        body.expressions[subject].ty = enum_type;
        let read = add(body, ExpressionKind::Local(n), Type::Int);
        let pattern = Pattern::Variant {
            enum_id: id,
            index: 0,
            name: "Of".to_string(),
            arguments: Vec::new(),
            fields: fields(n),
        };
        let when = add(
            body,
            ExpressionKind::When {
                subject: Some(subject),
                branches: vec![WhenBranch {
                    patterns: vec![pattern],
                    guard: None,
                    body: read,
                    span: Span::dummy(),
                }],
                exhaustive: true,
            },
            Type::Int,
        );
        body.value = Some(when);
        file
    }

    #[test]
    fn patterns_are_checked_against_their_definitions() {
        let binding = |mode| move |n| vec![Pattern::Binding { local: n, mode }, Pattern::Wildcard];
        let unreached = |found: &[String]| {
            found
                .iter()
                .filter(|v| !v.contains("not reached"))
                .cloned()
                .collect::<Vec<_>>()
        };
        let well_formed = when_file(binding(BindingMode::Copy), Type::Int);
        assert_eq!(unreached(&violations(&well_formed)), Vec::<String>::new());

        let mistyped = when_file(binding(BindingMode::SharedBorrow), Type::Int);
        let found = unreached(&violations(&mistyped));
        assert!(
            found
                .iter()
                .any(|v| v.contains("(shared borrow) has type Int")),
            "{:?}",
            found
        );

        let short = when_file(
            |n| {
                vec![Pattern::Binding {
                    local: n,
                    mode: BindingMode::Copy,
                }]
            },
            Type::Int,
        );
        let found = unreached(&violations(&short));
        assert!(
            found
                .iter()
                .any(|v| v.contains("1 sub-patterns for 2 parts")),
            "{:?}",
            found
        );

        let copied_string = when_file(
            |n| {
                vec![
                    Pattern::Wildcard,
                    Pattern::Binding {
                        local: n,
                        mode: BindingMode::Copy,
                    },
                ]
            },
            Type::String,
        );
        let found = unreached(&violations(&copied_string));
        assert!(
            found.iter().any(|v| v.contains("which is not Copy")),
            "{:?}",
            found
        );
    }

    #[test]
    fn taking_apart_a_field_is_reported() {
        let mut file = when_file(
            |n| {
                vec![
                    Pattern::Binding {
                        local: n,
                        mode: BindingMode::Copy,
                    },
                    Pattern::Binding {
                        local: n,
                        mode: BindingMode::Move,
                    },
                ]
            },
            Type::Int,
        );
        let body = body(&mut file);
        let when = body.value.unwrap();
        let ty = body.expressions[ExpressionId(0)].ty.clone();
        let field = add(
            body,
            ExpressionKind::Field {
                base: ExpressionId(0),
                index: 0,
                name: "inner".to_string(),
            },
            ty,
        );
        if let ExpressionKind::When { subject, .. } = &mut body.expressions[when].kind {
            *subject = Some(field);
        }
        let found = violations(&file);
        assert!(
            found
                .iter()
                .any(|v| v.contains("is taken apart but is not a whole binding")),
            "{:?}",
            found
        );
    }
}
