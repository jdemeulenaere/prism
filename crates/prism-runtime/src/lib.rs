//! `prism-runtime`: the functions that generated Prism code calls, and the process state behind
//! them (D17 of `codegen-core`).
//!
//! Generated code calls the `extern "C"` functions named `prism_rt_*` directly, by symbol: the
//! Tier 1 JIT registers every entry of [`RUNTIME_FUNCTIONS`] with its symbol table, and declares
//! each import with the signature the entry records. The runtime is never reloaded, so these
//! calls do not go through the function table.
//!
//! A run is bracketed by [`start`], which records the program's arguments, whether stdout is a
//! terminal and whether allocations are checked, and [`finish`], which flushes the program's
//! output and reports the allocations still live under the check. Every allocation goes through
//! [`prism_rt_allocate`] and [`prism_rt_free`], over the pool allocator ([`pool`]); a string is
//! a reference to an immutable object of the runtime's string descriptor, made by the string
//! functions and freed with its last reference (D2 and D17 of `strings-as-objects`). A runtime
//! error
//! ([`prism_rt_panic`]) flushes the output, reports the error and ends the process with status
//! [`PANIC_EXIT_STATUS`], without unwinding (D12).
//!
//! Generated code also reads one runtime static, [`STACK_LIMIT`], to detect a stack overflow
//! before it reaches the guard page. The same check is where the program thread applies a
//! reload a watch session prepared ([`reload`], D3 of `hot-reload`): the session interrupts the
//! limit, and the check's cold path, [`prism_rt_stack_check_failed`], applies the reload.
//!
//! Shares are objects ([`object`]): contents preceded by a 16-byte header, a count word and the
//! address of a type descriptor, allocated by [`prism_rt_object_allocate`] and destroyed
//! through their descriptor when [`prism_rt_object_release`] gives up the last reference (D5 to
//! D7 of `object-headers`). The layout's types are `prism-object`'s, re-exported here.
//!
//! This crate depends only on `prism-object`, the layout of objects, which depends on nothing,
//! so Tier 2 can link it into native executables without Cranelift (D1).

mod access;
mod allocation;
pub mod allocation_counter;
mod array;
pub mod comparable;
mod data_class;
mod double;
mod enum_class;
pub mod errors;
mod function_value;
mod functions;
mod kproperty;
mod object;
mod output;
mod panic;
mod pending;
pub mod pool;
mod process;
pub mod reload;
mod scalar_glue;
pub mod stack;
mod string;
pub use string::{
    literal_contents, string_descriptor, SharedString, StringView, STRING_DESCRIPTOR_SYMBOL,
};
pub mod type_registry;
pub mod unwind;
mod weak;
mod word;

pub use access::{
    held_accesses, prism_rt_access_begin, prism_rt_access_depth, prism_rt_access_end,
    prism_rt_access_truncate,
};
pub use allocation::{
    allocation_layout, allocation_statistics, prism_rt_allocate, prism_rt_free,
    prism_rt_reallocate, prism_rt_register_top_level_value, set_finish_report, test_lock,
    AllocationMap, AllocationStatistics, DropFunction, FinishReport, InvalidFree,
    ALLOCATION_CHECK_EXIT_STATUS, FREED_BYTE, FREED_MEMORY_WRITTEN_MESSAGE, FRESH_BYTE,
    INVALID_FREE_MESSAGE, QUARANTINE_ALLOCATIONS, QUARANTINE_BYTES, TOP_LEVEL_VALUE_DROPPED,
};
pub use array::array_list_refill;
pub use comparable::{prism_rt_double_compare, prism_rt_float_compare};
pub use double::format_double;
pub use errors::{
    error_descriptor, prism_rt_copy_error_location, prism_rt_error_is_fatal,
    prism_rt_error_matches_class, prism_rt_runtime_error_class, prism_rt_runtime_error_message,
    prism_rt_simple_class_name, prism_rt_throw, prism_rt_throwable_location,
    ERROR_DESCRIPTOR_SYMBOL, REPORTING_ERROR_MESSAGE,
};
pub use function_value::{
    prism_rt_closure_allocate, prism_rt_closure_allocate_part, prism_rt_closure_discard,
    prism_rt_closure_discard_at, prism_rt_closure_drop, prism_rt_closure_equals,
    prism_rt_closure_hash, prism_rt_closure_move, prism_rt_closure_promote,
    prism_rt_closure_retain_in_place, prism_rt_closure_share, prism_rt_closure_share_at,
    prism_rt_closure_text, prism_rt_closure_trace, prism_rt_function_value_equals,
    prism_rt_function_value_equals_at, prism_rt_function_value_equals_word,
    prism_rt_part_closure_release_from_owner, prism_rt_part_closure_store_to_owner,
    prism_rt_trace_function_outside, Descriptor, FrameClosure, FunctionValue, StaticClosure,
    FRAME_CLOSURE_KEPT_MESSAGE,
};
pub use functions::{
    runtime_function, RuntimeAddress, RuntimeFunction, RuntimeType, RUNTIME_FUNCTIONS,
};
pub use kproperty::{kproperty_descriptor, KPROPERTY_DESCRIPTOR_SYMBOL};
pub use object::{
    clear_tracked_objects, cycle_pass_count, has_pending_cycle_check, is_object_run_quiescent,
    object_activity, object_report, prism_rt_object_allocate, prism_rt_object_allocate_zeroed,
    prism_rt_object_release, prism_rt_object_release_at, prism_rt_object_retain,
    prism_rt_runtime_table, record_object_activity, report_new_cycles, request_cycle_check,
    run_pending_cycle_check, take_cycle_check_request, tracking_objects, write_cycle_report,
    FRAME_CLOSURE_RETAINED_MESSAGE, OBJECT_THREAD_MESSAGE,
};
pub use output::{
    finish, flush_output, format_bool, format_char, format_int, prism_rt_print_bool,
    prism_rt_print_char, prism_rt_print_double, prism_rt_print_float, prism_rt_print_int,
    prism_rt_print_newline, set_line_hook, start, start_with_tracking, write_output, LineHook,
    OUTPUT_BUFFER_SIZE,
};
pub use panic::{
    panic_at_location, panic_message, panic_without_location, prism_rt_double_remainder,
    prism_rt_float_remainder, prism_rt_panic, prism_rt_panic_without_location,
    prism_rt_unlinked_function, set_watch_mode, CallerLocation, PanicKind, StopHandler,
    PANIC_EXIT_STATUS,
};
/// The layout of a closure's descriptor: `prism-object`'s (D1 of `shared-function-values`).
pub use prism_object::closure;
/// The uniform word's encoding: `prism-object`'s constants (D1 and D2 of `uniform-words`).
pub use prism_object::word as word_layout;
pub use prism_object::{
    enum_table, reference_count, DropEntry, EqualsEntry, HashEntry, Location, ObjectHeader,
    RuntimeTable, StringContents, TextEntry, TraceEntry, TypeDescriptor, VisitFunction, BOX_FLAG,
    CLASS_FLAG, CLOSURE_FLAG, COLLECTOR_MASK, COUNT_SHIFT, DESTROYING_BIT, DESTROYING_COUNT_WORD,
    ENUM_FLAG, FLAGS_MASK, FRAME_BIT, FRAME_COUNT_WORD, HEADER_SIZE, LOW_FLAGS_MASK,
    NEW_COUNT_WORD, NEW_PART_COUNT_WORD, NO_CYCLE_FLAG, OBJECT_ALIGNMENT, OBJECT_LAYOUT_VERSION,
    ONE_REFERENCE, PART_BIT, PART_FLAG, RUNTIME_TABLE_VERSION, SHARED_BIT, STATIC_BIT,
    STATIC_COUNT_WORD, WEAK_BIT,
};
pub use prism_object::{
    ArrayContents, ArrayListContents, ARRAY_ELEMENTS_OFFSET, ARRAY_INT_KIND, ARRAY_LENGTH_OFFSET,
    ARRAY_WORD_KIND,
};
pub use process::{exit_status, prism_rt_exit};
pub use stack::{
    clear_stack_limit, end_interrupts, interrupt, prism_rt_stack_check_failed, set_stack_limit,
    INTERRUPT, STACK_LIMIT, STACK_LIMIT_SYMBOL, STACK_RESERVE,
};
pub use string::{
    prism_rt_bool_to_string, prism_rt_char_to_string, prism_rt_double_to_string,
    prism_rt_float_to_string, prism_rt_int_to_string, prism_rt_long_to_string,
    prism_rt_print_string, prism_rt_string_character, prism_rt_string_concatenate,
    prism_rt_string_equals, prism_rt_string_equals_at, prism_rt_string_template, TemplatePart,
    TEMPLATE_BOOL, TEMPLATE_CHAR, TEMPLATE_DOUBLE, TEMPLATE_FLOAT, TEMPLATE_INT, TEMPLATE_STRING,
    TEMPLATE_TEXT,
};
pub use weak::{
    part_weak_table_len, prism_rt_weak_equals, prism_rt_weak_make, prism_rt_weak_make_word,
    prism_rt_weak_read, prism_rt_weak_read_word, weak_cell_descriptor, weak_table_len,
    WEAK_CELL_DESCRIPTOR_SYMBOL,
};
pub use word::{
    box_counts, double_descriptor, long_descriptor, prism_rt_box_double, prism_rt_box_long,
    prism_rt_class_is, prism_rt_double_hash, prism_rt_float_hash, prism_rt_long_hash,
    prism_rt_word_clone_at, prism_rt_word_default_text, prism_rt_word_descriptor,
    prism_rt_word_equals, prism_rt_word_equals_at, prism_rt_word_hash, prism_rt_word_identical,
    prism_rt_word_identity_hash, prism_rt_word_is, prism_rt_word_is_function,
    prism_rt_word_release, prism_rt_word_release_at, prism_rt_word_retain, prism_rt_word_to_string,
    prism_rt_word_trace, reset_box_counts, scalar_cell_descriptor, word_cell_descriptor,
    DOUBLE_DESCRIPTOR_SYMBOL, LONG_DESCRIPTOR_SYMBOL, OTHER_BOXES, SCALAR_CELL_DESCRIPTOR_SYMBOL,
    WORD_CELL_DESCRIPTOR_SYMBOL,
};
