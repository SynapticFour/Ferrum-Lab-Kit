#!/usr/bin/env bash
# Ferrum Lab Kit — Field/Edge one-shot installer.
# Field board: Raspberry Pi 5, 8 GB, 64-bit, USB SSD or NVMe (see docs/RASPBERRY-PI.md).
# This script also runs the same edge profile on Ubuntu 22.04/24.04 (x86_64 / ARM64) as a lab path.
# Minimal GA4GH node: Beacon v2 + DRS on the Ferrum monolith (port 8080).
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$ROOT"

LAB_KIT_VERSION="${LAB_KIT_VERSION:-latest}"
LAB_KIT_REPO="${LAB_KIT_REPO:-SynapticFour/Ferrum-Lab-Kit}"
FERRUM_PORT="${FERRUM_PORT:-8080}"
BEACON_PORT="${BEACON_PORT:-$FERRUM_PORT}"
DATA_DIR="${FERRUM_DATA_DIR:-$HOME/.ferrum}"
CONFIG="${LAB_KIT_CONFIG:-lab-kit.toml}"
COMPOSE_OUT="${COMPOSE_OUT:-docker-compose.yml}"
WITH_INFRA=0
WITH_SOLUM=0

usage() {
  cat <<'EOF'
Usage: install-edge.sh [--with-infra] [--with-solum]

  --with-infra   Co-deploy ga4gh-infra auth plane (broker 8180, registry 8183, mock-idp 9100)
  --with-solum   Co-deploy Solum sidecar (consent companion on 8787)

Environment:
  FERRUM_IMAGE   Override monolith image (default: edge SHA pin; --with-infra uses edge-infra)
  FERRUM_PORT    Gateway host port (default: 8080)
  FERRUM_DATA_DIR  Persistent data (default: ~/.ferrum)
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --with-infra)
      WITH_INFRA=1
      shift
      ;;
    --with-solum)
      WITH_SOLUM=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "error: unknown option: $1" >&2
      usage >&2
      exit 1
      ;;
  esac
done

echo "╔══════════════════════════════════════════════╗"
echo "║  Ferrum Lab Kit — Field/Edge Setup           ║"
echo "║  Synaptic Four · synapticfour.com            ║"
echo "╚══════════════════════════════════════════════╝"
echo ""
echo "This script installs a minimal GA4GH-compatible local node"
echo "(Beacon v2 + DRS via Ferrum monolith) on this machine."
echo ""

require_root_for_docker() {
  if command -v docker >/dev/null 2>&1; then
    return 0
  fi
  if [[ "${EUID:-$(id -u)}" -ne 0 ]]; then
    echo "Docker is not installed. Re-run with sudo to install Docker, or install Docker first." >&2
    exit 1
  fi
}

detect_arch() {
  local machine
  machine="$(uname -m)"
  case "$machine" in
    x86_64|amd64) echo "x86_64" ;;
    aarch64|arm64) echo "aarch64" ;;
    *)
      echo "error: unsupported architecture: $machine (need x86_64 or aarch64)" >&2
      exit 1
      ;;
  esac
}

default_ferrum_image() {
  local pin_file
  if [[ "${WITH_INFRA:-0}" -eq 1 ]]; then
    pin_file="$ROOT/config/ci/ferrum-image-edge-infra.txt"
  else
    case "$(detect_arch)" in
      aarch64) pin_file="$ROOT/config/ci/ferrum-image-arm64.txt" ;;
      *) pin_file="$ROOT/config/ci/ferrum-image-edge.txt" ;;
    esac
  fi
  if [[ -f "$pin_file" ]]; then
    grep -vE '^[[:space:]]*(#|$)' "$pin_file" | head -n1
    return
  fi
  # Last resort, only when the pin file above is missing. Kept at the release this
  # commit pins: it sat at v0.5.10 for ten releases, so a lost pin file would have
  # installed a year-old edge image without saying so.
  echo "ghcr.io/synapticfour/ferrum:v0.5.25-edge"
}

merge_env_file() {
  local src="$1"
  local dest="$2"
  [[ -f "$src" ]] || return 0
  if [[ ! -f "$dest" ]]; then
    cp "$src" "$dest"
    return 0
  fi
  local line key
  while IFS= read -r line || [[ -n "$line" ]]; do
    [[ "$line" =~ ^[[:space:]]*# ]] && continue
    [[ -z "${line// }" ]] && continue
    key="${line%%=*}"
    if ! grep -qE "^${key}=" "$dest" 2>/dev/null; then
      printf '%s\n' "$line" >>"$dest"
    fi
  done <"$src"
}

# Give KEY a value in .env, unless it has one.
set_env_default() {
  local key="$1" value="$2"
  grep -qE "^${key}=." "$ROOT/.env" 2>/dev/null && return 0
  touch "$ROOT/.env"
  sed -i.bak "/^${key}=$/d" "$ROOT/.env" && rm -f "$ROOT/.env.bak"
  printf '%s=%s\n' "$key" "$value" >>"$ROOT/.env"
}

install_docker_apt() {
  if command -v docker >/dev/null 2>&1; then
    echo "==> Docker already installed: $(docker --version)"
    return 0
  fi

  echo "==> Installing Docker via apt..."
  require_root_for_docker

  apt-get update -qq
  apt-get install -y ca-certificates curl gnupg
  install -m 0755 -d /etc/apt/keyrings
  if [[ ! -f /etc/apt/keyrings/docker.gpg ]]; then
    curl -fsSL https://download.docker.com/linux/ubuntu/gpg | gpg --dearmor -o /etc/apt/keyrings/docker.gpg
    chmod a+r /etc/apt/keyrings/docker.gpg
  fi

  local distro codename
  if [[ -f /etc/os-release ]]; then
    # shellcheck source=/dev/null
    . /etc/os-release
    distro="${ID:-ubuntu}"
    codename="${VERSION_CODENAME:-jammy}"
  else
    distro="ubuntu"
    codename="jammy"
  fi

  if [[ "$distro" == "raspbian" || "$distro" == "debian" ]]; then
    distro="debian"
    codename="${VERSION_CODENAME:-bookworm}"
  fi

  echo "deb [arch=$(dpkg --print-architecture) signed-by=/etc/apt/keyrings/docker.gpg] https://download.docker.com/linux/${distro} ${codename} stable" \
    > /etc/apt/sources.list.d/docker.list

  apt-get update -qq
  apt-get install -y docker-ce docker-ce-cli containerd.io docker-compose-plugin
  systemctl enable --now docker 2>/dev/null || true
  echo "==> Docker installed."
}

# Only the path goes to stdout: the caller reads it from there.
install_lab_kit_binary() {
  local arch bin_name dest
  arch="$(detect_arch)"
  bin_name="lab-kit-${arch}"
  dest="${INSTALL_DIR:-$HOME/.local/bin}/lab-kit"

  mkdir -p "$(dirname "$dest")"

  if [[ -x "$ROOT/bin/lab-kit" ]]; then
    echo "==> Using bundled lab-kit: $ROOT/bin/lab-kit" >&2
    install -m 0755 "$ROOT/bin/lab-kit" "$dest"
    echo "$dest"
    return 0
  fi
  if [[ -x "$ROOT/bin/$bin_name" ]]; then
    echo "==> Using bundled $bin_name" >&2
    install -m 0755 "$ROOT/bin/$bin_name" "$dest"
    echo "$dest"
    return 0
  fi

  if command -v cargo >/dev/null 2>&1 && [[ -f "$ROOT/Cargo.toml" ]]; then
    echo "==> Building lab-kit from source..." >&2
    cargo build --release -p lab-kit-selector --locked
    install -m 0755 "$ROOT/target/release/lab-kit" "$dest"
    echo "$dest"
    return 0
  fi

  echo "==> Downloading lab-kit release (${LAB_KIT_VERSION}, ${arch})..." >&2
  local url tmp
  tmp="$(mktemp)"
  if [[ "$LAB_KIT_VERSION" == "latest" ]]; then
    url="https://github.com/${LAB_KIT_REPO}/releases/latest/download/${bin_name}"
  else
    url="https://github.com/${LAB_KIT_REPO}/releases/download/${LAB_KIT_VERSION}/${bin_name}"
  fi

  if curl -fsSL "$url" -o "$tmp"; then
    install -m 0755 "$tmp" "$dest"
    rm -f "$tmp"
    echo "$dest"
    return 0
  fi

  rm -f "$tmp"
  echo "error: could not download lab-kit. Place a binary at bin/lab-kit or install Rust and clone this repo." >&2
  exit 1
}

ensure_compose_cmd() {
  if docker compose version >/dev/null 2>&1; then
    COMPOSE=(docker compose)
  elif command -v docker-compose >/dev/null 2>&1; then
    COMPOSE=(docker-compose)
  else
    echo "error: docker compose plugin not found" >&2
    exit 1
  fi
}

wait_for_gateway() {
  local url="http://127.0.0.1:${BEACON_PORT}/ga4gh/beacon/v2/info"
  local i
  for i in $(seq 1 45); do
    if curl -fsS "$url" >/dev/null 2>&1; then
      return 0
    fi
    if curl -fsS "http://127.0.0.1:${BEACON_PORT}/health" >/dev/null 2>&1; then
      return 0
    fi
    sleep 2
  done
  return 1
}

pick_profile() {
  if [[ "$WITH_INFRA" -eq 1 && "$WITH_SOLUM" -eq 1 ]]; then
    echo "field-edge+infra+solum"
  elif [[ "$WITH_INFRA" -eq 1 ]]; then
    echo "field-edge+infra"
  elif [[ "$WITH_SOLUM" -eq 1 ]]; then
    echo "field-edge+solum"
  else
    echo "field-edge"
  fi
}

main() {
  install_docker_apt
  ensure_compose_cmd

  export FERRUM_DATA_DIR="$DATA_DIR"
  export FERRUM_PORT
  export FERRUM_IMAGE="${FERRUM_IMAGE:-$(default_ferrum_image)}"
  mkdir -p "$DATA_DIR/objects"

  if [[ -f "$ROOT/.env.example" && ! -f "$ROOT/.env" ]]; then
    echo "==> Creating .env from .env.example (edit tokens before production use)"
    cp "$ROOT/.env.example" "$ROOT/.env"
  fi

  # The container writes as the owner of the data folder; with sudo that is not root.
  set_env_default FERRUM_UID "${SUDO_UID:-$(id -u)}"
  set_env_default FERRUM_GID "${SUDO_GID:-$(id -g)}"
  if [[ "$(id -u)" -eq 0 ]]; then
    chown "${SUDO_UID:-0}:${SUDO_GID:-0}" "$DATA_DIR" "$DATA_DIR/objects"
  fi
  # Nobody reads or writes protected data without a token. With ga4gh-infra people sign in
  # there; without it `lab-kit token` signs one with this secret.
  if [[ "$WITH_INFRA" -eq 0 ]]; then
    set_env_default FERRUM_JWT_SECRET "$(od -An -N32 -tx1 /dev/urandom | tr -d ' \n')"
  fi
  if [[ "$WITH_SOLUM" -eq 1 ]]; then
    set_env_default SOLUM_SIDECAR_TOKEN "solum-$(od -An -N24 -tx1 /dev/urandom | tr -d ' \n')"
  fi

  local lab_kit profile
  lab_kit="$(install_lab_kit_binary)"
  export PATH="$(dirname "$lab_kit"):$PATH"
  profile="$(pick_profile)"

  echo "==> Initializing profile: ${profile}"
  echo "    FERRUM_IMAGE=${FERRUM_IMAGE}"
  "$lab_kit" init --profile "$profile" --non-interactive --output "$CONFIG" --data-dir "$DATA_DIR"

  echo "==> Generating docker-compose.yml (monolith + selected surfaces)..."
  compose_args=(
    generate compose
    --config "$CONFIG"
    --fragments deploy/docker-compose
    --output "$COMPOSE_OUT"
  )
  if [[ "$WITH_INFRA" -eq 1 ]]; then
    compose_args+=(--with-ga4gh-infra)
  fi
  if [[ "$WITH_SOLUM" -eq 1 ]]; then
    compose_args+=(--with-solum)
  fi
  "$lab_kit" "${compose_args[@]}"

  if [[ "$WITH_INFRA" -eq 1 ]]; then
    echo "==> Generating ga4gh-infra secrets (gitignored)..."
    "$lab_kit" generate infra-secrets --output deploy/docker-compose/ga4gh-infra-secrets
    # The services join the group of the installing person to read their signing keys.
    chgrp "$(sed -n 's/^FERRUM_GID=//p' "$ROOT/.env" | tail -1)" deploy/docker-compose/ga4gh-infra-secrets/*.pem
    chmod 640 deploy/docker-compose/ga4gh-infra-secrets/*.pem
    merge_env_file deploy/docker-compose/ga4gh-infra-secrets/secrets.env "$ROOT/.env"
  fi

  echo "==> Starting Ferrum Lab Kit stack..."
  "${COMPOSE[@]}" -f "$COMPOSE_OUT" up -d --build

  echo "==> Waiting for Ferrum gateway on port ${BEACON_PORT}..."
  if wait_for_gateway; then
    echo ""
    echo "╔══════════════════════════════════════════════╗"
    echo "║  Field/Edge node is running                  ║"
    echo "╚══════════════════════════════════════════════╝"
    echo ""
    echo "  Gateway health:  http://127.0.0.1:${BEACON_PORT}/health"
    echo "  Beacon v2 info:  http://127.0.0.1:${BEACON_PORT}/ga4gh/beacon/v2/info"
    echo "  Data directory:  ${DATA_DIR}"
    echo "  Config:          ${ROOT}/${CONFIG}"
    echo "  Image:           ${FERRUM_IMAGE}"
    if [[ "$WITH_INFRA" -eq 1 ]]; then
      echo "  AAI broker:      http://127.0.0.1:8180"
    fi
    if [[ "$WITH_SOLUM" -eq 1 ]]; then
      echo "  Solum sidecar:   http://127.0.0.1:8787"
    fi
    echo ""
    if [[ "$WITH_INFRA" -eq 0 ]]; then
      echo "  Upload a file:   export FERRUM_TOKEN=\"\$($lab_kit token)\""
      echo "                   $lab_kit ingest upload --file FILE"
    fi
    echo "  Conformance:  lab-kit conformance run --config ${CONFIG}"
    echo "  Status:       lab-kit status --config ${CONFIG}"
    echo ""
  else
    echo ""
    echo "Stack started but gateway did not respond on port ${BEACON_PORT} within ~90s." >&2
    echo "Check: ${COMPOSE[*]} -f ${COMPOSE_OUT} ps && ${COMPOSE[*]} -f ${COMPOSE_OUT} logs ferrum-gateway" >&2
    exit 1
  fi
}

main
