#!/usr/bin/env bash
set -euo pipefail

REPO="${STARFALL_MCP_REPO:-awsifying/StarfallEx-MCP-Server}"
FROM_SOURCE=0

for arg in "$@"; do
  case "$arg" in
    --from-source) FROM_SOURCE=1 ;;
  esac
done

ensure_luacheck() {
  if command -v luacheck >/dev/null 2>&1; then
    echo "luacheck is already installed."
    return
  fi

  echo "luacheck not found. Attempting automatic installation..."
  local sudo_cmd=""
  if [ "$(id -u)" -ne 0 ] && command -v sudo >/dev/null 2>&1; then
    sudo_cmd="sudo"
  fi

  if command -v brew >/dev/null 2>&1; then
    brew install luacheck || true
  elif command -v luarocks >/dev/null 2>&1; then
    if [ "$(id -u)" -eq 0 ]; then
      luarocks install luacheck || true
    else
      luarocks install --local luacheck || true
      export PATH="${HOME}/.luarocks/bin:${PATH}"
    fi
  elif command -v apt-get >/dev/null 2>&1; then
    $sudo_cmd apt-get update && $sudo_cmd apt-get install -y lua-check || true
  elif command -v pacman >/dev/null 2>&1; then
    $sudo_cmd pacman -S --noconfirm luacheck || true
  elif command -v dnf >/dev/null 2>&1; then
    $sudo_cmd dnf install -y luacheck || true
  elif command -v apk >/dev/null 2>&1; then
    $sudo_cmd apk add luacheck || true
  fi

  if command -v luacheck >/dev/null 2>&1; then
    echo "luacheck installed successfully."
  else
    echo "Warning: Could not auto-install luacheck. 'check_sf_code' requires luacheck (install via brew, apt/pacman/dnf, or 'luarocks install luacheck')." >&2
  fi
}

if [ "$FROM_SOURCE" -eq 1 ]; then
  if ! command -v cargo >/dev/null 2>&1; then
    echo "Error: Rust (cargo) is not installed or not on PATH." >&2
    echo "Install Rust from https://rustup.rs and try again." >&2
    exit 1
  fi

  if [ -f "./Cargo.toml" ] && grep -q 'name = "starfallex-mcp-server"' ./Cargo.toml; then
    echo "Building starfallex-mcp-server from local repository..."
    cargo install --path . --force
  else
    echo "Building starfallex-mcp-server from https://github.com/${REPO}.git ..."
    cargo install --git "https://github.com/${REPO}.git" --force
  fi
  BIN_PATH="${HOME}/.cargo/bin/starfallex-mcp-server"
else
  OS="$(uname -s)"
  ARCH="$(uname -m)"

  case "${OS}-${ARCH}" in
    Linux-x86_64)   ASSET="starfallex-mcp-server-linux-x86_64" ;;
    Darwin-x86_64)  ASSET="starfallex-mcp-server-macos-x86_64" ;;
    Darwin-arm64)   ASSET="starfallex-mcp-server-macos-aarch64" ;;
    *)
      echo "Error: No prebuilt binary for ${OS} (${ARCH}). Re-run with --from-source." >&2
      exit 1
      ;;
  esac

  INSTALL_DIR="${HOME}/.local/bin"
  mkdir -p "$INSTALL_DIR"
  BIN_PATH="${INSTALL_DIR}/starfallex-mcp-server"
  URL="https://github.com/${REPO}/releases/latest/download/${ASSET}"

  echo "Downloading ${ASSET} from ${URL} ..."
  if ! curl -fsSL "$URL" -o "$BIN_PATH"; then
    echo "Error: Failed to download prebuilt binary from ${URL}." >&2
    echo "Make sure a GitHub Release exists, or re-run with --from-source if Rust is installed." >&2
    exit 1
  fi
  chmod +x "$BIN_PATH"

  case ":${PATH}:" in
    *":${INSTALL_DIR}:"*) ;;
    *)
      echo "Note: ${INSTALL_DIR} is not on your PATH. Add 'export PATH=\"\$HOME/.local/bin:\$PATH\"' to your shell profile." >&2
      ;;
  esac
fi

ensure_luacheck

echo ""
echo "Installed successfully: ${BIN_PATH}"
echo "To connect your MCP client, see the setup guide in the repository:"
echo "https://github.com/${REPO}#mcp-client-configuration"
