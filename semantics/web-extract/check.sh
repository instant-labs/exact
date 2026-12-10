#!/bin/sh
# Extract host/web-js/src/reads.rs and runner/src/instance/deps_core.rs to Lean
# via Charon + Aeneas, and build semantics/Contract/WebExtractSpec.lean (README.md).
#
# Tools, outside the repo: CHARON (default ~/tools/charon/bin/charon), its
# pinned nightly (CHARON_TOOLCHAIN, default the one ~/tools/charon pins),
# AENEAS_DIR (default ~/tools/aeneas, with bin/aeneas built and its Lean
# library built), and elan's lake. A missing tool skips the extraction check,
# naming it, with exit status 77 (UNAVAILABLE: neither a pass nor a failure).
set -u
here=$(cd "$(dirname "$0")" && pwd)
aeneas_dir=${AENEAS_DIR:-$HOME/tools/aeneas}
charon=${CHARON:-$HOME/tools/charon/bin/charon}
toolchain=${CHARON_TOOLCHAIN:-$(sed -n 's/^channel = "\(.*\)"/\1/p' "$(dirname "$(dirname "$charon")")/rust-toolchain" 2>/dev/null)}
PATH="$HOME/.elan/bin:$PATH"
skip() { echo "web-extract: skipped: $1"; exit 77; }
[ -x "$charon" ] || skip "Charon not found at $charon (CHARON)"
[ -x "$aeneas_dir/bin/aeneas" ] || skip "Aeneas not found at $aeneas_dir/bin/aeneas (AENEAS_DIR)"
[ -d "$aeneas_dir/backends/lean/.lake/build" ] || skip "Aeneas's Lean library is not built ($aeneas_dir/backends/lean: lake build)"
[ -n "$toolchain" ] || skip "Charon's nightly is not known (CHARON_TOOLCHAIN)"
rustup run "$toolchain" rustc --version >/dev/null 2>&1 || skip "Charon's nightly $toolchain is not installed"
command -v lake >/dev/null || skip "lake not found (elan)"

work=${TMPDIR:-/tmp}/web-extract.$$
mkdir -p "$work"
trap 'rm -rf "$work"' EXIT

echo "web-extract: charon"
(cd "$here" && RUSTUP_TOOLCHAIN=$toolchain CARGO_TARGET_DIR="$work/target" \
  "$charon" cargo --preset=aeneas \
  --start-from web_extract::reads::field_mask \
  --start-from web_extract::reads::pure_key \
  --start-from web_extract::deps_core::deps_closure \
  --start-from web_extract::deps_core::pack_smi_words \
  --start-from web_extract::deps_core::masks_overlap \
  --dest-file "$work/web.llbc" >"$work/charon.log" 2>&1) \
  || { cat "$work/charon.log"; echo "error: web-extract: charon failed"; exit 1; }

echo "web-extract: aeneas"
"$aeneas_dir/bin/aeneas" -backend lean -use-lean-modules false -split-files -sequential -loops-to-rec \
  -no-progress-bar -subdir WebExtract -dest "$work/lean" "$work/web.llbc" >"$work/aeneas.log" 2>&1 \
  || { cat "$work/aeneas.log"; echo "error: web-extract: aeneas failed"; exit 1; }

echo "web-extract: lake build Contract.WebExtractSpec"
log=$(cd "$here/.." && lake build Contract.WebExtractSpec 2>&1); status=$?
echo "$log"
[ $status -eq 0 ] || { echo "error: web-extract: WebExtractSpec build failed"; exit 1; }
if echo "$log" | grep -q "declaration uses .sorry."; then
  echo "error: web-extract: a proof uses sorry"; exit 1
fi
echo "web-extract: ok"
