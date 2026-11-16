//! The word benchmark (D18 of `uniform-words`; risk 1 of `docs/design/generics.md`): what the
//! coercions between typed values and words cost as Cranelift compiles them.
//!
//! - **A tag and a checked untag**: `word_tags.prism` converts a `Char` to an `Any`, casts it
//!   back and drops the word 100 million times, against `word_tags_baseline.prism`, the same
//!   calls on `Char`s. Target: at most 0.3 ns, 1.5 times the 0.18 ns of an untag and a retag in
//!   `generics.md`, section 2.
//! - **A box, a checked unbox and the release**: `word_boxes.prism` converts a `Double`, casts
//!   it back and releases its box 10 million times, against `word_boxes_baseline.prism`.
//!   Target: at most 2.4 ns, 1.5 times the 1.6 ns of a box there.
//! - Reported without a target: `word_int_tags.prism`, an `Int` tagged and untagged, which
//!   allocates nothing since `numeric-tower`, against `word_int_tags_baseline.prism`; and each
//!   against `word_loop_baseline.prism`: a word cloned and dropped, holding an immediate and
//!   holding a box; `==` on two words; `is`.
//!
//! The functions of the tag programs are called, not expanded, so that Cranelift
//! cannot fold a tag into its untag; the baselines make the same calls.
//!
//! It is ignored by default, since a debug build or a busy machine says nothing about the
//! cost. Run it on a release build, on an idle machine, with
//!
//! ```text
//! cargo test --release -p prism-cli --test word_timing -- --ignored --nocapture
//! ```
//!
//! Each program is run 15 times in turn with its baseline, so that a disturbance of the machine
//! hits both alike, and the report gives the difference of the two medians, with the difference
//! of the two best runs beside it; startup and compilation are in both, and cancel. A cost of
//! a few hundredths of a nanosecond is below what the machine's noise lets it tell from zero.
//! It fails on a time only under `PRISM_ASSERT_TIMING=1`, on the medians.

use std::path::Path;
use std::process::Command;
use std::time::Instant;

const RUNS: usize = 15;

/// The cost of a tag and a checked untag must stay under this, in nanoseconds.
const TAG_TARGET: f64 = 0.3;

/// The cost of a box, a checked unbox and the release must stay under this, in nanoseconds.
const BOX_TARGET: f64 = 2.4;

/// The wall time of one `prism run` of `program`, which prints `iterations`, in milliseconds.
fn run_once(root: &Path, program: &str, iterations: u64) -> f64 {
    let start = Instant::now();
    let output = Command::new(env!("CARGO_BIN_EXE_prism"))
        .env("PRISM_CACHE", "off")
        .args(["run", program])
        .current_dir(root)
        .output()
        .expect("failed to run prism");
    let elapsed = start.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}: {}",
        program,
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        format!("{}\n", iterations),
        "{}",
        program
    );
    elapsed
}

/// The wall times of a program: its median and its best run, in milliseconds.
#[derive(Clone, Copy)]
struct Times {
    median: f64,
    best: f64,
}

/// The times of each of `programs`, run in turn [`RUNS`] times after a warming run each.
fn measure(root: &Path, programs: &[&str], iterations: u64) -> Vec<Times> {
    let paths: Vec<String> = programs
        .iter()
        .map(|program| format!("tests/benchmarks/{}.prism", program))
        .collect();
    for path in &paths {
        run_once(root, path, iterations);
    }
    let mut times = vec![Vec::with_capacity(RUNS); paths.len()];
    for _ in 0..RUNS {
        for (index, path) in paths.iter().enumerate() {
            times[index].push(run_once(root, path, iterations));
        }
    }
    times
        .into_iter()
        .map(|mut times| {
            times.sort_by(|a, b| a.partial_cmp(b).unwrap());
            Times {
                median: times[RUNS / 2],
                best: times[0],
            }
        })
        .collect()
}

/// The cost per iteration of a program over its baseline, in nanoseconds: by the medians, and
/// by the best runs.
fn cost(program: Times, baseline: Times, iterations: u64) -> (f64, f64) {
    let per_iteration = |milliseconds: f64| milliseconds * 1_000_000.0 / iterations as f64;
    (
        per_iteration(program.median - baseline.median),
        per_iteration(program.best - baseline.best),
    )
}

#[test]
#[ignore = "a benchmark: run it on a release build with --ignored --nocapture"]
fn word_coercions_meet_their_targets() {
    const TAGS: u64 = 100_000_000;
    const BOXES: u64 = 10_000_000;
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let build = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };

    let tags = measure(root, &["word_tags", "word_tags_baseline"], TAGS);
    let boxes = measure(root, &["word_boxes", "word_boxes_baseline"], BOXES);
    let (tag, tag_best) = cost(tags[0], tags[1], TAGS);
    let (boxed, boxed_best) = cost(boxes[0], boxes[1], BOXES);
    println!(
        "{} build, medians of {} runs: tags {:.1} ms against {:.1} ms, boxes {:.1} ms against {:.1} ms",
        build, RUNS, tags[0].median, tags[1].median, boxes[0].median, boxes[1].median
    );
    println!(
        "  a tag, a checked untag and the drop: {:.2} ns (best runs {:.2} ns; target {:.1} ns)",
        tag, tag_best, TAG_TARGET
    );
    println!(
        "  a box, a checked unbox and the release: {:.2} ns (best runs {:.2} ns; target {:.1} ns)",
        boxed, boxed_best, BOX_TARGET
    );

    // An `Int` is an immediate (D9 of `numeric-tower`): no allocation, a tag's cost.
    let ints = measure(root, &["word_int_tags", "word_int_tags_baseline"], TAGS);
    let (int_tag, int_tag_best) = cost(ints[0], ints[1], TAGS);
    println!(
        "  an Int tagged, untagged and dropped: {:.2} ns (best runs {:.2} ns), allocating nothing",
        int_tag, int_tag_best
    );

    let others = measure(
        root,
        &[
            "word_loop_baseline",
            "word_clone_immediate",
            "word_clone_box",
            "word_equals",
            "word_is",
        ],
        BOXES,
    );
    let report = |index: usize| cost(others[index], others[0], BOXES);
    let (clone_immediate, clone_immediate_best) = report(1);
    let (clone_box, clone_box_best) = report(2);
    let (equals, equals_best) = report(3);
    let (is, is_best) = report(4);
    println!(
        "  a word cloned and dropped: {:.2} ns holding a Char (best runs {:.2}), {:.2} ns holding a boxed Double (best runs {:.2})",
        clone_immediate, clone_immediate_best, clone_box, clone_box_best
    );
    println!(
        "  '==' on two boxed words: {:.2} ns (best runs {:.2}); 'is' on a boxed word: {:.2} ns (best runs {:.2})",
        equals, equals_best, is, is_best
    );

    if std::env::var("PRISM_ASSERT_TIMING").is_ok_and(|value| value == "1") {
        assert!(
            tag <= TAG_TARGET,
            "a tag, a checked untag and the drop cost {:.2} ns, over the {:.1} ns target",
            tag,
            TAG_TARGET
        );
        assert!(
            boxed <= BOX_TARGET,
            "a box, a checked unbox and the release cost {:.2} ns, over the {:.1} ns target",
            boxed,
            BOX_TARGET
        );
    }
}
