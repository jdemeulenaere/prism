//! Tests of lowering and linking that compile real source through the front end and call the
//! compiled functions from Rust through their slots.

use crate::test_support::{bundled, lower_files, lower_source};
use crate::{check_file, Program};
use prism_mir::MirFile;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The program of `files`, with the member modules beside them, since every file may call
/// their members written in Prism (D3 of `core-library-in-prism`).
fn compile_files(mut files: Vec<MirFile>) -> Program {
    for member in member_mir() {
        if !files.iter().any(|file| file.module == member.module) {
            files.insert(0, member.clone());
        }
    }
    for file in &files {
        if let Err(errors) = check_file(file) {
            panic!("{} is not supported: {:?}", file.module, errors);
        }
    }
    Program::compile(&files).unwrap_or_else(|error| panic!("{}", error))
}

/// The composed MIR of the bundled member modules, lowered once per process.
fn member_mir() -> &'static [MirFile] {
    static MEMBERS: std::sync::OnceLock<Vec<MirFile>> = std::sync::OnceLock::new();
    MEMBERS.get_or_init(|| lower_files(&bundled(&[])))
}

/// The files of the library that `paths` name, with what they import, then `files`: the list
/// [`lower_files`] takes for a program that uses them.
fn with_library<'a>(paths: &[&str], files: &[(&'a str, &'a str)]) -> Vec<(&'a str, &'a str)> {
    let mut listed: Vec<(&'a str, &'a str)> = bundled(paths);
    listed.extend_from_slice(files);
    listed
}

/// The MIR of the file `module` among `files`.
fn file_named(files: Vec<MirFile>, module: &str) -> MirFile {
    files
        .into_iter()
        .find(|file| file.module == module)
        .unwrap_or_else(|| panic!("no file '{}'", module))
}

fn compile(source: &str) -> Program {
    // `listOf` is a generic function of the library (D10 of `vararg`): the program compiles its
    // instances from the library module's MIR.
    if source.contains("listOf") {
        return compile_files(lower_files(&with_library(
            &["prism/collections/list_of"],
            &[("main", source)],
        )));
    }
    compile_files(vec![lower_source(source)])
}

/// The program of `source` with the compose runtime module (D6 and D7 of
/// `compose-library-in-prism`).
fn compile_with_compose_runtime(source: &str) -> Program {
    compile_files(lower_files(&with_library(
        &["prism/compose/runtime"],
        &[("main", source)],
    )))
}

/// The compiled function `symbol` of `program`, as a function pointer of type `F`.
fn function<F: Copy>(program: &Program, symbol: &str) -> F {
    let address = program
        .function_address(symbol)
        .unwrap_or_else(|| panic!("{} has no slot", symbol));
    assert_eq!(std::mem::size_of::<F>(), std::mem::size_of::<*const u8>());
    // Generated code called directly runs while this thread holds the program role (D23 of
    // `error-unwinding`).
    prism_runtime::unwind::hold_role_on_this_thread();
    // SAFETY: the tests name each function with the type of its signature.
    unsafe { std::mem::transmute_copy(&address) }
}

type IntToInt = extern "C" fn(i32) -> i32;
type IntsToInt = extern "C" fn(i32, i32) -> i32;

#[test]
fn identity_and_if() {
    let program = compile(
        "fun id(n: Int): Int = n\n\
         fun sign(n: Int): Int = if (n < 0) -1 else if (n == 0) 0 else 1\n",
    );
    let id: IntToInt = function(&program, "main::id");
    assert_eq!(id(42), 42);
    assert_eq!(id(i32::MIN), i32::MIN);
    let sign: IntToInt = function(&program, "main::sign");
    assert_eq!([sign(-5), sign(0), sign(7)], [-1, 0, 1]);
}

#[test]
fn nested_when_over_int() {
    let program = compile(
        "fun f(x: Int, y: Int): Int = when (x) {\n\
             0 -> when (y) { 0 -> 1; in 1..5 -> 2; else -> 3 }\n\
             in 1..<10 -> 10\n\
             else -> 20\n\
         }\n",
    );
    let f: IntsToInt = function(&program, "main::f");
    assert_eq!(
        [f(0, 0), f(0, 3), f(0, 9), f(5, 0), f(10, 0), f(-1, 0)],
        [1, 2, 3, 10, 20, 20]
    );
}

#[test]
fn while_and_do_while() {
    let program = compile(
        "fun count(n: Int): Int { var i = 0; var steps = 0; while (i < n) { i += 1; steps += 1 }; return steps }\n\
         fun once(n: Int): Int { var m = n; do { m += 1 } while (false); return m }\n\
         fun first_multiple(of: Int): Int { var k = 1; while (true) { if (k % of == 0) break; k += 1 }; return k }\n",
    );
    let count: IntToInt = function(&program, "main::count");
    assert_eq!([count(0), count(3), count(-2)], [0, 3, 0]);
    let once: IntToInt = function(&program, "main::once");
    assert_eq!(once(0), 1);
    let first_multiple: IntToInt = function(&program, "main::first_multiple");
    assert_eq!(first_multiple(7), 7);
}

#[test]
fn for_over_both_range_kinds_with_break_and_continue() {
    let program = compile(
        "fun half_open(n: Int): Int { var sum = 0; for (i in 0..<n) { if (i == 2) continue; sum += i }; return sum }\n\
         fun closed(n: Int): Int { var sum = 0; for (i in 1..n) sum += i; return sum }\n\
         fun stored(n: Int): Int { val r = 1..n; var sum = 0; for (i in r) { if (i > 3) break; sum += i }; return sum }\n\
         fun nested(n: Int): Int {\n\
             var count = 0\n\
             for (i in 0..<n) { var j = 0; while (true) { if (j == i) break; j += 1; count += 1 } }\n\
             return count\n\
         }\n\
         fun last_two(): Int { var times = 0; for (i in 2147483646..2147483647) times += 1; return times }\n\
         fun last_one(): Int { var last = 0; for (i in 2147483646..<2147483647) last = i; return last }\n",
    );
    let half_open: IntToInt = function(&program, "main::half_open");
    assert_eq!([half_open(5), half_open(0), half_open(-3)], [8, 0, 0]);
    let closed: IntToInt = function(&program, "main::closed");
    assert_eq!([closed(3), closed(0)], [6, 0]);
    let stored: IntToInt = function(&program, "main::stored");
    assert_eq!(stored(10), 6);
    let nested: IntToInt = function(&program, "main::nested");
    assert_eq!(nested(4), 6);
    let last_two: extern "C" fn() -> i32 = function(&program, "main::last_two");
    assert_eq!(last_two(), 2);
    let last_one: extern "C" fn() -> i32 = function(&program, "main::last_one");
    assert_eq!(last_one(), i32::MAX - 1);
}

#[test]
fn integer_operators_on_boundary_values() {
    let program = compile(
        "fun add(a: Int, b: Int): Int = a + b\n\
         fun sub(a: Int, b: Int): Int = a - b\n\
         fun mul(a: Int, b: Int): Int = a * b\n\
         fun div(a: Int, b: Int): Int = a / b\n\
         fun rem(a: Int, b: Int): Int = a % b\n\
         fun neg(a: Int): Int = -a\n\
         fun compound(a: Int): Int { var n = a; n *= 3; n -= 1; n /= 2; n %= 5; n += 10; return n }\n",
    );
    let add: IntsToInt = function(&program, "main::add");
    assert_eq!(add(i32::MAX - 1, 1), i32::MAX);
    assert_eq!(add(-3, 5), 2);
    let sub: IntsToInt = function(&program, "main::sub");
    assert_eq!(sub(i32::MIN + 1, 1), i32::MIN);
    let mul: IntsToInt = function(&program, "main::mul");
    assert_eq!(mul(-4, 5), -20);
    assert_eq!(mul(i32::MIN, 1), i32::MIN);
    let div: IntsToInt = function(&program, "main::div");
    assert_eq!(
        [div(-7, 2), div(7, -2), div(i32::MIN, 1)],
        [-3, -3, i32::MIN]
    );
    let rem: IntsToInt = function(&program, "main::rem");
    assert_eq!(
        [rem(-7, 2), rem(7, -2), rem(i32::MIN, -1), rem(5, -1)],
        [-1, 1, 0, 0]
    );
    let neg: IntToInt = function(&program, "main::neg");
    assert_eq!([neg(5), neg(i32::MAX)], [-5, -i32::MAX]);
    // `+`, `-`, `*`, unary `-` and the smallest value divided by -1 wrap (D2 of `numeric-tower`).
    assert_eq!(add(i32::MAX, 1), i32::MIN);
    assert_eq!(sub(i32::MIN, 1), i32::MAX);
    assert_eq!(mul(i32::MAX, 2), -2);
    assert_eq!(div(i32::MIN, -1), i32::MIN);
    assert_eq!(neg(i32::MIN), i32::MIN);
    let compound: IntToInt = function(&program, "main::compound");
    // ((5 * 3 - 1) / 2) % 5 + 10
    assert_eq!(compound(5), 12);
}

#[test]
fn double_operators_and_comparisons() {
    let program = compile(
        "fun rem(a: Double, b: Double): Double = a % b\n\
         fun mix(a: Double, b: Double): Double = -(a * b) / (a - b) + a\n\
         fun lt(a: Double, b: Double): Bool = a < b\n\
         fun eq(a: Double, b: Double): Bool = a == b\n\
         fun ne(a: Double, b: Double): Bool = a != b\n\
         fun ge(a: Double, b: Double): Bool = a >= b\n\
         fun not(b: Bool): Bool = !b\n\
         fun chars(a: Char, b: Char): Bool = a < b && a != b\n",
    );
    let rem: extern "C" fn(f64, f64) -> f64 = function(&program, "main::rem");
    assert_eq!(rem(-7.5, 2.0), -1.5);
    let mix: extern "C" fn(f64, f64) -> f64 = function(&program, "main::mix");
    assert_eq!(mix(3.0, 1.0), -(3.0 * 1.0) / (3.0 - 1.0) + 3.0);
    assert!(mix(1.0, 1.0).is_infinite());
    type Compare = extern "C" fn(f64, f64) -> u8;
    let (lt, eq, ne, ge): (Compare, Compare, Compare, Compare) = (
        function(&program, "main::lt"),
        function(&program, "main::eq"),
        function(&program, "main::ne"),
        function(&program, "main::ge"),
    );
    let nan = f64::NAN;
    assert_eq!(
        [lt(nan, 1.0), eq(nan, nan), ne(nan, nan), ge(nan, nan)],
        [0, 0, 1, 0]
    );
    assert_eq!(
        [lt(1.0, 2.0), eq(2.0, 2.0), ne(2.0, 2.0), ge(2.0, 1.0)],
        [1, 1, 0, 1]
    );
    assert_eq!(eq(0.0, -0.0), 1);
    let not: extern "C" fn(u8) -> u8 = function(&program, "main::not");
    assert_eq!([not(0), not(1)], [1, 0]);
    let chars: extern "C" fn(u32, u32) -> u8 = function(&program, "main::chars");
    assert_eq!(
        [chars('a' as u32, 'b' as u32), chars('é' as u32, 'a' as u32)],
        [1, 0]
    );
}

#[test]
fn calls_through_slots() {
    let program = compile(
        "fun fact(n: Long): Long = if (n <= 1) 1 else n * fact(n - 1)\n\
         fun twice(n: Int): Int = n * 2\n\
         fun quad(n: Int): Int = twice(twice(n))\n\
         fun scale(a: Int, b: Int = a + 1): Int = a * b\n\
         fun scaled(a: Int): Int = scale(a) + scale(a, 10)\n\
         fun bump(r: &mut Int) { *r = r + 1 }\n\
         fun bumped(n: Int): Int { var m = n; bump(&mut m); bump(&mut m); return m }\n\
         fun cloned(n: Int): Int { val c = n.clone(); return c + 1 }\n",
    );
    let fact: extern "C" fn(i64) -> i64 = function(&program, "main::fact");
    assert_eq!(fact(20), 2432902008176640000);
    let quad: IntToInt = function(&program, "main::quad");
    assert_eq!(quad(3), 12);
    let scaled: IntToInt = function(&program, "main::scaled");
    assert_eq!(scaled(3), 3 * 4 + 3 * 10);
    let bumped: IntToInt = function(&program, "main::bumped");
    assert_eq!(bumped(1), 3);
    let cloned: IntToInt = function(&program, "main::cloned");
    assert_eq!(cloned(4), 5);
}

static INITIALIZATIONS: AtomicUsize = AtomicUsize::new(0);

/// A value and the error word, zero, as a function with an `Int` result returns them (D2 of
/// `error-returns`): in the first two integer return registers.
#[repr(C)]
struct IntAndError {
    value: i64,
    error: u64,
}

extern "C" fn counting_initializer() -> IntAndError {
    INITIALIZATIONS.fetch_add(1, Ordering::SeqCst);
    IntAndError { value: 5, error: 0 }
}

#[test]
fn a_top_level_value_initializes_once() {
    let program = compile(
        "fun five(): Int = 5\n\
         val V: Int = five()\n\
         val W: Int = V * 2\n\
         fun read(n: Int): Int = V + V + n\n\
         fun both(): Int = W + V\n",
    );
    let read: IntToInt = function(&program, "main::read");
    assert_eq!(read(1), 11);
    // The accessor calls the initializer through its slot, so pointing the slot at a counting
    // function shows how often it runs; the value is initialized already, so it never does.
    program.table().set(
        "main::V#init",
        counting_initializer as extern "C" fn() -> IntAndError as *const u8,
    );
    assert_eq!(read(0), 10);
    assert_eq!(INITIALIZATIONS.load(Ordering::SeqCst), 0);

    let fresh = compile("val V: Int = 1\nfun read(): Int = V + V + V\n");
    fresh.table().set(
        "main::V#init",
        counting_initializer as extern "C" fn() -> IntAndError as *const u8,
    );
    let read: extern "C" fn() -> i64 = function(&fresh, "main::read");
    assert_eq!(read(), 15);
    assert_eq!(read(), 15);
    assert_eq!(INITIALIZATIONS.load(Ordering::SeqCst), 1);
    let both: extern "C" fn() -> i64 = function(&program, "main::both");
    assert_eq!(both(), 15);
}

#[test]
fn files_call_each_other_in_both_directions() {
    let program = compile_files(lower_files(&[
        (
            "lib/even",
            "package lib\nimport /lib/odd\npublic fun isEven(n: Int): Bool = if (n == 0) true else isOdd(n - 1)\n",
        ),
        (
            "lib/odd",
            "package lib\nimport /lib/even\npublic fun isOdd(n: Int): Bool = if (n == 0) false else isEven(n - 1)\n",
        ),
    ]));
    let is_even: extern "C" fn(i64) -> u8 = function(&program, "lib/even::isEven");
    let is_odd: extern "C" fn(i64) -> u8 = function(&program, "lib/odd::isOdd");
    assert_eq!(
        [is_even(10), is_even(7), is_odd(7), is_odd(0)],
        [1, 0, 1, 0]
    );
}

#[test]
fn a_slot_nothing_defines_holds_the_unlinked_stub() {
    // `lib/a` calls `lib/b::g`, whose file is not part of the program.
    let files = lower_files(&[
        ("lib/b", "package lib\npublic fun g(): Int = 1\n"),
        (
            "lib/a",
            "package lib\nimport /lib/b\npublic fun f(): Int = g()\n",
        ),
    ]);
    let program = compile_files(vec![files[1].clone()]);
    let stub = prism_runtime::prism_rt_unlinked_function as extern "C" fn() -> ! as *const u8;
    assert_eq!(program.function_address("lib/b::g"), Some(stub));
    assert_ne!(program.function_address("lib/a::f"), Some(stub));
}

// Aggregates (D9 to D17 of `codegen-aggregates`).

type ToInt = extern "C" fn() -> i32;
type ToBool = extern "C" fn() -> u8;

#[test]
fn fields_are_read_and_written_in_place() {
    let program = compile(
        "struct Point : Copy { var x: Int, var y: Int }\n\
         struct Line : Copy { var from: Point, var to: Point }\n\
         fun bump(r: &mut Int) { *r = r + 1 }\n\
         fun shift(l: &mut Line) { l.to.y = 40; l.from = Point(7, 8) }\n\
         fun replace(r: &mut Point, v: Point) { *r = v }\n\
         fun fields(n: Int): Int {\n\
             var l = Line(Point(1, 2), Point(3, n))\n\
             l.from.x = 10; bump(&mut l.to.x); shift(&mut l); val y = l.to.y; replace(&mut l.to, Point(y, 5))\n\
             return l.from.x * 1000 + l.from.y * 100 + l.to.x + l.to.y\n\
         }\n\
         fun make(x: Int): Point = Point(x, x + 1)\n",
    );
    let fields: IntToInt = function(&program, "main::fields");
    assert_eq!(fields(4), 7000 + 800 + 40 + 5);
    // A result in memory is written through the address passed first.
    let make: extern "C" fn(*mut [i32; 2], i32) = function(&program, "main::make");
    let mut point = [0i32; 2];
    make(&mut point, 41);
    assert_eq!(point, [41, 42]);
}

#[test]
fn enums_and_nullables_of_both_kinds() {
    let program = compile(
        "enum Color { Red, Green, Blue }\n\
         enum Shape : Copy { Circle(Double), Rect(Int, Bool), Empty }\n\
         fun index(c: Color): Int = when (c) { Red -> 0; Green -> 1; Blue -> 2 }\n\
         fun pick(n: Int): Color = if (n == 0) Color.Red else if (n == 1) Color.Green else Color.Blue\n\
         fun shape(n: Int): Shape = if (n == 0) Shape.Circle(1.5) else if (n == 1) Shape.Rect(n, true) else Shape.Empty\n\
         fun same_shape(a: Int, b: Int): Bool = shape(a) == shape(b)\n\
         fun color(n: Int): Int = index(pick(n))\n\
         fun half(n: Int): Int? = if (n % 2 == 0) n / 2 else null\n\
         fun or_minus(n: Int): Int = half(n) ?: -1\n\
         fun view(r: (&Int)?): Int = r ?: &-1\n\
         fun viewed(n: Int): Int { val h = half(n); val a = 5; val r: (&Int)? = if (h == null) null else &a; return view(r) + view(null) }\n",
    );
    let color: IntToInt = function(&program, "main::color");
    assert_eq!([color(0), color(1), color(2)], [0, 1, 2]);
    let same_shape: extern "C" fn(i32, i32) -> u8 = function(&program, "main::same_shape");
    assert_eq!(
        [
            same_shape(0, 0),
            same_shape(1, 1),
            same_shape(2, 2),
            same_shape(0, 2),
            same_shape(1, 0)
        ],
        [1, 1, 1, 0, 0]
    );
    let or_minus: IntToInt = function(&program, "main::or_minus");
    assert_eq!([or_minus(8), or_minus(3)], [4, -1]);
    let viewed: IntToInt = function(&program, "main::viewed");
    assert_eq!([viewed(2), viewed(3)], [4, -2]);
    // `Int?` is a tag byte and the payload at offset 4.
    let half: extern "C" fn(*mut [i32; 2], i32) = function(&program, "main::half");
    let mut value = [-1i32; 2];
    half(&mut value, 10);
    assert_eq!((value[0] & 0xff, value[1]), (1, 5));
    half(&mut value, 3);
    assert_eq!(value[0] & 0xff, 0);
}

#[test]
fn large_structs_are_copied_and_compared() {
    let program = compile(
        "struct Big : Copy { var a: Int, var b: Int, var c: Int, var d: Int, var e: Int, var f: Double }\n\
         struct Two : Copy { var first: Big, var second: Big }\n\
         fun big(n: Int): Big = Big(n, n, n, n, n, 0.5)\n\
         fun copies(n: Int): Bool { val a = big(n); var b = a; val same = a == b; b.e = 0; return same && a != b && a.e == n }\n\
         fun swap(n: Int): Int { var t = Two(big(1), big(n)); t = Two(t.second, t.first); return t.first.a * 10 + t.second.e }\n",
    );
    let copies: extern "C" fn(i64) -> u8 = function(&program, "main::copies");
    assert_eq!(copies(7), 1);
    let swap: IntToInt = function(&program, "main::swap");
    assert_eq!(swap(3), 31);
}

#[test]
fn arguments_and_results_are_values() {
    let program = compile(
        "struct Point : Copy { var x: Int, var y: Int }\n\
         struct Counter { var n: Int }\n\
         fun mirror(p: Point): Point = Point(p.y, p.x)\n\
         fun mirrored(): Int { var p = Point(1, 2); p = mirror(p); return p.x * 10 + p.y }\n\
         fun f(p: Point, r: &mut Point): Int { r.x = 9; return p.x }\n\
         fun aliased(): Int { var a = Point(1, 0); val seen = f(a, &mut a); return seen * 10 + a.x }\n\
         fun take(c: Counter): Int = c.n\n\
         fun moved(flag: Bool): Int { val c = Counter(4); if (flag) return take(c); return 1 }\n",
    );
    let mirrored: ToInt = function(&program, "main::mirrored");
    assert_eq!(mirrored(), 21);
    let aliased: ToInt = function(&program, "main::aliased");
    assert_eq!(aliased(), 19);
    let moved: extern "C" fn(u8) -> i64 = function(&program, "main::moved");
    assert_eq!([moved(1), moved(0)], [4, 1]);
}

#[test]
fn equality_of_structs_enums_and_nullables() {
    let program = compile(
        "struct Point : Copy { val x: Int, val y: Int }\n\
         enum Shape : Copy { Circle(Double), Square(Double), Empty }\n\
         struct D : Copy { val v: Double }\n\
         struct Counter { val n: Int }\n\
         fun points(): Bool = Point(1, 2) == Point(1, 2) && Point(1, 2) != Point(2, 1)\n\
         fun shapes(): Bool = Shape.Circle(1.0) != Shape.Circle(2.0) && Shape.Circle(1.0) != Shape.Square(1.0) && Shape.Empty == Shape.Empty\n\
         fun nullables(): Bool { val a: Int? = null; val b: Int? = 1; val c: Int? = 1; return a == null && a != b && b == c && b != null }\n\
         fun doubles(): Bool = D(0.0 / 0.0) != D(0.0 / 0.0) && D(0.0) == D(-0.0)\n\
         fun same(a: Counter, b: Counter): Bool = a == b\n\
         fun counters(): Bool = same(Counter(1), Counter(1)) && !same(Counter(1), Counter(2))\n\
         fun optional(a: Counter?, b: Counter?): Bool = a == b\n\
         fun optionals(): Bool = optional(null, null) && !optional(Counter(1), null) && !optional(null, Counter(1)) && optional(Counter(3), Counter(3)) && !optional(Counter(3), Counter(4))\n",
    );
    for name in [
        "points",
        "shapes",
        "nullables",
        "doubles",
        "counters",
        "optionals",
    ] {
        let test: ToBool = function(&program, &format!("main::{}", name));
        assert_eq!(test(), 1, "{}", name);
    }
}

static AGGREGATE_INITIALIZATIONS: AtomicUsize = AtomicUsize::new(0);

extern "C" fn counting_point_initializer(result: *mut [i32; 2]) -> u64 {
    AGGREGATE_INITIALIZATIONS.fetch_add(1, Ordering::SeqCst);
    // SAFETY: the accessor passes the value's storage, 8 bytes aligned to 4.
    unsafe { *result = [3, 4] };
    0
}

#[test]
fn a_top_level_struct_initializes_once() {
    let program = compile(
        "struct Point : Copy { val x: Int, val y: Int }\n\
         val ORIGIN: Point = Point(0, 7)\n\
         fun read(): Int { val p = ORIGIN; return ORIGIN.x * 100 + p.y * 10 + ORIGIN.y }\n",
    );
    program.table().set(
        "main::ORIGIN#init",
        counting_point_initializer as extern "C" fn(*mut [i32; 2]) -> u64 as *const u8,
    );
    let read: ToInt = function(&program, "main::read");
    assert_eq!(read(), 344);
    assert_eq!(read(), 344);
    assert_eq!(AGGREGATE_INITIALIZATIONS.load(Ordering::SeqCst), 1);
}

// Strings (D1, D2, D7 and D15 of `strings-as-objects`): a `String` is passed and returned as
// its reference, and a `&String` as the address of a place holding one.

use prism_runtime::{allocation_statistics, SharedString};

/// Runs `test` under the allocation check, with the runtime's process-wide state to itself, and
/// returns the number of allocations it made, checking that it freed all of them.
fn checked(test: impl FnOnce()) -> u64 {
    let _lock = prism_runtime::test_lock();
    prism_runtime::start(Vec::new(), true);
    test();
    let statistics = allocation_statistics();
    assert_eq!(prism_runtime::finish(), 0);
    prism_runtime::start(Vec::new(), false);
    assert_eq!(statistics.live_allocations, 0, "{:?}", statistics);
    statistics.allocations_made
}

/// The string a compiled function returns, which the caller owns.
fn returned(reference: *mut u8) -> SharedString {
    // SAFETY: a function returning a `String` gives a reference its caller owns.
    unsafe { SharedString::from_owned(reference) }
}

/// The place a `&String` argument points at: a reference held in memory.
fn place(string: &SharedString) -> *const u8 {
    Box::leak(Box::new(string.reference())) as *const *mut u8 as *const u8
}

type StringResult = extern "C" fn() -> *mut u8;
type StringPair<R> = extern "C" fn(*const u8, *const u8) -> R;

#[test]
fn literals_and_their_clones_allocate_nothing() {
    // The scenarios "Literals do not allocate" and "An empty concatenation owns nothing".
    let program = compile(
        "fun literal(): String = \"héllo\"\n\
         fun cloned(): Int { val s = \"hi\"; val t = s.clone(); return t.length + s.length }\n\
         fun empty(): String = \"\" + \"\"\n\
         fun one_sided(): String = \"\" + \"ab\"\n",
    );
    let literal: StringResult = function(&program, "main::literal");
    let cloned: ToInt = function(&program, "main::cloned");
    let empty: StringResult = function(&program, "main::empty");
    let one_sided: StringResult = function(&program, "main::one_sided");
    let made = checked(|| {
        let text = returned(literal());
        let contents = text.view().contents();
        assert_eq!(
            (text.to_text().into_owned(), contents.bytes, contents.length),
            ("héllo".to_string(), 6, 5)
        );
        assert!(text.view().is_static());
        assert_eq!(literal(), text.reference(), "one object per literal");
        // The second call's count, given back.
        drop(returned(text.reference()));
        assert_eq!(cloned(), 4);
        let nothing = returned(empty());
        assert_eq!(nothing.view().length(), 0);
        let other = returned(one_sided());
        assert_eq!(other.to_text(), "ab");
        assert!(other.view().is_static(), "the other operand, shared");
    });
    assert_eq!(made, 0);
}

/// code-generation: "A concatenation with an empty operand shares the other": one allocation,
/// the text of `a`.
#[test]
fn a_concatenation_with_an_empty_operand_shares_the_other() {
    let program = compile(
        "fun f(): Int { val a = 77.toString(); val b = a + \"\"; val c = \"\" + b; return c.length }\n",
    );
    let f: ToInt = function(&program, "main::f");
    assert_eq!(checked(|| assert_eq!(f(), 2)), 1);
}

/// code-generation: "A literal survives unbalanced releases".
#[test]
fn a_literal_survives_unbalanced_releases() {
    let program = compile("fun text(): String = \"static text\"\n");
    let text: StringResult = function(&program, "main::text");
    let made = checked(|| {
        let first = text();
        for _ in 0..100_000 {
            // SAFETY: a static object is never destroyed, whatever is released.
            unsafe { prism_runtime::prism_rt_object_release(first) };
        }
        let again = returned(text());
        assert_eq!(again.reference(), first);
        assert_eq!(again.to_text(), "static text");
    });
    assert_eq!(made, 0);
}

#[test]
fn string_operations_give_their_results() {
    let program = compile(
        "fun join(a: &String, b: &String): String = a + b\n\
         fun same(a: &String, b: &String): Bool = a == b\n\
         fun differ(a: &String, b: &String): Bool = a != b\n\
         fun count(s: &String): Int = s.length\n\
         fun at(s: &String, i: Int): Char = s[i]\n\
         fun int(n: Int): String = n.toString()\n\
         fun double(d: Double): String = d.toString()\n\
         fun bool(b: Bool): String = b.toString()\n\
         fun char(c: Char): String = c.toString()\n\
         fun pick(s: String): Int = when (s) { \"one\" -> 1; \"two\" -> 2; else -> 0 }\n",
    );
    let join: StringPair<*mut u8> = function(&program, "main::join");
    let same: StringPair<u8> = function(&program, "main::same");
    let differ: StringPair<u8> = function(&program, "main::differ");
    let count: extern "C" fn(*const u8) -> i32 = function(&program, "main::count");
    let at: extern "C" fn(*const u8, i32) -> u32 = function(&program, "main::at");
    let int: extern "C" fn(i32) -> *mut u8 = function(&program, "main::int");
    let double: extern "C" fn(f64) -> *mut u8 = function(&program, "main::double");
    let boolean: extern "C" fn(u8) -> *mut u8 = function(&program, "main::bool");
    let char: extern "C" fn(u32) -> *mut u8 = function(&program, "main::char");
    let pick: extern "C" fn(*mut u8) -> i32 = function(&program, "main::pick");
    checked(|| {
        let pri = SharedString::new("pri");
        let sm = SharedString::new("sm");
        let prism = returned(join(place(&pri), place(&sm)));
        assert_eq!(
            (prism.to_text().into_owned(), prism.view().length()),
            ("prism".to_string(), 5)
        );
        assert_eq!(same(place(&prism), place(&SharedString::new("prism"))), 1);
        assert_eq!(same(place(&prism), place(&pri)), 0);
        assert_eq!(differ(place(&prism), place(&pri)), 1);
        let text = SharedString::new("héllo");
        assert_eq!(count(place(&text)), 5);
        assert_eq!(
            [at(place(&text), 1), at(place(&text), 4)],
            ['é' as u32, 'o' as u32]
        );
        let texts: Vec<String> = [int(-42), double(1.0e7), boolean(1), char('é' as u32)]
            .into_iter()
            .map(|string| returned(string).to_text().into_owned())
            .collect();
        assert_eq!(texts, ["-42", "1.0E7", "true", "é"]);
        for (word, expected) in [("two", 2), ("one", 1), ("three", 0)] {
            // The callee owns its `String` parameter and releases it.
            // `pick` is lent its string (D3 of `count-optimizer`).
            let word = SharedString::new(word);
            assert_eq!(pick(word.reference()), expected);
        }
    });
}

// Drop and clone glue (D9, D10 and D12 of `runtime-strings-and-drops`).

#[test]
fn drops_free_every_allocation_once() {
    let program = compile(
        "struct User { val name: String, val nick: String?, val age: Int }\n\
         struct Team { val lead: User, val size: Int, val motto: String }\n\
         enum Message { Text(String, Int), Pair(Int, String?), Empty }\n\
         fun text(n: Int): String = n.toString() + \"!\"\n\
         fun user(): Int { val u = User(text(1), text(2), 36); return u.age }\n\
         fun anonymous(): Int { val u = User(text(1), null, 7); return u.age }\n\
         fun team(): Int { val t = Team(User(text(1), text(2), 3), 4, text(5)); return t.size + t.lead.age }\n\
         fun message(n: Int): Int {\n\
             val m = if (n == 0) Message.Text(text(n), n) else if (n == 1) Message.Pair(n, text(n)) else if (n == 2) Message.Pair(n, null) else Message.Empty\n\
             return n\n\
         }\n\
         fun nullable(n: Int): Bool { val s: String? = if (n == 0) null else text(n); return s == null }\n\
         fun take(s: String): Int = s.length\n\
         fun flag(c: Bool): Int { val s = text(1); if (c) return take(s); return 0 }\n\
         fun reassign(): Int { var s = text(1); s = text(22); s += text(3); return s.length }\n\
         fun set(r: &mut String, v: String) { *r = v }\n\
         fun written(): Int { var s = text(1); set(&mut s, text(2)); return s.length }\n\
         fun temporaries(): Int = take(text(1)) + text(23).length\n",
    );
    let user: ToInt = function(&program, "main::user");
    let anonymous: ToInt = function(&program, "main::anonymous");
    let team: ToInt = function(&program, "main::team");
    let message: IntToInt = function(&program, "main::message");
    let nullable: extern "C" fn(i64) -> u8 = function(&program, "main::nullable");
    let flag: extern "C" fn(u8) -> i64 = function(&program, "main::flag");
    let reassign: ToInt = function(&program, "main::reassign");
    let written: ToInt = function(&program, "main::written");
    let temporaries: ToInt = function(&program, "main::temporaries");
    let made = checked(|| {
        assert_eq!(user(), 36);
        assert_eq!(anonymous(), 7);
        assert_eq!(team(), 7);
        assert_eq!(
            [message(0), message(1), message(2), message(3)],
            [0, 1, 2, 3]
        );
        assert_eq!([nullable(0), nullable(4)], [1, 0]);
        assert_eq!([flag(1), flag(0)], [2, 0]);
        assert_eq!(reassign(), 5);
        assert_eq!(written(), 2);
        assert_eq!(temporaries(), 5);
    });
    // Each `toString()` allocates, and each concatenation with a non-empty operand.
    assert!(made > 20, "{}", made);
}

#[test]
fn clones_own_their_buffers() {
    let program = compile(
        "struct User : Clone { var name: String, val nick: String?, val id: Int }\n\
         enum Message : Clone { Text(String, Int), Empty }\n\
         fun text(n: Int): String = n.toString() + \"!\"\n\
         fun users(): Bool {\n\
             var a = User(text(1), text(2), 7); val b = a.clone(); val same = a == b\n\
             a.name = text(3)\n\
             return same && a != b && b.nick == a.nick && b.name == text(1)\n\
         }\n\
         fun messages(): Bool {\n\
             val a = Message.Text(text(1), 2); val b = a.clone(); val e = Message.Empty; val f = e.clone()\n\
             return a == b && e == f\n\
         }\n\
         fun nullables(): Bool {\n\
             val a: String? = text(1); val b = a.clone(); val n: String? = null; val m = n.clone()\n\
             return a == b && m == null\n\
         }\n\
         fun strings(): Bool { var a = text(1); val b = a.clone(); a = text(2); return a != b }\n",
    );
    for name in ["users", "messages", "nullables", "strings"] {
        let test: ToBool = function(&program, &format!("main::{}", name));
        checked(|| assert_eq!(test(), 1, "{}", name));
    }
}

#[test]
fn top_level_values_are_released_before_the_check() {
    let program = compile(
        "val NAME: String = 4.toString() + \"2\"\n\
         fun read(): Int = NAME.length + NAME.length\n",
    );
    let read: ToInt = function(&program, "main::read");
    let _lock = prism_runtime::test_lock();
    prism_runtime::start(Vec::new(), true);
    assert_eq!(read(), 4);
    assert_eq!(allocation_statistics().live_allocations, 1);
    // `finish` drops the registered value, leaving nothing to report.
    assert_eq!(prism_runtime::finish(), 0);
    assert_eq!(allocation_statistics().live_allocations, 0);
    prism_runtime::start(Vec::new(), false);
}

#[test]
fn a_leak_of_compiled_code_is_reported() {
    // The scenario "A leak is reported", through compiled code: the check itself must catch a
    // value that nothing drops, so that every fixture passing it means something. Rust plays
    // the caller that forgets the returned string.
    let program = compile(
        "fun text(): String = 7.toString() + \"!!!!\"\n\
         struct User { val name: String, val id: Int }\n\
         fun user(): User = User(text(), 1)\n",
    );
    let text: StringResult = function(&program, "main::text");
    let user: extern "C" fn(*mut [u64; 2]) = function(&program, "main::user");
    let _lock = prism_runtime::test_lock();
    prism_runtime::start(Vec::new(), true);
    let leaked = returned(text());
    assert_eq!(leaked.to_text(), "7!!!!");
    let mut forgotten = [0u64; 2];
    user(&mut forgotten);
    let statistics = allocation_statistics();
    // Two string objects of 5 bytes of text: 16 bytes of header, 8 of words, 8 of text.
    assert_eq!(
        (statistics.live_allocations, statistics.live_bytes),
        (2, 64)
    );
    assert_eq!(
        prism_runtime::finish(),
        prism_runtime::ALLOCATION_CHECK_EXIT_STATUS
    );
    drop(leaked);
    // SAFETY: the user's name is at offset 0 (fields are ordered by alignment, then
    // declaration): a string reference, which nothing else releases.
    drop(unsafe { SharedString::from_owned(forgotten[0] as usize as *mut u8) });
    assert_eq!(allocation_statistics().live_allocations, 0);
    prism_runtime::start(Vec::new(), false);
}

#[test]
fn payloads_are_read_at_their_variant_offsets() {
    // `Wide`'s payloads follow the tag at offsets 8 and 16, `Small`'s at 1 (D17 of
    // `payload-patterns`).
    let program = compile(
        "enum Value { Small(Bool), Wide(Int, Int), Empty }\n\
         fun make(n: Int): Value = if (n < 0) Value.Small(n < -5) else if (n == 0) Value.Empty else Value.Wide(n, n * 10)\n\
         fun read(n: Int): Int = when (make(n)) { Value.Wide(val a, val b) -> a + b; Value.Small(true) -> -1; Value.Small(false) -> -2; Value.Empty -> 0 }\n\
         struct Pair { val first: Int, val second: Int }\n\
         fun sum(n: Int): Int { val (second, first) = Pair(n, n + 1); return first * 100 + second }\n",
    );
    let read: IntToInt = function(&program, "main::read");
    assert_eq!([read(3), read(0), read(-9), read(-1)], [33, 0, -1, -2]);
    let sum: IntToInt = function(&program, "main::sum");
    assert_eq!(sum(4), 405);
}

// Boxes (D3 and D12 to D14 of `heap-boxes`).

const BOXES: &str = "struct User : Clone { val name: String }\n\
     struct Point : Copy { val x: Int, val y: Int }\n\
     struct Marker : Copy {}\n\
     struct D(val d: Double)\n\
     enum W { Of(Heap<D>) }\n\
     enum Expr : Clone { Lit(Int), Add(Heap<Expr>, Heap<Expr>), Name(String) }\n\
     struct Node : Clone { val value: Int, val next: Heap<Node>? }\n\
     enum Tree : Clone { Leaf, Branch(Heap<Tree>, Int, Heap<Tree>) }\n\
     fun text(n: Int): String = n.toString() + \"!\"\n\
     fun scalar(n: Int): Int { val h = Heap(n); var g = Heap(n); *g += 1; return h + g.unbox() }\n\
     fun point(): Int { val h = Heap(Point(1, 2)); val p = h.unbox(); return p.x + p.y }\n\
     fun string(): Int { var h = Heap(text(12)); val n = h.length; *h = text(1); return n + h.length }\n\
     fun unboxed(): Int { val s = Heap(text(12)).unbox(); return s.length }\n\
     fun user(): Int { val h = Heap(User(text(5))); val c = h.clone(); val u = h.unbox(); return u.name.length + c.name.length }\n\
     fun marker(): Int { val h = Heap(Marker()); val g = h.clone(); val m = g.unbox(); return 1 }\n\
     fun eval(e: &Expr): Int = when (e) { Expr.Lit(val n) -> n; Expr.Add(val l, val r) -> eval(l) + eval(r); Expr.Name(val s) -> s.length }\n\
     fun expr(): Int {\n\
         val e = Expr.Add(Heap(Expr.Lit(1)), Heap(Expr.Add(Heap(Expr.Name(text(1))), Heap(Expr.Lit(3)))))\n\
         val c = e.clone()\n\
         return eval(&e) * 10 + eval(&c)\n\
     }\n\
     fun Node.total(): Int = value + (next?.total() ?: 0)\n\
     fun list(n: Int): Int {\n\
         var l: Heap<Node>? = null\n\
         var i = 1\n\
         while (i <= n) { l = Heap(Node(i, l)); i += 1 }\n\
         val c = l.clone()\n\
         l = null\n\
         return c?.total() ?: 0\n\
     }\n\
     fun Tree.size(): Int = when (this) { Tree.Leaf -> 0; Tree.Branch(val l, _, val r) -> 1 + l.size() + r.size() }\n\
     fun tree(depth: Int): Tree = if (depth == 0) Tree.Leaf else Tree.Branch(Heap(tree(depth - 1)), depth, Heap(tree(depth - 1)))\n\
     fun trees(): Int { val t = tree(4); val c = t.clone(); return t.size() + c.size() }\n\
     fun equal(): Bool { val a = tree(3); val b = tree(3); val c = tree(2); return a == b && a != c && a.clone() == a }\n\
     fun exprs(): Bool { val a = Expr.Add(Heap(Expr.Lit(1)), Heap(Expr.Name(text(1)))); val b = Expr.Add(Heap(Expr.Lit(1)), Heap(Expr.Name(text(2)))); return a == a.clone() && a != b }\n\
     fun nan(): Bool { val x = 0.0 / 0.0; return W.Of(Heap(D(x))) != W.Of(Heap(D(x))) }\n";

#[test]
fn boxes_hold_and_give_back_their_contents() {
    let program = compile(BOXES);
    let scalar: IntToInt = function(&program, "main::scalar");
    let point: ToInt = function(&program, "main::point");
    let string: ToInt = function(&program, "main::string");
    let unboxed: ToInt = function(&program, "main::unboxed");
    let user: ToInt = function(&program, "main::user");
    let made = checked(|| {
        assert_eq!(scalar(20), 41);
        assert_eq!(point(), 3);
        assert_eq!(string(), 5);
        assert_eq!(unboxed(), 3);
        assert_eq!(user(), 4);
    });
    assert!(made > 10, "{}", made);
}

#[test]
fn a_box_of_a_zero_sized_value_allocates_nothing() {
    // The scenario "A box of a zero-sized value allocates nothing" of the `code-generation`
    // spec.
    let program = compile(BOXES);
    let marker: ToInt = function(&program, "main::marker");
    let made = checked(|| assert_eq!(marker(), 1));
    assert_eq!(made, 0);
}

#[test]
fn recursive_values_are_dropped_and_cloned_once() {
    let program = compile(BOXES);
    let expr: ToInt = function(&program, "main::expr");
    let list: IntToInt = function(&program, "main::list");
    let trees: ToInt = function(&program, "main::trees");
    checked(|| {
        assert_eq!(expr(), 66);
        assert_eq!(list(100), 5050);
        assert_eq!(trees(), 30);
    });
}

#[test]
fn boxes_compare_their_contents() {
    let program = compile(BOXES);
    for name in ["equal", "exprs", "nan"] {
        let test: ToBool = function(&program, &format!("main::{}", name));
        checked(|| assert_eq!(test(), 1, "{}", name));
    }
}

/// A struct of `width` `Int` fields named `f0`, ..., built by `make(n)` with every field `n`
/// except the last, which is `last`.
fn wide_struct(width: usize) -> String {
    let fields: Vec<String> = (0..width)
        .map(|index| format!("val f{}: Int", index))
        .collect();
    let mut arguments = vec!["n"; width];
    arguments[width - 1] = "last";
    format!(
        "struct Wide : Copy {{ {} }}\nfun make(n: Int, last: Int): Wide = Wide({})\n",
        fields.join(", "),
        arguments.join(", ")
    )
}

#[test]
fn large_aggregates_compare_like_their_full_expansion() {
    // The scenario "Equality of a large aggregate" of the `code-generation` spec, over parts
    // beyond the inline budget in every position: a struct field, an enum payload, a nullable's
    // payload, a referent and a box's contents.
    let source = format!(
        "{}\
         struct Holder {{ val name: String, val wide: Wide, val count: Int? }}\n\
         enum Choice : Copy {{ Empty, One(Wide), Two(Wide, Double) }}\n\
         fun holder(name: String, last: Int, count: Int?): Holder = Holder(name, make(1, last), count)\n\
         fun holders(): Bool = holder(\"a\", 2, 3) == holder(\"a\", 2, 3) && holder(\"a\", 2, 3) != holder(\"a\", 4, 3)\n\
             && holder(\"a\", 2, 3) != holder(\"b\", 2, 3) && holder(\"a\", 2, null) != holder(\"a\", 2, 3)\n\
         fun choices(): Bool = Choice.One(make(1, 2)) == Choice.One(make(1, 2)) && Choice.One(make(1, 2)) != Choice.One(make(1, 3))\n\
             && Choice.Two(make(1, 2), 0.5) != Choice.Two(make(1, 2), 1.5) && Choice.Two(make(1, 2), 0.5) != Choice.One(make(1, 2))\n\
             && Choice.Empty == Choice.Empty && Choice.Two(make(1, 2), 0.0 / 0.0) != Choice.Two(make(1, 2), 0.0 / 0.0)\n\
         fun optional(a: Wide?, b: Wide?): Bool = a == b\n\
         fun optionals(): Bool = optional(null, null) && !optional(make(1, 2), null) && !optional(null, make(1, 2))\n\
             && optional(make(1, 2), make(1, 2)) && !optional(make(1, 2), make(1, 3))\n\
         fun same(a: &Wide, b: &Wide): Bool = a == b\n\
         fun references(): Bool = same(&make(1, 2), &make(1, 2)) && !same(&make(1, 2), &make(2, 2))\n\
         fun boxes(): Bool = Heap(make(1, 2)) == Heap(make(1, 2)) && Heap(make(1, 2)) != Heap(make(1, 3))\n",
        wide_struct(40)
    );
    let program = compile(&source);
    for name in ["holders", "choices", "optionals", "references", "boxes"] {
        let test: ToBool = function(&program, &format!("main::{}", name));
        checked(|| assert_eq!(test(), 1, "{}", name));
    }
}

#[test]
fn a_large_function_is_compiled_with_the_single_pass_allocator() {
    // 1000 sequential `if`s, well over the instructions of `LARGE_FUNCTION_INSTRUCTIONS`.
    let mut source = String::from("fun f(x: Int): Int {\n    var r = 0\n");
    for i in 0..1000 {
        source.push_str(&format!("    if (x == {i}) r += {i} else r -= 1\n"));
    }
    source.push_str("    return r\n}\n");
    let file = lower_source(&source);
    let mut module = cranelift_jit::JITModule::new(cranelift_jit::JITBuilder::with_isa(
        crate::isa::isa().unwrap(),
        cranelift_module::default_libcall_names(),
    ));
    let unit = crate::CodeUnit::lower(&file, &mut module).unwrap();
    assert!(crate::isa::is_large(&unit.functions[0].function));
    let program = compile(&source);
    let f: IntToInt = function(&program, "main::f");
    assert_eq!([f(3), f(-1), f(999)], [3 - 999, -1000, 999 - 999]);
}

// String templates (D12 and D13 of `string-templates`).

#[test]
fn a_template_allocates_its_result_once() {
    // The scenario "A template allocates its result once", both forms.
    let program = compile(
        "fun label(n: Int, s: &String): String = \"Count: $n, ${n * 2} of $s\"\n\
         fun empty(s: &String): String = \"$s$s\"\n\
         fun scalars(d: Double, b: Bool, c: Char): String = \"$d $b $c\"\n",
    );
    let label: extern "C" fn(i32, *const u8) -> *mut u8 = function(&program, "main::label");
    let empty: extern "C" fn(*const u8) -> *mut u8 = function(&program, "main::empty");
    let scalars: extern "C" fn(f64, u8, u32) -> *mut u8 = function(&program, "main::scalars");
    let x = SharedString::new("x");
    let allocations = checked(|| {
        let result = returned(label(7, place(&x)));
        assert_eq!(result.to_text(), "Count: 7, 14 of x");
    });
    assert_eq!(allocations, 1);
    let allocations = checked(|| {
        let nothing = SharedString::new("");
        let result = returned(empty(place(&nothing)));
        assert_eq!(result.view().length(), 0);
    });
    assert_eq!(allocations, 0);
    let allocations = checked(|| {
        let result = returned(scalars(0.1 + 0.2, 1, 'é' as u32));
        assert_eq!(
            (result.to_text().into_owned(), result.view().length()),
            ("0.30000000000000004 true é".to_string(), 26)
        );
    });
    assert_eq!(allocations, 1);
}

/// code-generation: "A template of one string shares it".
#[test]
fn a_template_of_one_string_shares_it() {
    let program = compile("fun same(s: &String, e: &String): String = \"$e$s$e\"\n");
    let same: StringPair<*mut u8> = function(&program, "main::same");
    let empty = SharedString::new("");
    let made = checked(|| {
        let text = SharedString::new("made at run time");
        let before = allocation_statistics().allocations_made;
        let result = returned(same(place(&text), place(&empty)));
        assert_eq!(result.reference(), text.reference());
        assert_eq!(allocation_statistics().allocations_made, before);
    });
    assert_eq!(made, 1);
}

#[test]
fn instances_of_one_generic_run_from_one_program() {
    // `keep<Int>` and `keep<String>` from one program (D3 of `monomorphization`).
    let program = compile(
        "fun <T> keep(x: T): T = x\n\
         fun length(s: String): Int = s.length\n\
         fun f(n: Int): Int = keep(n) + length(keep(\"abc\"))\n",
    );
    let f: IntToInt = function(&program, "main::f");
    assert_eq!(f(4), 7);
    let keep: IntToInt = function(&program, "main::keep<Int>");
    assert_eq!(keep(9), 9);
    assert!(program.function_address("main::keep<String>").is_some());
    assert!(program.function_address("main::keep").is_none());
}

// Closures (D2 to D6 of `closures`).

#[test]
fn closures_read_and_write_every_kind_of_captured_place() {
    let program = compile(
        "struct Pair { var a: Int, var b: Int }\n\
         inline fun run(f: () -> Int): Int = f()\n\
         inline fun go(f: () -> Unit) { f() }\n\
         fun local(n: Int): Int { var x = n; go { x += 1 }; return run { x * 10 } }\n\
         fun aggregate(p: Pair): Int = run { p.a + p.b }\n\
         fun mutable(n: Int): Int { var p = Pair(n, 0); go { p.b = p.a * 2 }; return p.b }\n\
         fun scaled(n: Int, m: Int = run { n * 3 }): Int = m\n\
         fun default_input(n: Int): Int = scaled(n)\n\
         fun nested(n: Int): Int { var total = 0; go { go { total += n }; go { total += 1 } }; return total }\n",
    );
    let local: IntToInt = function(&program, "main::local");
    assert_eq!(local(4), 50);
    let mutable: IntToInt = function(&program, "main::mutable");
    assert_eq!(mutable(6), 12);
    let default_input: IntToInt = function(&program, "main::default_input");
    assert_eq!(default_input(5), 15);
    let nested: IntToInt = function(&program, "main::nested");
    assert_eq!(nested(7), 8);
    let aggregate: extern "C" fn(*const [i32; 2]) -> i32 = function(&program, "main::aggregate");
    assert_eq!(aggregate(&[3, 4]), 7);
}

#[test]
fn a_closure_built_in_an_earlier_iteration_still_runs() {
    let program = compile(
        "fun f(n: Int): Int {\n\
             val a = n; var keep: () -> Int = { 0 }; var i = 0\n\
             while (i < 3) { val g = { a + 1 }; if (i == 0) keep = g; i += 1 }\n\
             return keep()\n\
         }\n",
    );
    let f: IntToInt = function(&program, "main::f");
    assert_eq!(f(10), 11);
}

#[test]
fn building_and_calling_closures_allocates_nothing() {
    let program = compile(
        "inline fun repeat(n: Int, f: () -> Unit) { var i = 0; while (i < n) { f(); i += 1 } }\n\
         fun double(n: Int): Int = n * 2\n\
         inline fun twice(f: (Int) -> Int, x: Int): Int = f(f(x))\n\
         fun f(n: Int): Int { var count = 0; repeat(n) { count += twice(double, 1) }; return count }\n",
    );
    let f: IntToInt = function(&program, "main::f");
    let allocations = checked(|| assert_eq!(f(3), 12));
    assert_eq!(allocations, 0);
}

#[test]
fn inline_forwarding_and_nullable_allocates_nothing() {
    let program = compile(
        "inline fun leaf(f: () -> Unit) { f() }\n\
         inline fun leafOpt(f: (() -> Unit)?) { if (f != null) f() }\n\
         inline fun outer(f: () -> Unit) { leaf(f); leafOpt(f) }\n\
         fun f(n: Int): Int { var sum = 0; var i = 0; while (i < n) { outer { sum += 1 }; i += 1 }; return sum }\n",
    );
    let f: IntToInt = function(&program, "main::f");
    let allocations = checked(|| assert_eq!(f(5), 10));
    assert_eq!(allocations, 0);
}

#[test]
fn a_repointed_closure_slot_is_followed() {
    // The scenario "A repointed closure slot is followed" of the `code-generation` spec: the
    // first closure's values call through its slot, so after the slot is pointed at the second
    // closure's code, both calls run the second closure.
    let program = compile(
        "fun run(f: () -> Int): Int = f()\n\
         fun f(): Int = run { 1 } * 10 + run { 2 }\n",
    );
    let f: extern "C" fn() -> i64 = function(&program, "main::f");
    assert_eq!(f(), 12);
    let second = program
        .function_address("main::f#closure1")
        .expect("the closure has a slot");
    program.table().set("main::f#closure0", second);
    assert_eq!(f(), 22);
}

/// Each kind of closure runs and frees what it allocates (D2 and D3 of `shared-function-values`):
/// a static object, a borrowing closure in a frame, and a described owning closure built in the
/// frame (0 allocations when only lent, 1 allocation when promoted into a holder).
#[test]
fn every_kind_of_environment_runs() {
    let program = compile(
        "struct Holder { val f: () -> Int }\n\
         inline fun run(f: () -> Int): Int = f()\n\
         fun store(f: () -> Int): Int = f()\n\
         fun keep(f: () -> Int): Int { val h = Holder(f); return h.f() }\n\
         fun none(): Int = store { 1 }\n\
         fun frame(n: Int): Int { var count = n; return run { count += 1; count } }\n\
         fun inline(n: Int): Int = store { n * 2 }\n\
         fun allocated(n: Int): Int { val s = n.toString(); return store { s.length + n } }\n\
         fun keptInline(n: Int): Int = keep { n * 2 }\n\
         fun keptAllocated(n: Int): Int { val s = n.toString(); return keep { s.length + n } }\n",
    );
    let none: ToInt = function(&program, "main::none");
    assert_eq!(checked(|| assert_eq!(none(), 1)), 0);
    let frame: IntToInt = function(&program, "main::frame");
    assert_eq!(checked(|| assert_eq!(frame(4), 5)), 0);
    // Built in the frame and lent to `store`: zero heap allocations for the closure.
    let inline: IntToInt = function(&program, "main::inline");
    assert_eq!(checked(|| assert_eq!(inline(21), 42)), 0);
    let allocated: IntToInt = function(&program, "main::allocated");
    // Only the string; the frame closure is discarded without allocating.
    assert_eq!(checked(|| assert_eq!(allocated(123), 126)), 1);
    // Promoted onto the heap when stored in `Holder` via the promoting share.
    let kept_inline: IntToInt = function(&program, "main::keptInline");
    assert_eq!(checked(|| assert_eq!(kept_inline(21), 42)), 1);
    let kept_allocated: IntToInt = function(&program, "main::keptAllocated");
    // The string, then the promoted closure object.
    assert_eq!(checked(|| assert_eq!(kept_allocated(123), 126)), 2);
}

/// compose: "A compose entry point declared with the wrong signature".
#[test]
fn a_compose_entry_point_declared_with_the_wrong_signature() {
    let source = "package prism\n\
        public fun f(): Bool = prism_compose_recompose(1.0)\n\
        external fun prism_compose_recompose(composition: Double): Bool\n";
    let file = lower_files(&[("prism/test", source)]).remove(0);
    let errors = check_file(&file).expect_err("the signature differs");
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].code(), "E6005");
    let notes = errors[0].notes.join("\n");
    assert!(
        notes.contains("'prism_compose_recompose' is (i64) -> i8") && notes.contains("(f64) -> i8"),
        "{}",
        notes
    );
}

/// compose: "Compose Entry Points Are Checked Like Runtime Entry Points": the JIT resolves a
/// compose entry point an external names, and every one is found by the backend's lookup.
#[test]
fn compose_entry_points_resolve() {
    for function in prism_compose::COMPOSE_FUNCTIONS {
        let found = crate::externals::entry_point(function.name).expect("found");
        assert_eq!(found.address, function.address);
    }
    let source = "package prism\n\
        public fun stale(): Long = prism_compose_root_scope(0)\n\
        public fun touch(): Unit = prism_compose_invalidate(12345)\n\
        external fun prism_compose_root_scope(composition: Long): Long\n\
        external fun prism_compose_invalidate(scope: Long): Unit\n";
    let program = compile_files(lower_files(&[("prism/test", source)]));
    let touch: extern "C" fn() = function(&program, "prism/test::touch");
    // Invalidating a word that names no scope does nothing.
    touch();
    assert!(program.function_address("prism/test::stale").is_some());
}

/// compose-transform, task 7.2: composed bodies run. A skippable composable invalidates its
/// own scope once through a remembered calculation, so the first recomposition runs and the
/// second has nothing to do; the composition is disposed when it is dropped.
#[test]
fn composed_bodies_run() {
    let program = compile_with_compose_runtime(
        "compose fun Once() { val s = currentRecomposeScope(); val first = remember { s.invalidate(); 0 } }\n\
         fun passes(): Int {\n\
             val c = composition { Once() }\n\
             val first = c.recompose()\n\
             val second = c.recompose()\n\
             return if (first && !second) 1 else 0\n\
         }\n",
    );
    let passes: extern "C" fn() -> i64 = function(&program, "main::passes");
    // A composition frees through the runtime's allocator, which the allocation check of a
    // concurrent test would see.
    let _lock = prism_runtime::test_lock();
    assert_eq!(passes(), 1);
    assert_eq!(prism_compose::live_compositions_report(), None);
}

/// ui (code-generation delta): "A UI entry point declared with the wrong signature".
#[test]
fn a_ui_entry_point_declared_with_the_wrong_signature() {
    let source = "package prism\n\
        public fun f(): Unit = prism_ui_set_enabled(1, 1.0)\n\
        private external fun prism_ui_set_enabled(node: Int, enabled: Double): Unit\n";
    let file = lower_files(&[("prism/test", source)]).remove(0);
    let errors = check_file(&file).expect_err("the signature differs");
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].code(), "E6005");
    let notes = errors[0].notes.join("\n");
    assert!(
        notes.contains("'prism_ui_set_enabled' is (i64, i8)") && notes.contains("(i32, f64)"),
        "{}",
        notes
    );
}

/// The machine IR of function `symbol` in the dump `dump`.
fn function_ir<'d>(dump: &'d str, symbol: &str) -> &'d str {
    let start = dump
        .find(&format!("function {}\n", symbol))
        .unwrap_or_else(|| panic!("no function {} in:\n{}", symbol, dump));
    let rest = &dump[start..];
    let end = rest.find("\n\nfunction ").unwrap_or(rest.len());
    &rest[..end]
}

/// D10 of `shareable-handlers`: a `HandlerId` is the word of its handler's handle, so `==` of
/// two ids and the comparison of a struct holding one compare words inline, calling no
/// operator and no runtime entry.
#[test]
fn comparing_handler_ids() {
    let source = "package prism.compose\n\
        import /prism/compose/ui/handler_id\n\
        public fun same(a: HandlerId, b: HandlerId): Bool = a == b\n\
        public struct Pair : Copy { val h: HandlerId }\n\
        public fun pairs(a: Pair, b: Pair): Bool = a == b\n";
    let files = lower_files(&with_library(
        &["prism/compose/ui/handler_id"],
        &[("prism/compose/test", source)],
    ));
    let dump = crate::dump::dump_file(&file_named(files, "prism/compose/test")).expect("it lowers");
    for function in ["prism/compose/test::same", "prism/compose/test::pairs"] {
        let ir = function_ir(&dump, function);
        assert!(ir.contains("icmp eq"), "{}", ir);
        assert!(!ir.contains("call_indirect"), "{}", ir);
        assert!(!ir.contains("HandlerId.equals"), "{}", ir);
    }
}

/// Every UI entry point is found by the backend's lookup and resolved by the JIT's linker.
#[test]
fn ui_entry_points_resolve() {
    for function in prism_ui::UI_FUNCTIONS {
        let found = crate::externals::entry_point(function.name).expect("found");
        assert_eq!(found.address, function.address);
        assert!(crate::externals::entry_points().any(|entry| entry.name == function.name));
    }
}

/// standard-library: "Content given to an external" (D4 of `compose-library-in-prism`): an
/// external may take composable content, passed by address and moved like any function value,
/// which matches the compose runtime's entry.
#[test]
fn content_given_to_an_external() {
    let source = "package prism\n\
        private external fun prism_compose_start_composable(content: compose () -> Unit): Long\n\
        public fun start(content: compose () -> Unit): Long = prism_compose_start_composable(content)\n";
    let file = lower_files(&[("prism/test", source)]).remove(0);
    check_file(&file).expect("the signature matches the entry point's");
    let dump = crate::dump::dump_file(&file).expect("it lowers");
    let start = function_ir(&dump, "prism/test::start");
    // One address parameter and a 64-bit result: the entry's signature, which raises as its
    // last action (D9 of `error-unwinding`).
    let parameters = "(i64)";
    let entry = start
        .lines()
        .find(|line| line.contains("%\"prism_compose_start_composable\""))
        .unwrap_or_else(|| panic!("no import of the entry in:\n{}", start));
    let signature = entry.rsplit(' ').next().unwrap();
    assert!(
        start.contains(&format!("{} = {} -> i64 system_v", signature, parameters))
            || start.contains(&format!(
                "{} = {} -> i64 apple_aarch64",
                signature, parameters
            )),
        "{}",
        start
    );
    // The content is passed by address, as any function value is.
    let function = entry.trim().split(" ").next().unwrap();
    assert!(start.contains(&format!("call {}(", function)), "{}", start);
}

/// A type descriptor as a unit emits it: its bytes read as the runtime's struct, whose pointer
/// fields are still zero, and the symbol each relocation writes, by the field's offset.
struct EmittedDescriptor {
    record: prism_runtime::TypeDescriptor,
    /// The length of the data, in bytes.
    length: usize,
    relocations: std::collections::HashMap<usize, String>,
    /// The bytes of the data object the name's relocation refers to.
    name: Vec<u8>,
}

impl EmittedDescriptor {
    /// The symbol the field at `offset` is relocated to, or `None` for a null word.
    fn entry(&self, offset: usize) -> Option<&str> {
        self.relocations.get(&offset).map(String::as_str)
    }
}

/// The unit artifact of `file`, compiled under its module's name and not linked.
fn unit_artifact(file: &MirFile) -> crate::UnitArtifact {
    check_file(file).unwrap_or_else(|errors| panic!("not supported: {:?}", errors));
    let mut linker = crate::Linker::new().unwrap_or_else(|error| panic!("{}", error));
    linker
        .compile_unit(file, &file.module)
        .unwrap_or_else(|error| panic!("{}", error))
}

/// code-generation: "The symbols of an object expression" (D18 of
/// `interfaces-and-inheritance`): the object's class has the descriptor and tables of a class
/// of its unit.
#[test]
fn the_descriptor_of_an_object_expression() {
    let file = lower_source(
        "interface Listener { fun fire(): Int }\n\
         fun make(k: Int): Listener = object : Listener { override fun fire(): Int = k }\n",
    );
    let artifact = unit_artifact(&file);
    assert!(
        artifact
            .data
            .iter()
            .any(|object| object.name == "main#type(main::make#object0)"),
        "{:?}",
        artifact
            .data
            .iter()
            .map(|object| &object.name)
            .collect::<Vec<_>>()
    );
}

/// code-generation: "A unit that only tests for a share" (D7 and D12 of `uniform-words`): a
/// unit that tests a word for `Rc<T>` and constructs none defines the descriptor of `T` with
/// no entry. No object points at it; the descriptors of objects are matched against it.
#[test]
fn a_unit_that_only_tests_for_a_share() {
    use prism_runtime::TypeDescriptor;
    use std::mem::offset_of;
    let file = lower_source(
        "struct Todo { val title: String }\nfun isTodo(x: &Any): Boolean = x is Rc<Todo>\n",
    );
    let artifact = unit_artifact(&file);
    let todo = emitted_descriptor(&artifact, "main#type(main::Todo)").expect("a descriptor");
    assert_eq!(todo.record.size, 8);
    assert_eq!(todo.record.alignment, 8);
    assert_eq!(todo.name, b"main::Todo");
    let ty = prism_typed_tree::Type::plain_struct(prism_typed_tree::NominalId::new("main", "Todo"));
    let fingerprint = crate::contract::TypeFingerprints::new(&file.types).fingerprint(&ty);
    assert_eq!(todo.record.fingerprint, fingerprint.0);
    assert_eq!(todo.record.tag, 0);
    // No entry: the only relocation is the name's.
    for (word, offset) in [
        ("drop", offset_of!(TypeDescriptor, drop)),
        ("trace", offset_of!(TypeDescriptor, trace)),
        ("equals", offset_of!(TypeDescriptor, equals)),
        ("hash", offset_of!(TypeDescriptor, hash)),
        ("text", offset_of!(TypeDescriptor, text)),
    ] {
        assert_eq!(todo.entry(offset), None, "the {} word", word);
    }
    assert_eq!(todo.relocations.len(), 1, "{:?}", todo.relocations);
    // And the unit has no glue for the contents it never makes, drops or compares.
    let functions: Vec<&str> = artifact
        .functions
        .iter()
        .map(|function| function.name.as_str())
        .collect();
    assert_eq!(functions, ["main::isTodo"]);
}

/// The descriptor `symbol` of `artifact`, or `None` when the unit defines none of that name.
fn emitted_descriptor(artifact: &crate::UnitArtifact, symbol: &str) -> Option<EmittedDescriptor> {
    use crate::artifact::{DataContents, RelocationTarget};
    let bytes_of = |name: &str| -> Option<(Vec<u8>, &crate::artifact::DataObject)> {
        let object = artifact.data.iter().find(|object| object.name == name)?;
        let bytes = match &object.contents {
            DataContents::Bytes(bytes) => bytes.clone(),
            DataContents::Zeros(length) => vec![0; *length],
        };
        Some((bytes, object))
    };
    let (bytes, object) = bytes_of(symbol)?;
    assert_eq!(object.alignment, Some(8), "{} is aligned to 8", symbol);
    let relocations: std::collections::HashMap<usize, String> = object
        .relocations
        .iter()
        .map(|relocation| {
            assert_eq!(relocation.addend, 0);
            let target = match &relocation.target {
                RelocationTarget::Function(name) | RelocationTarget::Data(name) => name.clone(),
                other => panic!("a descriptor relocated to {:?}", other),
            };
            (relocation.offset as usize, target)
        })
        .collect();
    assert_eq!(
        bytes.len(),
        std::mem::size_of::<prism_runtime::TypeDescriptor>()
    );
    // SAFETY: the bytes are as long as the struct, whose every field is valid for any bits
    // but its entries, which are zero (`None`) before relocation.
    let record: prism_runtime::TypeDescriptor =
        unsafe { std::ptr::read_unaligned(bytes.as_ptr().cast()) };
    let name_offset = std::mem::offset_of!(prism_runtime::TypeDescriptor, name);
    let name = relocations
        .get(&name_offset)
        .and_then(|symbol| bytes_of(symbol))
        .map(|(bytes, _)| bytes)
        .unwrap_or_default();
    Some(EmittedDescriptor {
        record,
        length: bytes.len(),
        relocations,
        name,
    })
}

/// code-generation: "Entries of a class with and without overrides" (D15 of
/// `interfaces-and-inheritance`): a class that overrides none of `Any`'s members has null
/// equality, hash and text entries; one that does has the unit's adapters for those it
/// overrides, inherited overrides included, and bit 2 when it overrides `equals`. The unit
/// defines each adapter once.
#[test]
fn entries_of_a_class_with_and_without_overrides() {
    use crate::artifact::{DataContents, RelocationTarget};
    use prism_runtime::TypeDescriptor;
    use std::mem::offset_of;
    let file = lower_source(
        "class Plain(val x: Int)\n\
         open class Point(val x: Int) {\n\
             override fun equals(other: Any?): Boolean = other is Point && other.x == x\n\
             override fun hashCode(): Int = x\n\
         }\n\
         class Named : Point(0) { override fun toString(): String = \"n\" }\n\
         fun make(): Plain = Plain(1)\n\
         fun other(): Named = Named()\n",
    );
    let artifact = unit_artifact(&file);
    // The descriptor starts after its class's directory: where the name's relocation, at 64
    // of the descriptor, says.
    let descriptor = |class: &str| {
        let symbol = format!("main#type(main::{})", class);
        let object = artifact
            .data
            .iter()
            .find(|object| object.name == symbol)
            .unwrap_or_else(|| panic!("no {}", symbol));
        let bytes = match &object.contents {
            DataContents::Bytes(bytes) => bytes.clone(),
            DataContents::Zeros(length) => vec![0; *length],
        };
        let targets: Vec<(usize, String)> = object
            .relocations
            .iter()
            .filter_map(|relocation| match &relocation.target {
                RelocationTarget::Function(name) | RelocationTarget::Data(name) => {
                    Some((relocation.offset as usize, name.clone()))
                }
                _ => None,
            })
            .collect();
        let name = offset_of!(TypeDescriptor, name);
        let start = targets
            .iter()
            .find(|(_, target)| target.contains("#text"))
            .map(|(offset, _)| offset - name)
            .expect("a name");
        let flags_at = start + offset_of!(TypeDescriptor, flags);
        let flags = u32::from_le_bytes(bytes[flags_at..flags_at + 4].try_into().unwrap());
        let entry = |offset: usize| {
            targets
                .iter()
                .find(|(at, _)| *at == start + offset)
                .map(|(_, target)| target.clone())
        };
        (
            flags,
            entry(offset_of!(TypeDescriptor, equals)),
            entry(offset_of!(TypeDescriptor, hash)),
            entry(offset_of!(TypeDescriptor, text)),
        )
    };
    let (flags, equals, hash, text) = descriptor("Plain");
    assert_eq!(flags, 9);
    assert_eq!((equals, hash, text), (None, None, None));
    let (flags, equals, hash, text) = descriptor("Point");
    assert_eq!(flags & 4, 4);
    assert_eq!(equals.as_deref(), Some("main#adapter(equals)"));
    assert_eq!(hash.as_deref(), Some("main#adapter(hashCode)"));
    assert_eq!(text, None);
    let (flags, equals, hash, text) = descriptor("Named");
    assert_eq!(flags & 4, 4);
    assert_eq!(equals.as_deref(), Some("main#adapter(equals)"));
    assert_eq!(hash.as_deref(), Some("main#adapter(hashCode)"));
    assert_eq!(text.as_deref(), Some("main#adapter(toString)"));
    let adapters: Vec<&str> = artifact
        .functions
        .iter()
        .map(|function| function.name.as_str())
        .filter(|name| name.contains("#adapter("))
        .collect();
    assert_eq!(
        adapters,
        [
            "main#adapter(equals)",
            "main#adapter(hashCode)",
            "main#adapter(toString)"
        ]
    );
}

/// code-generation: "The record matches the runtime's" (D3 and D4 of `object-headers`, D12 of
/// `uniform-words`): the bytes and relocations a unit emits for a type are the runtime's
/// `TypeDescriptor`, field by field. Here the record of the contents of a share the unit
/// constructs, which the header of each of its objects points at: it has the type's equality
/// entry, so that two shares held in words compare as they compare as shares.
#[test]
fn the_record_matches_the_runtimes() {
    use prism_runtime::TypeDescriptor;
    use std::mem::offset_of;
    let file =
        lower_source("struct Todo { val title: String }\nfun make(): Rc<Todo> = Rc(Todo(\"a\"))\n");
    let artifact = unit_artifact(&file);
    let todo = emitted_descriptor(&artifact, "main#type(main::Todo)").expect("a descriptor");
    assert_eq!(todo.length, 128);
    assert_eq!(todo.record.size, 8);
    assert_eq!(todo.record.alignment, 8);
    // A struct of a `String` holds neither a share nor a function value.
    assert_eq!(todo.record.flags, 1);
    assert_eq!(todo.name, b"main::Todo");
    assert_eq!(todo.record.name_length, "main::Todo".len());
    let ty = prism_typed_tree::Type::plain_struct(prism_typed_tree::NominalId::new("main", "Todo"));
    let fingerprint = crate::contract::TypeFingerprints::new(&file.types).fingerprint(&ty);
    assert_eq!(todo.record.fingerprint, fingerprint.0);
    // The drop and equality entries are the unit's glue of the contents; the trace, hash, text
    // and method-table words are null, and nothing relocates them.
    assert_eq!(
        todo.entry(offset_of!(TypeDescriptor, drop)),
        Some("main#drop(main::Todo)")
    );
    assert_eq!(
        todo.entry(offset_of!(TypeDescriptor, equals)),
        Some("main#equals(main::Todo)")
    );
    for (word, offset) in [
        ("trace", offset_of!(TypeDescriptor, trace)),
        ("hash", offset_of!(TypeDescriptor, hash)),
        ("text", offset_of!(TypeDescriptor, text)),
        ("directory", offset_of!(TypeDescriptor, directory)),
    ] {
        assert_eq!(todo.entry(offset), None, "the {} word", word);
    }
    assert!(todo.record.trace.is_none());
    assert!(todo.record.hash.is_none());
    assert!(todo.record.text.is_none());
    assert_eq!((todo.record.tag, todo.record.variable_kind), (0, 0));
    assert!(todo.record.iteration.is_null());
    assert_eq!(todo.record.directory, 0);
    assert_eq!(todo.relocations.len(), 3, "{:?}", todo.relocations);
    // The unit defines no record of the share type itself: nothing keeps an `Rc<Todo>`.
    assert!(emitted_descriptor(&artifact, "main#type(Rc<main::Todo>)").is_none());
}

/// The record of a remembered value, a slot type (D4 of `object-headers`): the same format,
/// with the equality entry a slot needs.
#[test]
fn the_record_of_a_remembered_value() {
    use prism_runtime::TypeDescriptor;
    use std::mem::offset_of;
    let file = file_named(
        lower_files(&with_library(
            &["prism/compose/runtime/remember"],
            &[(
                "main",
                "import /prism/compose/runtime/remember\n\
             struct Point : Copy { val x: Int }\n\
                 compose fun P(n: Int) { val p = remember { Point(n) } }\n",
            )],
        )),
        "main",
    );
    let artifact = unit_artifact(&file);
    let point = emitted_descriptor(&artifact, "main#type(main::Point)").expect("a descriptor");
    assert_eq!((point.record.size, point.record.alignment), (4, 4));
    assert_eq!(point.record.flags, prism_runtime::NO_CYCLE_FLAG);
    assert_eq!(point.name, b"main::Point");
    // No drop for a `Copy` value, no trace, the type's equality glue.
    assert_eq!(point.entry(offset_of!(TypeDescriptor, drop)), None);
    assert_eq!(point.entry(offset_of!(TypeDescriptor, trace)), None);
    assert_eq!(
        point.entry(offset_of!(TypeDescriptor, equals)),
        Some("main#equals(main::Point)")
    );
    assert_eq!(point.relocations.len(), 2, "{:?}", point.relocations);
    // The record of the `Int` the composable keeps, beside it, whose equality glue is the
    // runtime's glue of 4-byte values: the unit generates none.
    let int = emitted_descriptor(&artifact, "main#type(Int)").expect("a descriptor");
    assert_eq!((int.record.size, int.record.alignment), (4, 4));
    assert_eq!(int.name, b"Int");
    assert_eq!(
        int.entry(offset_of!(TypeDescriptor, equals)),
        Some("prism_rt_equals_32")
    );
    assert!(artifact
        .functions
        .iter()
        .all(|function| !function.name.starts_with("main#equals(Int")));
}

/// code-generation: "A kept callback is compared by its address": the record of a kept
/// reference compares the two words with the runtime's glue of 8-byte values, and the record
/// of a kept function value compares two values with the runtime's glue of every function
/// type; the unit generates neither.
#[test]
fn kept_references_and_function_values_compare_in_the_runtime() {
    use prism_runtime::TypeDescriptor;
    use std::mem::offset_of;
    let file = file_named(
        lower_files(&with_library(
            &["prism/core", "prism/compose/material3/button"],
            &[(
                "main",
                "import /prism/core\n\
                 import /prism/compose/material3/button\n\
                 struct Item { val id: Int }\n\
                 compose fun Plus(item: &Item) {}\n\
                 compose fun Screen(n: Int) { Button(onClick = { println(n) }) {} }\n",
            )],
        )),
        "main",
    );
    let artifact = unit_artifact(&file);
    let kept = emitted_descriptor(&artifact, "main#type(&main::Item)").expect("a descriptor");
    assert_eq!(kept.entry(offset_of!(TypeDescriptor, drop)), None);
    assert_eq!(
        kept.entry(offset_of!(TypeDescriptor, equals)),
        Some("prism_rt_equals_64")
    );
    let function = emitted_descriptor(&artifact, "main#type(() -> Unit)").expect("a descriptor");
    assert_eq!(
        function.entry(offset_of!(TypeDescriptor, equals)),
        Some("prism_rt_function_value_equals_at")
    );
    assert!(artifact.functions.iter().all(|function| {
        !function.name.contains("#identity(") && !function.name.contains("#equals(")
    }));
}

/// A unit that both constructs shares of a type and remembers values of it has one record of
/// the type, with the union of the entries the two uses need (D4 of `object-headers`).
#[test]
fn one_record_per_type_with_the_union_of_its_entries() {
    use prism_runtime::TypeDescriptor;
    use std::mem::offset_of;
    let file = file_named(
        lower_files(&with_library(
            &["prism/compose/runtime/remember"],
            &[(
                "main",
                "import /prism/compose/runtime/remember\n\
             struct Label { val text: String }\n\
                 fun share(): Rc<Label> = Rc(Label(\"a\"))\n\
                 compose fun P(n: Int) { val l = remember { Label(\"b\") } }\n",
            )],
        )),
        "main",
    );
    let artifact = unit_artifact(&file);
    let records = artifact
        .data
        .iter()
        .filter(|object| object.name == "main#type(main::Label)")
        .count();
    assert_eq!(records, 1);
    let label = emitted_descriptor(&artifact, "main#type(main::Label)").expect("a descriptor");
    assert_eq!(
        label.entry(offset_of!(TypeDescriptor, drop)),
        Some("main#drop(main::Label)")
    );
    assert_eq!(
        label.entry(offset_of!(TypeDescriptor, equals)),
        Some("main#equals(main::Label)")
    );
}

/// code-generation: "Flags of a leaf, of a holder of shares and of a holder of a closure" (D3
/// and D8 of `object-headers`): bit 0 says that no value of the type can be part of a cycle,
/// and a holder of a function value is traced, since a closure object is (D9 of
/// `shared-function-values`).
#[test]
fn flags_of_a_leaf_of_a_holder_of_shares_and_of_a_holder_of_a_closure() {
    use prism_runtime::TypeDescriptor;
    use std::mem::offset_of;
    let file = lower_source(
        "struct Leaf { val name: String }\n\
         struct Node { var next: Rc<Node>? }\n\
         struct Model { var onChange: (() -> Unit)? }\n\
         fun leaf(): Rc<Leaf> = Rc(Leaf(\"l\"))\n\
         fun node(): Rc<Node> = Rc(Node(null))\n\
         fun model(): Rc<Model> = Rc(Model(null))\n",
    );
    let artifact = unit_artifact(&file);
    let trace = offset_of!(TypeDescriptor, trace);
    let leaf = emitted_descriptor(&artifact, "main#type(main::Leaf)").expect("a descriptor");
    let node = emitted_descriptor(&artifact, "main#type(main::Node)").expect("a descriptor");
    let model = emitted_descriptor(&artifact, "main#type(main::Model)").expect("a descriptor");
    assert_eq!(
        [leaf.record.flags, node.record.flags, model.record.flags],
        [1, 0, 0]
    );
    assert_eq!(leaf.entry(trace), None);
    assert_eq!(node.entry(trace), Some("main#trace(main::Node)"));
    assert_eq!(model.entry(trace), Some("main#trace(main::Model)"));
    // The unit has the two trace functions, and no other.
    let traces: Vec<&str> = artifact
        .functions
        .iter()
        .map(|function| function.name.as_str())
        .filter(|name| name.contains("#trace("))
        .collect();
    assert_eq!(
        traces,
        ["main#trace(main::Model)", "main#trace(main::Node)"]
    );
}

/// code-generation: "Flags of a holder of a word" (D12 and D15 of `uniform-words`): a word may
/// be a reference to an object, so a type that holds one can be part of a cycle and is traced;
/// a box stands for a number, holds nothing and has no identity.
#[test]
fn flags_of_a_holder_of_a_word() {
    use prism_runtime::TypeDescriptor;
    use std::mem::offset_of;
    let file = lower_source(
        "struct Slot { var value: Any? }\n\
         fun slot(): Rc<Slot> = Rc(Slot(null))\n",
    );
    let artifact = unit_artifact(&file);
    let slot = emitted_descriptor(&artifact, "main#type(main::Slot)").expect("a descriptor");
    assert_eq!(slot.record.flags, 0);
    assert_eq!(
        slot.entry(offset_of!(TypeDescriptor, trace)),
        Some("main#trace(main::Slot)")
    );
    assert_eq!(
        prism_runtime::double_descriptor().flags,
        prism_runtime::NO_CYCLE_FLAG | prism_runtime::BOX_FLAG
    );
    assert_eq!(prism_runtime::double_descriptor().flags, 3);
    assert!(prism_runtime::double_descriptor().trace.is_none());
}

/// What can and cannot hold a share or a function value (D3 and D8 of `object-headers`):
/// through fields, payloads, nullables, boxes and list elements, with types that reach
/// themselves, and never through a borrow.
#[test]
fn types_that_hold_references_and_types_that_are_traced() {
    use crate::glue::{holds_reference, needs_trace};
    use prism_typed_tree::{NominalId, Type};
    let file = lower_source(
        "struct Leaf { val name: String, val size: Int }\n\
         struct Holder { val leaf: Rc<Leaf> }\n\
         struct Deep { val inner: Holder?, val n: Int }\n\
         enum Tree { Tip(Int), Branch(Heap<Tree>, Heap<Tree>) }\n\
         enum Shared { Tip, Branch(Heap<Shared>, Rc<Leaf>) }\n\
         struct Callback { val run: () -> Unit }\n\
         struct Borrower { val n: Int }\n",
    );
    let types = &file.types;
    let main = |name: &str| NominalId::new("main", name);
    let leaf = Type::plain_struct(main("Leaf"));
    let share = Type::Rc(Box::new(leaf.clone()));
    for (ty, holds, traced) in [
        (Type::Int, false, false),
        (Type::String, false, false),
        (leaf.clone(), false, false),
        (share.clone(), true, true),
        (share.clone().nullable(), true, true),
        (Type::list_of(share.clone()), true, true),
        (Type::Heap(Box::new(share.clone())), true, true),
        (Type::plain_struct(main("Holder")), true, true),
        (Type::plain_struct(main("Deep")), true, true),
        // A type that reaches itself through boxes and nothing else.
        (Type::plain_enum(main("Tree")), false, false),
        (Type::plain_enum(main("Shared")), true, true),
        // A function value is a reference to a closure object, which is traced.
        (Type::plain_struct(main("Callback")), true, true),
        // A borrow keeps no object alive.
        (
            Type::Reference {
                mutable: false,
                inner: Box::new(share.clone()),
            },
            false,
            false,
        ),
    ] {
        assert_eq!(
            holds_reference(&ty, types),
            holds,
            "{} holds a reference",
            ty
        );
        assert_eq!(needs_trace(&ty, types), traced, "{} is traced", ty);
    }
}

/// code-generation: "No error in the IR dump" (D2 of `error-unwinding`): `half` returns one
/// value, its result, and no call of generated code is followed by a branch on a value it
/// returned.
#[test]
fn no_error_in_the_ir_dump() {
    let file = lower_source(
        "fun half(n: Int): Int = n / 2\nfun twice(f: () -> Int): Int = f() + f()\n\
         fun main() { println(twice({ half(4) })) }\n",
    );
    let dump = crate::dump::dump_file(&file).expect("it lowers");
    let half = function_ir(&dump, "main::half");
    assert!(
        half.contains("function %\"main::half\"(i32) -> i32 apple_aarch64")
            || half.contains("function %\"main::half\"(i32) -> i32 system_v"),
        "{}",
        half
    );
    for function in ["main::twice", "main::main"] {
        let ir = function_ir(&dump, function);
        let lines: Vec<&str> = ir.lines().map(str::trim).collect();
        for (index, line) in lines.iter().enumerate() {
            if !line.contains("call_indirect") {
                continue;
            }
            let results = line.split(" = ").next().unwrap();
            let branch = lines[index + 1..]
                .iter()
                .find(|line| !line.contains(" -> "))
                .unwrap();
            for result in results.split(", ") {
                assert!(
                    !branch.starts_with(&format!("brif {},", result.trim())),
                    "a branch on a call's result in\n{}",
                    ir
                );
            }
        }
    }
}

/// The stack slot of `ir`'s shadow frame: the one whose address is stored to the shadow head.
fn shadow_slot(ir: &str) -> Option<String> {
    let head = ir
        .lines()
        .find(|line| line.contains("symbol %\"prism_rt_shadow_head\""))?
        .trim()
        .split(" = ")
        .next()?
        .to_string();
    // `vN = symbol_value.i64 gvH`, then `store notrap aligned vF, vN` with `vF = stack_addr ssK`.
    let head_value = ir
        .lines()
        .find(|line| line.trim().ends_with(&format!("symbol_value.i64 {}", head)))?
        .trim()
        .split(" = ")
        .next()?
        .to_string();
    let frame = ir.lines().find_map(|line| {
        let line = line.trim();
        let rest = line.strip_prefix("store notrap aligned ")?;
        let (value, address) = rest.split_once(", ")?;
        (address == head_value).then(|| value.to_string())
    })?;
    let slot = ir.lines().find_map(|line| {
        let line = line.trim();
        let rest = line.strip_prefix(&format!("{} = stack_addr.i64 ", frame))?;
        Some(rest.to_string())
    })?;
    Some(slot)
}

/// code-generation: "A frame and its records in the IR dump" (D2 to D6 of `error-unwinding`):
/// `f` links a frame recording `t` and not the lent `s` (D7 of `count-optimizer`), sets the
/// record of `t` after the concatenation and clears it before `t`'s drop, and unlinks before it
/// returns.
#[test]
fn a_frame_and_its_records_in_the_ir_dump() {
    let file =
        lower_source("fun g() {}\nfun f(s: String) { val t = s + \"!\"; g(); println(t) }\n");
    let dump = crate::dump::dump_file(&file).expect("it lowers");
    let ir = function_ir(&dump, "main::f");
    let slot = shadow_slot(ir).unwrap_or_else(|| panic!("no frame linked in\n{}", ir));
    assert!(ir.contains("symbol %\"main#shadow"), "{}", ir);
    // One record after the link and the table, word 2: `t`. The lent `s` has none.
    let record = |index: usize| format!("stack_addr.i64 {}+{}", slot, 8 * (2 + index));
    assert!(ir.contains(&record(0)), "{}", ir);
    assert!(!ir.contains(&record(1)), "{}", ir);
    // The record of `t` is set once the concatenation wrote it.
    let lines: Vec<&str> = ir.lines().map(str::trim).collect();
    let concatenate = lines
        .iter()
        .find(|line| line.contains("= %\"prism_rt_string_concatenate\""))
        .and_then(|line| line.split(" = ").next())
        .expect("the concatenation's import");
    // The concatenation gives the reference (D1 of `strings-as-objects`), stored into `t`'s
    // slot, whose address the record then holds.
    let concatenation = lines
        .iter()
        .position(|line| line.contains(&format!("= call {}(", concatenate)))
        .expect("the concatenation");
    assert!(
        lines[concatenation..]
            .iter()
            .take(6)
            .any(|line| line.ends_with(&record(0))),
        "the record of t is not set after the concatenation:\n{}",
        ir
    );
    // The frame is unlinked before every return.
    let returns: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line.starts_with("return"))
        .map(|(index, _)| index)
        .collect();
    assert!(!returns.is_empty());
    for index in returns {
        assert!(
            lines[index.saturating_sub(4)..index]
                .iter()
                .any(|line| line.starts_with("store notrap aligned")),
            "a return without the unlink before it:\n{}",
            ir
        );
    }
}

/// code-generation: "No frame without a value to release".
#[test]
fn no_frame_without_a_value_to_release() {
    let file =
        lower_source("fun half(n: Int): Int = n / 2\nfun first(s: &String): Int = s.length\n");
    let dump = crate::dump::dump_file(&file).expect("it lowers");
    for function in ["main::half", "main::first"] {
        let ir = function_ir(&dump, function);
        assert!(!ir.contains("prism_rt_shadow_head"), "{}", ir);
        assert!(!ir.contains("#shadow"), "{}", ir);
    }
}

/// code-generation: "A temporary moved before anything can raise": `take` neither records nor
/// releases `s`, which it is lent; `f` records the concatenation's temporary across the call
/// and releases it after the call, the one case where the lent convention moves a record from
/// the callee to the caller (D3 of `count-optimizer`).
#[test]
fn a_temporary_moved_before_anything_can_raise() {
    let file =
        lower_source("fun take(s: String): Int = s.length\nfun f(): Int = take(\"a\" + \"b\")\n");
    let dump = crate::dump::dump_file(&file).expect("it lowers");
    let take = function_ir(&dump, "main::take");
    assert!(!take.contains("prism_rt_shadow_head"), "{}", take);
    assert!(!take.contains("#shadow"), "{}", take);
    assert!(!take.contains("prism_rt_object_release"), "{}", take);
    let ir = function_ir(&dump, "main::f");
    let slot = shadow_slot(ir).unwrap_or_else(|| panic!("no frame linked in\n{}", ir));
    // The concatenation's result, `vR = call fnC(...)`, is stored in its record once it is
    // made, and so held across the call of `take`.
    let lines: Vec<&str> = ir.lines().map(str::trim).collect();
    let concatenate = lines
        .iter()
        .find(|line| line.contains("= %\"prism_rt_string_concatenate\""))
        .and_then(|line| line.split(" = ").next())
        .expect("the concatenation's import");
    let concatenation = lines
        .iter()
        .position(|line| line.contains(&format!("= call {}(", concatenate)))
        .expect("the concatenation");
    assert!(
        lines[concatenation..]
            .iter()
            .take(6)
            .any(|line| line.contains(&format!("stack_addr.i64 {}+", slot))),
        "the concatenation's temporary is not recorded:\n{}",
        ir
    );
    // It is released in `f`, after the call: in line, through the runtime where it was the
    // last reference.
    assert!(ir.contains("prism_rt_object_release"), "{}", ir);
}

/// The lowering before the lent convention kept no record for a temporary its callee owned;
/// what is left of that test: a single-owner temporary moved into a call is still never stored.
#[test]
fn a_single_owner_temporary_moved_before_anything_can_raise() {
    let file = lower_source(
        "fun take(s: Heap<Int>): Int = 1\nfun make(): Heap<Int> = Heap(1)\nfun f(): Int = take(make())\n",
    );
    let dump = crate::dump::dump_file(&file).expect("it lowers");
    let ir = function_ir(&dump, "main::f");
    assert!(!ir.contains("#shadow"), "{}", ir);
}

/// code-generation: "A lent argument is not recorded" (D7 of `count-optimizer`): `name` links
/// no frame and defines no table, and retains `s` once for its result.
#[test]
fn a_lent_argument_is_not_recorded() {
    let file = lower_source("fun name(s: String): String = s\n");
    let dump = crate::dump::dump_file(&file).expect("it lowers");
    let ir = function_ir(&dump, "main::name");
    assert!(!ir.contains("prism_rt_shadow_head"), "{}", ir);
    assert!(!ir.contains("#shadow"), "{}", ir);
    assert_eq!(ir.matches("iconst.i64 0x0001_0000\n").count(), 1, "{}", ir);
    assert!(!ir.contains("prism_rt_object_release"), "{}", ir);
}

/// code-generation: "A member of a class links no frame" (D7 of `count-optimizer`): the
/// receiver is lent, so `bump` holds nothing to release.
#[test]
fn a_member_of_a_class_links_no_frame() {
    let file = lower_source(
        "class Counter { var count: Int = 0; fun bump(by: Int): Int { count += by; return count } }\n",
    );
    let dump = crate::dump::dump_file(&file).expect("it lowers");
    let ir = function_ir(&dump, "main::main.Counter.bump");
    assert!(!ir.contains("prism_rt_shadow_head"), "{}", ir);
    assert!(!ir.contains("#shadow"), "{}", ir);
    assert!(!ir.contains("prism_rt_object_release"), "{}", ir);
}

/// code-generation: "An argument released by an error at the entry": `size` links its frame
/// only in the cold block where its stack check fails, and its other path stores nothing for
/// it.
#[test]
fn an_argument_released_by_an_error_at_the_entry() {
    let file = lower_source("struct Label { val text: String }\nfun size(l: Label): Int = 1\n");
    let dump = crate::dump::dump_file(&file).expect("it lowers");
    let ir = function_ir(&dump, "main::size");
    let slot = shadow_slot(ir).unwrap_or_else(|| panic!("no frame linked in\n{}", ir));
    // Every use of the frame's slot is in cold blocks.
    let mut cold = false;
    for line in ir.lines() {
        if line.starts_with("block") {
            cold = line.contains(" cold");
            continue;
        }
        if line.contains(&format!("stack_addr.i64 {}", slot)) {
            assert!(cold, "the frame is written on the normal path:\n{}", ir);
        }
    }
}

/// code-generation: "Drop glue around a hook" (D10 of `error-unwinding`): the drop glue of a
/// struct with a hook returns nothing, calls the hook through the protected call and branches
/// on its error to a cold block that calls the runtime's fatal entry.
#[test]
fn drop_glue_around_a_hook() {
    let file = lower_source(
        "struct Session { val id: Int, val name: String }\n\
         operator mut fun Session.drop() {}\n\
         fun f(s: Session) {}\n",
    );
    let dump = crate::dump::dump_file(&file).expect("it lowers");
    let glue = function_ir(&dump, "main#drop(main::Session)");
    let signature = glue.lines().nth(1).unwrap();
    assert!(!signature.contains("->"), "{}", glue);
    let lines: Vec<&str> = glue.lines().map(str::trim).collect();
    let import = |name: &str| {
        lines
            .iter()
            .find(|line| line.contains(&format!("= %\"{}\"", name)))
            .and_then(|line| line.split(" = ").next())
            .unwrap_or_else(|| panic!("no import of {} in\n{}", name, glue))
            .to_string()
    };
    let protected = import("prism_rt_protected_call1");
    let fatal = import("prism_rt_fatal");
    let call = lines
        .iter()
        .position(|line| line.contains(&format!("call {}(", protected)))
        .unwrap_or_else(|| {
            panic!(
                "the hook is not called through the protected call\n{}",
                glue
            )
        });
    let word = lines[call]
        .split(" = ")
        .next()
        .unwrap()
        .split(", ")
        .next()
        .unwrap();
    let branch = lines[call + 1..]
        .iter()
        .find(|line| line.starts_with("brif"))
        .expect("a branch on the error");
    assert!(branch.starts_with(&format!("brif {}, ", word)), "{}", glue);
    let cold = branch
        .split(", ")
        .nth(1)
        .unwrap()
        .split('(')
        .next()
        .unwrap();
    let block = glue
        .split("\n\n")
        .find(|block| block.trim_start().starts_with(&format!("{} cold:", cold)))
        .unwrap_or_else(|| panic!("{} is not a cold block of\n{}", cold, glue));
    assert!(block.contains(&format!("call {}(", fatal)), "{}", glue);
}

/// code-generation: "The accessor of a value whose initializer raises" (D10 of
/// `error-unwinding`): the accessor calls the initializer through the protected call and, on
/// the path where it gave an error, ends the program-code window, stores the uninitialized state
/// and raises the error again.
#[test]
fn the_accessor_of_a_value_whose_initializer_raises() {
    let file = lower_source("fun zero(): Int = 0\nval LIMIT: Int = 10 / zero()\n");
    let dump = crate::dump::dump_file(&file).expect("it lowers");
    let accessor = function_ir(&dump, "main::LIMIT#get");
    let lines: Vec<&str> = accessor.lines().map(str::trim).collect();
    let import = |name: &str| {
        lines
            .iter()
            .find(|line| line.contains(&format!("= %\"{}\"", name)))
            .and_then(|line| line.split(" = ").next())
            .unwrap_or_else(|| panic!("no import of {} in\n{}", name, accessor))
            .to_string()
    };
    let protected = import("prism_rt_protected_call1");
    let end = import("prism_compose_end_program");
    let unwind = import("prism_rt_unwind");
    assert!(!accessor.contains("call_indirect"), "{}", accessor);
    assert!(
        lines
            .iter()
            .any(|line| line.contains(&format!("call {}(", protected))),
        "{}",
        accessor
    );
    let failed = accessor
        .split("\n\n")
        .find(|block| block.contains(&format!("call {}(", unwind)))
        .unwrap_or_else(|| panic!("no raise in\n{}", accessor));
    assert!(
        failed.lines().next().unwrap().ends_with("cold:"),
        "{}",
        failed
    );
    let ended = failed
        .find(&format!("call {}(", end))
        .expect("the window ends");
    let stored = failed.find("store").expect("the state is stored");
    let raised = failed.find(&format!("call {}(", unwind)).unwrap();
    assert!(ended < raised && stored < raised, "{}", failed);
}

// The runtime's arrays (D3 of `kotlin-collections`), through a test module of the library, the
// only files that may name them.

/// A library test module over every member of `WordArray` and `IntArray`.
const ARRAYS: &str = "package prism.test\n\
    import /prism/collections/array\n\
    internal class Holder(val n: Int)\n\
    internal fun words(): Int {\n\
        val a = WordArray(4)\n\
        a.set(0, Holder(5))\n\
        a.set(1, \"text\")\n\
        a.set(2, 7)\n\
        a.set(0, Holder(6))\n\
        val b = a.copyOf(6)\n\
        b.copyInto(b, 1, 0, 4)\n\
        b.fill(Holder(1), 5, 6)\n\
        val held = b.get(1) as Holder\n\
        val number = b.get(3) as Int\n\
        val last = b.get(5) as Holder\n\
        return held.n * 100 + number * 10 + last.n + b.size * 1000 + a.size * 10000\n\
    }\n\
    internal fun integers(): Int {\n\
        val a = IntArray(3)\n\
        a.fill(4, 0, 3)\n\
        a.set(2, 1)\n\
        val b = a.copyOf(5)\n\
        a.copyInto(b, 2, 0, 3)\n\
        return b.get(0) * 1000 + b.get(2) * 100 + b.get(4) * 10 + b.size\n\
    }\n\
    internal fun empty(): Int = WordArray(0).size + IntArray(0).size\n\
    internal fun read(index: Int): Int {\n\
        val a = WordArray(2)\n\
        a.set(0, Holder(3))\n\
        val held = a.get(index) as Holder\n\
        return held.n\n\
    }\n\
    internal fun write(index: Int): Int {\n\
        val a = IntArray(2)\n\
        a.set(index, 3)\n\
        return a.get(0)\n\
    }\n";

fn compile_arrays() -> Program {
    compile_files(lower_files(&with_library(
        &["prism/collections/array"],
        &[("prism/test", ARRAYS)],
    )))
}

/// code-generation, "The Runtime's Arrays": a library module makes, reads, writes, copies and
/// fills arrays of words and of integers, every word released once (the allocation check), and
/// arrays of no element allocate nothing.
#[test]
fn arrays_of_words_and_integers() {
    let program = compile_arrays();
    let words: ToInt = function(&program, "prism/test::words");
    // a = [H6, "text", 7, null]; b = [H6, H6, "text", 7, null, H1].
    let made = checked(|| assert_eq!(words(), 4 * 10000 + 6 * 1000 + 600 + 70 + 1));
    assert!(made > 0);
    let integers: ToInt = function(&program, "prism/test::integers");
    // a = [4, 4, 1]; b = [4, 4, 4, 4, 1].
    checked(|| assert_eq!(integers(), 4000 + 400 + 10 + 5));
    let empty: ToInt = function(&program, "prism/test::empty");
    assert_eq!(checked(|| assert_eq!(empty(), 0)), 0);
}

/// An array held by a property of an object is released with the object, and a property
/// replaced by a copy releases the array it held (`kotlin-collections` group 4).
#[test]
fn arrays_held_by_objects() {
    const HELD: &str = "package prism.test\n\
    import /prism/collections/array\n\
    internal class Box(n: Int) {\n\
        internal var words: WordArray = WordArray(n)\n\
        internal fun grow() { words = words.copyOf(words.size + 2) }\n\
    }\n\
    internal fun keep(): Int {\n\
        val b = Box(3)\n\
        b.grow()\n\
        return b.words.size\n\
    }\n";
    let files = lower_files(&with_library(
        &["prism/collections/array"],
        &[("prism/test", HELD)],
    ));
    let program = compile_files(files);
    let keep: ToInt = function(&program, "prism/test::keep");
    checked(|| assert_eq!(keep(), 5));
}

/// A `var` array property is not guarded, its nullable during initialization included (D3 of
/// `kotlin-collections`): a read shares the array, so a write of the property while that share
/// is in use frees nothing it reaches. The receiver of `set` is read before its argument
/// replaces the property: the first array is still written and released once, after the call,
/// and no access to the property is taken.
#[test]
fn array_properties_are_not_guarded() {
    const REPLACED: &str = "package prism.test\n\
    import /prism/collections/array\n\
    internal class Box(n: Int) {\n\
        internal var words: WordArray = WordArray(n)\n\
        internal fun replace(): Int { words = WordArray(7); return 1 }\n\
        internal fun firstSize(): Int { val first = words; words.set(0, replace()); return first.size }\n\
    }\n\
    internal fun replaced(): Int {\n\
        val b = Box(3)\n\
        val old = b.words\n\
        b.words.set(0, b.replace())\n\
        return old.size * 100 + b.firstSize() * 10 + b.words.size\n\
    }\n";
    let files = lower_files(&with_library(
        &["prism/collections/array"],
        &[("prism/test", REPLACED)],
    ));
    let file = file_named(files.clone(), "prism/test");
    let dump = crate::dump::dump_file(&file).expect("it lowers");
    assert!(!dump.contains("prism_rt_access_begin"), "{}", dump);
    let program = compile_files(files);
    let replaced: ToInt = function(&program, "prism/test::replaced");
    checked(|| assert_eq!(replaced(), 377));
}

/// code-generation, "The Runtime's Arrays": an index outside the array, a negative one
/// included, raises `IndexOutOfBoundsException` at the access, before anything changes.
#[test]
fn an_index_outside_an_array_raises() {
    // The raises go through protected calls, which take the program role: in a child process,
    // so that no other test thread holds it (as `unwind_tests` do).
    const CHILD: &str = "PRISM_ARRAY_RAISE_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "lowering_tests::an_index_outside_an_array_raises",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(CHILD, "1")
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(0), "{}", stderr);
        assert_eq!(
            stderr.matches("raised as expected").count(),
            4,
            "{}",
            stderr
        );
        return;
    }
    let program = compile_arrays();
    let _role = prism_runtime::unwind::take_role();
    for (symbol, index, report) in [
        (
            "prism/test::read",
            2,
            "IndexOutOfBoundsException: Index 2 out of bounds for length 2\n",
        ),
        (
            "prism/test::read",
            -1,
            "IndexOutOfBoundsException: Index -1 out of bounds for length 2\n",
        ),
        (
            "prism/test::write",
            2,
            "IndexOutOfBoundsException: Index 2 out of bounds for length 2\n",
        ),
    ] {
        let address = program.function_address(symbol).expect("a slot");
        checked(|| {
            // SAFETY: a compiled function of one `Int`, called through a protected call.
            let (error, _) = unsafe {
                prism_runtime::unwind::protected_call1(address as usize, index as i64 as u64)
            };
            assert!(error.is_error(), "{} {}", symbol, index);
            // SAFETY: the error is live until released below.
            let text = unsafe { prism_runtime::errors::report_text(error) };
            assert!(text.starts_with(report), "{}", text);
            // SAFETY: the protected call gave the error to the test.
            unsafe { prism_runtime::prism_rt_object_release(error.0 as *mut u8) };
            eprintln!("raised as expected");
        });
    }
    let address = program
        .function_address("prism/test::read")
        .expect("a slot");
    checked(|| {
        // SAFETY: as above.
        let (error, result) =
            unsafe { prism_runtime::unwind::protected_call1(address as usize, 0) };
        assert!(error.is_none() && result as u32 == 3);
        eprintln!("raised as expected");
    });
}

/// Task 6.2 of `count-optimizer`: `WordArray.set` and `WordArray.fill` take their element lent
/// and retain it after their bounds/range checks, balancing both in-bounds writes (fresh owned
/// objects, lent locals/parameters, self-overwrite, string literals, `null`, empty and multi-slot
/// fills) and out-of-bounds raises (including through a by-value `var` array property) in both
/// default and naive counting modes.
#[test]
fn word_array_set_and_fill_lend_their_element() {
    const CHILD: &str = "PRISM_WORD_ARRAY_LENT_CHILD";
    if std::env::var_os(CHILD).is_none() {
        for mode in ["all", "naive"] {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "lowering_tests::word_array_set_and_fill_lend_their_element",
                    "--nocapture",
                ])
                .env(CHILD, mode)
                .output()
                .unwrap();
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert_eq!(output.status.code(), Some(0), "mode {}:\n{}", mode, stderr);
            assert_eq!(
                stderr.matches("lent check ok").count(),
                7,
                "mode {}:\n{}",
                mode,
                stderr
            );
        }
        return;
    }
    let mode_text = std::env::var(CHILD).unwrap();
    let mode = prism_mir::counts::Mode::parse(Some(&mode_text), None, None).expect("valid mode");
    prism_mir::counts::set_run_mode(mode, None);

    const SOURCE: &str = "package prism.test\n\
        import /prism/collections/array\n\
        internal class Item(val n: Int)\n\
        internal class Holder(n: Int) {\n\
            internal var words: WordArray = WordArray(n)\n\
        }\n\
        internal fun storeLent(a: WordArray, item: Item): Int {\n\
            a.set(0, item)\n\
            a.set(1, \"lit\")\n\
            a.set(0, a.get(0))\n\
            a.fill(item, 1, 3)\n\
            a.fill(Item(99), 2, 2)\n\
            a.fill(null, 0, 1)\n\
            val second = a.get(1) as Item\n\
            val third = a.get(2) as Item\n\
            return second.n * 10 + third.n\n\
        }\n\
        internal fun success(): Int {\n\
            val a = WordArray(3)\n\
            a.set(0, Item(4))\n\
            a.set(1, Item(5))\n\
            return storeLent(a, Item(7))\n\
        }\n\
        internal fun setOwnedOutOfBounds(index: Int): Int {\n\
            val a = WordArray(2)\n\
            a.set(0, Item(1))\n\
            a.set(index, Item(9))\n\
            return a.size\n\
        }\n\
        internal fun setLentOutOfBounds(index: Int): Int {\n\
            val a = WordArray(2)\n\
            val kept = Item(3)\n\
            a.set(index, kept)\n\
            return kept.n\n\
        }\n\
        internal fun setPropertyOutOfBounds(index: Int): Int {\n\
            val h = Holder(2)\n\
            h.words.set(index, Item(8))\n\
            return h.words.size\n\
        }\n\
        internal fun fillOwnedOutOfBounds(from: Int): Int {\n\
            val a = WordArray(2)\n\
            a.set(0, Item(1))\n\
            a.fill(Item(9), from, 4)\n\
            return a.size\n\
        }\n\
        internal fun fillLentOutOfBounds(from: Int): Int {\n\
            val a = WordArray(2)\n\
            val kept = Item(4)\n\
            a.fill(kept, from, 1)\n\
            return kept.n\n\
        }\n\
        internal fun fillPropertyOutOfBounds(from: Int): Int {\n\
            val h = Holder(2)\n\
            h.words.fill(Item(6), from, 5)\n\
            return h.words.size\n\
        }\n";

    let files = lower_files(&with_library(
        &["prism/collections/array"],
        &[("prism/test", SOURCE)],
    ));
    let test_file = file_named(files.clone(), "prism/test");
    let counted = prism_mir::counts::count_file(
        &test_file,
        prism_mir::counts::run_mode(),
        &prism_mir::counts::Decisions::default(),
    );
    for (id, body) in counted.bodies.iter() {
        let recorded = crate::record_candidates(body, &counted.types);
        let violations = prism_mir::counts::verify_counted(
            &counted,
            id,
            Some(&recorded),
            &crate::external_raises,
        );
        assert!(
            violations.is_empty(),
            "{} ({}):\n{}",
            counted.body_name(id),
            mode_text,
            violations.join("\n")
        );
    }

    let program = compile_files(files);
    let _role = prism_runtime::unwind::take_role();
    let success: ToInt = function(&program, "prism/test::success");
    checked(|| {
        assert_eq!(success(), 77);
        eprintln!("lent check ok");
    });
    for (symbol, argument) in [
        ("prism/test::setOwnedOutOfBounds", 2),
        ("prism/test::setLentOutOfBounds", -1),
        ("prism/test::setPropertyOutOfBounds", 3),
        ("prism/test::fillOwnedOutOfBounds", 0),
        ("prism/test::fillLentOutOfBounds", 2),
        ("prism/test::fillPropertyOutOfBounds", 1),
    ] {
        let address = program.function_address(symbol).expect("a slot");
        checked(|| {
            // SAFETY: a compiled function of one `Int`, called through a protected call.
            let (error, _) = unsafe {
                prism_runtime::unwind::protected_call1(address as usize, argument as i64 as u64)
            };
            assert!(error.is_error(), "{} {}", symbol, argument);
            // SAFETY: the protected call gave the error to the test.
            unsafe { prism_runtime::prism_rt_object_release(error.0 as *mut u8) };
            eprintln!("lent check ok");
        });
    }
}

/// code-generation, "A word array in the IR dump": a read is a load at the element's offset
/// after a check of the length and a share of the word, a write a store followed by a release
/// of the old word, and neither calls the runtime but to raise or to release.
#[test]
fn a_word_array_in_the_ir_dump() {
    let files = lower_files(&with_library(
        &["prism/collections/array"],
        &[(
            "prism/test",
            "package prism.test\n\
             import /prism/collections/array\n\
             internal fun swap(a: WordArray, i: Int): Unit {\n\
                 val word = a.get(i)\n\
                 a.set(0, word)\n\
             }\n",
        )],
    ));
    let file = file_named(files, "prism/test");
    let dump = crate::dump::dump_file(&file).expect("it lowers");
    let swap = function_ir(&dump, "prism/test::swap");
    for entry in [
        "prism_rt_array_",
        "prism_rt_word_retain",
        "prism_rt_object_retain",
    ] {
        assert!(!swap.contains(entry), "{} in:\n{}", entry, swap);
    }
    assert!(
        swap.contains("prism_rt_raise_index_out_of_bounds"),
        "{}",
        swap
    );
    assert!(swap.contains("load.i64"), "{}", swap);
    assert!(swap.contains("store"), "{}", swap);
}

/// Task 4.2 of `kotlin-collections` (owner's decision 9): `prism-object`'s contract for
/// `ArrayList` is the compiler's layout of the class, which the fast paths of code that does
/// not import the class read: its three properties at the contract's offsets, in that order, its
/// own id at the contract's entry of its display, and no subclass (the class is final), so that
/// an object passing the class test is an `ArrayList`.
#[test]
fn array_list_contents_is_the_class_layout() {
    use crate::layout::{LayoutTable, Shape};
    use prism_typed_tree::{NominalId, Type};
    let files = lower_files(&with_library(&["prism/collections/array_list"], &[]));
    let file = file_named(files, prism_object::ARRAY_LIST_MODULE);
    let id = NominalId::new(
        prism_object::ARRAY_LIST_MODULE.to_string(),
        prism_object::ARRAY_LIST_NAME.to_string(),
    );
    let layouts = LayoutTable::new(&file.types, cranelift_codegen::ir::types::I64);
    let contents = Type::Struct {
        id: id.clone(),
        arguments: vec![Type::Nullable(Box::new(Type::Any))],
    };
    let layout = layouts.layout(&contents).expect("ArrayList's layout");
    let Shape::Struct { fields } = &layout.shape else {
        panic!("ArrayList's contents are not a struct: {:?}", layout.shape);
    };
    let offsets: Vec<(&str, u32)> = fields
        .iter()
        .map(|field| (field.name.as_str(), field.offset))
        .collect();
    assert_eq!(
        offsets,
        [
            ("storage", prism_object::ARRAY_LIST_STORAGE_OFFSET as u32),
            ("length", prism_object::ARRAY_LIST_LENGTH_OFFSET as u32),
            (
                "modifications",
                prism_object::ARRAY_LIST_MODIFICATIONS_OFFSET as u32
            ),
        ]
    );
    // The array, a pointer (nullable while the object is being initialized, D13 of `classes`:
    // no code reads the list before its constructor has stored it).
    assert!(
        matches!(&fields[0].ty, Type::WordArray)
            || matches!(&fields[0].ty, Type::Nullable(inner) if **inner == Type::WordArray),
        "{:?}",
        fields[0]
    );
    assert!(matches!(fields[1].ty, Type::Int) && matches!(fields[2].ty, Type::Int));
    assert_eq!(
        file.types.superclass_chain(&id).len() - 1,
        prism_object::ARRAY_LIST_DISPLAY_DEPTH
    );
    let hierarchy = file.types.class_hierarchy(&id).expect("a class");
    assert!(!hierarchy.is_open && !hierarchy.is_abstract);
}

/// D17 of `kotlin-collections`: the runtime's scalar and string descriptors carry a one-slot
/// `Comparable` interface table at position 0; compiling the real `comparable.prism` must agree
/// on its interface id and its single member key `compareTo()`.
#[test]
fn comparable_interface_table_matches_runtime_contract() {
    use prism_typed_tree::NominalId;
    let files = lower_files(&with_library(&[prism_object::COMPARABLE_MODULE], &[]));
    let file = file_named(files, prism_object::COMPARABLE_MODULE);
    let id = NominalId::new(
        prism_object::COMPARABLE_MODULE.to_string(),
        prism_object::COMPARABLE_NAME.to_string(),
    );
    assert_eq!(
        crate::tables::type_id(&id),
        prism_object::COMPARABLE_INTERFACE_ID
    );
    assert_eq!(file.types.interface_table(&id), vec!["compareTo()"]);
}

/// D4 of `property-delegation`: the runtime's static `KProperty` descriptor carries a one-slot
/// `KProperty` interface table at position 0; compiling the real `k_property.prism` must agree
/// on its interface id and its single member key `get name`.
#[test]
fn kproperty_interface_table_matches_runtime_contract() {
    use prism_typed_tree::NominalId;
    let files = lower_files(&with_library(&[prism_object::KPROPERTY_MODULE], &[]));
    let file = file_named(files, prism_object::KPROPERTY_MODULE);
    let id = NominalId::new(
        prism_object::KPROPERTY_MODULE.to_string(),
        prism_object::KPROPERTY_NAME.to_string(),
    );
    assert_eq!(
        crate::tables::type_id(&id),
        prism_object::KPROPERTY_INTERFACE_ID
    );
    assert_eq!(file.types.interface_table(&id), vec!["name"]);
}

/// D4 and D6 of `property-delegation`: passing `property` to `getValue`, reading `property.name`,
/// checking `property is KProperty<*>` and keeping `property` in a local `Any` make zero heap
/// allocations.
#[test]
fn passing_a_delegated_property_allocates_nothing() {
    let source = "\
import /prism/core/k_property

struct S : Copy { val v: Int }

operator fun S.getValue(thisRef: Any?, property: KProperty<*>): Int {
    val isProp = property is KProperty<*>
    val held: Any = property
    val ok = held is KProperty<*> && property.name == \"target\"
    return if (isProp && ok) v else 0
}

fun readTarget(): Int {
    val target by S(42)
    return target
}
";
    let program = compile_files(lower_files(&with_library(
        &[prism_object::KPROPERTY_MODULE],
        &[("main", source)],
    )));
    let read_target: extern "C" fn() -> i32 = function(&program, "main::readTarget");
    let made = checked(|| {
        let before = allocation_statistics().allocations_made;
        assert_eq!(read_target(), 42);
        assert_eq!(read_target(), 42);
        assert_eq!(allocation_statistics().allocations_made, before);
    });
    assert_eq!(made, 0);
}

/// D1 of `exceptions-surface`: `ObjectAllocate` and the runtime's exception reporting read and
/// write `Throwable`'s `message`, `cause` and `location` fields at `ThrowableContents`'s offsets.
#[test]
fn throwable_contents_is_the_class_layout() {
    use crate::layout::{LayoutTable, Shape};
    use prism_typed_tree::{NominalId, Type};
    let files = lower_files(&with_library(&[prism_object::THROWABLE_MODULE], &[]));
    let file = file_named(files, prism_object::THROWABLE_MODULE);
    let id = NominalId::new(
        prism_object::THROWABLE_MODULE.to_string(),
        prism_object::THROWABLE_NAME.to_string(),
    );
    let layouts = LayoutTable::new(&file.types, cranelift_codegen::ir::types::I64);
    let contents = Type::Struct {
        id: id.clone(),
        arguments: Vec::new(),
    };
    let layout = layouts.layout(&contents).expect("Throwable's layout");
    let Shape::Struct { fields } = &layout.shape else {
        panic!("Throwable's contents are not a struct: {:?}", layout.shape);
    };
    let offsets: Vec<(&str, u32)> = fields
        .iter()
        .map(|field| (field.name.as_str(), field.offset))
        .collect();
    assert_eq!(
        offsets,
        [
            ("message", prism_object::THROWABLE_MESSAGE_OFFSET as u32),
            ("cause", prism_object::THROWABLE_CAUSE_OFFSET as u32),
            ("location", prism_object::THROWABLE_LOCATION_OFFSET as u32),
        ]
    );
    assert_eq!(fields[2].ty, Type::Long);
    assert!(file.types.is_throwable_class(&id));
    let sub = NominalId::new(
        prism_object::THROWABLE_MODULE.to_string(),
        "NumberFormatException".to_string(),
    );
    assert!(file.types.is_throwable_class(&sub));
}

/// code-generation: "The word of an entry" (D9 of `data-enum-sealed`): an entry of an enum
/// class in a word is the narrow immediate of the id the registry gave the enum class's
/// fingerprint, with the ordinal as payload.
#[test]
fn the_word_of_an_entry() {
    let program = compile("enum class Mode { On, Off }\nfun word(): Any = Mode.Off\n");
    let word = function::<extern "C" fn() -> u64>(&program, "main::word")();
    // The registry assigned the id when the unit was linked; asking again gives it back.
    let file = lower_source("enum class Mode { On, Off }\n");
    let mut fingerprints = crate::contract::TypeFingerprints::new(&file.types);
    let fingerprint = fingerprints.fingerprint(&prism_typed_tree::Type::EnumClass(
        prism_typed_tree::NominalId::new("main", "Mode"),
    ));
    let id = prism_runtime::type_registry::type_id(&fingerprint.0);
    assert!(id >= prism_object::word::FIRST_ASSIGNED_ID, "{}", id);
    assert_eq!(word, 1 << 32 | u64::from(id) << 2 | 1);
}

/// Regression for depth-limit parity between `prism_mir::counts::describe_capture_type` and
/// `prism_codegen::layout::LayoutTable::capture_records`: a 65-level nested `Copy` struct
/// captured in an escaping closure compiles in debug mode without tripping the layout/counts
/// parity assertion and runs cleanly with zero leaks.
#[test]
fn deeply_nested_copy_struct_capture_matches_layout_and_runs() {
    let mut source = String::from("struct S0 : Copy { val x: Int }\n");
    for level in 1..=65 {
        source.push_str(&format!(
            "struct S{level} : Copy {{ val inner: S{prev} }}\n",
            level = level,
            prev = level - 1
        ));
    }
    source.push_str("class Holder(val f: () -> Int)\n");
    source.push_str("fun make(v: S65): Holder = Holder({\n");
    source.push_str("    val u64 = v.inner\n");
    for level in (0..64).rev() {
        source.push_str(&format!(
            "    val u{level} = u{next}.inner\n",
            level = level,
            next = level + 1
        ));
    }
    source.push_str("    u0.x + 1\n})\n");
    source.push_str("fun run(x: Int): Int {\n    val v0 = S0(x)\n");
    for level in 1..=65 {
        source.push_str(&format!(
            "    val v{level} = S{level}(v{prev})\n",
            level = level,
            prev = level - 1
        ));
    }
    source.push_str("    val h = make(v65)\n    return h.f()\n}\n");

    let program = compile(&source);
    let run: IntToInt = function(&program, "main::run");
    assert_eq!(checked(|| assert_eq!(run(41), 42)), 2); // Holder + promoted closure
}

/// Regression for Finding #4 (`shared-function-values` Group 4): `inline operator fun` called via
/// compound assignment (`+=`) preserves `inline_parameters` so direct lambdas borrow in place and
/// forwarding an inline parameter through `+=` allocates nothing.
#[test]
fn inline_compound_operator_allocates_nothing() {
    let source = "\
struct Acc : Copy { val total: Int }
inline operator fun Acc.plus(f: () -> Int): Acc = Acc(this.total + f())
inline fun fwdCompound(initial: Acc, f: () -> Int): Int {
    var acc = initial
    acc += f
    return acc.total
}
fun run(seed: Int): Int {
    var n = seed
    var acc = Acc(5)
    acc += { n += 1; n }
    val forwarded = fwdCompound(acc) { n += 2; n }
    return forwarded + n
}
";
    let program = compile(source);
    let run: IntToInt = function(&program, "main::run");
    assert_eq!(checked(|| assert_eq!(run(10), 42)), 0);
}

/// Regression for Finding #2 (`shared-function-values` Group 4): forwarding an inline parameter
/// (non-nullable or nullable, whole or narrowed) inside a default-argument generator must not
/// promote a borrowing closure and must allocate nothing.
#[test]
fn inline_default_argument_forwarding_allocates_nothing() {
    let source = "\
inline fun helper(g: () -> Int): Int = g()
inline fun helperOpt(g: (() -> Int)?): Int = if (g != null) g() else 0
inline fun evil(f: () -> Int, x: Int = helper(f)): Int = x
inline fun d3(f: (() -> Int)?, x: Int = helperOpt(f)): Int = x
inline fun d4(f: (() -> Int)?, x: Int = if (f != null) helper(f) else 0): Int = x
fun run(seed: Int): Int {
    var n = seed
    val a = evil({ n += 1; n })
    val b = d3({ n += 1; n })
    val c = d3(null)
    val d = d4({ n += 1; n })
    val e = d4(null)
    return a + b + c + d + e
}
";
    let program = compile(source);
    let run: IntToInt = function(&program, "main::run");
    // seed=9 -> a=10, b=11, c=0, d=12, e=0 -> total 33
    assert_eq!(checked(|| assert_eq!(run(9), 33)), 0);
}
