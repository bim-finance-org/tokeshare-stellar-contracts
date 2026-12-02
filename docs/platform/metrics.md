# Metrics

The platform publishes its figures at <https://tokeshare.co/stellar/metrics>
and as JSON at `GET https://tokeshare.co/api/stellar/metrics`
(see [api.md](api.md#metrics)).

No figure is entered by hand. Each one is computed from data the indexer reads
from the chain, and can be recomputed from the contracts listed in
[README.md](README.md#mainnet-addresses). Figures cover Stellar mainnet only.

## Definitions

### Total value locked (TVL)

The value of the shares held by investors, plus the liquidity held in
secondary-market pools, in USDC.

```
TVL = Σ over assets ( shares held by investors × current share price )
    + liquidity in pools
```

- **Shares held by investors** excludes the sale contract, the operator
  account and liquidity venues. Unsold inventory is not value locked.
- **Current share price** is read from the sale contract.
- **Liquidity in pools** is what the secondary-market pools hold: their USDC,
  plus their shares at the current share price. Reserves are read from the
  pool contracts. Shares in a pool are counted here, not as investor holdings.
  The pools were opened by the operator, so this part of the TVL is the
  platform's own liquidity; the page and the API report it separately
  (`investorHoldingsUsdc`, `liquidityUsdc`).

### Tokenized value

Every share issued, sold or not, at the current share price. For TFW_001:
100 shares × 50 USDC = 5,000 USDC. This is the size of what has been
tokenized; TVL is the part investors hold.

### Holders

Distinct addresses holding a positive balance of at least one asset. An address
holding two assets counts once. The sale contracts, the operator account and
liquidity venues are not holders.

### Transactions

The on-chain operations the platform indexes:

| Kind | Counted when |
|---|---|
| Trade | A purchase or a buyback on a sale contract, or a swap on a liquidity pool, is indexed |
| Revenue payment | A holder's line is paid, by the Stellar Disbursement Platform or by the distributor contract |
| Bridge transfer | A CCTP transfer has been minted on Stellar |
| Bank payout | A payout through alfredpay has completed |

A revenue payment that failed, or that is still waiting to be claimed, is not
counted. Neither is a trade made by the operator account: it trades to open
and test the pools, which is not market activity. A liquidity deposit or
withdrawal is not a trade.

### Trading volume

USDC that changed hands in purchases and buybacks of shares and in swaps on
the liquidity pools. Trades made by the operator account are left out.

### Revenue distributed

USDC of revenue that has reached holders. Amounts allotted but not yet claimed
are not included.

### Bridged, and bank payouts

Bridged: USDC minted on Stellar by CCTP transfers the platform relayed.

Bank payouts: USDC paid out to bank accounts through alfredpay. The amount and
the completion are read by the server from alfredpay.

Cash deposits and withdrawals through MoneyGram are not counted yet. The app
only mirrors what the investor's browser reports about them, and a published
figure must not rest on client-reported data. They will be added once each
operation is checked against its transaction on-chain.

## History

One row is kept per UTC day, holding the figures at the end of that day. TVL
and holders are point-in-time values. Transactions, volume and revenue
distributed are running totals since the indexer started.

## Known limits

- **Before the indexer.** The indexer started in August 2026. Stellar RPC
  keeps only a few days of events, so earlier purchases are not in the trade
  count or the volume. Balances are unaffected: they are read from the token
  contract, not rebuilt from history.
- **Before pool indexing.** Pool swaps are indexed from 2 December 2026. The
  operator's four test swaps of 1 December are not in the database; they would
  not count in any case.
- **Freshness.** The indexer reads the chain every 30 minutes and the API
  caches for one minute.
- **Share price.** If the sale contract cannot be read, the price falls back to
  the asset's configured price.
