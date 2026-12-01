//! The loans of a body (D2 and D3 of `borrowck-exclusivity`): one per borrow its MIR makes,
//! written or implied, and one per capture of each closure value it builds, plus the inputs
//! that stand for what the caller passed to each loan-carrying argument or capture (D4 of
//! `borrowck-elision`).
//!
//! The analyses track loans per loan-carrying local ([`places::carries_loans`]): the items a
//! local may hold are the loans, numbered first, then the inputs. An input serves each role by
//! its local's type: a function input for an escaping closure (a type containing a function
//! type), a referent input for writes through a `&mut R` argument whose `R` carries loans, and
//! the origin of a returned borrow for any argument or capture.

use crate::location::Location;
use crate::places;
use prism_ast::Span;
use prism_mir::{
    BodyId, BorrowOrigin, CaptureMode, LocalId, LocalKind, MirFile, Place, Rvalue, StatementKind,
};
use prism_typed_tree::{define_id, Arena, ArenaId};
use std::collections::HashMap;

define_id!(
    /// A loan of a body.
    LoanId
);

/// What made a loan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoanKind {
    /// An `Rvalue::Borrow`, with its origin.
    Borrow(BorrowOrigin),
    /// Capture `index` of a value of the closure `closure`: a borrowed capture, or, when
    /// `pointer`, a pointer capture, a shared borrow the closure value holds (D7 of
    /// `composable-arguments-outlive`).
    Capture {
        closure: BodyId,
        index: usize,
        pointer: bool,
    },
    /// A value the composition keeps for a call, which the reference [`Rvalue::Keep`] gives
    /// borrows for the rest of the body (D4 and D12 of `composable-arguments-outlive`): never
    /// ended by a storage end, so only returning or storing a value that holds it is an error.
    Kept,
    /// A field access's tie of its holder to its record (D7 of
    /// `mutable-fields-through-references`): a shared loan of the record, whose end of storage,
    /// where the access ends, is `E5006` while the holder is used.
    Access,
}

/// One borrow made in a body.
#[derive(Debug, Clone, PartialEq)]
pub struct Loan {
    /// The borrowed place.
    pub place: Place,
    pub mutable: bool,
    /// The statement that makes it.
    pub location: Location,
    /// The span of that statement: the borrow, or the closure.
    pub span: Span,
    pub kind: LoanKind,
    /// Whether the borrowed place is itself a reference (its type is `&T`, `(&T)?`, ...): only
    /// a value whose type can borrow a reference holds the loan
    /// ([`places::can_borrow_reference`]).
    pub of_reference: bool,
}

/// An item a loan-carrying local may hold: a loan, or an input.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Item {
    Loan(LoanId),
    /// The input held at entry by the loan-carrying argument or capture local: whatever the
    /// caller passed, so a function input for a local whose type contains a function type, the
    /// caller's referent for an argument through which loans can be written (`&mut R` whose
    /// `R` carries loans), and what a returned borrow derived from the argument borrows.
    Input(LocalId),
}

/// The loans, inputs and loan-carrying locals of one body.
#[derive(Debug, Clone)]
pub struct BorrowSet {
    pub loans: Arena<LoanId, Loan>,
    /// The argument and capture locals whose type carries loans, each holding its own input at
    /// entry (D4 of `borrowck-elision`): so an escaping function-typed parameter is caught, a
    /// write through any copy of a `&mut R` argument reaches the argument, which the caller
    /// sees afterwards, and a returned borrow names the input it derives from.
    pub inputs: Vec<LocalId>,
    /// The locals whose type carries loans, in local order.
    pub carriers: Vec<LocalId>,
    /// The position of each local in `carriers`.
    carrier_index: Vec<Option<usize>>,
    /// The loan-carrying locals every `Return` uses (`liveness::returned_locals`).
    pub returned: Vec<LocalId>,
    /// The position of each local in `inputs`.
    input_index: Vec<Option<usize>>,
    /// The loans each statement makes.
    by_location: HashMap<Location, Vec<LoanId>>,
    /// The loans of places rooted at each local, in order.
    by_root: Vec<Vec<LoanId>>,
    /// The mutable ones among them.
    mutable_by_root: Vec<Vec<LoanId>>,
}

/// Interprocedural loan-export summary of an outlined [`BodyOwner::Try`] body, computed from its
/// own [`crate::loan_flow::LoanFlow`] before checking its enclosing body (`exceptions-surface`, D3).
#[derive(Debug, Default, Clone)]
pub(crate) struct TryLoanSummary {
    /// For each capture index `i` of the `try` body, whether a new borrow of that capture itself
    /// (`&cap_i` / `&mut cap_i`, without `Deref`) escapes via `WriteOut` or a mutable capture write.
    pub(crate) borrowed_captures: Vec<bool>,
    /// Capture indices whose new borrow escapes to `WriteOut(Result)`.
    pub(crate) result_borrows: Vec<usize>,
    /// Capture indices whose existing held items escape to `WriteOut(Result)`.
    pub(crate) result_inputs: Vec<usize>,
    /// Capture indices whose new borrow escapes to `WriteOut(Return)`.
    pub(crate) return_borrows: Vec<usize>,
    /// Capture indices whose existing held items escape to `WriteOut(Return)`.
    pub(crate) return_inputs: Vec<usize>,
    /// Writes into mutable capture `target_index`: `(target_index, borrow_sources, input_sources)`.
    pub(crate) capture_writes: Vec<(usize, Vec<usize>, Vec<usize>)>,
}

/// Whether an out-slot (`WriteOut` / `result_slot` / `return_slot`) of type `ty` can export loans
/// out of an outlined `BodyOwner::Try` body: any loan-receiving type (`&T`, `&mut T`, `&F`,
/// `@Keeper`, nullables/boxes thereof) plus `@Composable` function values inside a `@Composable`
/// context (whose caller-passed inputs must still be tracked by `escapes.rs`).
pub(crate) fn try_out_slot_exports_loans(
    file: &MirFile,
    body: &prism_mir::Body,
    ty: &prism_typed_tree::Type,
) -> bool {
    places::receives_written_loans(ty, &file.types)
        || (places::in_composable_context(file, body) && places::contains_composable_function(ty))
}

impl BorrowSet {
    /// Gathers the loans of `body`, a body of the elaborated `file` whose closure bodies record
    /// their capture modes.
    pub fn gather(file: &MirFile, body: &prism_mir::Body) -> Self {
        Self::gather_with_tries(file, body, &HashMap::new())
    }

    /// Gathers the loans of `body`, using `try_summaries` to allocate `ProtectedCall` capture
    /// loans only for captures actually borrowed and exported by each outlined `try` body.
    pub(crate) fn gather_with_tries(
        file: &MirFile,
        body: &prism_mir::Body,
        try_summaries: &HashMap<BodyId, TryLoanSummary>,
    ) -> Self {
        let mut carriers = Vec::new();
        let mut carrier_index = vec![None; body.locals.len()];
        let mut inputs = Vec::new();
        let mut input_index = vec![None; body.locals.len()];
        for (local, declaration) in body.locals.iter() {
            if places::carries_loans(&declaration.ty, &file.types) {
                carrier_index[local.index()] = Some(carriers.len());
                carriers.push(local);
            }
            // An argument or capture holds a borrow input only when it is a reference, a keeper
            // (`@Keeper`), an inline parameter of an `inline fun` (`shared-function-values` D4),
            // a `@Composable` function parameter/capture in a `@Composable` context (including
            // nested non-composable closures and default-argument generators, until Group 7
            // removes `CaptureMode::Pointer` and durable `&T` captures in composable lambdas), or
            // a function parameter whose return type contains a reference (for `returns.rs`
            // `E5009`). Every other function parameter is an owning closure with no caller borrow.
            if matches!(declaration.kind, LocalKind::Argument | LocalKind::Capture)
                && (places::is_input_borrow(&declaration.ty)
                    || places::contains_keeper(&declaration.ty, &file.types)
                    || declaration.is_inline_parameter
                    || function_returns_reference(&declaration.ty)
                    || places::is_composable_fn_input(file, body, declaration))
            {
                input_index[local.index()] = Some(inputs.len());
                inputs.push(local);
            }
        }
        let is_reference = |place: &Place| places::is_input_borrow(&place.ty(body, &file.types));
        // A loan of a place inside an object is a shared loan of the place that holds the
        // reference to the object (D4 of `classes`).
        let restricted =
            |place: &Place, mutable: bool| match places::object_holder(body, &file.types, place) {
                Some(holder) => (holder, false),
                None => (place.clone(), mutable),
            };
        let mut loans = Arena::new();
        let mut by_location: HashMap<Location, Vec<LoanId>> = HashMap::new();
        for (block, data) in body.blocks.iter() {
            for (index, statement) in data.statements.iter().enumerate() {
                let location = Location {
                    block,
                    statement: index,
                };
                // A field access ties its holder to its record.
                if let StatementKind::BeginAccess {
                    record,
                    holder: Some(_),
                    ..
                }
                | StatementKind::AccessDepth {
                    record,
                    holder: Some(_),
                } = &statement.kind
                {
                    let id = loans.alloc(Loan {
                        place: Place::local(*record),
                        mutable: false,
                        location,
                        span: statement.span,
                        kind: LoanKind::Access,
                        of_reference: false,
                    });
                    by_location.entry(location).or_default().push(id);
                    continue;
                }
                let StatementKind::Assign(destination, rvalue) = &statement.kind else {
                    continue;
                };
                match rvalue.as_ref() {
                    Rvalue::Borrow {
                        mutable,
                        origin,
                        place,
                    } => {
                        let (restricted, restricted_mutable) = restricted(place, *mutable);
                        let id = loans.alloc(Loan {
                            place: restricted,
                            mutable: restricted_mutable,
                            location,
                            span: statement.span,
                            kind: LoanKind::Borrow(*origin),
                            of_reference: is_reference(place),
                        });
                        by_location.entry(location).or_default().push(id);
                    }
                    // A kept value's reference holds a loan of the composition's storage, named
                    // by the moved temporary; a memoized function value (`Type::Fn`, D10) is a
                    // heap object and holds no borrow.
                    Rvalue::Keep(operand) => {
                        if matches!(
                            destination.ty(body, &file.types),
                            prism_typed_tree::Type::Reference { .. }
                        ) {
                            let place = match operand {
                                prism_mir::Operand::Move(place, _)
                                | prism_mir::Operand::Copy(place, _) => place.clone(),
                                prism_mir::Operand::Constant(_) => Place::return_place(),
                            };
                            let id = loans.alloc(Loan {
                                place,
                                mutable: false,
                                location,
                                span: statement.span,
                                kind: LoanKind::Kept,
                                of_reference: false,
                            });
                            by_location.entry(location).or_default().push(id);
                        }
                    }
                    Rvalue::Closure {
                        body: closure,
                        captures,
                    } => {
                        // Only borrowed and pointer captures are loans; an owned one is an operand
                        // (D2 of `escaping-closures`).
                        let modes = &file.bodies[*closure].capture_modes;
                        for (capture, place) in captures.iter().enumerate() {
                            let (place, pointer) = match place {
                                prism_mir::Capture::Borrowed(place) => (place, false),
                                prism_mir::Capture::Pointer(place) => (place, true),
                                prism_mir::Capture::Owned(_) => continue,
                            };
                            let mutable =
                                !pointer && modes.get(capture) == Some(&CaptureMode::Mutable);
                            let (restricted, mutable) = restricted(place, mutable);
                            let id = loans.alloc(Loan {
                                place: restricted,
                                mutable,
                                location,
                                span: statement.span,
                                kind: LoanKind::Capture {
                                    closure: *closure,
                                    index: capture,
                                    pointer,
                                },
                                of_reference: is_reference(place),
                            });
                            by_location.entry(location).or_default().push(id);
                        }
                    }
                    _ => {}
                }
            }
            if !carriers.is_empty() {
                if let prism_mir::TerminatorKind::ProtectedCall {
                    body: callee,
                    captures,
                    ..
                } = &data.terminator.kind
                {
                    if let Some(summary) = try_summaries.get(callee) {
                        let modes = &file.bodies[*callee].capture_modes;
                        let location = Location::terminator(body, block);
                        for (capture, place) in captures.iter().enumerate() {
                            if summary.borrowed_captures.get(capture) != Some(&true) {
                                continue;
                            }
                            let mutable = modes.get(capture) == Some(&CaptureMode::Mutable);
                            let (restricted, mutable) = restricted(place, mutable);
                            let id = loans.alloc(Loan {
                                place: restricted,
                                mutable,
                                location,
                                span: data.terminator.span,
                                kind: LoanKind::Capture {
                                    closure: *callee,
                                    index: capture,
                                    pointer: false,
                                },
                                of_reference: is_reference(place),
                            });
                            by_location.entry(location).or_default().push(id);
                        }
                    }
                }
            }
        }
        let mut by_root = vec![Vec::new(); body.locals.len()];
        let mut mutable_by_root = vec![Vec::new(); body.locals.len()];
        for (id, loan) in loans.iter() {
            // A kept value's loan is of the composition's storage, which nothing in the body
            // reaches or ends.
            if loan.kind == LoanKind::Kept {
                continue;
            }
            by_root[loan.place.local.index()].push(id);
            if loan.mutable {
                mutable_by_root[loan.place.local.index()].push(id);
            }
        }
        // The locals every `Return` uses: the loan-carrying captures, and the arguments through
        // which loans can be written, which the caller sees afterwards.
        let returned = body
            .locals
            .iter()
            .filter(|(local, declaration)| {
                carrier_index[local.index()].is_some()
                    && match declaration.kind {
                        LocalKind::Capture => true,
                        LocalKind::Argument => {
                            places::writes_loans_through(&declaration.ty, &file.types)
                        }
                        _ => false,
                    }
            })
            .map(|(local, _)| local)
            .collect();
        Self {
            loans,
            inputs,
            carriers,
            carrier_index,
            returned,
            input_index,
            by_location,
            by_root,
            mutable_by_root,
        }
    }

    /// The position of `local` among the loan-carrying locals, if it carries loans.
    pub fn carrier(&self, local: LocalId) -> Option<usize> {
        self.carrier_index.get(local.index()).copied().flatten()
    }

    /// The number of items a local may hold: the loans, then the inputs.
    pub fn item_count(&self) -> usize {
        self.loans.len() + self.inputs.len()
    }

    /// The index of `item` among the items.
    pub fn item_index(&self, item: Item) -> usize {
        match item {
            Item::Loan(loan) => loan.index(),
            Item::Input(local) => {
                self.loans.len() + self.input_index[local.index()].expect("an input of the body")
            }
        }
    }

    /// The item at `index`.
    pub fn item(&self, index: usize) -> Item {
        if index < self.loans.len() {
            Item::Loan(LoanId(index as u32))
        } else {
            Item::Input(self.inputs[index - self.loans.len()])
        }
    }

    /// The loans of places rooted at `local`, in order.
    pub fn loans_of(&self, local: LocalId) -> &[LoanId] {
        &self.by_root[local.index()]
    }

    /// The mutable loans of places rooted at `local`, in order.
    pub fn mutable_loans_of(&self, local: LocalId) -> &[LoanId] {
        &self.mutable_by_root[local.index()]
    }

    /// The loans the statement at `location` makes, in order.
    pub fn loans_at(&self, location: Location) -> &[LoanId] {
        self.by_location
            .get(&location)
            .map(Vec::as_slice)
            .unwrap_or_default()
    }
}

/// Whether `ty` is a function type (or nullable/box/share of one) whose return type contains a
/// reference: calling such a parameter yields an untied borrow (`E5009` in `returns.rs`).
fn function_returns_reference(ty: &prism_typed_tree::Type) -> bool {
    match ty {
        prism_typed_tree::Type::Fn { ret, .. } => ret.contains_reference(),
        prism_typed_tree::Type::Nullable(inner)
        | prism_typed_tree::Type::Heap(inner)
        | prism_typed_tree::Type::Rc(inner) => function_returns_reference(inner),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_bodies::{body, elaborate};

    const DECLARATIONS: &str = "\
struct User { var name: String }
struct Profile { var nick: String? }
struct Inner { val n: Int }
struct Holder { var inner: Inner }
struct Stack { var count: Int }
mut fun Stack.push(n: Int) {}
fun Stack.size(): Int = count
fun bump(r: &mut Int) {}
fun show(n: (&String)?) {}
inline fun run(f: () -> Int): Int = f()
";

    /// The loans of `f` in `source`, as `(kind, mutable)`, and the borrow set.
    fn loans(source: &str) -> (Vec<(LoanKind, bool)>, BorrowSet) {
        let file = elaborate(&format!("{}{}", DECLARATIONS, source));
        let set = BorrowSet::gather(&file, body(&file, "f"));
        // A field access's tie is a loan of its own, which the accesses' tests check.
        let loans = set
            .loans
            .iter()
            .filter(|(_, loan)| loan.kind != LoanKind::Access)
            .map(|(_, loan)| (loan.kind, loan.mutable))
            .collect();
        (loans, set)
    }

    fn borrow(origin: BorrowOrigin, mutable: bool) -> (LoanKind, bool) {
        (LoanKind::Borrow(origin), mutable)
    }

    #[test]
    fn written_and_argument_borrows() {
        let (found, set) = loans("fun f() { var x = 1; val r = &x; bump(&mut x) }\n");
        assert_eq!(
            found,
            vec![
                borrow(BorrowOrigin::Written, false),
                borrow(BorrowOrigin::Written, true)
            ]
        );
        // `r` and the argument's temporary carry loans; `x` does not.
        assert!(set.carrier(LocalId(1)).is_none());
        assert_eq!(set.carriers.len(), 2);
    }

    #[test]
    fn receiver_borrows() {
        let (found, _) = loans("fun f() { var v = Stack(0); v.push(v.size()) }\n");
        assert_eq!(
            found,
            vec![
                borrow(BorrowOrigin::Receiver, false),
                borrow(BorrowOrigin::Receiver, true)
            ]
        );
    }

    #[test]
    fn conversion_borrows() {
        // `show(p.nick)` borrows the payload as an argument; a `(&String)?` view of a written
        // borrow converts it.
        let (found, _) = loans("fun f(p: &Profile) { show(p.nick) }\n");
        assert_eq!(found, vec![borrow(BorrowOrigin::Argument, false)]);
        let (found, _) = loans("fun f(p: Profile) { val a: (&String)? = &p.nick; show(a) }\n");
        assert_eq!(
            found,
            vec![
                borrow(BorrowOrigin::Written, false),
                borrow(BorrowOrigin::Conversion, false)
            ]
        );
    }

    #[test]
    fn closure_captures_and_function_inputs() {
        let (found, set) = loans(
            "inline fun f(g: () -> Int) { var u = Holder(Inner(1)); run { u.inner = Inner(2); 1 } }\n",
        );
        let closure = match found[0].0 {
            LoanKind::Capture {
                closure, index: 0, ..
            } => closure,
            other => panic!("not a capture: {:?}", other),
        };
        assert_eq!(
            found,
            vec![(
                LoanKind::Capture {
                    closure,
                    index: 0,
                    pointer: false
                },
                true
            )]
        );
        // The capture of the guarded field `u.inner` is tied to its access by a second loan.
        assert_eq!(set.inputs, vec![LocalId(1)]);
        assert_eq!(set.item_count(), 3);
        assert_eq!(set.item(2), Item::Input(LocalId(1)));
        assert_eq!(set.item_index(Item::Input(LocalId(1))), 2);
    }

    #[test]
    fn every_loan_carrying_argument_holds_an_input() {
        let (_, set) = loans(
            "inline fun f(a: &Int, s: &mut &Int, g: () -> Int, noinline h: () -> Int, n: Int) {}\n",
        );
        assert_eq!(set.inputs, vec![LocalId(1), LocalId(2), LocalId(3)]);
    }
}
