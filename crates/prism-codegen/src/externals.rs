//! External functions (D5 of `standard-library`): `external fun` declarations of the bundled
//! library, runtime entry points called directly by the C symbol equal to their name.
//!
//! An external's machine signature is the one a Prism function of its signature has
//! ([`crate::representation::signature`]): scalars by value, a value held in memory and a
//! reference by address, a result held in memory through an address passed first, and no result
//! for `Unit` and `Nothing`, a `Nothing` result meaning the function never returns. The backend
//! compares it with the runtime's entry point before any code is generated, and reports a
//! missing symbol or another signature as `E6005` at the declaration.

use crate::error::{CodegenError, CodegenErrorKind};
use crate::representation::{is_pointer, representation, Representation};
use cranelift_codegen::ir::types;
use prism_compose::COMPOSE_FUNCTIONS;
use prism_mir::{ExternalDeclaration, MirFile};
use prism_runtime::{RuntimeFunction, RuntimeType, RUNTIME_FUNCTIONS};
use prism_typed_tree::Type;
use prism_ui::UI_FUNCTIONS;

/// The runtime's entry point named `symbol`, the one lookup every external and runtime import
/// goes through: the check of its declaration, the lowering of its calls and the unit's
/// imports. It searches the base runtime's table, then the compose runtime's (D2 of
/// `compose-runtime`), then the UI toolkit's (D2 of `ui-toolkit`).
pub fn entry_point(symbol: &str) -> Option<&'static RuntimeFunction> {
    entry_points()
        .find(|function| function.name == symbol)
        .or_else(|| foreign_function(symbol))
}

/// The shims of the Rust modules the process's programs import, by symbol (D12 of
/// `rust-packages`): entries looked up only after the runtime's tables miss, so that a program
/// that imports no Rust module never reads them. Each is leaked once registered: there are as
/// many as the items of the modules a process loads.
static FOREIGN_FUNCTIONS: std::sync::RwLock<Vec<&'static RuntimeFunction>> =
    std::sync::RwLock::new(Vec::new());

/// Whether any foreign entry was registered.
static ANY_FOREIGN_FUNCTION: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// An exported Rust function, as the backend calls it.
#[derive(Debug, Clone)]
pub struct ForeignFunction {
    /// Its shim's symbol, which its module's external names.
    pub symbol: String,
    /// The machine types of its parameters, the call's location last.
    pub parameters: Vec<RuntimeType>,
    pub result: Option<RuntimeType>,
    /// The shim's address in the loaded library; null until it is loaded, which a check never
    /// needs.
    pub address: *const u8,
}

/// Registers `functions`, replacing an earlier entry of the same symbol: what a Rust module's
/// externals are checked against and, once its library is loaded, linked to.
pub fn register_foreign_functions(functions: impl IntoIterator<Item = ForeignFunction>) {
    let mut registered = FOREIGN_FUNCTIONS
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    for function in functions {
        let entry: &'static RuntimeFunction = Box::leak(Box::new(RuntimeFunction {
            name: Box::leak(function.symbol.into_boxed_str()),
            address: prism_runtime::RuntimeAddress::new(function.address),
            parameters: Box::leak(function.parameters.into_boxed_slice()),
            result: function.result,
            never_returns: false,
            // A shim raises a panic as its last action, from a frame that holds nothing.
            raises: true,
        }));
        match registered.iter_mut().find(|known| known.name == entry.name) {
            // A check of a crate rebuilt while a program of its earlier library runs (a watch
            // session's reload) keeps the loaded shim of an unchanged signature: a library is
            // never replaced in place, and the reload links to what is loaded.
            Some(known)
                if entry.address.as_ptr().is_null()
                    && !known.address.as_ptr().is_null()
                    && known.parameters == entry.parameters
                    && known.result == entry.result => {}
            Some(known) => *known = entry,
            None => registered.push(entry),
        }
    }
    if !registered.is_empty() {
        ANY_FOREIGN_FUNCTION.store(true, std::sync::atomic::Ordering::Release);
    }
}

/// The registered shim `symbol`.
fn foreign_function(symbol: &str) -> Option<&'static RuntimeFunction> {
    // A process that registered none, every program without a Rust module, pays one load.
    if !ANY_FOREIGN_FUNCTION.load(std::sync::atomic::Ordering::Acquire) {
        return None;
    }
    FOREIGN_FUNCTIONS
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .iter()
        .find(|function| function.name == symbol)
        .copied()
}

/// The address of the loaded shim `symbol`, for the JIT's symbol lookup, which asks only for a
/// symbol no table of the runtime has.
pub(crate) fn foreign_address(symbol: &str) -> Option<*const u8> {
    foreign_function(symbol)
        .map(|function| function.address.as_ptr())
        .filter(|address| !address.is_null())
}

/// Every entry point the JIT resolves by symbol, from the three tables.
pub fn entry_points() -> impl Iterator<Item = &'static RuntimeFunction> {
    RUNTIME_FUNCTIONS
        .iter()
        .chain(COMPOSE_FUNCTIONS)
        .chain(UI_FUNCTIONS)
}

/// The machine signature of an external taking `parameters` and returning `result`, as the
/// runtime's table writes signatures: the parameter types, the result type and whether it
/// never returns. `None` for a type without a representation (a type parameter).
pub fn machine_signature(
    parameters: &[Type],
    result: &Type,
) -> Option<(Vec<RuntimeType>, Option<RuntimeType>, bool)> {
    let mut machine = Vec::new();
    let result_type = match representation(result, types::I64)? {
        Representation::Memory => {
            machine.push(RuntimeType::Pointer);
            None
        }
        Representation::Scalar(_) => Some(runtime_type(result)?),
        Representation::Empty => None,
    };
    for parameter in parameters {
        match representation(parameter, types::I64)? {
            Representation::Memory => machine.push(RuntimeType::Pointer),
            Representation::Scalar(_) => machine.push(runtime_type(parameter)?),
            Representation::Empty => {}
        }
    }
    Some((machine, result_type, *result == Type::Nothing))
}

/// The runtime type of a value of `ty` held in one machine value.
fn runtime_type(ty: &Type) -> Option<RuntimeType> {
    Some(match ty {
        Type::Byte => RuntimeType::I8,
        Type::Short => RuntimeType::I16,
        Type::Int => RuntimeType::I32,
        Type::Long => RuntimeType::I64,
        Type::Float => RuntimeType::F32,
        Type::Double => RuntimeType::F64,
        Type::Bool => RuntimeType::I8,
        Type::Char => RuntimeType::I32,
        // A word is passed as a 64-bit integer: it may be no address (D4 of `uniform-words`).
        ty if ty.is_word() => RuntimeType::I64,
        Type::Nullable(inner) if is_pointer(inner) => RuntimeType::Pointer,
        other if is_pointer(other) => RuntimeType::Pointer,
        _ => return None,
    })
}

/// The text of a machine signature in a diagnostic: `(i64, ptr) -> f64`, with `-> !` for a
/// function that never returns.
fn signature_text(parameters: &[RuntimeType], result: Option<RuntimeType>, never: bool) -> String {
    let name = |ty: &RuntimeType| match ty {
        RuntimeType::I8 => "i8",
        RuntimeType::I16 => "i16",
        RuntimeType::I32 => "i32",
        RuntimeType::I64 => "i64",
        RuntimeType::F32 => "f32",
        RuntimeType::F64 => "f64",
        RuntimeType::Pointer => "ptr",
    };
    let parameters: Vec<&str> = parameters.iter().map(name).collect();
    let result = match (result, never) {
        (_, true) => " -> !".to_string(),
        (Some(result), false) => format!(" -> {}", name(&result)),
        (None, false) => String::new(),
    };
    format!("({}){}", parameters.join(", "), result)
}

/// `E6005` for each external `file` declares that the runtime lacks or declares with another
/// machine signature.
pub fn check_externals(file: &MirFile) -> Vec<CodegenError> {
    file.externals.iter().filter_map(check_external).collect()
}

fn check_external(external: &ExternalDeclaration) -> Option<CodegenError> {
    let symbol = &external.path.name;
    let mismatch = |message: String, notes: Vec<String>| CodegenError {
        kind: CodegenErrorKind::ExternalMismatch,
        message,
        span: external.span,
        notes,
        help: Some(
            "declare the external with the parameter and result types of the runtime's entry point"
                .to_string(),
        ),
    };
    let Some(entry) = entry_point(symbol) else {
        return Some(mismatch(
            format!("the runtime has no entry point '{}'", symbol),
            vec![format!(
                "an external is named by the C symbol of a function of the runtime's table; '{}' is not one",
                symbol
            )],
        ));
    };
    // An external annotated `@TrackCaller` takes its call's location last (D6 of
    // `library-state`).
    let declared = machine_signature(&external.parameters, &external.result).map(
        |(mut parameters, result, never)| {
            if external.tracks_caller {
                parameters.push(RuntimeType::Pointer);
            }
            (parameters, result, never)
        },
    );
    let runtime = (entry.parameters.to_vec(), entry.result, entry.never_returns);
    if declared.as_ref() == Some(&runtime) {
        return None;
    }
    let declared_text = declared.map_or_else(
        || "a signature without a machine representation".to_string(),
        |(parameters, result, never)| signature_text(&parameters, result, never),
    );
    let runtime_text = signature_text(&runtime.0, runtime.1, runtime.2);
    Some(mismatch(
        format!(
            "the external '{}' does not match the runtime's entry point",
            symbol
        ),
        vec![
            format!("the runtime's '{}' is {}", symbol, runtime_text),
            format!("the declaration passes {}", declared_text),
        ],
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn machine_signatures_follow_the_prism_convention() {
        let string_result = machine_signature(&[Type::Int], &Type::String).unwrap();
        assert_eq!(
            string_result,
            (vec![RuntimeType::I32], Some(RuntimeType::Pointer), false)
        );
        let exit = machine_signature(&[Type::Int], &Type::Nothing).unwrap();
        assert_eq!(exit, (vec![RuntimeType::I32], None, true));
        let borrowed = Type::Reference {
            mutable: false,
            inner: Box::new(Type::String),
        };
        let print = machine_signature(&[borrowed], &Type::Unit).unwrap();
        assert_eq!(print, (vec![RuntimeType::Pointer], None, false));
        assert_eq!(
            machine_signature(&[Type::Bool, Type::Char, Type::Double], &Type::Int).unwrap(),
            (
                vec![RuntimeType::I8, RuntimeType::I32, RuntimeType::F64],
                Some(RuntimeType::I32),
                false
            )
        );
    }

    use crate::test_support::lower_files;

    const SYSTEM: &str = "package prism\n\
        public fun exitProcess(status: Int): Nothing = prism_rt_exit(status)\n\
        private external fun prism_rt_exit(status: Int): Nothing\n";

    /// code-generation: "A direct call of an external", and standard-library: "An external
    /// called from library code".
    #[test]
    fn a_direct_call_of_an_external() {
        let file = lower_files(&[("prism/system", SYSTEM)]).remove(0);
        assert!(check_externals(&file).is_empty());
        let clif = crate::dump_file(&file).expect("the unit compiles");
        let body = clif
            .split("\nfunction prism/")
            .find(|function| function.contains("exitProcess"))
            .expect("exitProcess has code");
        assert!(body.contains("prism_rt_exit"), "{}", body);
        assert!(!body.contains("call_indirect"), "a direct call: {}", body);
        assert!(
            body.contains("(i32)"),
            "status is passed as an i32: {}",
            body
        );
        // The external has no code, so no symbol and no slot.
        let symbols = crate::symbols::symbols_of(&file);
        assert!(!symbols
            .iter()
            .any(|symbol| symbol.contains("prism_rt_exit")));
    }

    /// standard-library: "A string result through an address".
    #[test]
    fn a_string_result_through_an_address() {
        let source = "package prism\n\
            public fun text(n: Int): String = prism_rt_int_to_string(n)\n\
            external fun prism_rt_int_to_string(value: Int): String\n";
        let file = lower_files(&[("prism/test", source)]).remove(0);
        assert!(check_externals(&file).is_empty(), "the declaration matches");
        let clif = crate::dump_file(&file).expect("the unit compiles");
        assert!(
            clif.contains("prism_rt_int_to_string") && !clif.contains("call_indirect"),
            "{}",
            clif
        );
        let entry = entry_point("prism_rt_int_to_string").unwrap();
        assert_eq!(entry.parameters, [RuntimeType::I32]);
        assert_eq!(entry.result, Some(RuntimeType::Pointer));
    }

    /// code-generation: "An external with the wrong signature".
    #[test]
    fn an_external_with_the_wrong_signature() {
        let source = "package prism\nexternal fun prism_rt_print_int(value: Double): Unit\n";
        let file = lower_files(&[("prism/test", source)]).remove(0);
        let errors = crate::check_file(&file).expect_err("the signature differs");
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].code(), "E6005");
        let notes = errors[0].notes.join("\n");
        assert!(
            notes.contains("(i64)") && notes.contains("(f64)"),
            "{}",
            notes
        );
        assert_eq!(errors[0].span.line, 2, "at the declaration");
    }

    /// code-generation: "An unknown external symbol".
    #[test]
    fn an_unknown_external_symbol() {
        let source = "package prism\nexternal fun prism_rt_missing(): Int\n";
        let file = lower_files(&[("prism/test", source)]).remove(0);
        let errors = crate::check_file(&file).expect_err("the runtime lacks it");
        assert_eq!(errors[0].code(), "E6005");
        assert!(
            errors[0]
                .message
                .contains("no entry point 'prism_rt_missing'"),
            "{}",
            errors[0].message
        );
    }

    #[test]
    fn the_exit_entry_point_matches_its_declaration() {
        let entry = entry_point("prism_rt_exit").unwrap();
        assert_eq!(
            machine_signature(&[Type::Int], &Type::Nothing).unwrap(),
            (entry.parameters.to_vec(), entry.result, entry.never_returns)
        );
        assert!(entry_point("prism_rt_missing").is_none());
    }
}
