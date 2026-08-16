#![no_std]

//! Tokeshare revenue distributor — one global contract for every tokenized
//! asset.
//!
//! ## Flow
//!
//! Each month, per asset, the operator computes the payout list off-chain
//! (holder balances at a snapshot ledger), builds its Merkle tree, and calls
//! [`create_cycle`]: the cycle's USDC is pulled into this contract and only
//! the 32-byte root is published. Payouts then follow two paths:
//!
//! * **push** (the nominal one): the operator calls [`distribute_for`] with
//!   the payout lines and their proofs — everyone with a USDC trustline is
//!   paid in one go, no holder action needed;
//! * **claim** (the catch-up): holders excluded from the push batch (no
//!   trustline at the time) claim their line themselves once their account
//!   can receive USDC.
//!
//! Both paths verify every line against the cycle's root — the contract never
//! trusts the server that computed the list. After the cycle expires, the
//! operator [`sweep`]s whatever was never paid out.
//!
//! ## Solvency guard
//!
//! The contract cannot know that the leaves of a root sum to the deposited
//! total — the root is opaque. What it enforces instead: cumulative payouts of
//! a cycle never exceed that cycle's deposit. A miscomputed (or malicious)
//! root can therefore never drain other cycles' funds.
//!
//! The Merkle spec and its cross-language parity contract live in [`merkle`].

pub mod merkle;

use soroban_sdk::{
    contract, contracterror, contractevent, contractimpl, contracttype, panic_with_error, token,
    Address, Env, Vec,
};

// Storage TTL management (~5s ledgers). Instance + touched cycle entries are
// bumped on every state-changing call; `bump_cycle` lets anyone re-extend a
// long-lived cycle so an untouched one is not archived before its expiry.
const DAY_IN_LEDGERS: u32 = 17_280;
const BUMP_AMOUNT: u32 = 30 * DAY_IN_LEDGERS;
const LIFETIME_THRESHOLD: u32 = BUMP_AMOUNT - DAY_IN_LEDGERS;

#[contracttype]
#[derive(Clone)]
enum DataKey {
    Admin,
    PaySac,
    /// Next cycle id (instance) — cycle ids are dense, starting at 0.
    NextCycleId,
    /// Cycle id → [`Cycle`] (persistent).
    Cycle(u32),
    /// (cycle id, holder) → paid flag (persistent).
    Paid(u32, Address),
}

/// One distribution round for one asset.
#[contracttype]
#[derive(Clone)]
pub struct Cycle {
    /// RWA token whose holders this cycle pays. Informational + indexed; the
    /// payout set itself is fixed by `root`.
    pub token: Address,
    /// USDC deposited for this cycle (payment stroops).
    pub total: i128,
    /// Cumulative amount already paid out (push + claims).
    pub claimed: i128,
    /// Merkle root of the payout list (see [`merkle`]).
    pub root: soroban_sdk::BytesN<32>,
    /// Ledger at which holder balances were read. Audit trail only.
    pub snapshot_ledger: u32,
    /// Unix time after which claims close and `sweep` opens.
    pub expires_at: u64,
    /// Set once the remainder has been swept; the cycle is then closed.
    pub swept: bool,
}

/// One payout line of a push batch.
#[contracttype]
#[derive(Clone)]
pub struct Entry {
    pub holder: Address,
    pub amount: i128,
    pub proof: Vec<soroban_sdk::BytesN<32>>,
}

// ---- events ----------------------------------------------------------------
// These are the indexer's interface: their shape is load-bearing for the
// tokeshare data layer. Change them like an API, not like logging.

/// A distribution cycle was opened and funded.
#[contractevent]
pub struct CycleCreated {
    #[topic]
    pub cycle_id: u32,
    #[topic]
    pub token: Address,
    pub total: i128,
    pub root: soroban_sdk::BytesN<32>,
    pub snapshot_ledger: u32,
    pub expires_at: u64,
}

/// One payout line settled. `pushed` distinguishes the operator batch from a
/// holder claim, so the UI can say "received" vs "claimed" without heuristics.
#[contractevent]
pub struct Paid {
    #[topic]
    pub cycle_id: u32,
    #[topic]
    pub holder: Address,
    pub amount: i128,
    pub pushed: bool,
}

/// A cycle's unpaid remainder was recovered; the cycle is closed.
#[contractevent]
pub struct Swept {
    #[topic]
    pub cycle_id: u32,
    pub to: Address,
    pub amount: i128,
}

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Error {
    NotInitialized = 1,
    InvalidAmount = 2,
    /// `expires_at` is not in the future at cycle creation.
    InvalidExpiry = 3,
    CycleNotFound = 4,
    /// The line's (cycle, holder, amount) does not hash into the cycle root.
    InvalidProof = 5,
    /// This holder's line was already paid (pushed or claimed).
    AlreadyPaid = 6,
    /// Paying this line would exceed the cycle's deposit — the root promises
    /// more than was funded. The solvency guard.
    OverTotal = 7,
    /// Claims are closed: the cycle passed `expires_at`.
    CycleExpired = 8,
    /// `sweep` called before `expires_at`.
    CycleNotExpired = 9,
    /// The cycle was swept; no further payouts.
    AlreadySwept = 10,
}

#[contract]
pub struct Distributor;

#[contractimpl]
impl Distributor {
    /// Runs once at deploy. `pay_sac` is the USDC Stellar Asset Contract.
    pub fn __constructor(env: Env, admin: Address, pay_sac: Address) {
        let storage = env.storage().instance();
        storage.set(&DataKey::Admin, &admin);
        storage.set(&DataKey::PaySac, &pay_sac);
        storage.set(&DataKey::NextCycleId, &0u32);
        storage.extend_ttl(LIFETIME_THRESHOLD, BUMP_AMOUNT);
    }

    // ---- operator ----

    /// Admin: open a distribution cycle. Pulls `total` USDC from the admin
    /// into this contract and publishes the payout list's Merkle `root`.
    /// Returns the cycle id.
    pub fn create_cycle(
        env: Env,
        token: Address,
        total: i128,
        snapshot_ledger: u32,
        root: soroban_sdk::BytesN<32>,
        expires_at: u64,
    ) -> u32 {
        let admin = Self::require_admin(&env);
        if total <= 0 {
            panic_with_error!(&env, Error::InvalidAmount);
        }
        if expires_at <= env.ledger().timestamp() {
            panic_with_error!(&env, Error::InvalidExpiry);
        }

        let pay_sac: Address = load_instance(&env, &DataKey::PaySac);
        token::TokenClient::new(&env, &pay_sac).transfer(
            &admin,
            env.current_contract_address(),
            &total,
        );

        let id: u32 = load_instance(&env, &DataKey::NextCycleId);
        env.storage().instance().set(&DataKey::NextCycleId, &(id + 1));
        let cycle = Cycle {
            token: token.clone(),
            total,
            claimed: 0,
            root: root.clone(),
            snapshot_ledger,
            expires_at,
            swept: false,
        };
        store_cycle(&env, id, &cycle);

        CycleCreated { cycle_id: id, token, total, root, snapshot_ledger, expires_at }
            .publish(&env);
        bump_instance(&env);
        id
    }

    /// Admin: push a batch of payout lines. Lines already paid are skipped, so
    /// overlapping batches are harmless; an invalid proof aborts the whole
    /// batch — a bad line in an operator batch is a bug, not a holder mistake.
    /// Returns the amount actually paid by this batch.
    ///
    /// Deliberately usable after `expires_at` (until the sweep): expiry closes
    /// self-service claims, not the operator settling a laggard.
    pub fn distribute_for(env: Env, cycle_id: u32, entries: Vec<Entry>) -> i128 {
        Self::require_admin(&env);
        let mut paid_out: i128 = 0;
        for entry in entries.iter() {
            paid_out += pay_line(&env, cycle_id, &entry.holder, entry.amount, &entry.proof, true);
        }
        bump_instance(&env);
        paid_out
    }

    /// Admin: recover whatever a cycle never paid out, once it has expired.
    /// Closes the cycle for good. Returns the swept amount.
    pub fn sweep(env: Env, cycle_id: u32, to: Address) -> i128 {
        Self::require_admin(&env);
        let mut cycle = load_cycle(&env, cycle_id);
        if cycle.swept {
            panic_with_error!(&env, Error::AlreadySwept);
        }
        if env.ledger().timestamp() < cycle.expires_at {
            panic_with_error!(&env, Error::CycleNotExpired);
        }

        let remainder = cycle.total - cycle.claimed;
        cycle.swept = true;
        store_cycle(&env, cycle_id, &cycle);

        if remainder > 0 {
            let pay_sac: Address = load_instance(&env, &DataKey::PaySac);
            token::TokenClient::new(&env, &pay_sac).transfer(
                &env.current_contract_address(),
                &to,
                &remainder,
            );
        }

        Swept { cycle_id, to, amount: remainder }.publish(&env);
        bump_instance(&env);
        remainder
    }

    // ---- holder ----

    /// Claim one payout line. The holder authorizes the call (their signed
    /// inner transaction may be fee-bumped by the platform — the signature
    /// stays theirs). Panics if the line was already paid, the proof does not
    /// match, or the cycle expired. Returns the amount paid.
    pub fn claim(
        env: Env,
        cycle_id: u32,
        holder: Address,
        amount: i128,
        proof: Vec<soroban_sdk::BytesN<32>>,
    ) -> i128 {
        holder.require_auth();
        let cycle = load_cycle(&env, cycle_id);
        if env.ledger().timestamp() >= cycle.expires_at {
            panic_with_error!(&env, Error::CycleExpired);
        }
        let paid = pay_line(&env, cycle_id, &holder, amount, &proof, false);
        bump_instance(&env);
        paid
    }

    // ---- views ----

    pub fn cycle(env: Env, cycle_id: u32) -> Cycle {
        load_cycle(&env, cycle_id)
    }

    /// Number of cycles ever created (ids are `0..cycle_count`).
    pub fn cycle_count(env: Env) -> u32 {
        load_instance(&env, &DataKey::NextCycleId)
    }

    pub fn is_paid(env: Env, cycle_id: u32, holder: Address) -> bool {
        env.storage().persistent().get(&DataKey::Paid(cycle_id, holder)).unwrap_or(false)
    }

    /// USDC still unpaid in a cycle (0 once swept).
    pub fn unclaimed(env: Env, cycle_id: u32) -> i128 {
        let cycle = load_cycle(&env, cycle_id);
        if cycle.swept {
            0
        } else {
            cycle.total - cycle.claimed
        }
    }

    pub fn admin(env: Env) -> Address {
        load_instance(&env, &DataKey::Admin)
    }

    pub fn pay_sac(env: Env) -> Address {
        load_instance(&env, &DataKey::PaySac)
    }

    /// Anyone: re-extend a cycle's storage TTL. Purely maintenance — a cycle
    /// with a long claim window must not be archived before it expires.
    pub fn bump_cycle(env: Env, cycle_id: u32) {
        let key = DataKey::Cycle(cycle_id);
        if !env.storage().persistent().has(&key) {
            panic_with_error!(&env, Error::CycleNotFound);
        }
        env.storage().persistent().extend_ttl(&key, LIFETIME_THRESHOLD, BUMP_AMOUNT);
    }

    fn require_admin(env: &Env) -> Address {
        let admin: Address = load_instance(env, &DataKey::Admin);
        admin.require_auth();
        admin
    }
}

/// Verify one payout line against its cycle root and pay it.
///
/// `pushed` is true for operator batches, false for holder claims. It decides
/// the already-paid behaviour — batches skip, claims fail loudly — and is
/// carried onto the [`Paid`] event.
fn pay_line(
    env: &Env,
    cycle_id: u32,
    holder: &Address,
    amount: i128,
    proof: &Vec<soroban_sdk::BytesN<32>>,
    pushed: bool,
) -> i128 {
    let mut cycle = load_cycle(env, cycle_id);
    if cycle.swept {
        panic_with_error!(env, Error::AlreadySwept);
    }
    if amount <= 0 {
        panic_with_error!(env, Error::InvalidAmount);
    }

    let paid_key = DataKey::Paid(cycle_id, holder.clone());
    if env.storage().persistent().get(&paid_key).unwrap_or(false) {
        if !pushed {
            panic_with_error!(env, Error::AlreadyPaid);
        }
        return 0;
    }

    let leaf = merkle::leaf_hash(env, cycle_id, holder, amount);
    if !merkle::verify(env, &leaf, proof, &cycle.root) {
        panic_with_error!(env, Error::InvalidProof);
    }

    // Solvency guard: an over-promising root cannot draw beyond its deposit.
    if cycle.claimed + amount > cycle.total {
        panic_with_error!(env, Error::OverTotal);
    }

    env.storage().persistent().set(&paid_key, &true);
    env.storage().persistent().extend_ttl(&paid_key, LIFETIME_THRESHOLD, BUMP_AMOUNT);
    cycle.claimed += amount;
    store_cycle(env, cycle_id, &cycle);

    let pay_sac: Address = load_instance(env, &DataKey::PaySac);
    token::TokenClient::new(env, &pay_sac).transfer(
        &env.current_contract_address(),
        holder,
        &amount,
    );

    Paid { cycle_id, holder: holder.clone(), amount, pushed }.publish(env);
    amount
}

fn load_cycle(env: &Env, cycle_id: u32) -> Cycle {
    let key = DataKey::Cycle(cycle_id);
    let cycle = env
        .storage()
        .persistent()
        .get(&key)
        .unwrap_or_else(|| panic_with_error!(env, Error::CycleNotFound));
    env.storage().persistent().extend_ttl(&key, LIFETIME_THRESHOLD, BUMP_AMOUNT);
    cycle
}

fn store_cycle(env: &Env, cycle_id: u32, cycle: &Cycle) {
    let key = DataKey::Cycle(cycle_id);
    env.storage().persistent().set(&key, cycle);
    env.storage().persistent().extend_ttl(&key, LIFETIME_THRESHOLD, BUMP_AMOUNT);
}

fn bump_instance(env: &Env) {
    env.storage().instance().extend_ttl(LIFETIME_THRESHOLD, BUMP_AMOUNT);
}

/// Read a required config value from instance storage. Every key is written by
/// the constructor, so a missing key means the contract was never initialized —
/// fail with a typed error instead of an opaque `unwrap` panic.
fn load_instance<V: soroban_sdk::TryFromVal<Env, soroban_sdk::Val>>(
    env: &Env,
    key: &DataKey,
) -> V {
    env.storage()
        .instance()
        .get(key)
        .unwrap_or_else(|| panic_with_error!(env, Error::NotInitialized))
}

#[cfg(test)]
mod test;
