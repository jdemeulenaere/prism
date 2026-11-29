//! Words in generated code (`uniform-words`): how a typed value becomes a word and a word a
//! typed value again.
//!
//! A word is 64 bits (`prism_object::word`): 0 for `null`, a reference to an object, or a
//! narrow immediate, whose low half is the tag of its type and whose high half is its value.
//! [`word_form`] says which of these a type's values are (D3 and D5):
//!
//! | Type | Word form |
//! |---|---|
//! | `Boolean`, `Char`, a number of at most 32 bits | a narrow immediate of the type's id |
//! | a 64-bit number | a box: an object of one of the runtime's two descriptors |
//! | `Rc<T>` | the reference itself |
//! | `Any` | itself |
//!
//! A number's form is read from its machine type, so a number type that changes width changes
//! form with it and nothing here is edited.
//!
//! The sequences (D6 and D7):
//!
//! - **Tag**: the value zero-extended to 64 bits (a narrower integer sign-extended to 32 bits
//!   first, a `Float` as its bits), shifted left by 32, or the tag. No call, no allocation.
//! - **Box**: one call of `prism_rt_box_long` or `prism_rt_box_double` with the number and the
//!   location record of the expression.
//! - **Test for an immediate**: the low 32 bits of the word compared with the tag. **Untag**:
//!   the word shifted right by 32.
//! - **Test for a reference**: the word rotated right by one bit is a positive number. Bit 0
//!   lands in the sign bit, so an immediate is negative, `null` is 0, and a reference, whose
//!   bit 0 is clear, is positive: one comparison tests for `null` and for an immediate
//!   together. **Every load through a word comes after this test**: of the header's descriptor
//!   word, 8 bytes before the address, of a box's number at the address, of a count word.
//! - **Counts** (D10): a clone adds one reference to the count word, 16 bytes before the
//!   address, and a drop calls the runtime's release of an object, each on a path taken only
//!   when the word is a reference. `null` and an immediate cost the test and a branch. A word
//!   inside a value in memory (a field, an element) is dropped and cloned by the runtime's
//!   glue entries for words.
//! - **Test for a box**: a reference whose descriptor word is the address of the runtime's
//!   descriptor, imported as a data symbol. **Test for a share**: a reference whose descriptor
//!   word is the unit's own descriptor of the contents, or, out of line, one that matches it
//!   (`prism_rt_word_is`).
//!
//! The helpers here build instructions over a function builder and decide nothing about
//! control flow: the bodies' lowering (`lower.rs`) and the glue (`glue.rs`) place them.

use crate::glue::GlueKind;
use cranelift_codegen::ir::{condcodes::IntCC, types, InstBuilder, MemFlagsData};
use cranelift_codegen::ir::{Type as MachineType, Value};
use cranelift_frontend::FunctionBuilder;
use prism_runtime::word_layout;
use prism_typed_tree::Type;

/// The runtime's entry point that boxes a 64-bit integer.
pub(crate) const BOX_LONG: &str = "prism_rt_box_long";
/// The runtime's entry point that boxes a `Double`.
pub(crate) const BOX_DOUBLE: &str = "prism_rt_box_double";
/// The drop glue of `Any` and `Any?`.
pub(crate) const RELEASE_AT: &str = "prism_rt_word_release_at";
/// The clone glue of `Any` and `Any?`.
pub(crate) const CLONE_AT: &str = "prism_rt_word_clone_at";
/// `==` on two words.
pub(crate) const EQUALS: &str = "prism_rt_word_equals";
/// The equality glue of `Any` and `Any?`.
pub(crate) const EQUALS_AT: &str = "prism_rt_word_equals_at";
/// How a kept word is compared: by identity, a string and a box of a number by value
/// (`compose`, "Parameters That Can Be Kept").
pub(crate) const IDENTICAL_AT: &str = "prism_rt_word_identical_at";
/// The out-of-line test of a word for an object of a descriptor.
pub(crate) const IS: &str = "prism_rt_word_is";
/// The out-of-line test of a word for a closure of a canonical function-type fingerprint.
pub(crate) const IS_FUNCTION: &str = "prism_rt_word_is_function";
/// The raise of a failed cast.
pub(crate) const RAISE_CLASS_CAST: &str = "prism_rt_raise_class_cast";

/// The runtime function that is the glue of `kind` for the types `Any` and `Any?` (D10 and D11):
/// no unit generates drop, clone or equality glue for a word. Trace glue is generated, and a
/// word has no index-of or identity glue.
pub(crate) fn glue_function(kind: GlueKind) -> Option<&'static str> {
    match kind {
        GlueKind::Drop => Some(RELEASE_AT),
        GlueKind::Clone => Some(CLONE_AT),
        GlueKind::Equals => Some(EQUALS_AT),
        GlueKind::Trace => None,
    }
}

/// How the values of a type that is not nullable sit in a word (D3 and D5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WordForm {
    /// A narrow immediate of the type id, holding a value of the machine type.
    Immediate { id: u32, machine: MachineType },
    /// A box of a 64-bit number of the machine type: an object the runtime makes with
    /// `allocate`, whose header names the runtime's descriptor `descriptor`.
    Box {
        machine: MachineType,
        allocate: &'static str,
        descriptor: &'static str,
    },
    /// A share: the word is the reference.
    Share,
    /// A string: the word is the reference, tested by the runtime's one `String` descriptor
    /// (D14 of `strings-as-objects`).
    String,
    /// A function value: the word is the reference to a closure object, tested by `CLOSURE_FLAG`
    /// and its canonical function-type fingerprint (D1 of `shared-function-values`).
    Function,
    /// An `Any`: the word itself.
    Word,
    /// An entry of an enum class (D9 of `data-enum-sealed`): a narrow immediate of the enum
    /// class's type id, which the registry assigns at link and the unit's descriptor of the
    /// enum class holds as its tag, with the ordinal as payload.
    Enum,
}

/// The word form of `ty`, which is not nullable, or `None` for a type that has none (D5): a
/// string, a struct, an enum, a list, a `Heap<T>`, a function value, `Unit`, a reference or a
/// type parameter. A nullable's form is its payload's, with 0 for `null`.
///
/// `Boolean` and `Char` have ids of their own. A number's form follows the machine type
/// `machine` its representation gives (`representation::machine_type`): an integer of 8, 16 or
/// 32 bits and a 32-bit float are immediates, a 64-bit number is a box.
pub(crate) fn word_form(ty: &Type, machine: Option<MachineType>) -> Option<WordForm> {
    match ty {
        Type::Bool => Some(WordForm::Immediate {
            id: word_layout::BOOLEAN,
            machine: types::I8,
        }),
        Type::Char => Some(WordForm::Immediate {
            id: word_layout::CHAR,
            machine: types::I32,
        }),
        Type::Byte | Type::Short | Type::Int | Type::Long | Type::Float | Type::Double => {
            number_form(machine?)
        }
        Type::Rc(_) => Some(WordForm::Share),
        Type::EnumClass(_) => Some(WordForm::Enum),
        Type::String => Some(WordForm::String),
        Type::Fn { .. } => Some(WordForm::Function),
        // An interface value is a word (D2 of `interfaces-and-inheritance`); a test for an
        // interface is the directory's (D16).
        Type::Any | Type::Interface { .. } => Some(WordForm::Word),
        _ => None,
    }
}

/// The word form of a number held in a value of `machine`.
fn number_form(machine: MachineType) -> Option<WordForm> {
    let immediate = |id| Some(WordForm::Immediate { id, machine });
    match machine {
        types::I8 => immediate(word_layout::BYTE),
        types::I16 => immediate(word_layout::SHORT),
        types::I32 => immediate(word_layout::INT),
        types::F32 => immediate(word_layout::FLOAT),
        types::I64 => Some(WordForm::Box {
            machine,
            allocate: BOX_LONG,
            descriptor: prism_runtime::LONG_DESCRIPTOR_SYMBOL,
        }),
        types::F64 => Some(WordForm::Box {
            machine,
            allocate: BOX_DOUBLE,
            descriptor: prism_runtime::DOUBLE_DESCRIPTOR_SYMBOL,
        }),
        _ => None,
    }
}

/// The narrow immediate of the type id `id` holding `value`, of the machine type `machine`:
/// the value in canonical form in the high half, the tag in the low half.
pub(crate) fn tag(
    builder: &mut FunctionBuilder,
    value: Value,
    machine: MachineType,
    id: u32,
) -> Value {
    // Canonical form: a `Float` as its bits, an integer narrower than 32 bits sign-extended to
    // 32, then everything zero-extended to the word. A `Boolean` is 0 or 1 already, and is the
    // one 8-bit kind that is not a number.
    let payload = match machine {
        types::F32 => builder
            .ins()
            .bitcast(types::I32, MemFlagsData::new(), value),
        types::I8 if id != word_layout::BOOLEAN => builder.ins().sextend(types::I32, value),
        types::I16 => builder.ins().sextend(types::I32, value),
        _ => value,
    };
    let wide = builder.ins().uextend(types::I64, payload);
    let shifted = builder
        .ins()
        .ishl_imm_s(wide, i64::from(word_layout::PAYLOAD_SHIFT));
    builder
        .ins()
        .bor_imm_s(shifted, i64::from(word_layout::tag(id)))
}

/// The value of the machine type `machine` in the high half of the narrow immediate `word`.
/// The word must have been tested for the type's tag.
pub(crate) fn untag(builder: &mut FunctionBuilder, word: Value, machine: MachineType) -> Value {
    let payload = builder
        .ins()
        .ushr_imm_s(word, i64::from(word_layout::PAYLOAD_SHIFT));
    match machine {
        types::F32 => {
            let bits = builder.ins().ireduce(types::I32, payload);
            builder.ins().bitcast(types::F32, MemFlagsData::new(), bits)
        }
        types::I64 => payload,
        machine => builder.ins().ireduce(machine, payload),
    }
}

/// Whether `word` is a narrow immediate of the type id `id`, as a `Bool`: its low 32 bits are
/// the type's tag. It reads the word alone.
pub(crate) fn has_tag(builder: &mut FunctionBuilder, word: Value, id: u32) -> Value {
    let low = builder.ins().ireduce(types::I32, word);
    builder
        .ins()
        .icmp_imm_s(IntCC::Equal, low, i64::from(word_layout::tag(id)))
}

/// Whether `word` is a reference to an object, as a `Bool`: not `null` and not an immediate.
/// Rotated right by one bit, an immediate has its bit 0 in the sign bit and is negative,
/// `null` is 0, and a reference is positive. It reads the word alone; only when it holds may
/// anything be loaded through the word.
pub(crate) fn is_reference(builder: &mut FunctionBuilder, word: Value) -> Value {
    let rotated = builder.ins().rotr_imm_s(word, 1);
    builder
        .ins()
        .icmp_imm_s(IntCC::SignedGreaterThan, rotated, 0)
}

/// The descriptor word of the header of the object `reference` refers to: the 8 bytes before
/// the address. `reference` must have passed [`is_reference`].
pub(crate) fn descriptor_word(
    builder: &mut FunctionBuilder,
    pointer: MachineType,
    reference: Value,
) -> Value {
    const OFFSET: i32 = std::mem::offset_of!(prism_runtime::ObjectHeader, descriptor) as i32
        - prism_runtime::HEADER_SIZE as i32;
    builder
        .ins()
        .load(pointer, MemFlagsData::trusted(), reference, OFFSET)
}

/// Whether `ty`, which is not nullable, is tested for without loading anything through the
/// word: an immediate kind, by its tag, or `Any`, which every word but `null` is.
pub(crate) fn tests_in_place(form: WordForm) -> bool {
    matches!(
        form,
        WordForm::Immediate { .. } | WordForm::Word | WordForm::Enum
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// D3's table: the form of a scalar follows its width.
    #[test]
    fn the_word_form_of_a_scalar_follows_its_width() {
        let immediate = |id, machine| Some(WordForm::Immediate { id, machine });
        assert_eq!(
            word_form(&Type::Bool, Some(types::I8)),
            immediate(1, types::I8)
        );
        assert_eq!(
            word_form(&Type::Char, Some(types::I32)),
            immediate(4, types::I32)
        );
        // Today's numbers are 64 bits wide: boxes of the runtime's two descriptors.
        assert_eq!(
            word_form(&Type::Int, Some(types::I64)),
            Some(WordForm::Box {
                machine: types::I64,
                allocate: "prism_rt_box_long",
                descriptor: "prism_rt_long_descriptor",
            })
        );
        assert_eq!(
            word_form(&Type::Double, Some(types::F64)),
            Some(WordForm::Box {
                machine: types::F64,
                allocate: "prism_rt_box_double",
                descriptor: "prism_rt_double_descriptor",
            })
        );
        // The day a number type is 32 bits wide or less, it is an immediate, with the id of
        // its width, and nothing here changes.
        assert_eq!(
            word_form(&Type::Int, Some(types::I32)),
            immediate(5, types::I32)
        );
        assert_eq!(
            word_form(&Type::Int, Some(types::I16)),
            immediate(3, types::I16)
        );
        assert_eq!(
            word_form(&Type::Int, Some(types::I8)),
            immediate(2, types::I8)
        );
        assert_eq!(
            word_form(&Type::Double, Some(types::F32)),
            immediate(6, types::F32)
        );
        assert_eq!(
            word_form(&Type::Rc(Box::new(Type::Int)), Some(types::I64)),
            Some(WordForm::Share)
        );
        assert_eq!(
            word_form(&Type::Any, Some(types::I64)),
            Some(WordForm::Word)
        );
        assert_eq!(
            word_form(&Type::String, Some(types::I64)),
            Some(WordForm::String)
        );
        assert_eq!(
            word_form(
                &Type::Fn {
                    is_compose: false,
                    receiver: false,
                    params: Vec::new(),
                    kinds: Vec::new(),
                    ret: Box::new(Type::Unit),
                },
                Some(types::I64)
            ),
            Some(WordForm::Function)
        );
        // What has no word form yet.
        for ty in [
            Type::Unit,
            Type::Heap(Box::new(Type::Int)),
            Type::Nullable(Box::new(Type::Int)),
        ] {
            assert_eq!(word_form(&ty, Some(types::I64)), None, "{}", ty);
        }
    }

    #[test]
    fn the_glue_of_a_word_is_the_runtimes() {
        assert_eq!(
            glue_function(GlueKind::Drop),
            Some("prism_rt_word_release_at")
        );
        assert_eq!(
            glue_function(GlueKind::Clone),
            Some("prism_rt_word_clone_at")
        );
        assert_eq!(
            glue_function(GlueKind::Equals),
            Some("prism_rt_word_equals_at")
        );
        assert_eq!(glue_function(GlueKind::Trace), None);
        // Each is an entry point of the runtime.
        for name in [
            BOX_LONG,
            BOX_DOUBLE,
            RELEASE_AT,
            CLONE_AT,
            EQUALS,
            EQUALS_AT,
            IS,
            IS_FUNCTION,
            RAISE_CLASS_CAST,
        ] {
            assert!(crate::externals::entry_point(name).is_some(), "{}", name);
        }
    }
}
