# Operating the platform

Contract-level operations (allowlisting, pricing, buyback, roles) are in
[`../OPERATIONS.md`](../OPERATIONS.md). This page covers what runs around the
contracts: revenue distributions, contract rent and monitoring.

## Accounts and what they need

| Account | Holds | Needs |
|---|---|---|
| **Operator** | The revenue to distribute, in USDC; XLM | USDC before each round. XLM for its own fees, for the fees it sponsors (claims, trustlines, CCTP mints) and for contract rent |
| **Disbursement account** | About 10 XLM; USDC only while a round is being paid | Nothing recurring: the app tops it up with the exact USDC of each round |
| **Distributor contract** | The USDC of lines waiting to be claimed | Nothing: funded when a cycle is created |

The operator account is the only one to fund on a schedule.

## Running a revenue distribution

1. Send the period's revenue, in USDC, to the operator account.
2. In the console, choose the asset and the total, then **Preview snapshot**.
   Check the table: each holder's amount, the channel that will pay it, the
   addresses left out, and the top-up that will go to the disbursement
   account.
3. **Distribute.** Payments and published Merkle roots are final.
4. Watch the round reach `settled`.

| Round state | Meaning | What to do |
|---|---|---|
| Stopped with an error | A step failed (RPC, balance, platform unreachable) | **Resume round**: it continues from the failed step and repeats nothing |
| `attention` | A payment failed on the disbursement platform, for example a trustline removed after the preview | **Move failed payments to claim**: those holders get a claimable line instead |
| `settled` | Every line is paid or claimable | Nothing |

> Never retry, from the disbursement platform's own dashboard, a payment that
> was moved to claim: the holder would be paid twice. The worker detects it and
> flags the line, but cannot prevent it.

Liquidity venues must be registered in the app before they hold shares, so
that they are excluded from snapshots. Do not run a round between funding a
new pool and deploying its address.

## Liquidity pools

The two TFW_001/USDC pools were opened by the operator account, which holds
their liquidity shares. Each step is one command of the app's
`npm run stellar:pools` script, which simulates and prints the call unless
`--yes` is given.

Opening a pool for a new asset, in this order:

1. Allowlist the future pool address on the token. A Soroswap pair address is
   known in advance (`router_pair_for`); an Aquarius pool address is returned
   by `init_standard_pool`, which costs a creation fee in AQUA.
2. Add the pool address to the app's venues registry and deploy the app and
   the indexer worker.
3. Deposit the liquidity.

Shares held by a pool earn no revenue. Aquarius keeps part of the swap fees
inside the pool for the protocol; the part denominated in an allowlisted
token can only be withdrawn to an allowlisted address.

## Contract rent

Soroban charges rent on a contract's instance and its Wasm code. Each entry
has a time to live. When it runs out the entry is archived, and the next
transaction that touches it must restore it, paying 120 days of rent at once.

Measured on mainnet on 1 December 2026:

| Contract | Rent per day | Restore |
|---|---|---|
| RWA token (37 KB of code) | about 0.26 XLM | about 31 XLM |
| Sale (12 KB) | about 0.13 XLM | about 15 XLM |
| Distributor (13 KB) | about 0.14 XLM | about 16 XLM |

Extending and restoring cost the same rent. What differs is who pays:

- the contracts extend their own lifetime to 30 days on every write once it
  falls under 29 days, at the expense of whoever sent the transaction;
- after 30 idle days a contract is archived, and the next investor pays the
  restore, or their transaction fails.

To keep both off investors, the worker checks every deployed contract once a
day. Below 35 days it extends to 65 days; an archived contract is restored.
The threshold stays above 30 days so the contracts' own top-up never fires on
an investor's transaction. Each transaction is capped, and a pass that could
not pay is reported by email.

For the three mainnet contracts this is about 15.5 XLM a month, paid by the
operator account. Each additional asset (a token and a sale) adds about
0.4 XLM a day.

The persistent entries of a distribution cycle have their own, smaller rent;
see *Storage upkeep* in [`../OPERATIONS.md`](../OPERATIONS.md).

## Monitoring

The worker exposes a health document:

| Field | What to look at |
|---|---|
| `ok` | False when a network has not been polled successfully within the lag budget. The process is then restarted |
| `networks` | Per network: last ledger read against the latest ledger, and `gapLedgers`, which must be 0 |
| `sdpSync` | Last synchronization with the disbursement platform, with its errors |
| `cctpSync` | Last pass over bridge transfers in flight |
| `ttl` | Last rent pass: days left per contract and what was done |

A non-zero `gapLedgers` means the worker was down longer than the RPC keeps
events. Addresses that first received shares in that window are missing from
the holder set and would be left out of distributions: re-seed the holder set
before the next round.

## Adding an asset

Deploying and wiring the contracts is in
[`../ADDING-AN-ASSET.md`](../ADDING-AN-ASSET.md). On the platform side, the
asset is added to the app's registry with its token and sale addresses. The
indexer, the API, the metrics and the rent keeper pick it up from there; there
is nothing to configure per asset in the database.
