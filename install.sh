#!/bin/bash
# install.sh — install recs binary from GitHub releases
#
# Usage:
#   curl -fsSL https://raw.githubusercontent.com/benbernard/RecordStream/master/install.sh | bash
#
# Environment variables:
#   INSTALL_DIR — custom install directory (default: /usr/local/bin or ~/.local/bin)
#   VERSION     — specific version to install (default: latest)
#   NATIVE      — set to 1 to opt into the native (Rust) recs from that release
#   NATIVE_RUN  — opt into a successful Native recs Actions run ID (requires gh)
#   RESTORE     — set to 1 to put back the recs that a native install replaced

set -euo pipefail

REPO="benbernard/RecordStream"
BINARY_NAME="recs"

# ── Detect platform ──────────────────────────────────────────────

detect_platform() {
  OS="$(uname -s | tr '[:upper:]' '[:lower:]')"
  ARCH="$(uname -m)"

  case "$OS" in
    linux)  OS="linux" ;;
    darwin) OS="darwin" ;;
    *)
      echo "Error: Unsupported operating system: $OS" >&2
      exit 1
      ;;
  esac

  case "$ARCH" in
    x86_64|amd64) ARCH="x64" ;;
    aarch64|arm64) ARCH="arm64" ;;
    *)
      echo "Error: Unsupported architecture: $ARCH" >&2
      exit 1
      ;;
  esac

  PLATFORM="${OS}-${ARCH}"
}

# ── Determine install directory ──────────────────────────────────

determine_install_dir() {
  if [ -n "${INSTALL_DIR:-}" ]; then
    TARGET_DIR="$INSTALL_DIR"
  elif [ -w /usr/local/bin ]; then
    TARGET_DIR="/usr/local/bin"
  else
    TARGET_DIR="${HOME}/.local/bin"
    mkdir -p "$TARGET_DIR"
  fi
}

# ── Download helper ──────────────────────────────────────────────

download() {
  url="$1"
  output="$2"

  if command -v curl >/dev/null 2>&1; then
    curl -fsSL -o "$output" "$url"
  elif command -v wget >/dev/null 2>&1; then
    wget -qO "$output" "$url"
  else
    echo "Error: Neither curl nor wget found. Please install one of them." >&2
    exit 1
  fi
}

# ── Fetch JSON helper ────────────────────────────────────────────

fetch_json() {
  url="$1"

  if command -v curl >/dev/null 2>&1; then
    curl -fsSL "$url"
  elif command -v wget >/dev/null 2>&1; then
    wget -qO- "$url"
  else
    echo "Error: Neither curl nor wget found." >&2
    exit 1
  fi
}

# ── Get latest version ───────────────────────────────────────────

get_latest_version() {
  if [ -n "${VERSION:-}" ]; then
    echo "$VERSION"
    return
  fi

  RELEASES_URL="https://api.github.com/repos/${REPO}/releases/latest"
  TAG=$(fetch_json "$RELEASES_URL" | grep '"tag_name"' | head -1 | sed 's/.*"tag_name"[[:space:]]*:[[:space:]]*"//' | sed 's/".*//')

  if [ -z "$TAG" ]; then
    echo "Error: Could not determine latest version." >&2
    exit 1
  fi

  echo "$TAG"
}

# ── Main ─────────────────────────────────────────────────────────

# Run the staged binary, keep it in a versioned directory beside its
# licenses and point INSTALL_DIR/recs at it. The first native install keeps
# the command it replaces as recs.previous.
activate_native() {
  local label="$1"
  tar -xzf "$STAGE/recs-archive.tar.gz" -C "$STAGE"
  rm "$STAGE/recs-archive.tar.gz"
  chmod +x "$STAGE/recs"
  # mktemp made the directory private. Give it the mode a plain mkdir
  # would, so that a shared INSTALL_DIR serves every user.
  chmod "$(printf '%o' $((0777 & ~$(umask))))" "$STAGE"
  "$STAGE/recs" --version
  "$STAGE/recs" --ts --version
  local dest="$TARGET_DIR/.recs-native-$label-$PLATFORM"
  if [[ ! -e "$dest" ]]; then
    mv "$STAGE" "$dest"
    trap - EXIT
  else
    # An earlier install of this version may have left it private.
    chmod "$(printf '%o' $((0777 & ~$(umask))))" "$dest" 2>/dev/null || true
  fi
  local current="$TARGET_DIR/$BINARY_NAME" previous="$TARGET_DIR/$BINARY_NAME.previous"
  if [[ -e "$current" || -L "$current" ]]; then
    case "$(readlink "$current" 2>/dev/null || true)" in
      .recs-native-*/recs) ;;
      *) mv -f "$current" "$previous" ;;
    esac
  fi
  ln -s "$(basename "$dest")/recs" "$dest/.link-$$"
  mv -f "$dest/.link-$$" "$current"
  echo "Installed native recs $label in $TARGET_DIR"
  if [[ -e "$previous" || -L "$previous" ]]; then
    echo "To switch back:  mv -f \"$previous\" \"$current\""
  else
    echo "To remove it:  rm \"$current\""
  fi
  case ":${PATH}:" in
    *":${TARGET_DIR}:"*) ;;
    *) echo "Note: ${TARGET_DIR} is not in your PATH." ;;
  esac
}

stage_native() {
  mkdir -p "$TARGET_DIR"
  STAGE=$(mktemp -d "$TARGET_DIR/.recs-install.XXXXXXXX")
  trap 'rm -rf "$STAGE"' EXIT
}

# The native archives reach a release after its five builds finish, later
# than the TypeScript binaries. Use the newest release that has them.
native_release_tag() {
  if [ -n "${VERSION:-}" ]; then
    echo "$VERSION"
    return
  fi
  local tag
  for tag in $(fetch_json "https://api.github.com/repos/${REPO}/releases?per_page=20" 2>/dev/null \
      | grep '"tag_name"' | sed 's/.*"tag_name"[[:space:]]*:[[:space:]]*"//' | sed 's/".*//'); do
    [[ "$tag" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || continue
    if fetch_json "https://github.com/${REPO}/releases/download/${tag}/recs-native-SHA256SUMS" >/dev/null 2>&1; then
      echo "$tag"
      return
    fi
  done
  echo "Error: no recent release has native archives." >&2
  exit 1
}

# Opt into the native archive that the Native recs workflow attaches to a
# release. Needs only curl or wget and tar.
install_native_release() {
  local tag asset base sums expected actual
  tag=$(native_release_tag)
  asset="recs-native-$PLATFORM.tar.gz"
  base="https://github.com/${REPO}/releases/download/${tag}"
  stage_native
  echo "  Downloading ${asset} from ${tag}..."
  download "$base/$asset" "$STAGE/recs-archive.tar.gz" || {
    echo "Error: ${tag} has no native archive for ${PLATFORM}." >&2
    exit 1
  }
  sums=$(fetch_json "$base/recs-native-SHA256SUMS") || {
    echo "Error: ${tag} has no native checksums." >&2
    exit 1
  }
  expected=$(printf '%s\n' "$sums" | awk -v name="$asset" '$2 == name { print $1 }')
  if command -v sha256sum >/dev/null 2>&1; then
    actual=$(sha256sum "$STAGE/recs-archive.tar.gz" | awk '{ print $1 }')
  else
    actual=$(shasum -a 256 "$STAGE/recs-archive.tar.gz" | awk '{ print $1 }')
  fi
  [[ -n "$expected" && "$expected" == "$actual" ]] || {
    echo "Error: checksum mismatch for ${asset}." >&2
    exit 1
  }
  activate_native "$tag"
}

install_native() {
  [[ "$NATIVE_RUN" =~ ^[0-9]+$ ]] || { echo "Expected an Actions run ID" >&2; exit 1; }
  command -v gh >/dev/null || { echo "Native artifacts require gh" >&2; exit 1; }
  # Do not install code from a pull request workflow or an unrelated branch.
  local metadata
  metadata=$(gh run view "$NATIVE_RUN" --repo "$REPO" \
    --json workflowName,headBranch,event,conclusion \
    --jq '[.workflowName,.headBranch,.event,.conclusion] | join("/")')
  case "$metadata" in
    "Native recs/fast-recs/push/success"|"Native recs/master/push/success") ;;
    *)
      echo "Expected a successful Native recs push on master or fast-recs" >&2
      exit 1
      ;;
  esac
  stage_native
  gh run download "$NATIVE_RUN" --repo "$REPO" -n "recs-$PLATFORM" -D "$STAGE"
  mv "$STAGE/recs-$PLATFORM.tar.gz" "$STAGE/recs-archive.tar.gz"
  activate_native "$NATIVE_RUN"
}

restore_previous() {
  local current="$TARGET_DIR/$BINARY_NAME" previous="$TARGET_DIR/$BINARY_NAME.previous"
  [[ -e "$previous" || -L "$previous" ]] || {
    echo "Error: $previous does not exist." >&2
    exit 1
  }
  mv -f "$previous" "$current"
  echo "Restored $current"
}

main() {
  echo "Installing recs..."

  detect_platform
  determine_install_dir

  if [[ "${RESTORE:-}" == 1 ]]; then
    restore_previous
    return
  fi

  if [[ -n "${NATIVE_RUN:-}" ]]; then
    install_native
    return
  fi

  if [[ "${NATIVE:-}" == 1 ]]; then
    install_native_release
    return
  fi

  VERSION_TAG=$(get_latest_version)
  VERSION_NUM="${VERSION_TAG#v}"

  ASSET_NAME="${BINARY_NAME}-${PLATFORM}"
  DOWNLOAD_URL="https://github.com/${REPO}/releases/download/${VERSION_TAG}/${ASSET_NAME}"

  echo "  Platform:  ${PLATFORM}"
  echo "  Version:   ${VERSION_TAG}"
  echo "  Directory: ${TARGET_DIR}"

  TMPFILE=$(mktemp)
  trap 'rm -f "$TMPFILE"' EXIT

  echo "  Downloading ${ASSET_NAME}..."
  download "$DOWNLOAD_URL" "$TMPFILE"

  chmod +x "$TMPFILE"

  # Verify the binary runs
  if ! "$TMPFILE" --version >/dev/null 2>&1; then
    echo "Error: Downloaded binary failed to run. The release may not include a binary for ${PLATFORM}." >&2
    exit 1
  fi

  # This install supersedes a native one and the command that it kept.
  case "$(readlink "${TARGET_DIR}/${BINARY_NAME}" 2>/dev/null || true)" in
    .recs-native-*/recs) rm -f "${TARGET_DIR}/${BINARY_NAME}.previous" ;;
  esac

  # Install atomically via rename
  mv "$TMPFILE" "${TARGET_DIR}/${BINARY_NAME}"

  echo ""
  echo "  recs ${VERSION_NUM} installed to ${TARGET_DIR}/${BINARY_NAME}"
  echo ""

  # Check if install dir is in PATH
  case ":${PATH}:" in
    *":${TARGET_DIR}:"*) ;;
    *)
      echo "  Note: ${TARGET_DIR} is not in your PATH."
      echo "  Add it with:  export PATH=\"${TARGET_DIR}:\$PATH\""
      echo ""
      ;;
  esac

  echo "  Get started:  recs help"
  echo "  Examples:     recs examples"
}

main
