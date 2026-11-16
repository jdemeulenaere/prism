//! Tests of linking subclasses of other units' classes (D13 of `interfaces-and-inheritance`):
//! base cells and descriptor sizes are filled from the layouts of the hierarchy, whatever the
//! order the units are defined in.

#[path = "../src/test_support.rs"]
#[allow(dead_code)]
mod test_support;

use prism_codegen::{check_file, Linker, UnitArtifact};
use prism_mir::MirFile;
use test_support::lower_files;

const A: &str = "package app\npublic open class A(val a: Int)\n";
const B: &str = "package app\nimport a\npublic open class B(val b: Int) : A(1)\n";
const C: &str = "package app\nimport b\nimport a\nclass C(val c: Int) : B(2)\npublic fun total(): Int {\n    val x = C(3)\n    return x.a * 100 + x.b * 10 + x.c\n}\npublic fun make(): Any = C(3)\n";

/// The artifact of each unit, compiled once.
fn artifacts(files: &[MirFile]) -> Vec<(String, UnitArtifact)> {
    files
        .iter()
        .map(|file| {
            check_file(file).unwrap_or_else(|errors| panic!("not supported: {:?}", errors));
            let mut linker = Linker::new().unwrap_or_else(|error| panic!("{}", error));
            let artifact = linker
                .compile_unit(file, &file.module)
                .unwrap_or_else(|error| panic!("{}", error));
            (file.module.clone(), artifact)
        })
        .collect()
}

/// code-generation: "Three levels in three units". Every order of defining the units gives
/// the same base cells and sizes: `C`'s own part starts after `B`'s contents, which start after
/// `A`'s, and its descriptor's size is 24.
#[test]
fn three_levels_in_three_units() {
    let _lock = prism_runtime::test_lock();
    let files = lower_files(&[("app/a", A), ("app/b", B), ("app/c", C)]);
    let units = artifacts(&files);
    let c = &units[2].1;
    assert!(
        c.base_cells
            .iter()
            .any(|cell| cell.name == "app/c#base(app/b::B)"),
        "{:?}",
        c.base_cells
    );
    let b = &units[1].1;
    assert!(
        b.base_cells
            .iter()
            .any(|cell| cell.name == "app/b#base(app/a::A)"),
        "{:?}",
        b.base_cells
    );
    prism_runtime::start(Vec::new(), false);
    for order in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        let mut linker = Linker::new().unwrap_or_else(|error| panic!("{}", error));
        for index in order {
            let (unit, artifact) = &units[index];
            linker
                .define_artifact(unit, artifact)
                .unwrap_or_else(|error| panic!("{:?}: {}", order, error));
        }
        let program = linker.link().unwrap_or_else(|error| panic!("{}", error));
        let total = program
            .function_address("app/c::total")
            .expect("total is linked");
        // Generated code called directly runs while this thread holds the program role (D23
        // of `error-unwinding`).
        prism_runtime::unwind::hold_role_on_this_thread();
        // SAFETY: `total` takes nothing and returns an `Int`, with the host's C calling
        // convention.
        let total: extern "C" fn() -> i32 = unsafe { std::mem::transmute(total) };
        assert_eq!(total(), 123, "in the order {:?}", order);
        let make = program
            .function_address("app/c::make")
            .expect("make is linked");
        // SAFETY: `make` takes nothing and returns a word, the reference of a new `C`.
        let make: extern "C" fn() -> *mut u8 = unsafe { std::mem::transmute(make) };
        let object = make();
        // SAFETY: an object's header holds its descriptor's address before its contents.
        let size = unsafe {
            let descriptor = *(object.sub(8) as *const *const prism_runtime::TypeDescriptor);
            (*descriptor).size
        };
        assert_eq!(size, 24, "in the order {:?}", order);
        // SAFETY: `object` is the one reference `make` returned.
        unsafe { prism_runtime::prism_rt_object_release(object) };
    }
}

/// code-generation: the linker refuses a base cell whose class no unit of the program lays out.
#[test]
fn a_base_cell_of_a_class_no_unit_declares() {
    let _lock = prism_runtime::test_lock();
    let files = lower_files(&[("app/a", A), ("app/b", B)]);
    let units = artifacts(&files);
    let mut linker = Linker::new().unwrap_or_else(|error| panic!("{}", error));
    let (unit, artifact) = &units[1];
    linker
        .define_artifact(unit, artifact)
        .unwrap_or_else(|error| panic!("{}", error));
    let error = match linker.link() {
        Ok(_) => panic!("a program without the layout of A linked"),
        Err(error) => error.to_string(),
    };
    assert!(
        error.contains("app/a::A") && error.contains("whose layout no unit of the program gives"),
        "{}",
        error
    );
}
