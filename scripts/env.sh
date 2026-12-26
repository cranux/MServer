# Toolchain for building with the project-local MinGW. Not needed where Visual Studio is installed.
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
if [ -d "$ROOT/.toolchain/w64devkit/bin" ]; then
    export PATH="$ROOT/.toolchain/w64devkit/bin:$HOME/.cargo/bin:$PATH"
    export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER="$(cygpath -m "$ROOT/.toolchain/w64devkit/bin/gcc.exe")"
fi
