# Operating a live asset

Day-to-day admin once an asset is deployed. Every command needs the right
network: prefix with `ENV_FILE=scripts/.env.mainnet` for a mainnet asset.

All of these are admin-only and cost roughly 0.01 XLM on testnet, 0.03 on
mainnet.

---

## Compliance

### Allowlisting an investor

An address that is not allowlisted **cannot receive or hold shares**. Its
purchase is rejected on chain with `#113`.

```bash
./scripts/allowlist.sh <slug> <address>              # allow
./scripts/allowlist.sh <slug> <address> disallow     # remove
```

If the sale contract has `auto_allow` on and holds the token's admin role, it
allowlists buyers itself and you never need to do this for ordinary purchases.
You still need it to authorize an address that receives shares **outside** a
purchase — a transfer between investors, or a new sale contract.

### Blocking an address

The blocklist overrides the allowlist. Use it to ban an address that is
allowlisted but must be stopped.

```bash
./scripts/allowlist.sh <slug> <address> block
./scripts/allowlist.sh <slug> <address> unblock
```

### Freezing

Freeze the whole address, or only part of its balance. A partial freeze leaves
the rest transferable — useful for a lock-up on a portion of someone's holding.

```bash
./scripts/lifecycle.sh <slug> freeze   <address>       # whole address
./scripts/lifecycle.sh <slug> unfreeze <address>
./scripts/lifecycle.sh <slug> freeze   <address> 7     # 7 shares only
./scripts/lifecycle.sh <slug> unfreeze <address> 7
```

### Pausing everything

Halts every transfer, burn and mint on the token — the emergency stop.

```bash
./scripts/lifecycle.sh <slug> pause
./scripts/lifecycle.sh <slug> unpause
```

It stops the sale too: `buy` and `sell` both move tokens.

### Reading the current state

```bash
./scripts/lifecycle.sh <slug> status            # paused, supply, cap
./scripts/lifecycle.sh <slug> status <address>  # + that holder's state
```

---

## Money

### Funding the buyback

The buyback pays out of the payment asset held **by the sale contract**. Sales
fill it automatically; you can also top it up with a plain transfer:

```bash
stellar contract invoke --id <USDC_SAC> --source-account <ops> \
  --rpc-url <RPC> --network-passphrase "<PASSPHRASE>" -- \
  transfer --from <ops> --to <SALE_ID> --amount 100000000   # 10 USDC
```

Check what it can honour right now:

```bash
stellar contract invoke --id <SALE_ID> --source-account <ops> ... -- buyback_available
stellar contract invoke --id <SALE_ID> --source-account <ops> ... -- pay_balance
```

### Taking the proceeds out

```bash
stellar contract invoke --id <SALE_ID> --source-account <ops> ... -- \
  withdraw_pay --to <destination> --amount <stroops>
```

> **This is the liquidity lever.** Whatever you withdraw is no longer available
> for buybacks. Take everything and the window goes dry — the front end will
> show "insufficient buyback funds, contact us". That is a legitimate policy,
> just make it a decision rather than an accident.

### Recovering unsold shares

```bash
stellar contract invoke --id <SALE_ID> --source-account <ops> ... -- \
  withdraw_tres --to <destination> --amount <base units>
```

Emptying the sale is also how you retire it: with no inventory, `buy` fails.

---

## Pricing

```bash
# sale price, in payment-asset stroops per whole share (50 USDC = 500000000)
... -- set_price --price 500000000

# buyback price; 0 closes the window entirely
... -- set_buyback_price --buyback_price 450000000

# buyback fee in basis points (500 = 5%), capped at 2000
... -- set_fee_bps --fee_bps 500

# where fees are sent
... -- set_treasury --treasury <address>
```

Closing the buyback is instant and reversible: `set_buyback_price 0`, then set
it back when you want to offer an exit again.

`set_treasury` is worth using: the treasury only ever **receives**, it never
signs, so pointing it at a cold wallet costs nothing in security and removes the
fees from the key that controls everything else.

---

## Roles

The admin can hand over or delegate without redeploying.

```bash
# add a second minter
... -- grant_role --account <address> --role minter --caller <admin>

# revoke
... -- revoke_role --account <address> --role minter --caller <admin>

# move the admin itself — two steps, the new admin must accept
... -- transfer_admin_role --new_admin <address> --live_until_ledger <ledger>
... -- accept_admin_transfer          # signed by the new admin
```

The two-step admin transfer is a safety feature: a typo in the address cannot
lock you out, because an address that never accepts never becomes admin.

**Concentration is worth a thought.** If admin, minter, distributor and treasury
are the same key, that key can pause the token, block anyone, and move every
unsold share. Moving the admin to a cold key later is a single transaction — the
whole point of the roles being rotatable.

---

## Costs

Storage rent dominates, and it is roughly 4× more expensive on mainnet.
Measured:

| | testnet | mainnet |
|---|---|---|
| upload the token wasm (37 453 B) | ~6 XLM | 26.78 XLM |
| upload the sale wasm (11 721 B) | — | 14.98 XLM |
| deploy an instance | ~0.25 XLM | ~0.09 XLM |
| an allowlist / lifecycle call | ~0.01 XLM | ~0.03 XLM |

The upload is paid **once per wasm**, not per asset. A second asset reuses the
same hash and costs a fraction of an XLM.

Watch the *spendable* balance, not the total: the base reserve (0.5 XLM per
subentry, plus 1 XLM) is permanently locked. `deploy-token.sh` reports both.

---

## When something goes wrong

**A submission times out.** It does not mean the transaction failed — it may
still land. Check before retrying:

```bash
curl -s "https://horizon.stellar.org/accounts/<ADMIN>/transactions?order=desc&limit=5" \
  | grep -o '"successful":[a-z]*\|"fee_charged":"[0-9]*"'
```

Re-running `deploy-token.sh` is safe regardless: it detects an already-installed
wasm and skips the upload.

**A purchase is rejected.** Read the code — the contract is telling you exactly
which gate closed. `#113` not allowlisted, `#114` blocked, `#302` frozen,
`#1000` paused, `#3` sale out of inventory, `#6` buyback underfunded. The full
table is in [ARCHITECTURE.md](ARCHITECTURE.md#error-codes).

**Keys for the wrong network.** A testnet key has no account on mainnet, so the
preflight catches it before anything is signed. If you see
`account … does not exist on mainnet`, you used the wrong `ENV_FILE`.
