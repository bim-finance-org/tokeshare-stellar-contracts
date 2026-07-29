#!/usr/bin/env bash
#
# Shared helpers for the deploy / allowlist / lifecycle scripts.
# Sourced, never executed directly.

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[1]}")" && pwd)"
STELLAR_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
OUTPUT_ENV="$SCRIPT_DIR/.deploy-output.env"
WASM_PATH="${WASM_PATH:-$STELLAR_DIR/target/wasm32v1-none/release/rwa_token.wasm}"

die() { echo "error: $*" >&2; exit 1; }

# Load a dotenv file WITHOUT clobbering variables already set in the environment.
#
# This matters: assets live on different networks, so there is usually more than
# one set of keys around. `source`-ing the file would let a leftover testnet
# .env silently override the mainnet keys passed on the command line — and sign
# a mainnet deploy with the wrong account.
load_dotenv() {
  local file="$1" line key val
  [[ -f "$file" ]] || return 0
  while IFS= read -r line || [[ -n "$line" ]]; do
    [[ -z "${line//[[:space:]]/}" || "$line" =~ ^[[:space:]]*# ]] && continue
    [[ "$line" == *=* ]] || continue
    key="${line%%=*}"
    key="${key#"${key%%[![:space:]]*}"}"
    key="${key%"${key##*[![:space:]]}"}"
    [[ "$key" =~ ^[A-Za-z_][A-Za-z0-9_]*$ ]] || continue
    [[ -n "${!key:-}" ]] && continue # already set: the environment wins
    val="${line#*=}"
    val="${val#"${val%%[![:space:]]*}"}"
    val="${val%"${val##*[![:space:]]}"}"
    [[ "$val" == \"*\" && "$val" == *\" ]] && val="${val:1:${#val}-2}"
    [[ "$val" == \'*\' && "$val" == *\' ]] && val="${val:1:${#val}-2}"
    export "$key=$val"
  done <"$file"
}

# Secrets live in a gitignored env file, never committed. Keep one per network
# (.env, .env.mainnet, …) and select it with ENV_FILE.
load_dotenv "${ENV_FILE:-$SCRIPT_DIR/.env}"

require_env() {
  for var in "$@"; do
    [[ -n "${!var:-}" ]] || die "missing required env var: $var"
  done
}

# Run a command, echoing it first. Honors DRY_RUN.
run() {
  echo "+ $*" >&2
  [[ "${DRY_RUN:-0}" == "1" ]] && return 0
  "$@"
}

# Run a command and capture its stdout (contract ids, wasm hashes).
capture() {
  echo "+ $*" >&2
  if [[ "${DRY_RUN:-0}" == "1" ]]; then echo "DRYRUN_PLACEHOLDER"; return 0; fi
  "$@"
}

# Load scripts/assets/<slug>.env and validate its contents.
#
# The target network is declared by the asset itself, not by the ambient
# environment: assets do not all live on the same network (TRES is a testnet
# re-issue, TFW_001 is a real mainnet issuance), and a slug deployed to the
# wrong one is either worthless or expensive and irreversible.
load_asset() {
  local slug="$1"
  local file="$SCRIPT_DIR/assets/${slug}.env"
  [[ -f "$file" ]] || die "unknown asset '$slug' — no such file: $file"
  # shellcheck disable=SC1090
  set -a; source "$file"; set +a
  require_env ASSET_NAME ASSET_SYMBOL DECIMALS TOTAL_SHARES NETWORK
  SLUG="$slug"
  resolve_network
}

# Map NETWORK to its passphrase and RPC endpoint. Both can still be overridden
# explicitly (a private RPC, a custom quickstart node), but never by accident.
resolve_network() {
  case "$NETWORK" in
    testnet)
      NETWORK_PASSPHRASE="${NETWORK_PASSPHRASE:-Test SDF Network ; September 2015}"
      RPC_URL="${RPC_URL:-https://soroban-testnet.stellar.org}"
      HORIZON_URL="${HORIZON_URL:-https://horizon-testnet.stellar.org}"
      ;;
    mainnet | public)
      NETWORK_PASSPHRASE="${NETWORK_PASSPHRASE:-Public Global Stellar Network ; September 2015}"
      RPC_URL="${RPC_URL:-https://mainnet.sorobanrpc.com}"
      HORIZON_URL="${HORIZON_URL:-https://horizon.stellar.org}"
      IS_MAINNET=1
      ;;
    *)
      die "unknown NETWORK '$NETWORK' in assets/${SLUG}.env (expected testnet or mainnet)"
      ;;
  esac
  IS_MAINNET="${IS_MAINNET:-0}"
}

# cap = TOTAL_SHARES * 10^DECIMALS, in base units. Shares are whole numbers, so
# this stays exact integer arithmetic.
compute_cap() {
  local shares="$1" decimals="$2" zeros=""
  [[ "$shares" =~ ^[0-9]+$ ]] || die "TOTAL_SHARES must be a whole number, got '$shares'"
  for ((i = 0; i < decimals; i++)); do zeros+="0"; done
  echo "${shares}${zeros}"
}

# Check that an account actually exists on the target network and report its
# spendable XLM (total minus the base reserve its subentries lock up).
#
# Cheap, read-only, and it catches the mistake that matters most: keys for the
# wrong network. A testnet key simply has no account on mainnet, so this fails
# loudly here instead of halfway through a partially-applied deployment.
preflight_account() {
  local label="$1" address="$2" min_xlm="${3:-0}"
  [[ "${DRY_RUN:-0}" == "1" ]] && return 0
  local body
  body="$(curl -s --max-time 20 "$HORIZON_URL/accounts/$address")" ||
    die "cannot reach $HORIZON_URL — check your connection"
  local verdict
  verdict="$(printf '%s' "$body" | MIN="$min_xlm" python3 -c "
import json, os, sys
d = json.load(sys.stdin)
if 'balances' not in d:
    print('MISSING'); raise SystemExit
xlm = float(next(b['balance'] for b in d['balances'] if b['asset_type'] == 'native'))
free = xlm - (2 + d['subentry_count']) * 0.5
print(('LOW' if free < float(os.environ['MIN']) else 'OK') + f' {free:.7f}')
" 2>/dev/null)" || die "unexpected response from Horizon for $label ($address)"

  local status="${verdict%% *}" available="${verdict#* }"
  [[ "$status" == "MISSING" || -z "$status" ]] &&
    die "$label account $address does not exist on $NETWORK — wrong network, or the account is unfunded"
  printf '   %-12s %s  (%s XLM spendable)\n' "$label" "$address" "$available" >&2
  [[ "$status" == "LOW" ]] &&
    die "$label has $available XLM spendable but needs ~$min_xlm — fund $address first"
  return 0
}

# The Soroban wasm hash is just the sha256 of the file, so it can be computed
# without touching the network.
wasm_hash() { sha256sum "$WASM_PATH" | cut -d' ' -f1; }

# Is this wasm already installed on the target network?
#
# Submitting a Soroban transaction can time out while the transaction still
# lands — a blind retry would then upload (and pay for) the same code twice.
# Checking first makes the upload step idempotent, which is exactly what you
# want when resuming after a timeout.
wasm_is_installed() {
  stellar contract info interface --wasm-hash "$(wasm_hash)" \
    --rpc-url "$RPC_URL" --network-passphrase "$NETWORK_PASSPHRASE" >/dev/null 2>&1
}

# Ask the network what uploading the wasm actually costs, in XLM.
#
# Storage rent dominates this fee and differs by an order of magnitude between
# networks — the same 37 KB upload measured 6.81 XLM on testnet and 30.80 on
# mainnet. Extrapolating from one to the other is how you discover
# `TxInsufficientBalance` halfway through a deployment, so ask instead of guess.
estimate_upload_xlm() {
  local source_pk="$1" xdr resp
  xdr="$(stellar contract upload --wasm "$WASM_PATH" --source "$source_pk" \
    --rpc-url "$RPC_URL" --network-passphrase "$NETWORK_PASSPHRASE" \
    --build-only 2>/dev/null | tail -1)"
  [[ -n "$xdr" ]] || return 1
  resp="$(printf '{"jsonrpc":"2.0","id":1,"method":"simulateTransaction","params":{"transaction":"%s"}}' "$xdr" |
    curl -s --max-time 60 -X POST -H 'Content-Type: application/json' --data @- "$RPC_URL")" || return 1
  printf '%s' "$resp" | python3 -c "
import sys, json
r = json.load(sys.stdin).get('result', {})
if 'error' in r or 'minResourceFee' not in r:
    raise SystemExit(1)
print(f\"{int(r['minResourceFee']) / 1e7:.4f}\")
" 2>/dev/null
}

# Uppercase env-var suffix for a slug: "tfw001" -> "TFW001".
slug_key() { echo "$1" | tr '[:lower:]-' '[:upper:]_'; }

# Resolve a previously deployed token id for a slug: TOKEN_ID env wins, then
# the id recorded by deploy-token.sh in .deploy-output.env.
#
# The network the token was deployed on is recorded alongside it and checked
# here: pointing a mainnet token id at a testnet RPC (or the reverse) would
# otherwise fail in confusing ways, or silently target nothing at all.
resolve_token_id() {
  local slug="$1"
  if [[ -n "${TOKEN_ID:-}" ]]; then echo "$TOKEN_ID"; return 0; fi
  [[ -f "$OUTPUT_ENV" ]] || die "no token id: pass TOKEN_ID=... or run deploy-token.sh $slug first"
  local key="TOKEN_ID_$(slug_key "$slug")"
  local net_key="NETWORK_$(slug_key "$slug")"
  # shellcheck disable=SC1090
  source "$OUTPUT_ENV"
  local id="${!key:-}"
  [[ -n "$id" ]] || die "no $key in $OUTPUT_ENV — pass TOKEN_ID=... explicitly"
  local recorded="${!net_key:-}"
  [[ -z "$recorded" || "$recorded" == "$NETWORK" ]] ||
    die "$slug was deployed on '$recorded' but assets/${slug}.env now says '$NETWORK'"
  echo "$id"
}

# On mainnet the confirmation asks for the asset symbol rather than "yes": a
# mainnet deploy spends real XLM and the contract it produces is immutable.
confirm() {
  [[ "${DRY_RUN:-0}" == "1" || "${SKIP_CONFIRM:-0}" == "1" ]] && return 0
  if [[ "${IS_MAINNET:-0}" == "1" ]]; then
    echo "⚠️  MAINNET — real funds, irreversible." >&2
    read -r -p "$1 Type the asset symbol ($ASSET_SYMBOL) to continue: " answer
    [[ "$answer" == "$ASSET_SYMBOL" ]] || die "aborted by user"
  else
    read -r -p "$1 Type 'yes' to continue: " answer
    [[ "$answer" == "yes" ]] || die "aborted by user"
  fi
}

# Common --rpc-url / --network-passphrase pair for every stellar CLI call.
net_args() { printf '%s\n' --rpc-url "$RPC_URL" --network-passphrase "$NETWORK_PASSPHRASE"; }

command -v stellar >/dev/null || die "stellar-cli not found on PATH"
