# Compliance model

A share of a tokenized asset is not a freely transferable token. The rules are
enforced by the token contract itself, so they hold whichever application or
contract is used to move it.

## The allowlist

Every transfer checks that **both** the sender and the recipient are on the
token's allowlist. A transfer to or from any other address fails with contract
error `#113`.

On top of the allowlist, the token has:

| Control | Effect | Error |
|---|---|---|
| Blocklist | A blocked address cannot send or receive, even if allowlisted | `#114` |
| Freeze | All or part of an address's balance cannot move | `#302`, `#303` |
| Pause | No balance moves at all | `#1000` |
| Cap | Supply can never exceed the number of shares of the asset | — |

All of them are gated on the admin role. The contract deliberately has no
identity module: how an address qualifies is decided off-chain.

## How an address gets allowed

- **By buying on the primary sale.** The sale contract holds the admin role on
  the token and allowlists a buyer just before delivering their first shares.
- **By the operator.** The operator console can allowlist an address by hand,
  for an investor who did not buy on the sale, or for a contract.

Every allowlisting emits a `user_allowed` event from the token, which the
indexer stores. The on-chain history of who was allowed, and when, is therefore
complete without a separate log.

## Liquidity venues

A secondary market needs contracts that hold shares: the liquidity pools, and
sometimes the router that executes a swap. Each of them must be on the
allowlist, and nothing else is.

| Venue | Holds shares | Allowlisted |
|---|---|---|
| Soroswap pair | Yes, its reserves | Yes |
| Soroswap router | No: transfers go straight between the user and the pair | No |
| Aquarius pool | Yes, its reserves | Yes |
| Aquarius router | Only in a swap that crosses several pools; a swap on one pool moves tokens straight between the user and the pool | Yes |

The consequence is the one that matters: a pool can only hand shares to an
allowlisted address. Trading on a third-party interface does not get around
the allowlist, because the token refuses the final transfer.

Aggregators that take custody of the input token and deduct their fee from it
are not used: selling shares through one would require allowlisting its fee
treasury.

Pausing the token halts every venue at once.

## Who is paid revenue

Revenue goes to investors, pro rata to the shares they hold at the snapshot.
These addresses hold shares without being investors, and are left out of every
distribution:

- the sale contract (unsold inventory);
- the operator account;
- every liquidity venue: pools and custodial routers.

Leaving venues out is a safety property as much as an accounting one: USDC sent
to a pool would not belong to anyone and could be taken by a third party.
Shares placed in a pool therefore earn no revenue while they are there.

## One payment per holder per round

A round pays each holder through exactly one channel:

- a holder that can receive USDC is paid by the Stellar Disbursement Platform
  and has **no** line in the distributor cycle of that round;
- a holder that cannot is given a line in the distributor cycle and is absent
  from the disbursement.

Because a holder paid by the disbursement platform has no leaf in the Merkle
tree, there is no proof with which to claim a second time. A payment that fails
on the disbursement platform can be moved to a new claim cycle; if it is then
retried by hand on the platform's own dashboard, the worker detects the second
payment and flags it to the operator.
