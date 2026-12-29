#!/usr/bin/env sh
# Portable POSIX sh user-local installer for SitePier (no root required).
set -eu

PREFIX="${PREFIX:-$HOME/.local}"
BIN_DIR="$PREFIX/bin"

if ! command -v cargo >/dev/null 2>&1; then
    echo "Error: cargo not found in PATH. Install Rust (https://rustup.rs) first." >&2
    exit 1
fi

SCRIPT_DIR="$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)"
echo "Building SitePier release binary from $SCRIPT_DIR..."
cargo build --release --locked --manifest-path "$SCRIPT_DIR/Cargo.toml"

mkdir -p "$BIN_DIR"
install -m 755 "$SCRIPT_DIR/target/release/sitepier" "$BIN_DIR/sitepier"

echo "Installed SitePier binary to $BIN_DIR/sitepier"

# Install SitePier's own desktop launcher entry, icon, and dedicated terminal window class (`sitepier`).
if "$BIN_DIR/sitepier" desktop install --binary "$BIN_DIR/sitepier"; then
    :
else
    echo "Note: Could not install desktop launcher automatically (no supported terminal found on PATH)." >&2
    echo "      You can install it later with: sitepier desktop install" >&2
fi

case ":$PATH:" in
    *":$BIN_DIR:"*) ;;
    *)
        echo "Note: $BIN_DIR is not currently in your PATH."
        echo "Add it to your shell profile to invoke 'sitepier' directly."
        ;;
esac
