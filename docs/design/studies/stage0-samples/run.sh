#!/bin/sh
# Runs the stage 0 spikes of ../stage0-spikes.md on a release build of today's compiler:
#   docs/design/studies/stage0-samples/run.sh cycles     every session of cycles/, under the allocation check
#   docs/design/studies/stage0-samples/run.sh skipping   the 1,000-item sessions on the original and each rewrite
#   docs/design/studies/stage0-samples/run.sh frames     toggle and typing frames: RUNS runs (5) of FRAMES frames (100),
#                                                         PACE milliseconds apart (100; 0 for back to back)
# Headless only. Build first (cargo build --release -p prism-cli), or name another binary in
# PRISM: the study used the release build of 2026-10-22.
set -u
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../../../.." && pwd)
prism="${PRISM:-$repo/target/release/prism}"
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
export PRISM_CACHE="$scratch/cache"

# The program a session of cycles/ runs: the file its `# entry:` line names.
entry_of() {
    sed -n 's/^# entry: \.\.\/\(.*\)$/\1/p' "$1"
}

cycles() {
    cd "$here"
    for script in cycles/sessions/*.events; do
        name=$(basename "$script" .events)
        output=$("$prism" run --check-allocations --headless --events "$script" "cycles/$(entry_of "$script")" 2>&1)
        status=$?
        echo "== $name: exit status $status"
        echo "$output" | grep -E '^(freed|allocation check|collected|Inbox|panic)' | sed 's/^/   /'
    done
}

# name:directory-to-run-from:entry
variants="original:$repo/examples:apps/todo/large.prism
hoisted:$here:skipping/hoisted/large.prism
shared:$here:skipping/shared/large.prism
inline:$here:skipping/inline/large.prism
eager:$here:skipping/eager/large.prism
identity:$here:skipping/identity/large.prism"

skipping() {
    for script in "$here"/skipping/sessions/*.events; do
        echo "== $(basename "$script" .events)"
        echo "$variants" | while IFS=: read -r name directory entry; do
            echo "-- $name"
            (cd "$directory" && "$prism" run --check-allocations --frame-stats --headless --events "$script" "$entry" 2>&1) |
                grep -E '^(recompositions|  [a-z]|frame stats: (allocations|live)|allocation check|panic)' | sed 's/^/   /'
        done
    done
}

frames() {
    i=0
    pause=""
    if [ "${PACE:-100}" -gt 0 ]; then
        pause="pause ${PACE:-100}"
    fi
    : > "$scratch/toggle.events"
    printf 'click textfield\nframe\n%s\n' "$pause" > "$scratch/typing.events"
    while [ $i -lt "${FRAMES:-100}" ]; do
        printf 'click checkbox 2\nframe\n%s\n' "$pause" >> "$scratch/toggle.events"
        printf 'type "a"\nframe\n%s\n' "$pause" >> "$scratch/typing.events"
        i=$((i + 1))
    done
    echo "load: $(sysctl -n vm.loadavg 2>/dev/null || uptime)"
    for session in toggle typing; do
        echo "$variants" | while IFS=: read -r name directory entry; do
            run=0
            while [ $run -lt "${RUNS:-5}" ]; do
                (cd "$directory" && "$prism" run --frame-stats --headless --events "$scratch/$session.events" "$entry" 2>&1) |
                    grep -E '^frame stats: (recomposition|frame median|allocations)' | sed "s/^frame stats: /$session $name: /"
                run=$((run + 1))
            done
        done
    done
}

case "${1:-}" in
    cycles) cycles ;;
    skipping) skipping ;;
    frames) frames ;;
    *) echo "usage: $0 cycles|skipping|frames" >&2; exit 2 ;;
esac
