#![no_std]

//! Tokeshare sale contract.
//!
//! Sells a fixed-price RWA token for a payment asset (e.g. USDC), and buys it
//! back. Both sides are accessed through their token contract, so this works
//! with a custom SEP-41 Soroban token as well as any classic Stellar asset
//! wrapped into a Stellar Asset Contract (SAC).
//!
//! ## Flow
//!
//! The contract is pre-funded with shares. A buyer calls `buy`, which pulls the
//! payment asset from the buyer **into this contract** and sends shares out.
//! Keeping the proceeds here is what funds the buyback: `sell` is the mirror
//! operation, returning shares to inventory and paying the seller out of that
//! balance, minus a fee that goes to the treasury.
//!
//! The buyback is therefore only as open as the contract is funded — there is
//! no promise of liquidity. `buyback_available()` says how many shares can be
//! bought back right now, so a front end can show the real state instead of
//! letting a user sign a transaction that cannot succeed. The admin moves money
//! in with a plain transfer and out with `withdraw_pay`.
//!
//! Prices are fixed (no oracle) and admin-updatable.

use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, panic_with_error, token, Address, Env,
    TryFromVal, Val,
};

/// XLM and classic Stellar assets (including USDC on Stellar) all use 7
/// decimals, so one whole unit is 10^7 base units ("stroops"). Prices are
/// expressed as payment-asset stroops per one whole share, and amounts are
/// passed in share base units.
const SCALE: i128 = 10_000_000;

/// Fees are in basis points: 500 = 5%.
const BPS_DENOM: i128 = 10_000;
/// Sanity ceiling on the fee. Not a business rule — a guard against a
/// fat-fingered `set_fee_bps` quietly confiscating a seller's proceeds.
const MAX_FEE_BPS: u32 = 2_000;

// Instance-storage TTL management (~5s ledgers). Each state-changing call bumps
// the contract instance so its config does not expire on a live network.
const DAY_IN_LEDGERS: u32 = 17_280;
const INSTANCE_BUMP_AMOUNT: u32 = 30 * DAY_IN_LEDGERS;
const INSTANCE_LIFETIME_THRESHOLD: u32 = INSTANCE_BUMP_AMOUNT - DAY_IN_LEDGERS;

/// Minimal view of the RWA token's allowlist, so a purchase can add the buyer
/// before delivering shares.
///
/// A plain SAC does not expose these functions, which is why the behaviour is
/// gated behind the `auto_allow` constructor flag rather than always on.
mod rwa {
    use soroban_sdk::{contractclient, Address, Env};

    // Only the generated client is used; the trait itself exists to declare the
    // shape of the calls.
    #[allow(dead_code)]
    #[contractclient(name = "RwaAllowlistClient")]
    pub trait RwaAllowlist {
        fn allowed(env: Env, account: Address) -> bool;
        fn allow_user(env: Env, user: Address, operator: Address);
    }
}
use rwa::RwaAllowlistClient;

#[contracttype]
#[derive(Clone)]
enum DataKey {
    Admin,
    TresSac,
    PaySac,
    Treasury,
    Price,
    BuybackPrice,
    FeeBps,
    AutoAllow,
}

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Error {
    InvalidPrice = 1,
    InvalidAmount = 2,
    InsufficientInventory = 3,
    NotInitialized = 4,
    /// `buyback_price` is 0: the buyback window is closed.
    BuybackClosed = 5,
    /// The contract does not hold enough of the payment asset to honour this
    /// buyback. Not a failure of the seller — the window is simply underfunded.
    InsufficientBuybackFunds = 6,
    InvalidFee = 7,
}

#[contract]
pub struct SaleContract;

#[contractimpl]
impl SaleContract {
    /// Runs once at deploy.
    ///
    /// * `price` — payment-asset stroops per one whole share.
    /// * `buyback_price` — same unit; `0` closes the buyback window.
    /// * `fee_bps` — fee taken on buybacks only, in basis points (500 = 5%).
    /// * `auto_allow` — whether to allowlist buyers on the token before
    ///   delivering shares. Requires this contract to hold the token's `admin`
    ///   role. Set it to `false` for a plain SAC, which has no allowlist.
    #[allow(clippy::too_many_arguments)]
    pub fn __constructor(
        env: Env,
        admin: Address,
        tres_sac: Address,
        pay_sac: Address,
        treasury: Address,
        price: i128,
        buyback_price: i128,
        fee_bps: u32,
        auto_allow: bool,
    ) {
        if price <= 0 {
            panic_with_error!(&env, Error::InvalidPrice);
        }
        if buyback_price < 0 {
            panic_with_error!(&env, Error::InvalidPrice);
        }
        if fee_bps > MAX_FEE_BPS {
            panic_with_error!(&env, Error::InvalidFee);
        }
        let storage = env.storage().instance();
        storage.set(&DataKey::Admin, &admin);
        storage.set(&DataKey::TresSac, &tres_sac);
        storage.set(&DataKey::PaySac, &pay_sac);
        storage.set(&DataKey::Treasury, &treasury);
        storage.set(&DataKey::Price, &price);
        storage.set(&DataKey::BuybackPrice, &buyback_price);
        storage.set(&DataKey::FeeBps, &fee_bps);
        storage.set(&DataKey::AutoAllow, &auto_allow);
        storage.extend_ttl(INSTANCE_LIFETIME_THRESHOLD, INSTANCE_BUMP_AMOUNT);
    }

    /// Buy `tres_amount` (share base units) at the current price. Returns the
    /// payment cost in stroops. The buyer authorizes both this call and the
    /// payment transfer out of their account.
    ///
    /// The payment stays in this contract rather than going straight to the
    /// treasury: that balance is what the buyback draws on.
    pub fn buy(env: Env, buyer: Address, tres_amount: i128) -> i128 {
        buyer.require_auth();
        if tres_amount <= 0 {
            panic_with_error!(&env, Error::InvalidAmount);
        }

        let price: i128 = load(&env, &DataKey::Price);
        let tres_sac: Address = load(&env, &DataKey::TresSac);
        let pay_sac: Address = load(&env, &DataKey::PaySac);

        let pay_cost = cost(price, tres_amount);

        let tres = token::TokenClient::new(&env, &tres_sac);
        let pay = token::TokenClient::new(&env, &pay_sac);
        let contract = env.current_contract_address();

        if tres.balance(&contract) < tres_amount {
            panic_with_error!(&env, Error::InsufficientInventory);
        }

        // The RWA token refuses to deliver to an address that is not
        // allowlisted, so put the buyer on the list first. Skipped when already
        // allowed, to avoid paying for a no-op write.
        if load::<bool>(&env, &DataKey::AutoAllow) {
            let allowlist = RwaAllowlistClient::new(&env, &tres_sac);
            if !allowlist.allowed(&buyer) {
                allowlist.allow_user(&buyer, &contract);
            }
        }

        // Buyer -> this contract (payment asset): the token calls
        // buyer.require_auth() internally, covered by the buyer's signature on
        // this invocation tree.
        pay.transfer(&buyer, &contract, &pay_cost);
        // Contract -> buyer (shares): a contract authorizes transfers of its own
        // balance automatically as the direct invoker.
        tres.transfer(&contract, &buyer, &tres_amount);

        bump(&env);
        pay_cost
    }

    /// Sell `tres_amount` (share base units) back to the contract. Returns the
    /// payment received, net of the fee. The seller authorizes both this call
    /// and the share transfer out of their account.
    ///
    /// Shares return to inventory and become sellable again. The fee goes to
    /// the treasury; the rest goes to the seller.
    pub fn sell(env: Env, seller: Address, tres_amount: i128) -> i128 {
        seller.require_auth();
        if tres_amount <= 0 {
            panic_with_error!(&env, Error::InvalidAmount);
        }

        let buyback_price: i128 = load(&env, &DataKey::BuybackPrice);
        if buyback_price <= 0 {
            panic_with_error!(&env, Error::BuybackClosed);
        }

        let fee_bps: u32 = load(&env, &DataKey::FeeBps);
        let gross = proceeds(buyback_price, tres_amount);
        let fee = fee_on(gross, fee_bps);
        let net = gross - fee;

        let tres_sac: Address = load(&env, &DataKey::TresSac);
        let pay_sac: Address = load(&env, &DataKey::PaySac);
        let treasury: Address = load(&env, &DataKey::Treasury);

        let tres = token::TokenClient::new(&env, &tres_sac);
        let pay = token::TokenClient::new(&env, &pay_sac);
        let contract = env.current_contract_address();

        // Check the whole gross up front: paying the seller and then failing to
        // pay the fee would leave the books inconsistent.
        if pay.balance(&contract) < gross {
            panic_with_error!(&env, Error::InsufficientBuybackFunds);
        }

        // Seller -> contract (shares), then contract -> seller (payment).
        tres.transfer(&seller, &contract, &tres_amount);
        pay.transfer(&contract, &seller, &net);
        if fee > 0 {
            pay.transfer(&contract, &treasury, &fee);
        }

        bump(&env);
        net
    }

    // ---- admin ----

    /// Admin: update the sale price (payment-asset stroops per whole share).
    pub fn set_price(env: Env, price: i128) {
        Self::require_admin(&env);
        if price <= 0 {
            panic_with_error!(&env, Error::InvalidPrice);
        }
        env.storage().instance().set(&DataKey::Price, &price);
        bump(&env);
    }

    /// Admin: update the buyback price. `0` closes the buyback window.
    pub fn set_buyback_price(env: Env, buyback_price: i128) {
        Self::require_admin(&env);
        if buyback_price < 0 {
            panic_with_error!(&env, Error::InvalidPrice);
        }
        env.storage().instance().set(&DataKey::BuybackPrice, &buyback_price);
        bump(&env);
    }

    /// Admin: update the buyback fee, in basis points (500 = 5%).
    pub fn set_fee_bps(env: Env, fee_bps: u32) {
        Self::require_admin(&env);
        if fee_bps > MAX_FEE_BPS {
            panic_with_error!(&env, Error::InvalidFee);
        }
        env.storage().instance().set(&DataKey::FeeBps, &fee_bps);
        bump(&env);
    }

    /// Admin: change where fees are sent.
    pub fn set_treasury(env: Env, treasury: Address) {
        Self::require_admin(&env);
        env.storage().instance().set(&DataKey::Treasury, &treasury);
        bump(&env);
    }

    /// Admin: recover unsold shares from the contract.
    pub fn withdraw_tres(env: Env, to: Address, amount: i128) {
        Self::require_admin(&env);
        let tres_sac: Address = load(&env, &DataKey::TresSac);
        token::TokenClient::new(&env, &tres_sac).transfer(
            &env.current_contract_address(),
            &to,
            &amount,
        );
    }

    /// Admin: withdraw sale proceeds. Whatever is left behind is what remains
    /// available for buybacks, so this is the lever that decides how much
    /// liquidity the window offers.
    pub fn withdraw_pay(env: Env, to: Address, amount: i128) {
        Self::require_admin(&env);
        let pay_sac: Address = load(&env, &DataKey::PaySac);
        token::TokenClient::new(&env, &pay_sac).transfer(
            &env.current_contract_address(),
            &to,
            &amount,
        );
    }

    // ---- views ----

    /// Payment cost (stroops) to buy `tres_amount` share base units.
    pub fn quote(env: Env, tres_amount: i128) -> i128 {
        let price: i128 = load(&env, &DataKey::Price);
        cost(price, tres_amount)
    }

    /// Payment received (stroops) for selling `tres_amount` back, fee deducted.
    /// This is the authoritative number to show a seller.
    pub fn quote_sell(env: Env, tres_amount: i128) -> i128 {
        let buyback_price: i128 = load(&env, &DataKey::BuybackPrice);
        let fee_bps: u32 = load(&env, &DataKey::FeeBps);
        let gross = proceeds(buyback_price, tres_amount);
        gross - fee_on(gross, fee_bps)
    }

    /// Shares still available for sale (contract balance, in base units).
    pub fn available(env: Env) -> i128 {
        let tres_sac: Address = load(&env, &DataKey::TresSac);
        token::TokenClient::new(&env, &tres_sac).balance(&env.current_contract_address())
    }

    /// How many share base units the contract can currently buy back, given its
    /// payment-asset balance. `0` when the window is closed or unfunded.
    pub fn buyback_available(env: Env) -> i128 {
        let buyback_price: i128 = load(&env, &DataKey::BuybackPrice);
        if buyback_price <= 0 {
            return 0;
        }
        let pay_sac: Address = load(&env, &DataKey::PaySac);
        let balance =
            token::TokenClient::new(&env, &pay_sac).balance(&env.current_contract_address());
        // Inverse of `proceeds`, floored: the largest amount whose gross cost
        // the balance still covers.
        balance * SCALE / buyback_price
    }

    /// Payment asset held by the contract — the buyback float.
    pub fn pay_balance(env: Env) -> i128 {
        let pay_sac: Address = load(&env, &DataKey::PaySac);
        token::TokenClient::new(&env, &pay_sac).balance(&env.current_contract_address())
    }

    pub fn price(env: Env) -> i128 {
        load(&env, &DataKey::Price)
    }

    pub fn buyback_price(env: Env) -> i128 {
        load(&env, &DataKey::BuybackPrice)
    }

    pub fn fee_bps(env: Env) -> u32 {
        load(&env, &DataKey::FeeBps)
    }

    pub fn auto_allow(env: Env) -> bool {
        load(&env, &DataKey::AutoAllow)
    }

    pub fn admin(env: Env) -> Address {
        load(&env, &DataKey::Admin)
    }

    pub fn treasury(env: Env) -> Address {
        load(&env, &DataKey::Treasury)
    }

    fn require_admin(env: &Env) {
        let admin: Address = load(env, &DataKey::Admin);
        admin.require_auth();
    }
}

/// Cost to buy, rounded **up** so rounding never short-changes the seller.
/// `overflow-checks = true` (release profile) turns any overflow into a panic.
fn cost(price: i128, tres_amount: i128) -> i128 {
    (tres_amount * price + SCALE - 1) / SCALE
}

/// Gross proceeds of a buyback, rounded **down** — the mirror of `cost`, so
/// sub-stroop rounding always favours the contract rather than draining it.
fn proceeds(buyback_price: i128, tres_amount: i128) -> i128 {
    tres_amount * buyback_price / SCALE
}

/// Fee on a buyback, rounded **up**, for the same reason.
fn fee_on(gross: i128, fee_bps: u32) -> i128 {
    (gross * fee_bps as i128 + BPS_DENOM - 1) / BPS_DENOM
}

fn bump(env: &Env) {
    env.storage().instance().extend_ttl(INSTANCE_LIFETIME_THRESHOLD, INSTANCE_BUMP_AMOUNT);
}

/// Read a required config value from instance storage. Every key is written by
/// the constructor, so a missing key means the contract was never initialized —
/// fail with a typed error instead of an opaque `unwrap` panic.
fn load<V: TryFromVal<Env, Val>>(env: &Env, key: &DataKey) -> V {
    env.storage()
        .instance()
        .get(key)
        .unwrap_or_else(|| panic_with_error!(env, Error::NotInitialized))
}

mod test;
