#!/usr/bin/env bash
# The examples checks of openspec/config.yaml's apply guidance, as CI runs them: every file
# under examples/ checks and is formatted, the executable example and the UI entries run under
# the allocation check, and every other file reports a diagnostic rather than crash.
#
# Usage, from the repository root, once `prism` is built (cargo build -p prism-cli):
#   .github/scripts/check-examples.sh [path to prism, default target/debug/prism]
set -euo pipefail

prism="${1:-target/debug/prism}"

# The program `prism run` runs to its end, and the UI entries, which run headless: without
# --headless they would open a window.
program="examples/run/main.prism"
ui_entries="examples/apps/counter/main.prism examples/apps/todo/main.prism examples/apps/todo/large.prism examples/demo/ui/ui.prism"

echo "== prism check examples, then every file on its own"
"$prism" check examples
find examples -name '*.prism' -print0 | xargs -0 -n 1 "$prism" check > /dev/null

echo "== prism fmt --check examples/"
"$prism" fmt --check examples/

echo "== prism run --check-allocations $program"
"$prism" run --check-allocations "$program"

for entry in $ui_entries; do
    echo "== prism run --check-allocations --headless $entry"
    errors="$("$prism" run --check-allocations --headless "$entry" 2>&1 > /dev/null)"
    if [ -n "$errors" ]; then
        echo "$entry wrote to stderr:"
        echo "$errors"
        exit 1
    fi
done

echo "== prism run on every other file reports a diagnostic"
find examples -name '*.prism' | sort | while read -r file; do
    case " $program $ui_entries " in
        *" $file "*) continue ;;
    esac
    status=0
    errors="$("$prism" run --headless "$file" 2>&1 > /dev/null)" || status=$?
    if [ "$status" -ne 1 ] || ! grep -q '^error\[E' <<< "$errors"; then
        echo "$file: prism run ended with status $status and no diagnostic:"
        echo "$errors"
        exit 1
    fi
done

echo "examples: ok"
