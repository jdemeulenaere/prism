//! The intrinsic catalog (D6 of `standard-library`): every function and property the compiler
//! provides to the bundled library, by declaration path, with the built-in its calls lower to
//! and the canonical text of the declaration the library must give it.
//!
//! A library file's `intrinsic` declaration is checked against its entry: an unknown path or a
//! different signature is `E4029` (`InvalidLibraryDeclaration`). So the declaration, the code
//! that types its calls and the code that lowers them cannot drift apart. Calls of a
//! signature-typed intrinsic are checked as calls of its declaration; a rule-typed one is typed
//! by its own checker, selected by its built-in, because its behavior needs a feature Prism
//! lacks (overloading, arguments of different types, traits).

use prism_ast::decl::{ExtensionPropertyDecl, FunctionDecl};
use prism_ast::types::{Type, TypeKind};
use prism_typed_tree::BuiltinFunction;

/// One intrinsic the compiler provides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Intrinsic {
    /// The library module declaring it (`prism/core`).
    pub module: &'static str,
    /// The receiver type constructor of an intrinsic extension (`Int`, `List`), `None` for a
    /// plain function.
    pub receiver: Option<&'static str>,
    pub name: &'static str,
    pub builtin: BuiltinFunction,
    /// The declaration as [`declaration_text`] renders it: visibility, modifiers, signature,
    /// and no default value.
    pub signature: &'static str,
    /// Whether calls are typed by a rule rather than by the declared signature.
    pub rule_typed: bool,
}

/// The file of `print` and `println`.
const CORE: &str = "prism/core";
/// The member file of the number types, `Bool`, `Char`, `String` and `Any`.
const PRIMITIVES: &str = "prism/core/primitives";
/// The member file of the number conversions and character codes (D16 of `numeric-tower`).
const CONVERSIONS: &str = "prism/core/conversions";
/// The member file of the bit functions (D16 of `numeric-tower`).
const BITS: &str = "prism/core/bits";
/// The member file of `List<T>`.
const LIST: &str = "prism/collections/list";
const EQUALITY: &str = "prism/core/equality";
const REMEMBER: &str = "prism/compose/runtime/remember";
const KEY: &str = "prism/compose/runtime/key";
const OBSERVER: &str = "prism/compose/runtime/observer";
const CURRENT_COMPOSER: &str = "prism/compose/runtime/current_composer";
/// The file of the runtime's arrays, internal to the library (D3 of `kotlin-collections`).
const ARRAY: &str = "prism/collections/array";

/// The member files of Kotlin's collection interfaces (D2 of `kotlin-collections`).
const ITERATOR: &str = "prism/collections/iterator";
const ITERABLE: &str = "prism/collections/iterable";
const COLLECTION: &str = "prism/collections/collection";
const SET: &str = "prism/collections/set";
const MAPS: &str = "prism/collections/maps";

/// The member modules (D3 of `core-library-in-prism`, D5 of `explicit-file-imports`): every
/// extension one declares on a built-in type, intrinsic or written in Prism, is a member of
/// that type. `prism_library::MEMBER_MODULES` lists the same files, which `library_tests.rs`
/// checks.
pub const MEMBER_MODULES: &[&str] = &[
    PRIMITIVES,
    CONVERSIONS,
    BITS,
    LIST,
    ITERATOR,
    ITERABLE,
    COLLECTION,
    SET,
    MAPS,
];

/// The member modules whose exported names are in scope in every workspace file without an
/// import, below the file's own names and its imports' (D-021, the user's decision of
/// 2026-11-17): the six declaration files of Kotlin's twelve collection interfaces
/// (`Iterator`, `MutableIterator`, `Iterable`, `MutableIterable`, `Collection`,
/// `MutableCollection`, `List`, `MutableList`, `Set`, `MutableSet`, `Map`, `MutableMap`).
/// Nothing else of the library is in scope without an import.
pub const NAME_MODULES: &[&str] = prism_typed_tree::types::BUILT_IN_NAME_MODULES;

const fn entry(
    module: &'static str,
    receiver: Option<&'static str>,
    name: &'static str,
    builtin: BuiltinFunction,
    signature: &'static str,
    rule_typed: bool,
) -> Intrinsic {
    Intrinsic {
        module,
        receiver,
        name,
        builtin,
        signature,
        rule_typed,
    }
}

/// Every intrinsic, in the order of the library's declarations.
pub const CATALOG: &[Intrinsic] = &[
    // `/prism/core`: `print` and `println` take any argument with a text form (D9), and
    // `println` also none, until traits and overloading exist.
    entry(
        CORE,
        None,
        "print",
        BuiltinFunction::Print,
        "public intrinsic fun <T> print(value: &T): Unit",
        true,
    ),
    entry(
        CORE,
        None,
        "println",
        BuiltinFunction::PrintLine,
        "public intrinsic fun <T> println(value: &T): Unit",
        true,
    ),
    // The number conversions and character codes of `/prism/core/conversions` (D4 and D8 of
    // `numeric-tower`), each one built-in whose source and target are its argument's and its
    // node's types.
    entry(
        CONVERSIONS,
        Some("Byte"),
        "toByte",
        BuiltinFunction::ConvertNumber,
        "public intrinsic fun Byte.toByte(): Byte",
        false,
    ),
    entry(
        CONVERSIONS,
        Some("Byte"),
        "toShort",
        BuiltinFunction::ConvertNumber,
        "public intrinsic fun Byte.toShort(): Short",
        false,
    ),
    entry(
        CONVERSIONS,
        Some("Byte"),
        "toInt",
        BuiltinFunction::ConvertNumber,
        "public intrinsic fun Byte.toInt(): Int",
        false,
    ),
    entry(
        CONVERSIONS,
        Some("Byte"),
        "toLong",
        BuiltinFunction::ConvertNumber,
        "public intrinsic fun Byte.toLong(): Long",
        false,
    ),
    entry(
        CONVERSIONS,
        Some("Byte"),
        "toFloat",
        BuiltinFunction::ConvertNumber,
        "public intrinsic fun Byte.toFloat(): Float",
        false,
    ),
    entry(
        CONVERSIONS,
        Some("Byte"),
        "toDouble",
        BuiltinFunction::ConvertNumber,
        "public intrinsic fun Byte.toDouble(): Double",
        false,
    ),
    entry(
        CONVERSIONS,
        Some("Short"),
        "toByte",
        BuiltinFunction::ConvertNumber,
        "public intrinsic fun Short.toByte(): Byte",
        false,
    ),
    entry(
        CONVERSIONS,
        Some("Short"),
        "toShort",
        BuiltinFunction::ConvertNumber,
        "public intrinsic fun Short.toShort(): Short",
        false,
    ),
    entry(
        CONVERSIONS,
        Some("Short"),
        "toInt",
        BuiltinFunction::ConvertNumber,
        "public intrinsic fun Short.toInt(): Int",
        false,
    ),
    entry(
        CONVERSIONS,
        Some("Short"),
        "toLong",
        BuiltinFunction::ConvertNumber,
        "public intrinsic fun Short.toLong(): Long",
        false,
    ),
    entry(
        CONVERSIONS,
        Some("Short"),
        "toFloat",
        BuiltinFunction::ConvertNumber,
        "public intrinsic fun Short.toFloat(): Float",
        false,
    ),
    entry(
        CONVERSIONS,
        Some("Short"),
        "toDouble",
        BuiltinFunction::ConvertNumber,
        "public intrinsic fun Short.toDouble(): Double",
        false,
    ),
    entry(
        CONVERSIONS,
        Some("Int"),
        "toByte",
        BuiltinFunction::ConvertNumber,
        "public intrinsic fun Int.toByte(): Byte",
        false,
    ),
    entry(
        CONVERSIONS,
        Some("Int"),
        "toShort",
        BuiltinFunction::ConvertNumber,
        "public intrinsic fun Int.toShort(): Short",
        false,
    ),
    entry(
        CONVERSIONS,
        Some("Int"),
        "toInt",
        BuiltinFunction::ConvertNumber,
        "public intrinsic fun Int.toInt(): Int",
        false,
    ),
    entry(
        CONVERSIONS,
        Some("Int"),
        "toLong",
        BuiltinFunction::ConvertNumber,
        "public intrinsic fun Int.toLong(): Long",
        false,
    ),
    entry(
        CONVERSIONS,
        Some("Int"),
        "toFloat",
        BuiltinFunction::ConvertNumber,
        "public intrinsic fun Int.toFloat(): Float",
        false,
    ),
    entry(
        CONVERSIONS,
        Some("Int"),
        "toDouble",
        BuiltinFunction::ConvertNumber,
        "public intrinsic fun Int.toDouble(): Double",
        false,
    ),
    entry(
        CONVERSIONS,
        Some("Long"),
        "toByte",
        BuiltinFunction::ConvertNumber,
        "public intrinsic fun Long.toByte(): Byte",
        false,
    ),
    entry(
        CONVERSIONS,
        Some("Long"),
        "toShort",
        BuiltinFunction::ConvertNumber,
        "public intrinsic fun Long.toShort(): Short",
        false,
    ),
    entry(
        CONVERSIONS,
        Some("Long"),
        "toInt",
        BuiltinFunction::ConvertNumber,
        "public intrinsic fun Long.toInt(): Int",
        false,
    ),
    entry(
        CONVERSIONS,
        Some("Long"),
        "toLong",
        BuiltinFunction::ConvertNumber,
        "public intrinsic fun Long.toLong(): Long",
        false,
    ),
    entry(
        CONVERSIONS,
        Some("Long"),
        "toFloat",
        BuiltinFunction::ConvertNumber,
        "public intrinsic fun Long.toFloat(): Float",
        false,
    ),
    entry(
        CONVERSIONS,
        Some("Long"),
        "toDouble",
        BuiltinFunction::ConvertNumber,
        "public intrinsic fun Long.toDouble(): Double",
        false,
    ),
    entry(
        CONVERSIONS,
        Some("Float"),
        "toInt",
        BuiltinFunction::ConvertNumber,
        "public intrinsic fun Float.toInt(): Int",
        false,
    ),
    entry(
        CONVERSIONS,
        Some("Float"),
        "toLong",
        BuiltinFunction::ConvertNumber,
        "public intrinsic fun Float.toLong(): Long",
        false,
    ),
    entry(
        CONVERSIONS,
        Some("Float"),
        "toFloat",
        BuiltinFunction::ConvertNumber,
        "public intrinsic fun Float.toFloat(): Float",
        false,
    ),
    entry(
        CONVERSIONS,
        Some("Float"),
        "toDouble",
        BuiltinFunction::ConvertNumber,
        "public intrinsic fun Float.toDouble(): Double",
        false,
    ),
    entry(
        CONVERSIONS,
        Some("Double"),
        "toInt",
        BuiltinFunction::ConvertNumber,
        "public intrinsic fun Double.toInt(): Int",
        false,
    ),
    entry(
        CONVERSIONS,
        Some("Double"),
        "toLong",
        BuiltinFunction::ConvertNumber,
        "public intrinsic fun Double.toLong(): Long",
        false,
    ),
    entry(
        CONVERSIONS,
        Some("Double"),
        "toFloat",
        BuiltinFunction::ConvertNumber,
        "public intrinsic fun Double.toFloat(): Float",
        false,
    ),
    entry(
        CONVERSIONS,
        Some("Double"),
        "toDouble",
        BuiltinFunction::ConvertNumber,
        "public intrinsic fun Double.toDouble(): Double",
        false,
    ),
    entry(
        CONVERSIONS,
        Some("Int"),
        "toChar",
        BuiltinFunction::ConvertNumber,
        "public intrinsic fun Int.toChar(): Char",
        false,
    ),
    entry(
        CONVERSIONS,
        Some("Char"),
        "code",
        BuiltinFunction::ConvertNumber,
        "public intrinsic val Char.code: Int",
        false,
    ),
    // The bit functions of `/prism/core/bits` (D7 of `numeric-tower`), each lowered to one
    // bit operator.
    entry(
        BITS,
        Some("Int"),
        "shl",
        BuiltinFunction::ShiftLeft,
        "public intrinsic fun Int.shl(bitCount: Int): Int",
        false,
    ),
    entry(
        BITS,
        Some("Int"),
        "shr",
        BuiltinFunction::ShiftRight,
        "public intrinsic fun Int.shr(bitCount: Int): Int",
        false,
    ),
    entry(
        BITS,
        Some("Int"),
        "ushr",
        BuiltinFunction::UnsignedShiftRight,
        "public intrinsic fun Int.ushr(bitCount: Int): Int",
        false,
    ),
    entry(
        BITS,
        Some("Int"),
        "and",
        BuiltinFunction::BitAnd,
        "public intrinsic fun Int.and(other: Int): Int",
        false,
    ),
    entry(
        BITS,
        Some("Int"),
        "or",
        BuiltinFunction::BitOr,
        "public intrinsic fun Int.or(other: Int): Int",
        false,
    ),
    entry(
        BITS,
        Some("Int"),
        "xor",
        BuiltinFunction::BitXor,
        "public intrinsic fun Int.xor(other: Int): Int",
        false,
    ),
    entry(
        BITS,
        Some("Int"),
        "inv",
        BuiltinFunction::BitInvert,
        "public intrinsic fun Int.inv(): Int",
        false,
    ),
    entry(
        BITS,
        Some("Long"),
        "shl",
        BuiltinFunction::ShiftLeft,
        "public intrinsic fun Long.shl(bitCount: Int): Long",
        false,
    ),
    entry(
        BITS,
        Some("Long"),
        "shr",
        BuiltinFunction::ShiftRight,
        "public intrinsic fun Long.shr(bitCount: Int): Long",
        false,
    ),
    entry(
        BITS,
        Some("Long"),
        "ushr",
        BuiltinFunction::UnsignedShiftRight,
        "public intrinsic fun Long.ushr(bitCount: Int): Long",
        false,
    ),
    entry(
        BITS,
        Some("Long"),
        "and",
        BuiltinFunction::BitAnd,
        "public intrinsic fun Long.and(other: Long): Long",
        false,
    ),
    entry(
        BITS,
        Some("Long"),
        "or",
        BuiltinFunction::BitOr,
        "public intrinsic fun Long.or(other: Long): Long",
        false,
    ),
    entry(
        BITS,
        Some("Long"),
        "xor",
        BuiltinFunction::BitXor,
        "public intrinsic fun Long.xor(other: Long): Long",
        false,
    ),
    entry(
        BITS,
        Some("Long"),
        "inv",
        BuiltinFunction::BitInvert,
        "public intrinsic fun Long.inv(): Long",
        false,
    ),
    entry(
        BITS,
        Some("Boolean"),
        "and",
        BuiltinFunction::BitAnd,
        "public intrinsic fun Boolean.and(other: Boolean): Boolean",
        false,
    ),
    entry(
        BITS,
        Some("Boolean"),
        "or",
        BuiltinFunction::BitOr,
        "public intrinsic fun Boolean.or(other: Boolean): Boolean",
        false,
    ),
    entry(
        BITS,
        Some("Boolean"),
        "xor",
        BuiltinFunction::BitXor,
        "public intrinsic fun Boolean.xor(other: Boolean): Boolean",
        false,
    ),
    // Equality through a type parameter, until traits exist (D5 of `library-state`).
    entry(
        EQUALITY,
        None,
        "structurallyEqual",
        BuiltinFunction::StructurallyEqual,
        "public intrinsic fun <T> structurallyEqual(a: &T, b: &T): Boolean",
        false,
    ),
    entry(
        PRIMITIVES,
        Some("String"),
        "length",
        BuiltinFunction::StringLength,
        "public intrinsic val String.length: Int",
        false,
    ),
    entry(
        LIST,
        Some("List"),
        "size",
        BuiltinFunction::ListSize,
        "public intrinsic val <T> List<T>.size: Int",
        false,
    ),
    // `contains` and `indexOf` also need `==` on the element type at each call, until traits.
    entry(
        LIST,
        Some("List"),
        "contains",
        BuiltinFunction::ListContains,
        "public intrinsic operator fun <T> List<T>.contains(element: &T): Boolean",
        true,
    ),
    entry(
        LIST,
        Some("List"),
        "indexOf",
        BuiltinFunction::ListIndexOf,
        "public intrinsic fun <T> List<T>.indexOf(element: &T): Int",
        true,
    ),
    entry(
        LIST,
        Some("List"),
        "add",
        BuiltinFunction::ListAdd,
        "public intrinsic mut fun <T> List<T>.add(element: T): Unit",
        false,
    ),
    entry(
        LIST,
        Some("List"),
        "insert",
        BuiltinFunction::ListInsert,
        "public intrinsic mut fun <T> List<T>.insert(index: Int, element: T): Unit",
        false,
    ),
    entry(
        LIST,
        Some("List"),
        "removeAt",
        BuiltinFunction::ListRemoveAt,
        "public intrinsic mut fun <T> List<T>.removeAt(index: Int): T",
        false,
    ),
    entry(
        LIST,
        Some("List"),
        "removeLast",
        BuiltinFunction::ListRemoveLast,
        "public intrinsic mut fun <T> List<T>.removeLast(): T",
        false,
    ),
    entry(
        LIST,
        Some("List"),
        "reverse",
        BuiltinFunction::ListReverse,
        "public intrinsic mut fun <T> List<T>.reverse(): Unit",
        false,
    ),
    entry(
        LIST,
        Some("List"),
        "clear",
        BuiltinFunction::ListClear,
        "public intrinsic mut fun <T> List<T>.clear(): Unit",
        false,
    ),
    // The compose runtime's files (D15 of `compose-transform`, D11 of `compose-library-in-prism`):
    // the compose transform lowers every call to the compose runtime's protocol. `remember`
    // also takes up to three keys before its calculation.
    entry(
        REMEMBER,
        None,
        "remember",
        BuiltinFunction::Remember,
        "public intrinsic compose fun <T> remember(calculation: () -> T): T",
        true,
    ),
    entry(
        KEY,
        None,
        "key",
        BuiltinFunction::Key,
        "public intrinsic compose fun key(value: Int, content: @Composable () -> Unit): Unit",
        false,
    ),
    // A replaced value kept for the compositions that read it (D13 of `library-state`): the
    // composition protocol, as `remember` is.
    entry(
        OBSERVER,
        None,
        "keepForReaders",
        BuiltinFunction::KeepForReaders,
        "public intrinsic fun <T> keepForReaders(value: T, record: Long): Unit",
        false,
    ),
    // The composer of the running body, Compose's `currentComposer`: the one composer-access
    // primitive (D3 of `compose-library-in-prism`).
    entry(
        CURRENT_COMPOSER,
        None,
        "currentComposer",
        BuiltinFunction::CurrentComposer,
        "public intrinsic compose fun currentComposer(): Long",
        false,
    ),
    // The runtime's arrays (D3 of `kotlin-collections`), internal to the library.
    entry(
        ARRAY,
        Some("WordArray"),
        "size",
        BuiltinFunction::ArraySize,
        "internal intrinsic val WordArray.size: Int",
        false,
    ),
    entry(
        ARRAY,
        Some("WordArray"),
        "get",
        BuiltinFunction::ArrayGet,
        "internal intrinsic fun WordArray.get(index: Int): Any?",
        false,
    ),
    entry(
        ARRAY,
        Some("WordArray"),
        "set",
        BuiltinFunction::ArraySet,
        "internal intrinsic fun WordArray.set(index: Int, element: Any?): Unit",
        false,
    ),
    entry(
        ARRAY,
        None,
        "WordArray",
        BuiltinFunction::ArrayNew,
        "internal intrinsic fun WordArray(size: Int): WordArray",
        false,
    ),
    entry(
        ARRAY,
        Some("WordArray"),
        "copyOf",
        BuiltinFunction::ArrayCopyOf,
        "internal intrinsic fun WordArray.copyOf(newSize: Int): WordArray",
        false,
    ),
    entry(
        ARRAY,
        Some("WordArray"),
        "copyInto",
        BuiltinFunction::ArrayCopyInto,
        "internal intrinsic fun WordArray.copyInto(destination: WordArray, destinationOffset: Int, startIndex: Int, endIndex: Int): Unit",
        false,
    ),
    entry(
        ARRAY,
        Some("WordArray"),
        "fill",
        BuiltinFunction::ArrayFill,
        "internal intrinsic fun WordArray.fill(element: Any?, fromIndex: Int, toIndex: Int): Unit",
        false,
    ),
    entry(
        ARRAY,
        Some("IntArray"),
        "size",
        BuiltinFunction::ArraySize,
        "internal intrinsic val IntArray.size: Int",
        false,
    ),
    entry(
        ARRAY,
        Some("IntArray"),
        "get",
        BuiltinFunction::ArrayGet,
        "internal intrinsic fun IntArray.get(index: Int): Int",
        false,
    ),
    entry(
        ARRAY,
        Some("IntArray"),
        "set",
        BuiltinFunction::ArraySet,
        "internal intrinsic fun IntArray.set(index: Int, element: Int): Unit",
        false,
    ),
    entry(
        ARRAY,
        None,
        "IntArray",
        BuiltinFunction::ArrayNew,
        "internal intrinsic fun IntArray(size: Int): IntArray",
        false,
    ),
    entry(
        ARRAY,
        Some("IntArray"),
        "copyOf",
        BuiltinFunction::ArrayCopyOf,
        "internal intrinsic fun IntArray.copyOf(newSize: Int): IntArray",
        false,
    ),
    entry(
        ARRAY,
        Some("IntArray"),
        "copyInto",
        BuiltinFunction::ArrayCopyInto,
        "internal intrinsic fun IntArray.copyInto(destination: IntArray, destinationOffset: Int, startIndex: Int, endIndex: Int): Unit",
        false,
    ),
    entry(
        ARRAY,
        Some("IntArray"),
        "fill",
        BuiltinFunction::ArrayFill,
        "internal intrinsic fun IntArray.fill(element: Int, fromIndex: Int, toIndex: Int): Unit",
        false,
    ),
];

/// The intrinsic of `module` named `name`, on the receiver type constructor `receiver` for an
/// extension. A linear search over a few dozen entries, done once per intrinsic declaration
/// and per ingested intrinsic symbol.
pub fn lookup(module: &str, receiver: Option<&str>, name: &str) -> Option<&'static Intrinsic> {
    CATALOG
        .iter()
        .find(|entry| entry.module == module && entry.receiver == receiver && entry.name == name)
}

/// The type constructor of a written receiver type: its name, without type arguments, with
/// `Float` spelled `Double`, the name the catalog uses.
pub fn constructor_name(ty: &Type) -> Option<&str> {
    match &ty.kind {
        TypeKind::Named { name, .. } => Some(prism_ast::canonical_type_name(name)),
        _ => None,
    }
}

/// The type parameter list of a declaration, `<T, R : Copy> ` with a trailing space, or
/// nothing.
fn type_parameter_text(parameters: &[prism_ast::decl::TypeParameter]) -> String {
    if parameters.is_empty() {
        return String::new();
    }
    let parameters: Vec<String> = parameters
        .iter()
        .map(|p| match p.bound {
            Some(bound) => format!("{} : {}", p.name, bound.as_str()),
            None => p.name.clone(),
        })
        .collect();
    format!("<{}> ", parameters.join(", "))
}

/// The canonical text of an intrinsic or external function declaration, as `prism abi` shows
/// it and the catalog records it: visibility, modifiers, type parameters, receiver, name,
/// parameters without defaults, and the result (`Unit` when none is written).
pub fn declaration_text(f: &FunctionDecl) -> String {
    let mut text = format!("{} ", f.visibility);
    if let Some(library) = f.library {
        text.push_str(library.kind.as_str());
        text.push(' ');
    }
    if f.is_operator {
        text.push_str("operator ");
    }
    if f.is_compose {
        text.push_str("compose ");
    }
    if let Some(receiver) = &f.receiver {
        if !receiver.mode.as_str().is_empty() {
            text.push_str(receiver.mode.as_str());
            text.push(' ');
        }
    }
    text.push_str("fun ");
    text.push_str(&type_parameter_text(&f.type_parameters));
    if let Some(receiver) = &f.receiver {
        text.push_str(&format!("{}.", receiver.ty));
    }
    let parameters: Vec<String> = f
        .params
        .iter()
        .map(|p| {
            // A vararg is compared with the catalog like the rest of the signature (D9 of
            // `vararg`).
            let modifier = if p.is_vararg { "vararg " } else { "" };
            format!("{}{}: {}{}", modifier, p.name, p.kind, p.ty)
        })
        .collect();
    let result = f
        .return_type
        .as_ref()
        .map_or_else(|| "Unit".to_string(), ToString::to_string);
    text.push_str(&format!(
        "{}({}): {}",
        f.name,
        parameters.join(", "),
        result
    ));
    text
}

/// The canonical text of an intrinsic extension property declaration.
pub fn property_text(p: &ExtensionPropertyDecl) -> String {
    format!(
        "{} intrinsic {} {}{}.{}: {}",
        p.visibility,
        p.keyword(),
        type_parameter_text(&p.type_parameters),
        p.receiver,
        p.name,
        p.ty
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_entry_is_found_by_its_path_and_paths_are_distinct() {
        for entry in CATALOG {
            assert_eq!(
                lookup(entry.module, entry.receiver, entry.name),
                Some(entry),
                "{}",
                entry.signature
            );
        }
    }

    #[test]
    fn list_member_entries_match_the_built_in_signatures() {
        for builtin in BuiltinFunction::LIST_MEMBERS {
            let entry = lookup(LIST, Some("List"), builtin.name()).expect("an entry");
            assert_eq!(entry.builtin, builtin);
            let signature = builtin.list_member_signature().expect("a list member");
            let mode = match signature.mode.as_str() {
                "" => String::new(),
                mode => format!("{} ", mode),
            };
            let parameters: Vec<String> = signature
                .parameters
                .iter()
                .map(|(name, ty)| format!("{}: {}", name, ty))
                .collect();
            let expected = match builtin {
                BuiltinFunction::ListSize => format!(
                    "public intrinsic val <T> List<T>.{}: {}",
                    builtin.name(),
                    signature.result
                ),
                // `contains` serves `in` (D8 of `operator-conventions`).
                BuiltinFunction::ListContains => format!(
                    "public intrinsic operator {}fun <T> List<T>.{}({}): {}",
                    mode,
                    builtin.name(),
                    parameters.join(", "),
                    signature.result
                ),
                _ => format!(
                    "public intrinsic {}fun <T> List<T>.{}({}): {}",
                    mode,
                    builtin.name(),
                    parameters.join(", "),
                    signature.result
                ),
            };
            assert_eq!(entry.signature, expected);
        }
    }
}
