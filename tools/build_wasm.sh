#!/bin/sh
# The compiler as WebAssembly, for the "Try it" page of the site:
# compiler/ built for wasm32-wasip1 and copied to site/try/soma.wasm.
#
#   WASI_SDK_PATH=/path/to/wasi-sdk tools/build_wasm.sh
#
# Needs, once:
#   rustup target add wasm32-wasip1
#   wasi-sdk (https://github.com/WebAssembly/wasi-sdk/releases) — the C
#   compiler for GMP, SQLite and ring; Apple's clang has no wasm backend.
#
# In the browser the binary has one thread, no process and no network:
# `[native]` handlers run interpreted, and the commands that start a server
# or another process are not offered by the page.
set -eu
: "${WASI_SDK_PATH:?set WASI_SDK_PATH to an unpacked wasi-sdk}"
root=$(cd "$(dirname "$0")/.." && pwd)
sysroot="$WASI_SDK_PATH/share/wasi-sysroot"
[ -x "$WASI_SDK_PATH/bin/clang" ] || { echo "no clang in $WASI_SDK_PATH/bin" >&2; exit 1; }

# what wasi-libc emulates and GMP asks for (signals, a process id)
emu="-D_WASI_EMULATED_SIGNAL -D_WASI_EMULATED_GETPID -D_WASI_EMULATED_PROCESS_CLOCKS -D_WASI_EMULATED_MMAN"
libs="wasi-emulated-signal wasi-emulated-getpid wasi-emulated-process-clocks wasi-emulated-mman"

# GMP's configure reads CC and CFLAGS; the cc crate reads the per-target names
export CC="$WASI_SDK_PATH/bin/clang"
export AR="$WASI_SDK_PATH/bin/llvm-ar"
export RANLIB="$WASI_SDK_PATH/bin/llvm-ranlib"
export NM="$WASI_SDK_PATH/bin/llvm-nm"
export CFLAGS="--target=wasm32-wasip1 --sysroot=$sysroot -O2 $emu"
export LDFLAGS="$(for l in $libs; do printf -- '-l%s ' "$l"; done)"
export CC_wasm32_wasip1="$CC"
export AR_wasm32_wasip1="$AR"
export CFLAGS_wasm32_wasip1="--sysroot=$sysroot $emu"
export CARGO_TARGET_WASM32_WASIP1_LINKER="$WASI_SDK_PATH/bin/wasm-ld"
# a 32 MB stack: the interpreter's own depth guard fires before it is full
flags="-L $sysroot/lib/wasm32-wasip1 -C link-arg=-zstack-size=33554432"
for l in $libs; do flags="$flags -C link-arg=-l$l"; done
export CARGO_TARGET_WASM32_WASIP1_RUSTFLAGS="$flags"

cd "$root/compiler"
cargo build --release --target wasm32-wasip1
mkdir -p "$root/site/try"
cp target/wasm32-wasip1/release/soma.wasm "$root/site/try/soma.wasm"
ls -l "$root/site/try/soma.wasm"
node "$root/tools/try_wasm_test.mjs"
node "$root/tools/try_jit_test.mjs"
node "$root/tools/try_nim_test.mjs"
