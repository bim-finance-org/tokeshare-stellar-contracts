#!/usr/bin/env bash
#
# Admin lifecycle controls on a deployed token — the compliance levers.
#
#   ./lifecycle.sh <slug> pause
#   ./lifecycle.sh <slug> unpause
#   ./lifecycle.sh <slug> freeze   <address>            full-address freeze
#   ./lifecycle.sh <slug> unfreeze <address>            lift a full freeze
#   ./lifecycle.sh <slug> freeze   <address> <shares>   partial freeze
#   ./lifecycle.sh <slug> unfreeze <address> <shares>   release a partial freeze
#   ./lifecycle.sh <slug> status                        read the current state
#
# `<shares>` is a whole number of shares; it is scaled by 10^DECIMALS before
# being sent on chain.
#
# Flags:  DRY_RUN=1   SKIP_CONFIRM=1

source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

[[ $# -ge 2 ]] || die "usage: $0 <slug> pause|unpause|freeze|unfreeze|status [args]"
load_asset "$1"
ACTION="$2"
shift 2

require_env ADMIN_PUBLIC ADMIN_SECRET
mapfile -t NET < <(net_args)
TOKEN_ID="$(resolve_token_id "$SLUG")"

invoke() {
  run stellar contract invoke --id "$TOKEN_ID" --source-account "$ADMIN_SECRET" "${NET[@]}" -- "$@"
}

case "$ACTION" in
  pause)
    confirm "Pause ALL transfers of $ASSET_SYMBOL?"
    invoke pause --caller "$ADMIN_PUBLIC"
    ;;

  unpause)
    confirm "Resume transfers of $ASSET_SYMBOL?"
    invoke unpause --caller "$ADMIN_PUBLIC"
    ;;

  freeze | unfreeze)
    [[ $# -ge 1 ]] || die "usage: $0 $SLUG $ACTION <address> [shares]"
    target="$1"
    if [[ $# -eq 1 ]]; then
      # No amount: flip the whole-address freeze flag.
      if [[ "$ACTION" == "freeze" ]]; then flag="true"; else flag="false"; fi
      confirm "Set address_frozen=$flag for $target on $ASSET_SYMBOL?"
      invoke set_address_frozen --user "$target" --freeze "$flag" --operator "$ADMIN_PUBLIC"
    else
      amount="$(compute_cap "$2" "$DECIMALS")" # same shares -> base units scaling
      if [[ "$ACTION" == "freeze" ]]; then
        fn="freeze_partial_tokens"
      else
        fn="unfreeze_partial_tokens"
      fi
      confirm "$fn $2 shares ($amount base units) for $target on $ASSET_SYMBOL?"
      invoke "$fn" --user "$target" --amount "$amount" --operator "$ADMIN_PUBLIC"
    fi
    ;;

  status)
    echo ">> $ASSET_SYMBOL ($TOKEN_ID)" >&2
    invoke paused
    invoke total_supply
    invoke cap
    if [[ $# -eq 1 ]]; then
      echo ">> holder $1" >&2
      invoke balance --account "$1"
      invoke allowed --account "$1"
      invoke blocked --account "$1"
      invoke is_frozen --user "$1"
      invoke frozen_tokens --user "$1"
    fi
    ;;

  *)
    die "unknown action '$ACTION' (expected pause, unpause, freeze, unfreeze or status)"
    ;;
esac

echo "✅ $ACTION done on $ASSET_SYMBOL" >&2
