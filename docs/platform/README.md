# Tokeshare on Stellar — platform documentation

Tokeshare tokenizes real-world assets on Stellar. An asset is split into
shares, each share is a unit of an allowlisted SEP-41 token, investors buy
shares in USDC, and the revenue the asset earns is paid back to them in USDC.

The contracts live in this repository and are documented in
[`../ARCHITECTURE.md`](../ARCHITECTURE.md), [`../OPERATIONS.md`](../OPERATIONS.md)
and [`../ADDING-AN-ASSET.md`](../ADDING-AN-ASSET.md). This folder documents the
platform around them: the indexer, the public API, the revenue distribution
pipeline and the integrations that move money in and out.

The platform runs at <https://tokeshare.co>.

## Contents

| Document | What it covers |
|---|---|
| [architecture.md](architecture.md) | Components, data flow, and the main journeys end to end |
| [compliance.md](compliance.md) | The allowlist model, liquidity venues, who is paid revenue |
| [integrations.md](integrations.md) | Wallets, MoneyGram, alfredpay, Stellar Disbursement Platform, CCTP, Soroswap, Aquarius |
| [api.md](api.md) | Public HTTP API reference |
| [metrics.md](metrics.md) | Definition of every published metric |
| [operations.md](operations.md) | Running distributions, contract rent, monitoring |

## Status

As of 1 December 2026, on Stellar mainnet.

| Capability | Status |
|---|---|
| RWA token, sale and distributor contracts | Live |
| First tokenized asset (TFW_001, 100 shares at 50 USDC) | Live |
| Purchase and buyback in USDC | Live |
| Event indexer and public API | Live |
| Revenue distributions through the Stellar Disbursement Platform | Live |
| Claim path for holders without a USDC trustline, fees sponsored | Live |
| Email and social login with embedded wallets (Privy) | Live |
| Stellar wallets (Stellar Wallets Kit) | Live |
| Cash deposits and withdrawals (MoneyGram, SEP-10 and SEP-24) | Live |
| Bank withdrawals in Mexican pesos (alfredpay) | Live |
| Public metrics page and API | Live |
| Contract rent paid by the platform | Live |
| USDC from Base and Polygon with Circle CCTP | Live |
| Secondary market: TFW_001/USDC pools on Soroswap and Aquarius | Live |

## Mainnet addresses

| | |
|---|---|
| TFW_001 token | [`CC2MTI3REEQUMDJYOLQHK4D6GPGSTGPZOWH3G75SECSOTOH7L7GGLG5O`](https://stellar.expert/explorer/public/contract/CC2MTI3REEQUMDJYOLQHK4D6GPGSTGPZOWH3G75SECSOTOH7L7GGLG5O) |
| TFW_001 sale | [`CAFYUWC2U7GX4DNG6JRZLPYDNXDOLJNHP5RWVAMOTOA5QO75N4B56X45`](https://stellar.expert/explorer/public/contract/CAFYUWC2U7GX4DNG6JRZLPYDNXDOLJNHP5RWVAMOTOA5QO75N4B56X45) |
| Revenue distributor | [`CD5G6SFEJZOIADCGKFNZ3HPX3RCHHUVBQLJG3XRMGE3ENNTGWKEDSYJE`](https://stellar.expert/explorer/public/contract/CD5G6SFEJZOIADCGKFNZ3HPX3RCHHUVBQLJG3XRMGE3ENNTGWKEDSYJE) |
| Operator account (admin, minter, treasury, fee sponsor) | [`GCBHFIQNNXYC6AVKCFAC3I6EN3E2ZDNBIQ6RUSZDS2IMYVRXAWZH3OYZ`](https://stellar.expert/explorer/public/account/GCBHFIQNNXYC6AVKCFAC3I6EN3E2ZDNBIQ6RUSZDS2IMYVRXAWZH3OYZ) |
| Disbursement account (Stellar Disbursement Platform) | [`GDKY6DB53WHFGGKBFPT6VDIGD7QTUPAOZFHONVPXTXXUVGFRLUV24WAQ`](https://stellar.expert/explorer/public/account/GDKY6DB53WHFGGKBFPT6VDIGD7QTUPAOZFHONVPXTXXUVGFRLUV24WAQ) |
| TFW_001/USDC pool on Soroswap | [`CB2EDQIP6FF7YDXEE46DALBCSXPQ2AWOAVW6GRQ4YR3CN7QJQ3WX7YFD`](https://stellar.expert/explorer/public/contract/CB2EDQIP6FF7YDXEE46DALBCSXPQ2AWOAVW6GRQ4YR3CN7QJQ3WX7YFD) |
| TFW_001/USDC pool on Aquarius | [`CAEQUO3IEET7ETQKNTJBOM56YVBCJGEJRMMGDL3P57AIF2L2MVAOVS5N`](https://stellar.expert/explorer/public/contract/CAEQUO3IEET7ETQKNTJBOM56YVBCJGEJRMMGDL3P57AIF2L2MVAOVS5N) |
| Payment asset | USDC (Circle), contract `CCW67TSZV3SSS2HXMBQ5JFGCKJNXKZM7UQUWUZPUTHXSTZLEO7SJMI75` |

Third-party contracts the platform calls are listed in
[integrations.md](integrations.md).
