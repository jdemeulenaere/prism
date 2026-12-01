//! The meaning check run on every formatting (D4 of `prism-fmt`): the output must parse to the
//! input's tree with every span erased, and hold the input's comments in order.

use crate::Parsed;
use prism_ast::*;
use prism_lexer::{Comment, CommentKind};

/// `Ok` when `output` keeps the meaning and comments of `source`, otherwise why not.
pub(crate) fn same_meaning(
    source: &str,
    input: &Parsed,
    output: &str,
    reparsed: &Parsed,
) -> Result<(), String> {
    let mut before = input.file.clone();
    let mut after = reparsed.file.clone();
    erase_file(&mut before);
    erase_file(&mut after);
    // Import order has no meaning, and the formatter sorts imports (D9 of `explicit-library`):
    // compare them as lists sorted the same way, so any other difference still shows.
    for file in [&mut before, &mut after] {
        file.imports
            .sort_by_cached_key(crate::printer::declarations::import_text);
    }
    if before != after {
        return Err(
            "the formatted source parses to a different syntax tree; the input was left unchanged"
                .to_string(),
        );
    }
    let comments_before = comment_texts(source, &input.comments);
    let comments_after = comment_texts(output, &reparsed.comments);
    if comments_before != comments_after {
        return Err(
            "the formatted source does not hold the same comments; the input was left unchanged"
                .to_string(),
        );
    }
    Ok(())
}

/// The text of each comment, line comments without trailing whitespace (which the formatter
/// removes).
pub(crate) fn comment_texts<'a>(source: &'a str, comments: &[Comment]) -> Vec<&'a str> {
    comments
        .iter()
        .map(|comment| {
            let text = &source[comment.span.start..comment.span.end];
            match comment.kind {
                CommentKind::Line => text.trim_end(),
                CommentKind::Block => text,
            }
        })
        .collect()
}

fn erase(span: &mut Span) {
    *span = Span::dummy();
}

fn erase_annotations(annotations: &mut [Annotation]) {
    for annotation in annotations {
        erase(&mut annotation.span);
    }
}

pub(crate) fn erase_file(file: &mut SourceFile) {
    erase(&mut file.span);
    erase_annotations(&mut file.annotations);
    for annotation in &mut file.annotation_uses {
        erase(&mut annotation.span);
    }
    if let Some(package) = &mut file.package {
        erase(&mut package.span);
    }
    for import in &mut file.imports {
        erase(&mut import.span);
        // Which line an import was written in has no meaning (D2 of `grouped-imports`).
        import.group = None;
    }
    // The declarations an enum class stands for follow from its written form, compared
    // below (D9 of `data-enum-sealed`).
    file.declarations
        .retain(|declaration| !declaration.is_generated());
    for declaration in &mut file.declarations {
        erase_declaration(declaration);
    }
}

fn erase_declaration(declaration: &mut Declaration) {
    for annotation in declaration.annotations_mut() {
        erase(&mut annotation.span);
    }
    match declaration {
        Declaration::Function(function) => {
            erase(&mut function.span);
            if let Some(context) = &mut function.context {
                erase(&mut context.span);
                erase_type(&mut context.ty);
            }
            if let Some(receiver) = &mut function.receiver {
                erase(&mut receiver.span);
                erase_type(&mut receiver.ty);
            }
            erase_type_parameters(&mut function.type_parameters);
            for parameter in &mut function.params {
                erase(&mut parameter.span);
                erase_annotations(&mut parameter.annotations);
                erase_type(&mut parameter.ty);
                if let Some(default) = &mut parameter.default_value {
                    erase_expression(default);
                }
            }
            if let Some(return_type) = &mut function.return_type {
                erase_type(return_type);
            }
            if let Some(library) = &mut function.library {
                erase(&mut library.span);
            }
            match &mut function.body {
                Some(FunctionBody::Block(block)) => erase_block(block),
                Some(FunctionBody::Expr(expression)) => erase_expression(expression),
                None => {}
            }
        }
        Declaration::Struct(structure) => {
            erase(&mut structure.span);
            erase(&mut structure.name_span);
            erase_type_parameters(&mut structure.type_parameters);
            for field in &mut structure.fields {
                erase(&mut field.span);
                for annotation in &mut field.annotations {
                    erase(&mut annotation.span);
                }
                erase_type(&mut field.ty);
                if let Some(default) = &mut field.default {
                    erase_expression(default);
                }
            }
        }
        Declaration::Enum(enumeration) => {
            erase(&mut enumeration.span);
            erase(&mut enumeration.name_span);
            erase_annotations(&mut enumeration.annotations);
            if let Some(class) = &mut enumeration.class_form {
                erase_class(class);
            }
            erase_type_parameters(&mut enumeration.type_parameters);
            for variant in &mut enumeration.variants {
                erase(&mut variant.span);
                for field in &mut variant.fields {
                    erase_type(field);
                }
            }
        }
        Declaration::Var(variable) => {
            erase(&mut variable.span);
            if let Some(ty) = &mut variable.ty {
                erase_type(ty);
            }
            erase_expression(&mut variable.initializer);
        }
        Declaration::Class(class) => erase_class(class),
        Declaration::ExtensionProperty(property) => {
            erase(&mut property.span);
            if let Some(library) = &mut property.library {
                erase(&mut library.span);
            }
            erase_type_parameters(&mut property.type_parameters);
            erase_type(&mut property.receiver);
            erase_type(&mut property.ty);
            if let Some(getter) = &mut property.getter {
                erase(&mut getter.span);
                erase_annotations(&mut getter.annotations);
                match &mut getter.body {
                    FunctionBody::Block(block) => erase_block(block),
                    FunctionBody::Expr(expression) => erase_expression(expression),
                }
            }
            if let Some(setter) = &mut property.setter {
                erase(&mut setter.span);
                erase_annotations(&mut setter.annotations);
                erase(&mut setter.parameter_span);
                if let Some(ty) = &mut setter.parameter_type {
                    erase_type(ty);
                }
                match &mut setter.body {
                    FunctionBody::Block(block) => erase_block(block),
                    FunctionBody::Expr(expression) => erase_expression(expression),
                }
            }
        }
    }
}

fn erase_function_body(body: &mut FunctionBody) {
    match body {
        FunctionBody::Block(block) => erase_block(block),
        FunctionBody::Expr(expression) => erase_expression(expression),
    }
}

fn erase_parameter(parameter: &mut Param) {
    erase(&mut parameter.span);
    erase_annotations(&mut parameter.annotations);
    erase_type(&mut parameter.ty);
    if let Some(default) = &mut parameter.default_value {
        erase_expression(default);
    }
}

/// Erases the spans of a class, of its members and of the classes nested in it.
fn erase_supertypes(supertypes: &mut [Supertype]) {
    for supertype in supertypes {
        erase(&mut supertype.span);
        erase_type(&mut supertype.ty);
        for argument in supertype.arguments.iter_mut().flatten() {
            erase(&mut argument.span);
            erase_expression(&mut argument.value);
        }
    }
}

fn erase_class(class: &mut ClassDecl) {
    erase(&mut class.span);
    erase(&mut class.name_span);
    erase_annotations(&mut class.annotations);
    if let Some(constructor) = &mut class.constructor {
        erase(&mut constructor.span);
        for parameter in &mut constructor.params {
            erase(&mut parameter.span);
            erase_parameter(&mut parameter.param);
        }
    }
    erase_type_parameters(&mut class.type_parameters);
    erase_supertypes(&mut class.supertypes);
    erase_members(&mut class.members);
    for entry in class.entries.iter_mut().flatten() {
        erase(&mut entry.span);
        erase(&mut entry.name_span);
        for argument in entry.arguments.iter_mut().flatten() {
            erase(&mut argument.span);
            erase_expression(&mut argument.value);
        }
        if let Some(members) = &mut entry.body {
            erase_members(members);
        }
    }
}

fn erase_members(members: &mut [ClassMember]) {
    for member in members {
        match member {
            ClassMember::Property(property) => {
                erase(&mut property.span);
                erase(&mut property.name_span);
                erase_annotations(&mut property.annotations);
                if let Some(ty) = &mut property.ty {
                    erase_type(ty);
                }
                if let Some(initializer) = &mut property.initializer {
                    erase_expression(initializer);
                }
                if let Some(delegate) = &mut property.delegate {
                    erase(&mut delegate.by_span);
                    erase_expression(&mut delegate.expr);
                }
                if let Some(getter) = &mut property.getter {
                    erase(&mut getter.span);
                    erase_annotations(&mut getter.annotations);
                    erase_function_body(&mut getter.body);
                }
                if let Some(clause) = &mut property.setter {
                    erase(&mut clause.span);
                    if let Some(setter) = &mut clause.setter {
                        erase(&mut setter.span);
                        erase_annotations(&mut setter.annotations);
                        erase(&mut setter.parameter_span);
                        if let Some(ty) = &mut setter.parameter_type {
                            erase_type(ty);
                        }
                        erase_function_body(&mut setter.body);
                    }
                }
            }
            ClassMember::Init(init) => {
                erase(&mut init.span);
                erase_block(&mut init.block);
            }
            ClassMember::Function(member) => {
                let mut declaration = Declaration::Function(member.function.clone());
                erase_declaration(&mut declaration);
                if let Declaration::Function(function) = declaration {
                    member.function = function;
                }
            }
            ClassMember::Constructor(constructor) => {
                erase(&mut constructor.span);
                erase_annotations(&mut constructor.annotations);
                for parameter in &mut constructor.params {
                    erase_parameter(parameter);
                }
                if let Some((arguments, span)) = &mut constructor.delegation {
                    erase(span);
                    for argument in arguments {
                        erase(&mut argument.span);
                        erase_expression(&mut argument.value);
                    }
                }
                if let Some(body) = &mut constructor.body {
                    erase_block(body);
                }
            }
            ClassMember::Class(nested) => erase_class(nested),
        }
    }
}

fn erase_type_parameters(parameters: &mut [TypeParameter]) {
    for parameter in parameters {
        erase(&mut parameter.span);
        if let Some(bound) = &mut parameter.upper_bound {
            erase_type(bound);
        }
    }
}

fn erase_type(ty: &mut Type) {
    erase(&mut ty.span);
    erase_annotations(&mut ty.annotations);
    match &mut ty.kind {
        TypeKind::Named { type_args, .. } => {
            for argument in type_args {
                erase_type(argument);
            }
        }
        TypeKind::Nullable(inner) | TypeKind::Reference { inner, .. } => erase_type(inner),
        TypeKind::Unit | TypeKind::Star => {}
        TypeKind::Function {
            receiver,
            params,
            return_type,
            ..
        } => {
            if let Some(receiver) = receiver {
                erase_type(&mut receiver.ty);
            }
            for parameter in params {
                erase_type(parameter);
            }
            erase_type(return_type);
        }
    }
}

fn erase_block(block: &mut Block) {
    erase(&mut block.span);
    erase(&mut block.close_brace);
    for statement in &mut block.statements {
        erase_statement(statement);
    }
    if let Some(tail) = &mut block.tail {
        erase_expression(tail);
    }
}

fn erase_statement(statement: &mut Statement) {
    erase(&mut statement.span);
    erase_annotations(&mut statement.annotations);
    match &mut statement.kind {
        StatementKind::Local {
            ty,
            initializer,
            delegate,
            ..
        } => {
            if let Some(ty) = ty {
                erase_type(ty);
            }
            erase_expression(initializer);
            if let Some(by_span) = delegate {
                erase(by_span);
            }
        }
        StatementKind::Destructure {
            entries,
            initializer,
            ..
        } => {
            erase_entries(entries);
            erase_expression(initializer);
        }
        StatementKind::Assign { target, value }
        | StatementKind::CompoundAssign { target, value, .. } => {
            erase_expression(target);
            erase_expression(value);
        }
        StatementKind::Expression(expression) => erase_expression(expression),
        StatementKind::While { condition, body } | StatementKind::DoWhile { body, condition } => {
            erase_expression(condition);
            erase_block(body);
        }
        StatementKind::For {
            variable_span,
            iterable,
            body,
            destructured,
            ..
        } => {
            erase(variable_span);
            erase_expression(iterable);
            erase_block(body);
            if let Some(entries) = destructured {
                erase_entries(entries);
            }
        }
    }
}

/// Erases the spans of destructuring entries, and of their written types.
fn erase_entries(entries: &mut [prism_ast::statement::DestructureEntry]) {
    for entry in entries {
        erase(&mut entry.field_span);
        erase(&mut entry.name_span);
        if let Some(ty) = &mut entry.ty {
            erase_type(ty);
        }
    }
}

fn erase_pattern(pattern: &mut Pattern) {
    erase(&mut pattern.span);
    match &mut pattern.kind {
        PatternKind::Wildcard | PatternKind::Binding { .. } => {}
        PatternKind::Value(expression) => erase_expression(expression),
        PatternKind::IsType { ty, .. } => erase_type(ty),
        PatternKind::In { collection, .. } => erase_expression(collection),
        PatternKind::InRange { start, end, .. } => {
            erase_expression(start);
            erase_expression(end);
        }
        PatternKind::Constructor { callee, arguments } => {
            erase_expression(callee);
            for argument in arguments {
                erase(&mut argument.span);
                erase_pattern(&mut argument.pattern);
            }
        }
    }
}

fn erase_expression(expression: &mut Expr) {
    // Whether a call is written infix is in its spans (D7 of `numeric-tower`), which are
    // erased: it is kept as a callee that starts after its receiver.
    let infix = expression.is_infix_call();
    erase(&mut expression.span);
    if let Some(annotations) = &mut expression.annotations {
        erase_annotations(annotations);
    }
    match &mut expression.kind {
        ExprKind::Literal(_)
        | ExprKind::Ident(_)
        | ExprKind::This
        | ExprKind::Break
        | ExprKind::Continue => {}
        ExprKind::Super { qualifier } => {
            if let Some((_, span)) = qualifier {
                erase(span);
            }
        }
        ExprKind::Object(object) => {
            erase(&mut object.object_span);
            erase_supertypes(&mut object.supertypes);
            erase_members(&mut object.members);
        }
        ExprKind::Binary { left, right, .. } => {
            erase_expression(left);
            erase_expression(right);
        }
        ExprKind::Unary { expr, .. } => erase_expression(expr),
        ExprKind::TypeTest { expr, ty, .. } | ExprKind::Cast { expr, ty, .. } => {
            erase_expression(expr);
            erase_type(ty);
        }
        ExprKind::Increment { target, .. } => erase_expression(target),
        ExprKind::Call {
            callee,
            type_arguments,
            args,
        } => {
            erase_expression(callee);
            if infix {
                callee.span.start = 1;
            }
            for argument in type_arguments {
                erase_type(argument);
            }
            for argument in args {
                erase(&mut argument.span);
                erase_expression(&mut argument.value);
            }
        }
        ExprKind::MemberAccess { target, .. } => erase_expression(target),
        ExprKind::Block(block) => erase_block(block),
        ExprKind::If {
            cond,
            then_branch,
            else_branch,
        } => {
            erase_expression(cond);
            erase_expression(then_branch);
            if let Some(else_branch) = else_branch {
                erase_expression(else_branch);
            }
        }
        ExprKind::When {
            subject,
            target,
            branches,
        } => {
            if let Some(subject) = subject {
                erase(&mut subject.span);
                if let Some(ty) = &mut subject.ty {
                    erase_type(ty);
                }
            }
            if let Some(target) = target {
                erase_expression(target);
            }
            for branch in branches {
                erase(&mut branch.span);
                for pattern in &mut branch.patterns {
                    if let WhenPattern::Pattern(pattern) = pattern {
                        erase_pattern(pattern);
                    }
                }
                if let Some(guard) = &mut branch.guard {
                    erase_expression(guard);
                }
                erase_expression(&mut branch.body);
            }
        }
        ExprKind::Return(label, value) => {
            if let Some(label) = label {
                erase(&mut label.span);
            }
            if let Some(value) = value {
                erase_expression(value);
            }
        }
        ExprKind::Throw(value) => erase_expression(value),
        ExprKind::Try {
            body,
            catches,
            finally,
        } => {
            erase_block(body);
            for clause in catches {
                erase(&mut clause.name_span);
                erase_type(&mut clause.ty);
                erase_block(&mut clause.body);
                erase(&mut clause.span);
            }
            if let Some(finally_block) = finally {
                erase_block(finally_block);
            }
        }
        ExprKind::Closure {
            params,
            arrow,
            body,
        } => {
            for parameter in params {
                erase(&mut parameter.span);
                if let Some(ty) = &mut parameter.ty {
                    erase_type(ty);
                }
                if let Some(entries) = &mut parameter.destructured {
                    erase_entries(entries);
                }
            }
            if let Some(arrow) = arrow {
                erase(arrow);
            }
            erase_block(body);
        }
        ExprKind::Index { target, indices } => {
            erase_expression(target);
            for index in indices {
                erase_expression(index);
            }
        }
        ExprKind::Template(parts) => {
            for part in parts {
                if let TemplatePart::Expression(expression) = part {
                    erase_expression(expression);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(source: &str) -> Parsed {
        crate::parse(source).expect("parses")
    }

    #[test]
    fn layout_differences_are_the_same_meaning() {
        let before = "fun f( a:Int ) { val x = (a+1) ; x }";
        let after = "fun f(a: Int) {\n    val x = (a + 1)\n    x\n}\n";
        assert_eq!(
            same_meaning(before, &parsed(before), after, &parsed(after)),
            Ok(())
        );
    }

    #[test]
    fn a_changed_tree_is_detected() {
        let before = "fun f() { return\n1 }";
        let after = "fun f() { return 1 }";
        assert!(same_meaning(before, &parsed(before), after, &parsed(after)).is_err());
    }

    #[test]
    fn a_lost_or_changed_comment_is_detected() {
        let before = "val x = 1 // one\n/* two */";
        for after in ["val x = 1 // one\n", "val x = 1 /* two */ // one\n"] {
            assert!(same_meaning(before, &parsed(before), after, &parsed(after)).is_err());
        }
        let trimmed = "val x = 1 // one\n/* two */\n";
        let spaced = "val x = 1 // one   \n/* two */";
        assert_eq!(
            same_meaning(spaced, &parsed(spaced), trimmed, &parsed(trimmed)),
            Ok(())
        );
    }
}
