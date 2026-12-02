//! Symbols of generated functions and data, derived from declaration paths alone (D5 of
//! `codegen-core`).
//!
//! | Body | Symbol |
//! |---|---|
//! | function `name` of module `m` | `m::name` |
//! | extension `name` on receiver `R` of module `m` | `m::R.name`, `R` as the ABI writes it |
//! | extension `name` on `R` with context `C` | `m::R.name#context(C)`, `C` written as `R` is |
//! | function or extension whose name is overloaded | `m::name(P1, vararg E)`, `m::R.name(P1)`, the parameter types written as instances write type arguments |
//! | generator of the default of parameter `p` | `<function symbol>#default(p)` |
//! | initializer and accessor of top-level `val` `name` | `m::name#init`, `m::name#get` |
//! | instance of a generic function or extension for type arguments `A, B` | `<symbol><A, B>` |
//! | instance of a default generator | `<instance symbol>#default(p)` |
//! | closure `i` of a body | `<parent symbol>#closure<i>` |
//! | descriptor of a closure | `<closure symbol>#descriptor` |
//! | slot of any of these functions in the function table | `<symbol>#slot` |
//! | storage of top-level `val` `name` | `m::name#storage`, `m::name#state` |
//!
//! A closure is named after the body it is lowered in and its index there, so a closure of an
//! instance after the instance (`main::apply<Int>#closure0`, D4 and D11 of `closures`). An
//! instance's type arguments are written as glue names types: every struct and enum qualified by
//! its module (`lib/box::keep<lib/user::User>`, D4 of `monomorphization`).

use crate::glue::qualified_name;
use prism_mir::{Body, BodyOwner, Callee, MirFile};
use prism_typed_tree::ArenaId;
use prism_typed_tree::{DeclarationPath, Type};

/// The symbol of the function or extension `path`.
pub fn function_symbol(path: &DeclarationPath) -> String {
    match &path.receiver {
        Some(receiver) => format!(
            "{}::{}.{}{}{}",
            path.module,
            receiver.receiver_constructor(),
            path.name,
            path.signature_suffix(qualified_name),
            path.context_suffix(Type::receiver_constructor)
        ),
        None if path.signature.is_none() => format!("{}::{}", path.module, path.name),
        None => format!(
            "{}::{}{}",
            path.module,
            path.name,
            path.signature_suffix(qualified_name)
        ),
    }
}

/// The symbol of the instance of the generic function or extension `path` for
/// `type_arguments`, or the function's own symbol when there are none.
pub fn instance_symbol(path: &DeclarationPath, type_arguments: &[Type]) -> String {
    let symbol = function_symbol(path);
    if type_arguments.is_empty() {
        return symbol;
    }
    let arguments: Vec<String> = type_arguments.iter().map(qualified_name).collect();
    format!("{}<{}>", symbol, arguments.join(", "))
}

/// The symbol of the generator of the default value of the parameter `parameter` of `function`.
pub fn default_symbol(function: &DeclarationPath, parameter: &str) -> String {
    default_instance_symbol(function, &[], parameter)
}

/// The symbol of the instance for `type_arguments` of the generator of the default value of the
/// parameter `parameter` of `function`.
pub fn default_instance_symbol(
    function: &DeclarationPath,
    type_arguments: &[Type],
    parameter: &str,
) -> String {
    format!(
        "{}#default({})",
        instance_symbol(function, type_arguments),
        parameter
    )
}

/// The symbol of the initializer of the top-level `val` `path`, its MIR body.
pub fn initializer_symbol(path: &DeclarationPath) -> String {
    format!("{}#init", function_symbol(path))
}

/// The symbol of the accessor of the top-level `val` `path`, which initializes it on its first
/// call and returns its address (D18).
pub fn accessor_symbol(path: &DeclarationPath) -> String {
    format!("{}#get", function_symbol(path))
}

/// The symbol of the storage of the top-level `val` `path`.
pub fn storage_symbol(path: &DeclarationPath) -> String {
    format!("{}#storage", function_symbol(path))
}

/// The symbol of the initialization state byte of the top-level `val` `path`.
pub fn state_symbol(path: &DeclarationPath) -> String {
    format!("{}#state", function_symbol(path))
}

/// The symbol of the slot of the function table that holds the address of `symbol` (D4).
pub fn slot_symbol(symbol: &str) -> String {
    format!("{}#slot", symbol)
}

/// The drop function of a closure's allocated environment, which its descriptor names (D8 of
/// `escaping-closures`): `<closure symbol>#drop-environment`.
pub fn environment_drop_symbol(closure_symbol: &str) -> String {
    format!("{}#drop-environment", closure_symbol)
}

/// The symbol of the descriptor of the closure whose code is `closure_symbol` (D3 of
/// `closures`): static data holding the address of the closure's slot and its environment's
/// drop entry.
pub fn descriptor_symbol(closure_symbol: &str) -> String {
    format!("{}#descriptor", closure_symbol)
}

/// The function symbol a slot symbol stands for, if `name` is one.
pub fn slot_owner(name: &str) -> Option<&str> {
    name.strip_suffix("#slot")
}

/// The symbol of `body` of `file`, an instance's with its type arguments.
pub fn symbol_of(body: &Body, file: &MirFile) -> String {
    match &body.owner {
        BodyOwner::Function(path) => instance_symbol(path, &body.type_arguments),
        BodyOwner::Value(path) => initializer_symbol(path),
        BodyOwner::Default { function, name, .. } => {
            default_instance_symbol(function, &body.type_arguments, name)
        }
        BodyOwner::Closure { parent, index } => {
            format!(
                "{}#closure{}",
                symbol_of(&file.bodies[*parent], file),
                index
            )
        }
        // Named by what they belong to, so inserting a closure never shifts them (D19 of
        // `compose-transform`).
        BodyOwner::Restart { function } => {
            format!("{}#restart", symbol_of(&file.bodies[*function], file))
        }
        BodyOwner::Try { parent, index } => {
            format!("{}#try{}", symbol_of(&file.bodies[*parent], file), index)
        }
        BodyOwner::FunctionAdapter { name } => format!("{}#fn-adapter({})", file.module, name),
    }
}

/// The symbol of every body of `file`, indexed by its id. Each symbol is built once, a
/// closure's by extending its parent's, so naming every body of closures nested `d` deep costs
/// the length of their symbols, where calling [`symbol_of`] for each would rebuild every
/// parent's symbol again for each of its closures.
pub fn symbols_of(file: &MirFile) -> Vec<String> {
    let mut symbols: Vec<Option<String>> = vec![None; file.bodies.len()];
    for (id, _) in file.bodies.iter() {
        // The bodies from `id` up to the first whose symbol is known or that is no closure,
        // named outermost first.
        let mut chain = vec![id];
        while let Some(parent) =
            prism_mir::record::parent_of(&file.bodies[*chain.last().unwrap()].owner)
        {
            if symbols[parent.index()].is_some() {
                break;
            }
            chain.push(parent);
        }
        for body_id in chain.into_iter().rev() {
            if symbols[body_id.index()].is_some() {
                continue;
            }
            let body = &file.bodies[body_id];
            let parent_symbol = |parent: &prism_mir::BodyId| {
                symbols[parent.index()]
                    .as_deref()
                    .expect("a parent is named before its closures")
                    .to_string()
            };
            let symbol = match &body.owner {
                BodyOwner::Closure { parent, index } => {
                    format!("{}#closure{}", parent_symbol(parent), index)
                }
                BodyOwner::Restart { function } => format!("{}#restart", parent_symbol(function)),
                BodyOwner::Try { parent, index } => {
                    format!("{}#try{}", parent_symbol(parent), index)
                }
                _ => symbol_of(body, file),
            };
            symbols[body_id.index()] = Some(symbol);
        }
    }
    symbols
        .into_iter()
        .map(|symbol| symbol.expect("every body is named"))
        .collect()
}

/// The symbol a call of `callee` with `type_arguments` calls through its slot, an instance's for
/// a generic callee: `None` for a built-in, which is not a generated function, for an external,
/// which is called by its C symbol and has no slot (D5 of `standard-library`), and for a
/// function value.
pub fn callee_symbol(callee: &Callee, type_arguments: &[Type]) -> Option<String> {
    match callee {
        Callee::Function(path) => Some(instance_symbol(path, type_arguments)),
        // The member the checker resolved, which the dispatched call may reach (D9 of
        // `interfaces-and-inheritance`): for dumps and contracts.
        Callee::Dispatched(dispatch) => Some(function_symbol(&dispatch.member)),
        Callee::Default { function, name, .. } => {
            Some(default_instance_symbol(function, type_arguments, name))
        }
        Callee::Builtin(_) | Callee::External(_) | Callee::Value(..) | Callee::Composer(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{lower_files, lower_source};
    use prism_mir::TerminatorKind;

    fn symbols(file: &MirFile) -> Vec<String> {
        file.bodies
            .iter()
            .map(|(_, body)| symbol_of(body, file))
            .collect()
    }

    /// D19 of `compose-transform`: a restart function is named after the body it belongs to,
    /// an instance's after the instance.
    #[test]
    fn restart_symbols() {
        let mut file = lower_source("fun <T> show(x: T) {}\nfun main() {}\n");
        let show = prism_mir::BodyId(0);
        let mut restart = file.bodies[show].clone();
        restart.owner = BodyOwner::Restart { function: show };
        file.bodies.alloc(restart);
        let mut instance = file.bodies[show].clone();
        instance.type_parameters.clear();
        instance.type_arguments = vec![Type::Int];
        let instance = file.bodies.alloc(instance);
        let mut instance_restart = file.bodies[show].clone();
        instance_restart.owner = BodyOwner::Restart { function: instance };
        file.bodies.alloc(instance_restart);
        let expected = [
            "main::show",
            "main::main",
            "main::show#restart",
            "main::show<Int>",
            "main::show<Int>#restart",
        ];
        assert_eq!(symbols(&file), expected);
        assert_eq!(symbols_of(&file), expected);
    }

    #[test]
    fn symbols_of_a_file() {
        // The scenario "Symbols of a file" of the `code-generation` spec.
        let files = lower_files(&[(
            "lib/math",
            "package lib\n\
             public fun Int.double(): Int = this * 2\n\
             public fun scale(a: Int, b: Int = 2): Int = a * b\n\
             public val BASE: Int = 3\n",
        )]);
        assert_eq!(
            symbols(&files[0]),
            [
                "lib/math::Int.double",
                "lib/math::scale",
                "lib/math::scale#default(b)",
                "lib/math::BASE#init",
            ]
        );
        let base = DeclarationPath::new("lib/math", "BASE");
        assert_eq!(accessor_symbol(&base), "lib/math::BASE#get");
        assert_eq!(storage_symbol(&base), "lib/math::BASE#storage");
        assert_eq!(slot_symbol("lib/math::scale"), "lib/math::scale#slot");
        assert_eq!(slot_owner("lib/math::scale#slot"), Some("lib/math::scale"));
    }

    #[test]
    fn symbols_of_a_hierarchy() {
        // The scenario "The symbols of a hierarchy" of the `code-generation` spec: an abstract
        // class has an initializer and no allocating constructor, an open one both, a final
        // one its constructor only (D14 of `interfaces-and-inheritance`).
        let file = lower_source(
            "abstract class Screen(val id: Int)\n\
             open class Home : Screen(1)\n\
             class Start : Home()\n",
        );
        let symbols = symbols(&file);
        for defined in [
            "main::Screen#init",
            "main::Home",
            "main::Home#init",
            "main::Start",
        ] {
            assert!(
                symbols.iter().any(|symbol| symbol == defined),
                "{:?}",
                symbols
            );
        }
        for missing in ["main::Screen", "main::Start#init"] {
            assert!(
                !symbols.iter().any(|symbol| symbol == missing),
                "{:?}",
                symbols
            );
        }
    }

    #[test]
    fn the_symbols_of_an_object_expression() {
        // The scenario "The symbols of an object expression" of the `code-generation` spec:
        // the object's class is a class of its unit named after the enclosing declaration,
        // and evaluating the expression is one call of its constructor with the captures (D18
        // of `interfaces-and-inheritance`).
        let file = lower_source(
            "interface Listener { fun fire(): Int }\n\
             fun make(k: Int): Listener = object : Listener { override fun fire(): Int = k }\n",
        );
        let symbols = symbols(&file);
        for defined in ["main::make#object0", "main::main.make#object0.fire"] {
            assert!(
                symbols.iter().any(|symbol| symbol == defined),
                "{:?}",
                symbols
            );
        }
        let make = file
            .bodies
            .iter()
            .find(|(_, body)| symbol_of(body, &file) == "main::make")
            .map(|(_, body)| body)
            .expect("make");
        // The constructor is given `k`, and the caller's location for the leak report.
        let calls: Vec<(Option<String>, usize)> = make
            .blocks
            .iter()
            .filter_map(|(_, block)| match &block.terminator.kind {
                TerminatorKind::Call {
                    callee,
                    type_arguments,
                    arguments,
                    ..
                } => Some((callee_symbol(callee, type_arguments), arguments.len())),
                _ => None,
            })
            .collect();
        assert_eq!(calls, [(Some("main::make#object0".to_string()), 2)]);
    }

    #[test]
    fn an_extension_on_a_struct_of_another_module() {
        let files = lower_files(&[
            (
                "lib/team",
                "package lib\npublic struct Team { val size: Int }\n",
            ),
            (
                "app/main",
                "package app\nimport /lib/team\n\
                 fun Team.grow(): Int = 1\n\
                 fun f(t: Team): Int = t.grow()\n",
            ),
        ]);
        let main = &files[1];
        assert_eq!(symbols(main)[0], "app/main::lib/team.Team.grow");
        let call = main
            .bodies
            .iter()
            .flat_map(|(_, body)| body.blocks.iter())
            .find_map(|(_, block)| match &block.terminator.kind {
                TerminatorKind::Call {
                    callee,
                    type_arguments,
                    ..
                } => callee_symbol(callee, type_arguments),
                _ => None,
            });
        assert_eq!(call.as_deref(), Some("app/main::lib/team.Team.grow"));
    }

    /// D13 of `overloads`: a path with a signature writes its parameter types after its name,
    /// nominal types with their module and a `vararg` parameter by its element type; a path
    /// without one keeps its symbol.
    #[test]
    fn symbols_of_overloads() {
        let shape = Type::plain_struct(prism_typed_tree::NominalId::new("main", "Shape"));
        let signature =
            |parameters: Vec<Type>, vararg| prism_typed_tree::Signature { parameters, vararg };
        let area = DeclarationPath::new("main", "area");
        assert_eq!(function_symbol(&area), "main::area");
        let by_reference = area.clone().with_signature(Some(signature(
            vec![
                Type::Double,
                Type::Reference {
                    mutable: false,
                    inner: Box::new(shape.clone()),
                },
            ],
            None,
        )));
        assert_eq!(by_reference.to_string(), "main::area(Double, &Shape)");
        assert_eq!(
            function_symbol(&by_reference),
            "main::area(Double, &main::Shape)"
        );
        assert_eq!(
            default_symbol(&by_reference, "h"),
            "main::area(Double, &main::Shape)#default(h)"
        );
        let sum = DeclarationPath::new("main", "sum")
            .with_signature(Some(signature(vec![Type::list_of(Type::Int)], Some(0))));
        assert_eq!(function_symbol(&sum), "main::sum(vararg Int)");
        let list = DeclarationPath::new("main", "sum")
            .with_signature(Some(signature(vec![Type::list_of(Type::Int)], None)));
        assert_eq!(
            function_symbol(&list),
            "main::sum(prism/collections/list::List<Int>)"
        );
        let greet = DeclarationPath::extension("main", shape, "greet")
            .with_signature(Some(signature(vec![Type::Int], None)));
        assert_eq!(greet.to_string(), "main::Shape.greet(Int)");
        assert_eq!(function_symbol(&greet), "main::main.Shape.greet(Int)");
        assert_eq!(
            prism_typed_tree::instantiation::generic_name(&greet),
            "main::main.Shape.greet(Int)"
        );
        // A codec round trip keeps the signature.
        let bytes = prism_mir::codec::encode(&by_reference);
        assert_eq!(
            prism_mir::codec::decode::<DeclarationPath>(&bytes),
            Some(by_reference)
        );
    }

    /// The scenario "Symbols of two overloads" of the `code-generation` spec.
    #[test]
    fn symbols_of_two_overloads() {
        let file = lower_source(
            "import /prism/core\n\
             fun area(r: Double): Double = r\n\
             fun area(w: Double, h: Double = 1.0): Double = w * h\n\
             fun one(): Int = 1\n\
             fun main() { println(area(2.0) + area(2.0, 3.0)) }\n",
        );
        assert_eq!(
            symbols(&file),
            [
                "main::area(Double)",
                "main::area(Double, Double)",
                "main::area(Double, Double)#default(h)",
                "main::one",
                "main::main",
            ]
        );
        let main = file
            .bodies
            .iter()
            .find(|(_, body)| symbol_of(body, &file) == "main::main")
            .expect("main is lowered")
            .1;
        let called: Vec<String> = main
            .blocks
            .iter()
            .filter_map(|(_, block)| match &block.terminator.kind {
                TerminatorKind::Call {
                    callee,
                    type_arguments,
                    ..
                } => callee_symbol(callee, type_arguments),
                _ => None,
            })
            .collect();
        assert_eq!(called, ["main::area(Double)", "main::area(Double, Double)"]);
    }

    /// The scenario "A private overload leaves the exported symbol alone" of the
    /// `code-generation` spec: the exported function's symbol depends on the exported
    /// functions of its name alone, so an importer finds it from the ABI.
    #[test]
    fn a_private_overload_leaves_the_exported_symbol_alone() {
        let files = lower_files(&[
            (
                "lib/geo",
                "package lib\n\
                 public fun area(r: Double): Double = r\n\
                 fun area(s: &String): Double = area(1.0)\n",
            ),
            (
                "app/main",
                "package app\nimport /lib/geo\nfun f(): Double = area(2.0)\n",
            ),
        ]);
        assert_eq!(
            symbols(&files[0]),
            ["lib/geo::area", "lib/geo::area(&String)"]
        );
        let calls = |file: &MirFile| -> Vec<String> {
            file.bodies
                .iter()
                .flat_map(|(_, body)| body.blocks.iter())
                .filter_map(|(_, block)| match &block.terminator.kind {
                    TerminatorKind::Call {
                        callee,
                        type_arguments,
                        ..
                    } => callee_symbol(callee, type_arguments),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(calls(&files[0]), ["lib/geo::area"]);
        assert_eq!(calls(&files[1]), ["lib/geo::area"]);
    }

    #[test]
    fn symbols_of_instances() {
        // The names of the scenario "Symbols of instances" of the `code-generation` spec.
        let user = Type::plain_struct(prism_typed_tree::NominalId::new("lib/user", "User"));
        let keep = DeclarationPath::new("lib/box", "keep");
        assert_eq!(
            instance_symbol(&keep, std::slice::from_ref(&user)),
            "lib/box::keep<lib/user::User>"
        );
        let boxed = Type::Struct {
            id: prism_typed_tree::NominalId::new("lib/box", "Box"),
            arguments: vec![Type::Int],
        };
        let get = DeclarationPath::extension("lib/box", boxed, "get");
        assert_eq!(
            instance_symbol(&get, &[Type::Int]),
            "lib/box::lib/box.Box.get<Int>"
        );
        let pad = DeclarationPath::new("lib/box", "pad");
        assert_eq!(
            default_instance_symbol(&pad, &[Type::Int], "y"),
            "lib/box::pad<Int>#default(y)"
        );
        assert_eq!(
            instance_symbol(
                &DeclarationPath::new("main", "pair"),
                &[Type::Int.nullable(), Type::Heap(Box::new(user))]
            ),
            "main::pair<Int?, Heap<lib/user::User>>"
        );
        assert_eq!(instance_symbol(&keep, &[]), "lib/box::keep");
    }

    #[test]
    fn closures_are_named_after_their_parent() {
        let file = lower_source("fun f(): Int { val g = { 1 }; return g() }\n");
        assert_eq!(symbols(&file), ["main::f", "main::f#closure0"]);
        assert_eq!(
            descriptor_symbol("main::f#closure0"),
            "main::f#closure0#descriptor"
        );
    }

    #[test]
    fn symbols_of_nested_and_default_closures() {
        // The names of the scenario "Symbols of nested and default closures" of the
        // `code-generation` spec.
        let file = lower_source(
            "fun run(f: () -> Int): Int = f()\n\
             fun pick(n: Int, f: () -> Int = { 3 }): Int = n + f()\n\
             fun main() { println(run { run { 1 } }); println(pick(1)) }\n",
        );
        assert_eq!(
            symbols(&file),
            [
                "main::run",
                "main::pick",
                "main::pick#default(f)",
                "main::pick#default(f)#closure0",
                "main::main",
                "main::main#closure0",
                "main::main#closure0#closure0",
            ]
        );
    }
}
