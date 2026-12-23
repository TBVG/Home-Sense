#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Checks the Kotlin core against the Rust code in both directions. Needs cargo, kotlinc and a JDK (17+).
set -eu
cd "$(dirname "$0")/../.."
mkdir -p android/out
kotlinc android/core/src/main/kotlin android/interop/Interop.kt -include-runtime -d android/out/interop.jar 2>/dev/null
cargo build -q -p link --example android_interop
RUST="${CARGO_TARGET_DIR:-target}/debug/examples/android_interop"
KT="java -Dfile.encoding=UTF-8 -Dstdout.encoding=UTF-8 -jar android/out/interop.jar"
T=$(mktemp -d)
ok() { echo "ok   $1"; }
fail() { echo "FAIL $1"; exit 1; }

"$RUST" >"$T/rust"
[ "$(grep '^router=' "$T/rust")" = "$($KT ids)" ] && ok "router names match" || fail "router names"

$KT open "$(sed -n 's/^packet=//p' "$T/rust")" >"$T/o"
grep -q '^name=Rust ✓$' "$T/o" && grep -q '^link=ffffffffffffffff,0,-88$' "$T/o" && ok "Kotlin reads a Rust packet" || fail "Rust to Kotlin"

"$RUST" open "$($KT seal)" >"$T/o"
grep -q '^name=Kotlin ✓$' "$T/o" && grep -q '^device=fffffffffffffffe$' "$T/o" && grep -q '^noisy=ffffffffffffffff$' "$T/o" && ok "Rust reads a Kotlin packet" || fail "Kotlin to Rust"

"$RUST" listen 47811 >"$T/o" &
sleep 1; $KT send 47811; wait $!
grep -q '^name=Kotlin over UDP$' "$T/o" && ok "Kotlin to Rust over UDP" || fail "UDP"

# pseudo-random signal series: both sides must compute the same disturbance for every network
for seed in 1 2 3 4 5; do
    awk -v s=$seed 'BEGIN { srand(s); for (k = 0; k < 90; k++) { print "scan"; for (i = 0; i < 8; i++) {
        swing = (k > 78 && i % 2) ? 12 : 3; printf "02:00:00:00:%02d:00 %d %d\n", i, -45 - i * 6 - int(rand() * swing), 1000000000 + k * 5000 } } }' >"$T/series"
    "$RUST" weights 1000446000 <"$T/series" >"$T/a"
    $KT weights 1000446000 <"$T/series" >"$T/b"
    [ -s "$T/a" ] && cmp -s "$T/a" "$T/b" || fail "Wi-Fi analysis differs (seed $seed): $(diff "$T/a" "$T/b" | head -4)"
done
ok "Wi-Fi analysis matches on 5 series"
rm -rf "$T"
