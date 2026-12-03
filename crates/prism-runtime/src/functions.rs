//! The table of runtime functions generated code may call (D17 of `codegen-core`): each one's
//! symbol, address and signature, from which the code generator declares its imports and the JIT
//! resolves them.

use crate::access::{
    prism_rt_access_begin, prism_rt_access_depth, prism_rt_access_end, prism_rt_access_truncate,
};
use crate::allocation::{
    prism_rt_allocate, prism_rt_free, prism_rt_reallocate, prism_rt_register_top_level_value,
};
use crate::array::{
    prism_rt_array_copy_into, prism_rt_array_copy_of, prism_rt_array_fill, prism_rt_array_new,
};
use crate::comparable::{prism_rt_double_compare, prism_rt_float_compare};
use crate::errors::{
    prism_rt_copy_error_location, prism_rt_error_is_fatal, prism_rt_error_matches_class,
    prism_rt_fatal, prism_rt_raise, prism_rt_raise_class_cast,
    prism_rt_raise_concurrent_modification, prism_rt_raise_illegal_argument,
    prism_rt_raise_illegal_state, prism_rt_raise_index_out_of_bounds,
    prism_rt_raise_index_out_of_bounds_message, prism_rt_raise_no_such_element,
    prism_rt_raise_unsupported_operation, prism_rt_runtime_error_class,
    prism_rt_runtime_error_message, prism_rt_simple_class_name, prism_rt_throw,
    prism_rt_throwable_location,
};
use crate::function_value::{
    prism_rt_closure_allocate, prism_rt_closure_allocate_part, prism_rt_closure_discard,
    prism_rt_closure_discard_at, prism_rt_closure_drop, prism_rt_closure_equals,
    prism_rt_closure_hash, prism_rt_closure_move, prism_rt_closure_promote,
    prism_rt_closure_retain_in_place, prism_rt_closure_share, prism_rt_closure_share_at,
    prism_rt_closure_text, prism_rt_closure_trace, prism_rt_function_value_equals,
    prism_rt_function_value_equals_at, prism_rt_function_value_equals_word,
    prism_rt_part_closure_release_from_owner, prism_rt_part_closure_store_to_owner,
    prism_rt_trace_function_outside,
};
use crate::object::{
    prism_rt_object_allocate, prism_rt_object_allocate_zeroed, prism_rt_object_release,
    prism_rt_object_release_at, prism_rt_object_retain, prism_rt_runtime_table,
};
use crate::output::{
    prism_rt_print_bool, prism_rt_print_char, prism_rt_print_double, prism_rt_print_float,
    prism_rt_print_int, prism_rt_print_newline,
};
use crate::panic::{
    prism_rt_double_remainder, prism_rt_float_remainder, prism_rt_panic,
    prism_rt_panic_without_location, prism_rt_unlinked_function,
};
use crate::process::prism_rt_exit;
use crate::scalar_glue::{
    prism_rt_equals_16, prism_rt_equals_32, prism_rt_equals_64, prism_rt_equals_8,
    prism_rt_equals_double, prism_rt_equals_float,
};
use crate::stack::{prism_rt_stack_check_failed, prism_rt_stack_check_raise};
use crate::string::{
    prism_rt_bool_to_string, prism_rt_char_to_string, prism_rt_double_to_string,
    prism_rt_float_to_string, prism_rt_int_to_string, prism_rt_long_to_string,
    prism_rt_print_string, prism_rt_string_character, prism_rt_string_concatenate,
    prism_rt_string_equals, prism_rt_string_equals_at, prism_rt_string_template,
};
use crate::unwind::{
    prism_rt_protected_call, prism_rt_protected_call1, prism_rt_protected_call2, prism_rt_unwind,
};
use crate::weak::{
    prism_rt_weak_equals, prism_rt_weak_make, prism_rt_weak_make_word, prism_rt_weak_read,
    prism_rt_weak_read_word,
};
use crate::word::{
    prism_rt_box_double, prism_rt_box_long, prism_rt_class_is, prism_rt_double_hash,
    prism_rt_float_hash, prism_rt_long_hash, prism_rt_removed_word, prism_rt_word_clone_at,
    prism_rt_word_default_text, prism_rt_word_descriptor, prism_rt_word_equals,
    prism_rt_word_equals_at, prism_rt_word_hash, prism_rt_word_identical,
    prism_rt_word_identity_hash, prism_rt_word_is, prism_rt_word_is_function,
    prism_rt_word_release, prism_rt_word_release_at, prism_rt_word_retain, prism_rt_word_to_string,
    prism_rt_word_trace,
};

/// The type of a runtime function's parameter or result, as the code generator maps it to a
/// machine type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeType {
    /// An 8-bit integer: a `Bool` or a `Byte`.
    I8,
    /// A 16-bit integer: a `Short`.
    I16,
    /// A 32-bit integer: a `Char`, a panic kind, a line or column.
    I32,
    /// A 64-bit integer: an `Int` (until the flag day of `numeric-tower`) or a `Long`.
    I64,
    /// A 32-bit float: a `Float`.
    F32,
    /// A 64-bit float: a `Double`.
    F64,
    /// A pointer or a pointer-sized length.
    Pointer,
}

/// One runtime function.
#[derive(Debug, Clone, Copy)]
pub struct RuntimeFunction {
    /// Its symbol, which generated code imports.
    pub name: &'static str,
    /// Its address in this process.
    pub address: RuntimeAddress,
    pub parameters: &'static [RuntimeType],
    /// Its result; `None` for a function returning nothing or never returning.
    pub result: Option<RuntimeType>,
    /// Whether it never returns, so a call of it ends its block.
    pub never_returns: bool,
    /// Whether a call of it can raise an error, which it does as its last action, from a frame
    /// that holds nothing (D9 of `error-unwinding`): a raise site for the records of its caller
    /// (D3).
    pub raises: bool,
}

/// The address of a runtime function.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RuntimeAddress(*const u8);

// SAFETY: the address of a function is immutable and valid on every thread.
unsafe impl Sync for RuntimeAddress {}
unsafe impl Send for RuntimeAddress {}

impl RuntimeAddress {
    /// The address of a function, for the tables of other runtime crates (`prism-compose`).
    pub const fn new(address: *const u8) -> Self {
        RuntimeAddress(address)
    }

    pub fn as_ptr(self) -> *const u8 {
        self.0
    }
}

use RuntimeType::{Pointer, F32, F64, I32, I64, I8};

/// Every `extern "C"` function of the runtime, once each.
pub static RUNTIME_FUNCTIONS: &[RuntimeFunction] = &[
    // The protected call and the raise (D7 and D8 of `error-unwinding`). The register forms
    // return two words, the error and the result, which `unwind::PAIR_RESULT_ENTRIES` names:
    // `result` is the first.
    RuntimeFunction {
        name: "prism_rt_protected_call",
        address: RuntimeAddress(prism_rt_protected_call as *const u8),
        parameters: &[Pointer, Pointer],
        result: Some(I64),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_protected_call1",
        address: RuntimeAddress(prism_rt_protected_call1 as *const u8),
        parameters: &[Pointer, I64],
        result: Some(I64),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_protected_call2",
        address: RuntimeAddress(prism_rt_protected_call2 as *const u8),
        parameters: &[Pointer, I64, I64],
        result: Some(I64),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_unwind",
        address: RuntimeAddress(prism_rt_unwind as *const u8),
        parameters: &[I64],
        result: None,
        never_returns: true,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_raise",
        address: RuntimeAddress(prism_rt_raise as *const u8),
        parameters: &[I32, Pointer, Pointer, Pointer],
        result: None,
        never_returns: true,
        raises: false,
    },
    // The errors of collections (D10 of `kotlin-collections`), raised by the library's classes
    // through private `@TrackCaller` externals.
    RuntimeFunction {
        name: "prism_rt_raise_index_out_of_bounds",
        address: RuntimeAddress(prism_rt_raise_index_out_of_bounds as *const u8),
        parameters: &[I32, I32, Pointer],
        result: None,
        never_returns: true,
        raises: true,
    },
    // `valueOf` of an enum class (D9 of `data-enum-sealed`): the descriptor, a borrowed
    // string, the location record; the ordinal, or `IllegalArgumentException`.
    RuntimeFunction {
        name: "prism_rt_enum_value_of",
        address: RuntimeAddress(crate::enum_class::prism_rt_enum_value_of as *const u8),
        parameters: &[Pointer, Pointer, Pointer],
        result: Some(I32),
        never_returns: false,
        raises: true,
    },
    RuntimeFunction {
        name: "prism_rt_raise_no_such_element",
        address: RuntimeAddress(prism_rt_raise_no_such_element as *const u8),
        parameters: &[Pointer, Pointer],
        result: None,
        never_returns: true,
        raises: true,
    },
    RuntimeFunction {
        name: "prism_rt_raise_unsupported_operation",
        address: RuntimeAddress(prism_rt_raise_unsupported_operation as *const u8),
        parameters: &[Pointer, Pointer],
        result: None,
        never_returns: true,
        raises: true,
    },
    RuntimeFunction {
        name: "prism_rt_raise_illegal_state",
        address: RuntimeAddress(prism_rt_raise_illegal_state as *const u8),
        parameters: &[Pointer, Pointer],
        result: None,
        never_returns: true,
        raises: true,
    },
    RuntimeFunction {
        name: "prism_rt_raise_index_out_of_bounds_message",
        address: RuntimeAddress(prism_rt_raise_index_out_of_bounds_message as *const u8),
        parameters: &[Pointer, Pointer],
        result: None,
        never_returns: true,
        raises: true,
    },
    RuntimeFunction {
        name: "prism_rt_raise_illegal_argument",
        address: RuntimeAddress(prism_rt_raise_illegal_argument as *const u8),
        parameters: &[Pointer, Pointer],
        result: None,
        never_returns: true,
        raises: true,
    },
    RuntimeFunction {
        name: "prism_rt_raise_concurrent_modification",
        address: RuntimeAddress(prism_rt_raise_concurrent_modification as *const u8),
        parameters: &[Pointer],
        result: None,
        never_returns: true,
        raises: true,
    },
    // The runtime's arrays (D3 of `kotlin-collections`): what `WordArray` and `IntArray` do
    // beyond their inline `size`, `get` and `set`. Each raises before it changes anything.
    RuntimeFunction {
        name: "prism_rt_removed_word",
        address: RuntimeAddress(prism_rt_removed_word as *const u8),
        parameters: &[],
        result: Some(I64),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_array_new",
        address: RuntimeAddress(prism_rt_array_new as *const u8),
        parameters: &[I32, I32, Pointer],
        result: Some(Pointer),
        never_returns: false,
        raises: true,
    },
    RuntimeFunction {
        name: "prism_rt_array_copy_of",
        address: RuntimeAddress(prism_rt_array_copy_of as *const u8),
        parameters: &[Pointer, I32, Pointer],
        result: Some(Pointer),
        never_returns: false,
        raises: true,
    },
    RuntimeFunction {
        name: "prism_rt_array_copy_into",
        address: RuntimeAddress(prism_rt_array_copy_into as *const u8),
        parameters: &[Pointer, Pointer, I32, I32, I32, Pointer],
        result: None,
        never_returns: false,
        raises: true,
    },
    RuntimeFunction {
        name: "prism_rt_array_fill",
        address: RuntimeAddress(prism_rt_array_fill as *const u8),
        parameters: &[Pointer, I64, I32, I32, Pointer],
        result: None,
        never_returns: false,
        raises: true,
    },
    RuntimeFunction {
        name: "prism_rt_raise_class_cast",
        address: RuntimeAddress(prism_rt_raise_class_cast as *const u8),
        parameters: &[I64, Pointer, Pointer, Pointer, Pointer],
        result: None,
        never_returns: true,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_access_truncate",
        address: RuntimeAddress(prism_rt_access_truncate as *const u8),
        parameters: &[I64],
        result: None,
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_fatal",
        address: RuntimeAddress(prism_rt_fatal as *const u8),
        parameters: &[Pointer],
        result: None,
        never_returns: true,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_access_begin",
        address: RuntimeAddress(prism_rt_access_begin as *const u8),
        parameters: &[Pointer, Pointer, I8, Pointer],
        result: Some(I64),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_access_depth",
        address: RuntimeAddress(prism_rt_access_depth as *const u8),
        parameters: &[],
        result: Some(I64),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_access_end",
        address: RuntimeAddress(prism_rt_access_end as *const u8),
        parameters: &[I64, I64],
        result: None,
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_reallocate",
        address: RuntimeAddress(prism_rt_reallocate as *const u8),
        parameters: &[Pointer, Pointer, Pointer, Pointer],
        result: Some(Pointer),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_print_int",
        address: RuntimeAddress(prism_rt_print_int as *const u8),
        parameters: &[I64],
        result: None,
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_print_float",
        address: RuntimeAddress(prism_rt_print_float as *const u8),
        parameters: &[F32],
        result: None,
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_float_remainder",
        address: RuntimeAddress(prism_rt_float_remainder as *const u8),
        parameters: &[F32, F32],
        result: Some(F32),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_long_to_string",
        address: RuntimeAddress(prism_rt_long_to_string as *const u8),
        parameters: &[I64],
        result: Some(Pointer),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_float_to_string",
        address: RuntimeAddress(prism_rt_float_to_string as *const u8),
        parameters: &[F32],
        result: Some(Pointer),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_print_double",
        address: RuntimeAddress(prism_rt_print_double as *const u8),
        parameters: &[F64],
        result: None,
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_print_bool",
        address: RuntimeAddress(prism_rt_print_bool as *const u8),
        parameters: &[I8],
        result: None,
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_print_char",
        address: RuntimeAddress(prism_rt_print_char as *const u8),
        parameters: &[I32],
        result: None,
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_print_newline",
        address: RuntimeAddress(prism_rt_print_newline as *const u8),
        parameters: &[],
        result: None,
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_double_remainder",
        address: RuntimeAddress(prism_rt_double_remainder as *const u8),
        parameters: &[F64, F64],
        result: Some(F64),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_panic",
        address: RuntimeAddress(prism_rt_panic as *const u8),
        parameters: &[I32, Pointer, Pointer, Pointer, Pointer, I32, I32],
        result: None,
        never_returns: true,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_panic_without_location",
        address: RuntimeAddress(prism_rt_panic_without_location as *const u8),
        parameters: &[I32],
        result: None,
        never_returns: true,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_string_concatenate",
        address: RuntimeAddress(prism_rt_string_concatenate as *const u8),
        parameters: &[Pointer, Pointer],
        result: Some(Pointer),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_string_template",
        address: RuntimeAddress(prism_rt_string_template as *const u8),
        parameters: &[Pointer, Pointer],
        result: Some(Pointer),
        never_returns: false,
        raises: false,
    },
    // The entries of a closure's descriptor and the promoting share (`function_value`).
    RuntimeFunction {
        name: "prism_rt_closure_allocate",
        address: RuntimeAddress(prism_rt_closure_allocate as *const u8),
        parameters: &[Pointer],
        result: Some(Pointer),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_function_value_equals",
        address: RuntimeAddress(prism_rt_function_value_equals as *const u8),
        parameters: &[Pointer, Pointer],
        result: Some(I8),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_function_value_equals_word",
        address: RuntimeAddress(prism_rt_function_value_equals_word as *const u8),
        parameters: &[Pointer, I64],
        result: Some(I8),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_closure_share",
        address: RuntimeAddress(prism_rt_closure_share as *const u8),
        parameters: &[Pointer],
        result: Some(Pointer),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_closure_share_at",
        address: RuntimeAddress(prism_rt_closure_share_at as *const u8),
        parameters: &[Pointer, Pointer],
        result: None,
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_closure_promote",
        address: RuntimeAddress(prism_rt_closure_promote as *const u8),
        parameters: &[Pointer],
        result: Some(Pointer),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_closure_move",
        address: RuntimeAddress(prism_rt_closure_move as *const u8),
        parameters: &[Pointer],
        result: Some(Pointer),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_closure_discard",
        address: RuntimeAddress(prism_rt_closure_discard as *const u8),
        parameters: &[Pointer],
        result: None,
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_closure_discard_at",
        address: RuntimeAddress(prism_rt_closure_discard_at as *const u8),
        parameters: &[Pointer],
        result: None,
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_closure_drop",
        address: RuntimeAddress(prism_rt_closure_drop as *const u8),
        parameters: &[Pointer],
        result: None,
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_closure_trace",
        address: RuntimeAddress(prism_rt_closure_trace as *const u8),
        parameters: &[Pointer, Pointer, Pointer],
        result: None,
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_closure_equals",
        address: RuntimeAddress(prism_rt_closure_equals as *const u8),
        parameters: &[Pointer, Pointer],
        result: Some(I8),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_closure_hash",
        address: RuntimeAddress(prism_rt_closure_hash as *const u8),
        parameters: &[Pointer],
        result: Some(I32),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_closure_text",
        address: RuntimeAddress(prism_rt_closure_text as *const u8),
        parameters: &[Pointer],
        result: Some(Pointer),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_closure_allocate_part",
        address: RuntimeAddress(prism_rt_closure_allocate_part as *const u8),
        parameters: &[Pointer],
        result: Some(Pointer),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_closure_retain_in_place",
        address: RuntimeAddress(prism_rt_closure_retain_in_place as *const u8),
        parameters: &[Pointer],
        result: None,
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_part_closure_store_to_owner",
        address: RuntimeAddress(prism_rt_part_closure_store_to_owner as *const u8),
        parameters: &[Pointer, Pointer],
        result: None,
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_part_closure_release_from_owner",
        address: RuntimeAddress(prism_rt_part_closure_release_from_owner as *const u8),
        parameters: &[Pointer, Pointer],
        result: None,
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_trace_function_outside",
        address: RuntimeAddress(prism_rt_trace_function_outside as *const u8),
        parameters: &[Pointer, Pointer, Pointer],
        result: None,
        never_returns: false,
        raises: false,
    },
    // The equality glue of every function type (`function_value`).
    RuntimeFunction {
        name: "prism_rt_function_value_equals_at",
        address: RuntimeAddress(prism_rt_function_value_equals_at as *const u8),
        parameters: &[Pointer, Pointer],
        result: Some(I8),
        never_returns: false,
        raises: false,
    },
    // The equality glue of the scalars and of kept references (`scalar_glue`).
    RuntimeFunction {
        name: "prism_rt_equals_8",
        address: RuntimeAddress(prism_rt_equals_8 as *const u8),
        parameters: &[Pointer, Pointer],
        result: Some(I8),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_equals_16",
        address: RuntimeAddress(prism_rt_equals_16 as *const u8),
        parameters: &[Pointer, Pointer],
        result: Some(I8),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_equals_32",
        address: RuntimeAddress(prism_rt_equals_32 as *const u8),
        parameters: &[Pointer, Pointer],
        result: Some(I8),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_equals_64",
        address: RuntimeAddress(prism_rt_equals_64 as *const u8),
        parameters: &[Pointer, Pointer],
        result: Some(I8),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_equals_float",
        address: RuntimeAddress(prism_rt_equals_float as *const u8),
        parameters: &[Pointer, Pointer],
        result: Some(I8),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_equals_double",
        address: RuntimeAddress(prism_rt_equals_double as *const u8),
        parameters: &[Pointer, Pointer],
        result: Some(I8),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_string_equals",
        address: RuntimeAddress(prism_rt_string_equals as *const u8),
        parameters: &[Pointer, Pointer],
        result: Some(I8),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_string_character",
        address: RuntimeAddress(prism_rt_string_character as *const u8),
        parameters: &[Pointer, I64, Pointer],
        result: Some(I32),
        never_returns: false,
        raises: true,
    },
    RuntimeFunction {
        name: "prism_rt_string_compare",
        address: RuntimeAddress(crate::string::prism_rt_string_compare as *const u8),
        parameters: &[Pointer, Pointer],
        result: Some(I32),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_string_hash",
        address: RuntimeAddress(crate::string::prism_rt_string_hash as *const u8),
        parameters: &[Pointer],
        result: Some(I32),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_data_equals",
        address: RuntimeAddress(crate::data_class::prism_rt_data_equals as *const u8),
        parameters: &[Pointer, Pointer, Pointer],
        result: Some(I8),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_data_equals_member",
        address: RuntimeAddress(crate::data_class::prism_rt_data_equals_member as *const u8),
        parameters: &[Pointer, Pointer, Pointer],
        result: Some(I8),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_data_hash_member",
        address: RuntimeAddress(crate::data_class::prism_rt_data_hash_member as *const u8),
        parameters: &[Pointer, Pointer],
        result: Some(I32),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_data_text_member",
        address: RuntimeAddress(crate::data_class::prism_rt_data_text_member as *const u8),
        parameters: &[Pointer, Pointer],
        result: Some(Pointer),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_string_substring",
        address: RuntimeAddress(crate::string::prism_rt_string_substring as *const u8),
        parameters: &[Pointer, I32, I32, Pointer],
        result: Some(Pointer),
        never_returns: false,
        raises: true,
    },
    RuntimeFunction {
        name: "prism_rt_string_index_of",
        address: RuntimeAddress(crate::string::prism_rt_string_index_of as *const u8),
        parameters: &[Pointer, Pointer, I32, I8],
        result: Some(I32),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_string_last_index_of",
        address: RuntimeAddress(crate::string::prism_rt_string_last_index_of as *const u8),
        parameters: &[Pointer, Pointer, I32, I8],
        result: Some(I32),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_string_index_of_char",
        address: RuntimeAddress(crate::string::prism_rt_string_index_of_char as *const u8),
        parameters: &[Pointer, I32, I32, I8],
        result: Some(I32),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_string_last_index_of_char",
        address: RuntimeAddress(crate::string::prism_rt_string_last_index_of_char as *const u8),
        parameters: &[Pointer, I32, I32, I8],
        result: Some(I32),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_string_region_matches",
        address: RuntimeAddress(crate::string::prism_rt_string_region_matches as *const u8),
        parameters: &[Pointer, I32, Pointer, I32, I32, I8],
        result: Some(I8),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_string_lowercase",
        address: RuntimeAddress(crate::string::prism_rt_string_lowercase as *const u8),
        parameters: &[Pointer],
        result: Some(Pointer),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_string_uppercase",
        address: RuntimeAddress(crate::string::prism_rt_string_uppercase as *const u8),
        parameters: &[Pointer],
        result: Some(Pointer),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_string_replace",
        address: RuntimeAddress(crate::string::prism_rt_string_replace as *const u8),
        parameters: &[Pointer, Pointer, Pointer, I8],
        result: Some(Pointer),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_string_replace_char",
        address: RuntimeAddress(crate::string::prism_rt_string_replace_char as *const u8),
        parameters: &[Pointer, I32, I32, I8],
        result: Some(Pointer),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_string_repeat",
        address: RuntimeAddress(crate::string::prism_rt_string_repeat as *const u8),
        parameters: &[Pointer, I32, Pointer],
        result: Some(Pointer),
        never_returns: false,
        raises: true,
    },
    RuntimeFunction {
        name: "prism_rt_string_to_int",
        address: RuntimeAddress(crate::string::prism_rt_string_to_int as *const u8),
        parameters: &[Pointer],
        result: Some(I64),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_string_is_double",
        address: RuntimeAddress(crate::string::prism_rt_string_is_double as *const u8),
        parameters: &[Pointer],
        result: Some(I8),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_string_to_double",
        address: RuntimeAddress(crate::string::prism_rt_string_to_double as *const u8),
        parameters: &[Pointer],
        result: Some(F64),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_number_format",
        address: RuntimeAddress(crate::string::prism_rt_number_format as *const u8),
        parameters: &[Pointer, Pointer],
        result: None,
        never_returns: true,
        raises: true,
    },
    RuntimeFunction {
        name: "prism_rt_string_negative_count",
        address: RuntimeAddress(crate::string::prism_rt_string_negative_count as *const u8),
        parameters: &[I32, I32, Pointer],
        result: None,
        never_returns: true,
        raises: true,
    },
    RuntimeFunction {
        name: "prism_rt_string_empty",
        address: RuntimeAddress(crate::string::prism_rt_string_empty as *const u8),
        parameters: &[Pointer],
        result: None,
        never_returns: true,
        raises: true,
    },
    RuntimeFunction {
        name: "prism_rt_string_equals_at",
        address: RuntimeAddress(prism_rt_string_equals_at as *const u8),
        parameters: &[Pointer, Pointer],
        result: Some(I8),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_print_string",
        address: RuntimeAddress(prism_rt_print_string as *const u8),
        parameters: &[Pointer],
        result: None,
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_int_to_string",
        address: RuntimeAddress(prism_rt_int_to_string as *const u8),
        parameters: &[I32],
        result: Some(Pointer),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_double_to_string",
        address: RuntimeAddress(prism_rt_double_to_string as *const u8),
        parameters: &[F64],
        result: Some(Pointer),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_bool_to_string",
        address: RuntimeAddress(prism_rt_bool_to_string as *const u8),
        parameters: &[I8],
        result: Some(Pointer),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_char_to_string",
        address: RuntimeAddress(prism_rt_char_to_string as *const u8),
        parameters: &[I32],
        result: Some(Pointer),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_allocate",
        address: RuntimeAddress(prism_rt_allocate as *const u8),
        parameters: &[Pointer, Pointer],
        result: Some(Pointer),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_free",
        address: RuntimeAddress(prism_rt_free as *const u8),
        parameters: &[Pointer, Pointer, Pointer],
        result: None,
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_register_top_level_value",
        address: RuntimeAddress(prism_rt_register_top_level_value as *const u8),
        parameters: &[Pointer, Pointer, Pointer],
        result: None,
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_stack_check_failed",
        address: RuntimeAddress(prism_rt_stack_check_failed as *const u8),
        parameters: &[Pointer, I8],
        result: Some(I8),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_stack_check_raise",
        address: RuntimeAddress(prism_rt_stack_check_raise as *const u8),
        parameters: &[Pointer, Pointer, I64],
        result: None,
        never_returns: false,
        raises: true,
    },
    RuntimeFunction {
        name: "prism_rt_unlinked_function",
        address: RuntimeAddress(prism_rt_unlinked_function as *const u8),
        parameters: &[],
        result: None,
        never_returns: true,
        raises: false,
    },
    // The object entry points (D5 and D6 of `object-headers`): a new object of a descriptor,
    // created at a location; one more reference; one less, by reference or by its place.
    RuntimeFunction {
        name: "prism_rt_object_allocate",
        address: RuntimeAddress(prism_rt_object_allocate as *const u8),
        parameters: &[Pointer, Pointer],
        result: Some(Pointer),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_object_allocate_zeroed",
        address: RuntimeAddress(prism_rt_object_allocate_zeroed as *const u8),
        parameters: &[Pointer, Pointer],
        result: Some(Pointer),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_object_retain",
        address: RuntimeAddress(prism_rt_object_retain as *const u8),
        parameters: &[Pointer],
        result: None,
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_object_release",
        address: RuntimeAddress(prism_rt_object_release as *const u8),
        parameters: &[Pointer],
        result: None,
        never_returns: false,
        raises: false,
    },
    // Weak-reference cells and word-form weak entries (`weak-references` D1, D4).
    RuntimeFunction {
        name: "prism_rt_weak_make",
        address: RuntimeAddress(prism_rt_weak_make as *const u8),
        parameters: &[Pointer],
        result: Some(Pointer),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_weak_read",
        address: RuntimeAddress(prism_rt_weak_read as *const u8),
        parameters: &[Pointer],
        result: Some(Pointer),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_weak_make_word",
        address: RuntimeAddress(prism_rt_weak_make_word as *const u8),
        parameters: &[I64],
        result: Some(I64),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_weak_read_word",
        address: RuntimeAddress(prism_rt_weak_read_word as *const u8),
        parameters: &[I64],
        result: Some(I64),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_weak_equals",
        address: RuntimeAddress(prism_rt_weak_equals as *const u8),
        parameters: &[I64, I64],
        result: Some(I8),
        never_returns: false,
        raises: true,
    },
    RuntimeFunction {
        name: "prism_rt_box_long",
        address: RuntimeAddress(prism_rt_box_long as *const u8),
        parameters: &[I64, Pointer],
        result: Some(I64),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_box_double",
        address: RuntimeAddress(prism_rt_box_double as *const u8),
        parameters: &[F64, Pointer],
        result: Some(I64),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_word_retain",
        address: RuntimeAddress(prism_rt_word_retain as *const u8),
        parameters: &[I64],
        result: None,
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_word_release",
        address: RuntimeAddress(prism_rt_word_release as *const u8),
        parameters: &[I64],
        result: None,
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_word_release_at",
        address: RuntimeAddress(prism_rt_word_release_at as *const u8),
        parameters: &[Pointer],
        result: None,
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_word_clone_at",
        address: RuntimeAddress(prism_rt_word_clone_at as *const u8),
        parameters: &[Pointer, Pointer],
        result: None,
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_word_trace",
        address: RuntimeAddress(prism_rt_word_trace as *const u8),
        parameters: &[I64, Pointer, Pointer],
        result: None,
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_pend_error",
        address: RuntimeAddress(crate::pending::prism_rt_pend_error as *const u8),
        parameters: &[I64],
        result: None,
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_word_equals",
        address: RuntimeAddress(prism_rt_word_equals as *const u8),
        parameters: &[I64, I64],
        result: Some(I8),
        never_returns: false,
        raises: true,
    },
    RuntimeFunction {
        name: "prism_rt_word_equals_at",
        address: RuntimeAddress(prism_rt_word_equals_at as *const u8),
        parameters: &[Pointer, Pointer],
        result: Some(I8),
        never_returns: false,
        raises: true,
    },
    RuntimeFunction {
        name: "prism_rt_word_identical_at",
        address: RuntimeAddress(crate::word::prism_rt_word_identical_at as *const u8),
        parameters: &[Pointer, Pointer],
        result: Some(I8),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_word_hash",
        address: RuntimeAddress(prism_rt_word_hash as *const u8),
        parameters: &[Pointer],
        result: Some(I32),
        never_returns: false,
        raises: true,
    },
    RuntimeFunction {
        name: "prism_rt_word_hash_pending",
        address: RuntimeAddress(crate::word::prism_rt_word_hash_pending as *const u8),
        parameters: &[Pointer],
        result: Some(I32),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_word_to_string_pending",
        address: RuntimeAddress(crate::word::prism_rt_word_to_string_pending as *const u8),
        parameters: &[Pointer],
        result: Some(Pointer),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_raise_pending_releasing",
        address: RuntimeAddress(crate::pending::prism_rt_raise_pending_releasing as *const u8),
        parameters: &[Pointer],
        result: None,
        never_returns: false,
        raises: true,
    },
    RuntimeFunction {
        name: "prism_rt_long_hash",
        address: RuntimeAddress(prism_rt_long_hash as *const u8),
        parameters: &[I64],
        result: Some(I32),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_float_hash",
        address: RuntimeAddress(prism_rt_float_hash as *const u8),
        parameters: &[F32],
        result: Some(I32),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_double_hash",
        address: RuntimeAddress(prism_rt_double_hash as *const u8),
        parameters: &[F64],
        result: Some(I32),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_float_compare",
        address: RuntimeAddress(prism_rt_float_compare as *const u8),
        parameters: &[F32, F32],
        result: Some(I32),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_double_compare",
        address: RuntimeAddress(prism_rt_double_compare as *const u8),
        parameters: &[F64, F64],
        result: Some(I32),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_word_to_string",
        address: RuntimeAddress(prism_rt_word_to_string as *const u8),
        parameters: &[Pointer],
        result: Some(Pointer),
        never_returns: false,
        raises: true,
    },
    RuntimeFunction {
        name: "prism_rt_word_identical",
        address: RuntimeAddress(prism_rt_word_identical as *const u8),
        parameters: &[I64, I64],
        result: Some(I8),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_word_identity_hash",
        address: RuntimeAddress(prism_rt_word_identity_hash as *const u8),
        parameters: &[Pointer],
        result: Some(I32),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_word_default_text",
        address: RuntimeAddress(prism_rt_word_default_text as *const u8),
        parameters: &[Pointer],
        result: Some(Pointer),
        never_returns: false,
        raises: true,
    },
    RuntimeFunction {
        name: "prism_rt_word_is",
        address: RuntimeAddress(prism_rt_word_is as *const u8),
        parameters: &[I64, Pointer],
        result: Some(I8),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_word_is_function",
        address: RuntimeAddress(prism_rt_word_is_function as *const u8),
        parameters: &[I64, Pointer],
        result: Some(I8),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_word_descriptor",
        address: RuntimeAddress(prism_rt_word_descriptor as *const u8),
        parameters: &[I64],
        result: Some(Pointer),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_class_is",
        address: RuntimeAddress(prism_rt_class_is as *const u8),
        parameters: &[I64, I64, I32],
        result: Some(I8),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_object_release_at",
        address: RuntimeAddress(prism_rt_object_release_at as *const u8),
        parameters: &[Pointer],
        result: None,
        never_returns: false,
        raises: false,
    },
    // The runtime table, which gives foreign code the object entry points (D12 of
    // `object-headers`).
    RuntimeFunction {
        name: "prism_rt_runtime_table",
        address: RuntimeAddress(prism_rt_runtime_table as *const u8),
        parameters: &[],
        result: Some(Pointer),
        never_returns: false,
        raises: false,
    },
    // The external of `/prism/system`'s `exitProcess` (D10 of `standard-library`).
    RuntimeFunction {
        name: "prism_rt_exit",
        address: RuntimeAddress(prism_rt_exit as *const u8),
        parameters: &[I32],
        result: None,
        never_returns: true,
        raises: false,
    },
    // The externals of `/prism/core/exceptions` (D1 of `exceptions-surface`).
    RuntimeFunction {
        name: "prism_rt_simple_class_name",
        address: RuntimeAddress(prism_rt_simple_class_name as *const u8),
        parameters: &[Pointer],
        result: Some(Pointer),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_throwable_location",
        address: RuntimeAddress(prism_rt_throwable_location as *const u8),
        parameters: &[Pointer],
        result: Some(I64),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_throw",
        address: RuntimeAddress(prism_rt_throw as *const u8),
        parameters: &[Pointer],
        result: None,
        never_returns: true,
        raises: true,
    },
    // Runtime error matching and materialization for `try`/`catch`/`finally` (D4, D6 of
    // `exceptions-surface`).
    RuntimeFunction {
        name: "prism_rt_error_matches_class",
        address: RuntimeAddress(prism_rt_error_matches_class as *const u8),
        parameters: &[Pointer, I64],
        result: Some(I8),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_error_is_fatal",
        address: RuntimeAddress(prism_rt_error_is_fatal as *const u8),
        parameters: &[Pointer],
        result: Some(I8),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_runtime_error_class",
        address: RuntimeAddress(prism_rt_runtime_error_class as *const u8),
        parameters: &[Pointer],
        result: Some(I32),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_runtime_error_message",
        address: RuntimeAddress(prism_rt_runtime_error_message as *const u8),
        parameters: &[Pointer],
        result: Some(Pointer),
        never_returns: false,
        raises: false,
    },
    RuntimeFunction {
        name: "prism_rt_copy_error_location",
        address: RuntimeAddress(prism_rt_copy_error_location as *const u8),
        parameters: &[Pointer, Pointer],
        result: None,
        never_returns: false,
        raises: false,
    },
];

/// The runtime function named `name`.
pub fn runtime_function(name: &str) -> Option<&'static RuntimeFunction> {
    RUNTIME_FUNCTIONS
        .iter()
        .find(|function| function.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    /// The `extern "C"` functions this crate's sources define, read from the sources themselves
    /// so a function added without a table entry fails this test.
    fn exported_functions() -> HashSet<String> {
        let sources = [
            include_str!("access.rs"),
            include_str!("output.rs"),
            include_str!("panic.rs"),
            include_str!("double.rs"),
            include_str!("allocation.rs"),
            include_str!("string/mod.rs"),
            include_str!("string/entries.rs"),
            include_str!("string/object.rs"),
            include_str!("string/create.rs"),
            include_str!("string/index.rs"),
            include_str!("string/compare.rs"),
            include_str!("string/convert.rs"),
            include_str!("string/template.rs"),
            include_str!("string/library.rs"),
            include_str!("array.rs"),
            include_str!("stack.rs"),
            include_str!("process.rs"),
            include_str!("function_value.rs"),
            include_str!("object.rs"),
            include_str!("weak.rs"),
            include_str!("word.rs"),
            include_str!("data_class.rs"),
            include_str!("enum_class.rs"),
            include_str!("pending.rs"),
            include_str!("errors.rs"),
            include_str!("unwind.rs"),
            include_str!("scalar_glue.rs"),
            include_str!("comparable.rs"),
        ];
        // The trampoline's entries, defined in assembly and declared in an `extern` block.
        let mut names: HashSet<String> = [
            "prism_rt_protected_call",
            "prism_rt_protected_call1",
            "prism_rt_protected_call2",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        for source in sources {
            for line in source.lines() {
                let line = line.trim_start();
                let Some(rest) = line
                    .strip_prefix("pub extern \"C\" fn ")
                    .or_else(|| line.strip_prefix("pub unsafe extern \"C\" fn "))
                else {
                    continue;
                };
                let name: String = rest
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || *c == '_')
                    .collect();
                // `comparable.rs`'s per-kind entries fill tables, not the runtime table.
                if name.starts_with("prism_rt_") {
                    names.insert(name);
                }
            }
        }
        names
    }

    #[test]
    fn every_exported_function_is_listed_once() {
        let listed: Vec<&str> = RUNTIME_FUNCTIONS.iter().map(|f| f.name).collect();
        let unique: HashSet<&str> = listed.iter().copied().collect();
        assert_eq!(listed.len(), unique.len(), "a function is listed twice");
        let exported = exported_functions();
        let listed: HashSet<String> = unique.iter().map(|s| s.to_string()).collect();
        assert_eq!(listed, exported);
        for function in RUNTIME_FUNCTIONS {
            assert!(!function.address.as_ptr().is_null());
            assert!(!(function.never_returns && function.result.is_some()));
        }
        assert!(runtime_function("prism_rt_panic").is_some_and(|f| f.never_returns));
    }
}
