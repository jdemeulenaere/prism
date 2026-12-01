//! Places as the exclusivity check sees them (D3, D6 and D13 of `borrowck-exclusivity`): which
//! types carry loans, when two places overlap, whether a place reaches into another through a
//! reference, and how a place is named in a diagnostic.

use prism_mir::{Body, BodyOwner, LocalDeclaration, LocalKind, MirFile, Place, Projection};
use prism_typed_tree::{Type, TypeTable};

/// Whether a value of type `ty` can hold loans: a reference or a function type outside a
/// nominal type (`&T`, `&mut T`, `() -> Int`), a keeper (a `@Keeper` struct such as
/// `Composition`, which holds the loans of the content it keeps, or `Modifier`, which holds its
/// callbacks', D12 and D13 of `composable-arguments-outlive`), or a nullable or `Heap<T>` of one. Other structs and enums never carry loans, since their fields and payloads cannot be
/// borrows and a capturing closure cannot be stored in them. Neither does a value of a type
/// parameter: type arguments are borrow-free, and a capturing closure is never passed for one
/// (D7 of `generics`).
pub fn carries_loans(ty: &Type, types: &TypeTable) -> bool {
    // The rule lives with the type table, which also uses it to say what may be held in an
    // `Any`: nothing that carries loans (D5 of `uniform-words`).
    types.carries_loans(ty)
}

/// Whether a value of type `ty` holds the borrows of the calls that make it (D12 of
/// `composable-arguments-outlive`): a keeper, or a nullable or `Heap<T>` of one.
pub fn contains_keeper(ty: &Type, types: &TypeTable) -> bool {
    ty.contains_keeper(types)
}

/// Whether `ty` is a function type, or a nullable or `Heap<T>` of one. A type parameter is not:
/// what it stands for holds no capture loans (D7 of `generics`).
pub fn contains_function(ty: &Type) -> bool {
    match ty {
        Type::Fn { .. } => true,
        Type::Nullable(inner) | Type::Heap(inner) | Type::Rc(inner) => contains_function(inner),
        _ => false,
    }
}

/// Whether `ty` is a `@Composable` function type, or a reference, nullable, `Heap<T>`, or `Rc<T>`
/// of one. References are unwrapped because default-argument generators and borrowing closures
/// receive earlier `@Composable` parameters as `&@Composable (...) -> ...`.
pub fn contains_composable_function(ty: &Type) -> bool {
    match ty {
        Type::Fn {
            is_compose: true, ..
        } => true,
        Type::Reference { inner, .. }
        | Type::Nullable(inner)
        | Type::Heap(inner)
        | Type::Rc(inner) => contains_composable_function(inner),
        _ => false,
    }
}

/// Whether `body` is a `@Composable` function/lambda, a default-argument generator of one, or a
/// closure nested at any depth inside one (including inside a `@Composable` default argument).
pub fn in_composable_context(file: &MirFile, body: &Body) -> bool {
    let mut current = body;
    loop {
        if current.is_compose {
            return true;
        }
        match &current.owner {
            BodyOwner::Closure { parent, .. }
            | BodyOwner::Restart { function: parent }
            | BodyOwner::Try { parent, .. } => {
                current = &file.bodies[*parent];
            }
            BodyOwner::Default { function, .. } => {
                return file.bodies.iter().any(|(_, candidate)| {
                    candidate.is_compose
                        && matches!(&candidate.owner, BodyOwner::Function(path) if path == function)
                });
            }
            BodyOwner::Function(_) | BodyOwner::Value(_) => return false,
        }
    }
}

/// Whether `decl` (an argument or capture of `body`) may hold a `@Composable` function value
/// passed from a `@Composable` caller with `CaptureMode::Pointer` or durable `&T` captures:
/// - in a `@Composable` body (`body.is_compose`): any `Argument` or `Capture`;
/// - in a default-argument generator of a `@Composable` function: any `Argument`;
/// - in a non-composable closure nested inside a `@Composable` context: any `Capture` (excluding
///   the non-composable closure's own `Argument`s, such as a function-reference wrapper for
///   `composition` or `runApp`).
pub fn is_composable_fn_input(file: &MirFile, body: &Body, decl: &LocalDeclaration) -> bool {
    if !contains_composable_function(&decl.ty) {
        return false;
    }
    match decl.kind {
        LocalKind::Argument => {
            body.is_compose
                || (matches!(body.owner, BodyOwner::Default { .. })
                    && in_composable_context(file, body))
        }
        LocalKind::Capture => in_composable_context(file, body),
        _ => false,
    }
}

/// Whether a mutable variable or `&mut` referent of type `ty` can receive loans written into it:
/// references (`&T`, `&mut T`, `&F`) and `@Keeper` types (`Composition`, `Modifier`), or
/// nullables, `Heap<T>`, or `Rc<T>` of them. Function values (`Type::Fn`) cannot receive loans
/// (`shared-function-values` D4/D5): any storable lambda is an owning closure whose captures hold
/// no borrows (`E4037`), and inline parameters cannot be stored (`E5007`).
pub fn receives_written_loans(ty: &Type, types: &TypeTable) -> bool {
    match ty {
        Type::Reference { .. } => true,
        Type::Struct { .. } => ty.contains_keeper(types),
        Type::Nullable(inner) | Type::Heap(inner) | Type::Rc(inner) => {
            receives_written_loans(inner, types)
        }
        _ => false,
    }
}

/// Whether a value of type `ty` lets whoever holds it write loans into what it points at: a
/// `&mut R` whose `R` can receive written loans (`&mut &Int`, `&mut &() -> Unit`, `&mut Modifier`),
/// a reference to a keeper that is not `Copy` (`&Composition`), or a nullable of one.
pub fn writes_loans_through(ty: &Type, types: &TypeTable) -> bool {
    match ty {
        Type::Reference {
            mutable: true,
            inner,
        } => receives_written_loans(inner, types),
        // A keeper keeps what an argument holds through any reference to it (`setContent`, D13
        // of `composable-arguments-outlive`); a `Copy` keeper (`Modifier`) is plain data, which
        // nothing writes through a shared reference.
        Type::Reference { inner, .. } if inner.contains_keeper(types) && !types.is_copy(inner) => {
            true
        }
        Type::Nullable(inner) => writes_loans_through(inner, types),
        _ => false,
    }
}

/// Whether a parameter of type `parameter` is an input borrow (D9): its type contains a
/// reference outside a function type (`&T`, `&mut T`, `(&T)?`).
pub fn is_input_borrow(parameter: &Type) -> bool {
    match parameter {
        Type::Reference { .. } => true,
        Type::Nullable(inner) | Type::Heap(inner) | Type::Rc(inner) => is_input_borrow(inner),
        _ => false,
    }
}

/// Whether a value of type `ty` is a shared input borrow (D10 of `borrowck-elision`): an input
/// borrow whose outermost reference, under nullables, is shared (`&T`, `(&T)?`).
pub fn is_shared_input_borrow(ty: &Type) -> bool {
    match ty {
        Type::Reference { mutable, .. } => !mutable,
        Type::Nullable(inner) | Type::Heap(inner) | Type::Rc(inner) => {
            is_shared_input_borrow(inner)
        }
        _ => false,
    }
}

/// Whether a value of type `ty` can borrow a place whose type is itself a reference (`&T`,
/// `(&T)?`): `ty` contains a reference whose referent contains a reference (`&&Int`,
/// `&(&Int)?`), or a function type, whose closure may borrow any place. A value of any other
/// type points past such a place, never at it: a `&Int` copied out of a `&&Int`, or a call's
/// `&String` result, borrows what the reference refers to, not the reference.
pub fn can_borrow_reference(ty: &Type) -> bool {
    match ty {
        Type::Fn { .. } => true,
        Type::Reference { inner, .. } => is_input_borrow(inner) || can_borrow_reference(inner),
        Type::Nullable(inner) | Type::Heap(inner) | Type::Rc(inner) => can_borrow_reference(inner),
        _ => false,
    }
}

/// Whether the places `a` and `b` of one body overlap: they have the same root local, and one
/// is a prefix of the other once equal projections are skipped. Two different fields, or two
/// different payloads of one variant, are disjoint; two indices always overlap, since the
/// indices are not known.
pub fn places_overlap(a: &Place, b: &Place) -> bool {
    if a.local != b.local {
        return false;
    }
    for (left, right) in a.projections.iter().zip(&b.projections) {
        match (left, right) {
            (Projection::Field(i), Projection::Field(j)) if i != j => return false,
            // Payloads of one variant are disjoint like fields; payloads of different variants
            // share storage, so they overlap (D16 of `payload-patterns`).
            (
                Projection::VariantField {
                    variant: v,
                    field: i,
                },
                Projection::VariantField {
                    variant: w,
                    field: j,
                },
            ) if v == w && i != j => return false,
            _ => {}
        }
    }
    true
}

/// Whether `place` starts with every projection of `prefix`.
pub fn is_prefix(prefix: &Place, place: &Place) -> bool {
    prefix.local == place.local && place.projections.starts_with(&prefix.projections)
}

/// The place that holds the reference to the first object of a class that `place` goes
/// through: `m` for `(*m).items`, and `None` for a place that dereferences no class value.
/// A borrow of or through an object restricts that holder and nothing inside the object, and
/// an access through an object reads the holder ("Loans stop at an object", D4 of `classes`):
/// what protects a borrow into an object is what protects it against a second reference to
/// the object, the field guard and `val`.
pub fn object_holder(body: &Body, types: &TypeTable, place: &Place) -> Option<Place> {
    if place.projections.is_empty() {
        return None;
    }
    // A captured reassigned `var`'s cell (`Rc<T>`) is a shared mutable container: reads and
    // writes through `*cell` only read the cell reference itself (D6 of `shared-function-values`).
    if place.projections[0] == Projection::Deref
        && body
            .locals
            .get(place.local)
            .is_some_and(|local| local.is_cell)
    {
        return Some(Place::local(place.local));
    }
    if !types.has_classes() {
        return None;
    }
    let mut ty = body.locals.get(place.local)?.ty.clone();
    for (index, projection) in place.projections.iter().enumerate() {
        if *projection == Projection::Deref
            && matches!(&ty, Type::Rc(contents) if types.is_class_contents(contents))
        {
            return Some(Place {
                local: place.local,
                projections: place.projections[..index].to_vec(),
            });
        }
        ty = prism_mir::projection_type(&ty, *projection, types)?;
    }
    None
}

/// Whether `place` continues `prefix` through a dereference of a reference (rather than of a
/// `Heap<T>`, which `prefix` owns): what it names is not owned by `prefix`, so writing,
/// dropping or ending `prefix` leaves it alone.
pub fn extends_through_reference(
    body: &Body,
    types: &TypeTable,
    place: &Place,
    prefix: &Place,
) -> bool {
    if !is_prefix(prefix, place) {
        return false;
    }
    let mut ty = prefix.ty(body, types);
    for projection in &place.projections[prefix.projections.len()..] {
        if *projection == Projection::Deref && matches!(ty, Type::Reference { .. }) {
            return true;
        }
        match prism_mir::projection_type(&ty, *projection, types) {
            Some(next) => ty = next,
            None => return false,
        }
    }
    false
}

/// The source name of `place` in `body`: its local's name followed by its field names, with
/// dereferences, payloads and indices implicit (`(*_1).user` of `o` is `o.user`), or `None` for
/// a place rooted at a temporary.
pub fn place_name(body: &Body, types: &TypeTable, place: &Place) -> Option<String> {
    let declaration = body.locals.get(place.local)?;
    let mut name = declaration.name.clone()?;
    let mut ty = declaration.ty.clone();
    for projection in &place.projections {
        if let (Projection::Field(index), Type::Struct { id, .. }) = (projection, &ty) {
            if let Some((field, _, _)) = types.struct_fields(id).and_then(|f| f.get(*index)) {
                name = format!("{}.{}", name, field);
            }
        }
        match prism_mir::projection_type(&ty, *projection, types) {
            Some(next) => ty = next,
            None => break,
        }
    }
    Some(name)
}

/// `'name'`, or "a temporary value" for a place without a name.
pub fn quoted(name: &Option<String>) -> String {
    match name {
        Some(name) => format!("'{}'", name),
        None => "a temporary value".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_bodies::{body, lower};
    use prism_mir::{LocalId, Rvalue, StatementKind};

    #[test]
    fn type_parameters_are_borrow_free_and_function_free() {
        for bound in [None, Some(prism_ast::TypeMarker::Copy)] {
            let parameter = Type::Parameter(prism_typed_tree::TypeParameter {
                index: 0,
                name: "T".to_string(),
                bound,
                ..Default::default()
            });
            let nullable = parameter.clone().nullable();
            for ty in [&parameter, &nullable] {
                assert!(!carries_loans(ty, &TypeTable::new()), "{}", ty);
                assert!(!contains_function(ty), "{}", ty);
                assert!(!writes_loans_through(ty, &TypeTable::new()), "{}", ty);
                assert!(!is_input_borrow(ty), "{}", ty);
                assert!(!can_borrow_reference(ty), "{}", ty);
            }
            // A borrow of a type-parameter value is an input borrow like any other.
            let borrowed = Type::Reference {
                mutable: false,
                inner: Box::new(parameter),
            };
            assert!(is_input_borrow(&borrowed) && carries_loans(&borrowed, &TypeTable::new()));
        }
    }

    const SOURCE: &str = "\
struct User { var name: String }
struct Order { var user: User, var email: String }
struct Point { var x: Int }
fun touch(a: &mut User, b: &mut String) {}
fun f(o: &mut Order, h: Heap<Point>, s: String) {
    touch(&mut o.user, &mut o.email)
    val r = &h.x
    val c = s[0]
    val d = s[1]
}
";

    /// The places borrowed in `f`, in order.
    fn borrowed_places() -> (prism_mir::MirFile, Vec<Place>) {
        let file = lower(SOURCE);
        let f = body(&file, "f");
        let mut places = Vec::new();
        for (_, block) in f.blocks.iter() {
            for statement in &block.statements {
                if let StatementKind::Assign(_, rvalue) = &statement.kind {
                    if let Rvalue::Borrow { place, .. } = rvalue.as_ref() {
                        places.push(place.clone());
                    }
                }
            }
        }
        (file, places)
    }

    #[test]
    fn fields_are_disjoint_and_prefixes_overlap() {
        let (file, places) = borrowed_places();
        let f = body(&file, "f");
        let (user, email) = (&places[0], &places[1]);
        assert_eq!(place_name(f, &file.types, user).as_deref(), Some("o.user"));
        assert_eq!(
            place_name(f, &file.types, email).as_deref(),
            Some("o.email")
        );
        assert!(!places_overlap(user, email));
        let order = Place::local(LocalId(1)).project(Projection::Deref);
        assert!(places_overlap(&order, user) && places_overlap(user, &order));
        assert!(places_overlap(user, user));
        // `o.user` continues `o` through the reference, not `(*o)`.
        let o = Place::local(LocalId(1));
        assert!(extends_through_reference(f, &file.types, user, &o));
        assert!(!extends_through_reference(f, &file.types, user, &order));
        assert_eq!(place_name(f, &file.types, &o).as_deref(), Some("o"));
    }

    #[test]
    fn a_heap_is_owned() {
        let (file, places) = borrowed_places();
        let f = body(&file, "f");
        let x = &places[2];
        let h = Place::local(LocalId(2));
        assert!(is_prefix(&h, x));
        assert!(!extends_through_reference(f, &file.types, x, &h));
        assert_eq!(place_name(f, &file.types, x).as_deref(), Some("h.x"));
    }

    #[test]
    fn loan_carrying_types() {
        let int_reference = Type::Reference {
            mutable: false,
            inner: Box::new(Type::Int),
        };
        let function = Type::function(false, vec![], Type::Int);
        assert!(carries_loans(&int_reference, &TypeTable::new()));
        assert!(carries_loans(
            &int_reference.clone().nullable(),
            &TypeTable::new()
        ));
        assert!(carries_loans(&function, &TypeTable::new()));
        assert!(!carries_loans(&Type::String, &TypeTable::new()));
        assert!(contains_function(&function.clone().nullable()));
        assert!(!contains_function(&int_reference));
        assert!(is_input_borrow(&int_reference.clone().nullable()));
        assert!(!is_input_borrow(&function));
        assert!(is_shared_input_borrow(&int_reference.clone().nullable()));
        let mutable_reference = Type::Reference {
            mutable: true,
            inner: Box::new(Type::Int),
        };
        assert!(!is_shared_input_borrow(&mutable_reference));
        assert!(!is_shared_input_borrow(&Type::Int));
        // A `&Int` cannot borrow a reference; a `&&Int`, a `&(&Int)?` and a function can.
        let int_reference_reference = Type::Reference {
            mutable: false,
            inner: Box::new(int_reference.clone()),
        };
        assert!(!can_borrow_reference(&int_reference));
        assert!(!can_borrow_reference(&mutable_reference.nullable()));
        assert!(can_borrow_reference(&int_reference_reference));
        assert!(can_borrow_reference(&Type::Reference {
            mutable: false,
            inner: Box::new(int_reference.clone().nullable()),
        }));
        assert!(can_borrow_reference(&function));
        assert!(!receives_written_loans(&function, &TypeTable::new()));
        assert!(!writes_loans_through(
            &Type::Reference {
                mutable: true,
                inner: Box::new(function.clone()),
            },
            &TypeTable::new()
        ));
        assert!(receives_written_loans(&int_reference, &TypeTable::new()));
        assert!(writes_loans_through(
            &Type::Reference {
                mutable: true,
                inner: Box::new(Type::Reference {
                    mutable: false,
                    inner: Box::new(function),
                }),
            },
            &TypeTable::new()
        ));
    }
}
