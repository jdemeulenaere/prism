//! The equality glue of the types whose values are one number, `Boolean` or `Char`, and of
//! kept references, which the type descriptors of every code unit name rather than each unit
//! generating its own (`code-generation`, "Kept Values and References Are Compared by Equality
//! Glue"): a type descriptor's equality entry, given the addresses of two values, gives 1 when
//! they are equal by the type's `==`. One function per width serves every type of that width,
//! so a program that keeps an `Int`, an enum class's entry and a `Char` in three units compiles
//! no equality glue for them.
//!
//! An integer, a `Boolean`, a `Char` and an entry of an enum class (its ordinal) compare their
//! bits; a `Float` and a `Double` compare as IEEE numbers, as `==` does in generated code (`NaN`
//! is equal to nothing, `-0.0` equals `0.0`); a kept reference compares its word, the address
//! it refers to.

/// The equality glue of the 1-byte scalars: `Boolean` and `Byte`.
///
/// # Safety
///
/// `left` and `right` must be valid for a read of one byte.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_equals_8(left: *const u8, right: *const u8) -> u8 {
    u8::from(*left == *right)
}

/// The equality glue of the 2-byte scalars: `Short`.
///
/// # Safety
///
/// `left` and `right` must be valid, aligned addresses of a 16-bit value.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_equals_16(left: *const u16, right: *const u16) -> u8 {
    u8::from(*left == *right)
}

/// The equality glue of the 4-byte integer scalars: `Int`, `Char` and an entry of an enum
/// class.
///
/// # Safety
///
/// `left` and `right` must be valid, aligned addresses of a 32-bit value.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_equals_32(left: *const u32, right: *const u32) -> u8 {
    u8::from(*left == *right)
}

/// The equality glue of the 8-byte integer scalars, `Long`, and of a kept reference, which
/// compares the address it refers to (D8 of `composable-arguments-outlive`).
///
/// # Safety
///
/// `left` and `right` must be valid, aligned addresses of a 64-bit value.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_equals_64(left: *const u64, right: *const u64) -> u8 {
    u8::from(*left == *right)
}

/// The equality glue of `Float`.
///
/// # Safety
///
/// `left` and `right` must be valid, aligned addresses of a `Float`.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_equals_float(left: *const f32, right: *const f32) -> u8 {
    u8::from(*left == *right)
}

/// The equality glue of `Double`.
///
/// # Safety
///
/// `left` and `right` must be valid, aligned addresses of a `Double`.
#[no_mangle]
pub unsafe extern "C" fn prism_rt_equals_double(left: *const f64, right: *const f64) -> u8 {
    u8::from(*left == *right)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_width_compares_its_values() {
        unsafe {
            assert_eq!(prism_rt_equals_8(&1, &1), 1);
            assert_eq!(prism_rt_equals_8(&1, &0), 0);
            assert_eq!(prism_rt_equals_16(&300, &300), 1);
            assert_eq!(prism_rt_equals_16(&300, &301), 0);
            assert_eq!(prism_rt_equals_32(&70_000, &70_000), 1);
            assert_eq!(prism_rt_equals_32(&70_000, &7), 0);
            assert_eq!(prism_rt_equals_64(&(1 << 40), &(1 << 40)), 1);
            assert_eq!(prism_rt_equals_64(&(1 << 40), &1), 0);
        }
    }

    #[test]
    fn floating_point_values_compare_as_numbers() {
        unsafe {
            assert_eq!(prism_rt_equals_float(&f32::NAN, &f32::NAN), 0);
            assert_eq!(prism_rt_equals_float(&-0.0, &0.0), 1);
            assert_eq!(prism_rt_equals_float(&1.5, &1.5), 1);
            assert_eq!(prism_rt_equals_double(&f64::NAN, &f64::NAN), 0);
            assert_eq!(prism_rt_equals_double(&-0.0, &0.0), 1);
            assert_eq!(prism_rt_equals_double(&2.5, &3.5), 0);
        }
    }
}
