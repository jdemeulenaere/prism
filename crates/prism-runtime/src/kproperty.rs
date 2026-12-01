//! Static property descriptor objects for delegated declarations (D4 of `property-delegation`).
//!
//! Each delegated declaration emits one static object in its code unit: a 16-byte header with
//! [`prism_object::STATIC_COUNT_WORD`] and the address of [`kproperty_descriptor`], followed by
//! one 8-byte pointer to the static `String` object of the declaration's name. Its
//! [`SingleInterfaceDescriptor`] carries a one-entry directory for
//! [`prism_object::KPROPERTY_INTERFACE_ID`] whose single slot returns that static string with one
//! reference retained, so passing `property` to `getValue`/`setValue` and reading `property.name`
//! perform zero heap allocations.

use crate::string::object::retain;
use crate::string::{SharedString, StringView};
use prism_object::{
    SingleInterfaceDescriptor, SingleSlotInterfaceTable, StaticCodeSlot, TypeDescriptor,
    KPROPERTY_INTERFACE_ID, NO_CYCLE_FLAG,
};

/// The fingerprint of the runtime's static `KProperty` descriptor.
const KPROPERTY_FINGERPRINT: [u8; 32] = {
    let name = b"prism::KProperty";
    let mut fingerprint = [0u8; 32];
    let mut index = 0;
    while index < name.len() {
        fingerprint[index] = name[index];
        index += 1;
    }
    fingerprint
};

/// The symbol of [`kproperty_descriptor`], which every static property object's header names.
pub const KPROPERTY_DESCRIPTOR_SYMBOL: &str = "prism_rt_kproperty_descriptor";

static KPROPERTY_NAME_SLOT: StaticCodeSlot = StaticCodeSlot(kproperty_get_name as *const u8);
static KPROPERTY_TABLE: SingleSlotInterfaceTable = SingleSlotInterfaceTable([&KPROPERTY_NAME_SLOT]);

/// The one descriptor shared by every static property object emitted for `by` declarations,
/// wrapped with a one-entry `KProperty` interface directory at `descriptor - 16`.
static KPROPERTY_DESCRIPTOR_RECORD: SingleInterfaceDescriptor = SingleInterfaceDescriptor::new(
    KPROPERTY_INTERFACE_ID,
    &KPROPERTY_TABLE,
    TypeDescriptor {
        flags: NO_CYCLE_FLAG,
        text: Some(kproperty_text_entry),
        ..TypeDescriptor::new("KProperty", 8, 8, KPROPERTY_FINGERPRINT)
    },
);

/// The runtime's descriptor of every static `KProperty` object, inside its
/// [`SingleInterfaceDescriptor`] so that `descriptor - 16` holds its `KProperty` directory.
pub const fn kproperty_descriptor() -> &'static TypeDescriptor {
    &KPROPERTY_DESCRIPTOR_RECORD.descriptor
}

/// Interface table slot 0 of `KProperty`: `val name: String`, returning the static `String`
/// reference stored at offset 0 of the property object's contents with one count retained.
///
/// # Safety
///
/// `reference` must point to the contents of a static `KProperty` object whose first word is a
/// live static `String` reference.
unsafe extern "C" fn kproperty_get_name(reference: *const u8) -> *mut u8 {
    let name = *(reference as *const *mut u8);
    retain(name);
    name
}

/// `Any.toString()` for a static `KProperty` object: `"property <name>"`.
///
/// # Safety
///
/// `reference` must point to the contents of a static `KProperty` object whose first word is a
/// live static `String` reference.
unsafe extern "C" fn kproperty_text_entry(reference: *const u8) -> *mut u8 {
    let name = *(reference as *const *mut u8);
    let view = StringView::of(name);
    let text = format!("property {}", view.to_text());
    SharedString::new(&text).into_owned()
}
