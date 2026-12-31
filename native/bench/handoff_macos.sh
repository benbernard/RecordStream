#!/bin/bash
# Run on macOS with handoff_macos.c as stdin. Keep the socket address
# short by using a relative path inside a private per-run TMPDIR.
set -euo pipefail
umask 077
ulimit -c 0
d=$(mktemp -d "${TMPDIR:?}/recs-pipe.XXXXXX")
cleanup() {
    cd /
    rm -r -- "$d"
    test ! -e "$d" && echo 'temporary directory removed'
}
trap cleanup EXIT
cd "$d"
export TMPDIR="$d/" CLANG_MODULE_CACHE_PATH="$d/modules"
nice -n 15 /usr/bin/clang -x c -std=gnu11 -O2 -Wall -Wextra -Werror -o probe -
for i in 1 2 3; do
    echo direct
    ./probe write | ./probe read
    echo exec
    ./probe write | sh -c 'exec ./probe read'
    echo stale
    (sleep .2; exec ./probe write) | sh -c './probe crash; test "$?" = 137 && exec ./probe read'
done
test -z "$(find . -type s -print)"
echo 'all nine pipelines passed, no remaining socket'
