#!/usr/bin/env bash
# Start the Ferrum Lab Kit stack. Runs install-edge.sh on first use, then reuses compose.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

COMPOSE_OUT="${COMPOSE_OUT:-docker-compose.yml}"
WITH_INFRA=0
WITH_SOLUM=0

usage() {
  cat <<'EOF'
Usage: scripts/stack-up.sh [--with-infra] [--with-solum]

  --with-infra   Co-deploy ga4gh-infra auth plane (broker, registry, mock-idp)
  --with-solum   Co-deploy Solum sidecar (consent companion)

If docker-compose.yml is missing, delegates to ./install-edge.sh (full first-time setup).
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    -h|--help)
      usage
      exit 0
      ;;
    --with-infra)
      WITH_INFRA=1
      shift
      ;;
    --with-solum)
      WITH_SOLUM=1
      shift
      ;;
    *)
      echo "Unknown option: $1" >&2
      usage >&2
      exit 2
      ;;
  esac
done

if [[ ! -f "$COMPOSE_OUT" ]]; then
  args=()
  if [[ "$WITH_INFRA" -eq 1 ]]; then
    args+=(--with-infra)
  fi
  if [[ "$WITH_SOLUM" -eq 1 ]]; then
    args+=(--with-solum)
  fi
  exec "$ROOT/install-edge.sh" ${args[@]+"${args[@]}"}
fi

# Written by Lab Kit until January 2027: database, files and key lie inside the container.
if grep -q 'sqlite:~/' "$COMPOSE_OUT"; then
  cat >&2 <<'EOF'
This docker-compose.yml keeps the data of the node inside its container, where `make down`
and every update remove it. Save it and write the file again:

  docker compose cp 'ferrum-gateway:/app/~/.ferrum/.' ~/.ferrum-saved    # while it runs
  make down && rm docker-compose.yml lab-kit.toml
  make up && make down
  cp -R ~/.ferrum-saved/. ~/.ferrum/ && make up

Nothing to save: make down && rm docker-compose.yml lab-kit.toml && make up
EOF
  exit 1
fi

if [[ "$WITH_INFRA" -eq 1 ]] && ! grep -qE 'aai-broker|8180' "$COMPOSE_OUT" 2>/dev/null; then
  echo "Existing $COMPOSE_OUT does not include ga4gh-infra. Re-run:" >&2
  echo "  make destroy && make up-with-infra" >&2
  exit 1
fi

if [[ "$WITH_SOLUM" -eq 1 ]] && ! grep -q 'solum-sidecar' "$COMPOSE_OUT" 2>/dev/null; then
  echo "Existing $COMPOSE_OUT does not include Solum. Re-run:" >&2
  echo "  make destroy && make up-with-solum" >&2
  exit 1
fi

if grep -qE 'aai-broker|8180' "$COMPOSE_OUT" 2>/dev/null; then
  secrets_dir="$ROOT/deploy/docker-compose/ga4gh-infra-secrets"
  if [[ ! -f "$secrets_dir/secrets.env" ]]; then
    if command -v lab-kit >/dev/null 2>&1; then
      echo "==> Generating ga4gh-infra secrets..."
      lab-kit generate infra-secrets --output "$secrets_dir"
    elif [[ -x "$ROOT/target/release/lab-kit" ]]; then
      echo "==> Generating ga4gh-infra secrets..."
      "$ROOT/target/release/lab-kit" generate infra-secrets --output "$secrets_dir"
    else
      echo "error: ga4gh-infra compose needs secrets. Run: lab-kit generate infra-secrets" >&2
      exit 1
    fi
  fi
  if [[ -f "$secrets_dir/secrets.env" ]]; then
    if [[ ! -f "$ROOT/.env" ]]; then
      cp "$secrets_dir/secrets.env" "$ROOT/.env"
    else
      while IFS= read -r line || [[ -n "$line" ]]; do
        [[ "$line" =~ ^[[:space:]]*# ]] && continue
        [[ -z "${line// }" ]] && continue
        key="${line%%=*}"
        if ! grep -qE "^${key}=" "$ROOT/.env" 2>/dev/null; then
          printf '%s\n' "$line" >>"$ROOT/.env"
        fi
      done <"$secrets_dir/secrets.env"
    fi
  fi
fi

echo "==> Starting Ferrum Lab Kit stack ($COMPOSE_OUT)..."
docker compose -f "$COMPOSE_OUT" up -d --build
echo "Stack is up. Status: lab-kit status --config ${LAB_KIT_CONFIG:-lab-kit.toml}"
