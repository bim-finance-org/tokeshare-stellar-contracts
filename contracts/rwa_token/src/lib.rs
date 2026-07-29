#![no_std]

//! Tokeshare RWA token — one reusable SEP-41 fungible token, deployed once per
//! tokenized asset (one contract instance = one "bien").
//!
//! It composes the plain OpenZeppelin extensions — there is deliberately **no**
//! identity/KYC module: how an address qualifies for the allowlist is decided
//! off-chain and is out of scope here.
//!
//! ## Composition
//!
//! `ContractType = AllowList`, so every base operation already runs the
//! allowlist check from `stellar-tokens`. On top of that, this contract layers
//! three more gates in its own overrides of `transfer` / `transfer_from` /
//! `approve` / `burn` / `burn_from` / `mint`:
//!
//! 1. **paused** — `stellar-contract-utils`, halts every balance movement;
//! 2. **blocklist** — `BlockList` storage helpers used directly (the
//!    `FungibleBlockList` trait itself requires `ContractType = BlockList`, so
//!    allowlist and blocklist cannot both be the contract type — only their
//!    storage layers are composable);
//! 3. **freeze** — full-address and partial freeze, cherry-picked from the RWA
//!    module's storage helpers, which touch nothing but the frozen-amount keys
//!    and so pull in neither the compliance dispatcher nor the identity
//!    registry.
//!
//! Supply is bounded by `FungibleCapped`: `cap = total_shares * 10^decimals`.
//!
//! ## Roles
//!
//! * `admin` — allow / disallow / block / unblock / pause / unpause / freeze /
//!   unfreeze, and (as the access-control admin) granting the roles themselves.
//! * `minter` — `mint`, up to the cap.

use soroban_sdk::{
    contract, contractimpl, panic_with_error, symbol_short, Address, Env, MuxedAddress, String,
    Symbol, Vec,
};
use stellar_access::access_control::{self as access_control, AccessControl};
use stellar_contract_utils::pausable::{self as pausable, Pausable};
use stellar_macros::only_role;
use stellar_tokens::{
    fungible::{
        allowlist::{AllowList, FungibleAllowList},
        blocklist::BlockList,
        burnable::FungibleBurnable,
        capped::{check_cap, query_cap, set_cap},
        Base, FungibleToken, FungibleTokenError,
    },
    rwa::{RWAError, RWA},
};

/// Every compliance and lifecycle operation is gated on this role.
const ADMIN_ROLE: Symbol = symbol_short!("admin");
/// Issuance is gated on this role, and still bounded by the cap.
const MINTER_ROLE: Symbol = symbol_short!("minter");

// Instance-storage TTL management (~5s ledgers). Metadata, cap and the admin
// live in instance storage, so every state-changing call bumps the instance to
// keep the contract from expiring on a live network.
const DAY_IN_LEDGERS: u32 = 17_280;
const INSTANCE_EXTEND_AMOUNT: u32 = 30 * DAY_IN_LEDGERS;
const INSTANCE_TTL_THRESHOLD: u32 = INSTANCE_EXTEND_AMOUNT - DAY_IN_LEDGERS;

#[contract]
pub struct RwaToken;

#[contractimpl]
impl RwaToken {
    /// Runs once at deploy.
    ///
    /// `cap` is expressed in base units: a "share" is one whole unit, so an
    /// asset split into `n` shares with `d` decimals has `cap = n * 10^d`.
    ///
    /// Nobody is allowlisted at this point — not even `admin`. The deploy
    /// pipeline allowlists the distributor before minting to it.
    pub fn __constructor(
        e: &Env,
        admin: Address,
        minter: Address,
        name: String,
        symbol: String,
        decimals: u32,
        cap: i128,
    ) {
        Base::set_metadata(e, decimals, name, symbol);
        set_cap(e, cap);

        // `set_admin` makes `admin` the access-control admin (it can grant and
        // revoke roles later); the explicit ADMIN_ROLE grant is what the
        // `#[only_role(_, "admin")]` guards below check against.
        access_control::set_admin(e, &admin);
        access_control::grant_role_no_auth(e, &admin, &ADMIN_ROLE, &admin);
        access_control::grant_role_no_auth(e, &minter, &MINTER_ROLE, &admin);

        bump_instance(e);
    }

    // ################## ISSUANCE ##################

    /// Minter: issue `amount` base units to `to`. Fails past the cap, and `to`
    /// must be able to hold the token (allowlisted, not blocked, not frozen).
    #[only_role(operator, "minter")]
    pub fn mint(e: &Env, to: Address, amount: i128, operator: Address) {
        pausable::when_not_paused(e);
        Self::ensure_can_receive(e, &to);
        check_cap(e, amount, Base::total_supply(e));
        Base::mint(e, &to, amount);
        bump_instance(e);
    }

    // ################## BLOCKLIST ##################
    //
    // The allowlist counterparts live in the `FungibleAllowList` impl below;
    // these cannot, because that trait's blocklist sibling would require
    // `ContractType = BlockList`. The storage layer is the same either way.

    /// Admin: block `user` from sending or receiving.
    #[only_role(operator, "admin")]
    pub fn block_user(e: &Env, user: Address, operator: Address) {
        BlockList::block_user(e, &user);
    }

    /// Admin: lift a block.
    #[only_role(operator, "admin")]
    pub fn unblock_user(e: &Env, user: Address, operator: Address) {
        BlockList::unblock_user(e, &user);
    }

    pub fn blocked(e: &Env, account: Address) -> bool {
        BlockList::blocked(e, &account)
    }

    // ################## FREEZE ##################

    /// Admin: freeze (or unfreeze) `user` entirely — a frozen address can
    /// neither send nor receive.
    #[only_role(operator, "admin")]
    pub fn set_address_frozen(e: &Env, user: Address, freeze: bool, operator: Address) {
        RWA::set_address_frozen(e, &user, freeze);
    }

    /// Admin: freeze `amount` base units held by `user`. The rest of the
    /// balance stays transferable.
    #[only_role(operator, "admin")]
    pub fn freeze_partial_tokens(e: &Env, user: Address, amount: i128, operator: Address) {
        RWA::freeze_partial_tokens(e, &user, amount);
    }

    /// Admin: release `amount` base units previously frozen on `user`.
    #[only_role(operator, "admin")]
    pub fn unfreeze_partial_tokens(e: &Env, user: Address, amount: i128, operator: Address) {
        RWA::unfreeze_partial_tokens(e, &user, amount);
    }

    pub fn is_frozen(e: &Env, user: Address) -> bool {
        RWA::is_frozen(e, &user)
    }

    /// Base units frozen on `user` (excludes a full-address freeze, which
    /// blocks the whole balance regardless of this number).
    pub fn frozen_tokens(e: &Env, user: Address) -> i128 {
        RWA::get_frozen_tokens(e, &user)
    }

    /// Balance minus partially-frozen tokens.
    pub fn free_tokens(e: &Env, user: Address) -> i128 {
        RWA::get_free_tokens(e, &user)
    }

    // ################## VIEWS ##################

    /// Maximum total supply, in base units.
    pub fn cap(e: &Env) -> i128 {
        query_cap(e)
    }

    /// The access-control admin. `None` only if the contract was never
    /// constructed, which cannot happen on a deployed instance.
    pub fn admin(e: &Env) -> Option<Address> {
        access_control::get_admin(e)
    }

    // ################## INTERNAL GATES ##################

    /// Gate for any address that ends up holding tokens.
    ///
    /// The allowlist is re-checked here even though `AllowList` checks it again
    /// on the transfer paths: `Base::mint` does *not* go through the
    /// `ContractType` overrides, so leaving it to the delegate would let the
    /// minter issue shares to an address that is not allowed to hold them. One
    /// redundant `has` on an already-extended storage key is worth the
    /// guarantee that every entry point enforces the same rule.
    fn ensure_can_receive(e: &Env, account: &Address) {
        if !AllowList::allowed(e, account) {
            panic_with_error!(e, FungibleTokenError::UserNotAllowed);
        }
        if BlockList::blocked(e, account) {
            panic_with_error!(e, FungibleTokenError::UserBlocked);
        }
        if RWA::is_frozen(e, account) {
            panic_with_error!(e, RWAError::AddressFrozen);
        }
    }

    /// Gate for any address losing `amount` base units: same checks as
    /// receiving, plus the partial-freeze reserve.
    ///
    /// The reserve check only fires when something is actually frozen, so a
    /// plain overdraft still surfaces as `InsufficientBalance` from the base
    /// layer rather than being mislabelled as a freeze.
    fn ensure_can_send(e: &Env, from: &Address, amount: i128) {
        Self::ensure_can_receive(e, from);
        let frozen = RWA::get_frozen_tokens(e, from);
        if frozen > 0 && Base::balance(e, from) - frozen < amount {
            panic_with_error!(e, RWAError::InsufficientFreeTokens);
        }
    }
}

/// SEP-41 base. `AllowList` supplies the allowlist-aware defaults; the methods
/// overridden here add the pause, blocklist and freeze gates on top before
/// delegating back to it.
#[contractimpl(contracttrait)]
impl FungibleToken for RwaToken {
    type ContractType = AllowList;

    fn transfer(e: &Env, from: Address, to: MuxedAddress, amount: i128) {
        pausable::when_not_paused(e);
        Self::ensure_can_send(e, &from, amount);
        Self::ensure_can_receive(e, &to.address());
        AllowList::transfer(e, &from, &to, amount);
    }

    fn transfer_from(e: &Env, spender: Address, from: Address, to: Address, amount: i128) {
        pausable::when_not_paused(e);
        Self::ensure_can_send(e, &from, amount);
        Self::ensure_can_receive(e, &to);
        AllowList::transfer_from(e, &spender, &from, &to, amount);
    }

    fn approve(e: &Env, owner: Address, spender: Address, amount: i128, live_until_ledger: u32) {
        pausable::when_not_paused(e);
        Self::ensure_can_receive(e, &owner);
        AllowList::approve(e, &owner, &spender, amount, live_until_ledger);
    }
}

/// Burn — mandatory for SEP-41 compliance. Burning reduces both the holder's
/// balance and the total supply, which frees room under the cap again.
#[contractimpl(contracttrait)]
impl FungibleBurnable for RwaToken {
    fn burn(e: &Env, from: Address, amount: i128) {
        pausable::when_not_paused(e);
        Self::ensure_can_send(e, &from, amount);
        AllowList::burn(e, &from, amount);
    }

    fn burn_from(e: &Env, spender: Address, from: Address, amount: i128) {
        pausable::when_not_paused(e);
        Self::ensure_can_send(e, &from, amount);
        AllowList::burn_from(e, &spender, &from, amount);
    }
}

/// Allowlist. `allowed()` keeps the trait's default implementation.
#[contractimpl(contracttrait)]
impl FungibleAllowList for RwaToken {
    #[only_role(operator, "admin")]
    fn allow_user(e: &Env, user: Address, operator: Address) {
        AllowList::allow_user(e, &user);
    }

    #[only_role(operator, "admin")]
    fn disallow_user(e: &Env, user: Address, operator: Address) {
        AllowList::disallow_user(e, &user);
    }
}

/// Emergency stop. `paused()` keeps the trait's default implementation.
#[contractimpl(contracttrait)]
impl Pausable for RwaToken {
    #[only_role(caller, "admin")]
    fn pause(e: &Env, caller: Address) {
        pausable::pause(e);
    }

    #[only_role(caller, "admin")]
    fn unpause(e: &Env, caller: Address) {
        pausable::unpause(e);
    }
}

/// Role management (`grant_role`, `revoke_role`, `has_role`, …) straight from
/// `stellar-access`, so the admin can rotate the minter without a redeploy.
#[contractimpl(contracttrait)]
impl AccessControl for RwaToken {}

fn bump_instance(e: &Env) {
    e.storage().instance().extend_ttl(INSTANCE_TTL_THRESHOLD, INSTANCE_EXTEND_AMOUNT);
}

mod test;
