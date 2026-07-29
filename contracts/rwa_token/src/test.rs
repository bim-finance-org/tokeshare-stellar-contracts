#![cfg(test)]

extern crate std;

use soroban_sdk::{testutils::Address as _, Address, Env, String};

use crate::{RwaToken, RwaTokenClient};

/// Stellar convention, and what the tokeshare sale contract's `SCALE` assumes.
const DECIMALS: u32 = 7;
/// One whole share in base units.
const SHARE: i128 = 10_000_000;
/// The QUAD asset: 100 shares.
const TOTAL_SHARES: i128 = 100;
const CAP: i128 = TOTAL_SHARES * SHARE;

// Contract errors surface as `Error(Contract, #<code>)`, which is what the
// `should_panic` assertions below match on:
//   100 InsufficientBalance   106 ExceededCap      113 UserNotAllowed
//   114 UserBlocked           (FungibleTokenError)
//   302 AddressFrozen         303 InsufficientFreeTokens   (RWAError)
//  1000 EnforcedPause         (PausableError)
//  2000 Unauthorized          (AccessControlError)

struct Setup<'a> {
    env: Env,
    token: RwaTokenClient<'a>,
    admin: Address,
    minter: Address,
    /// Holds the whole supply, allowlisted.
    distributor: Address,
    /// Allowlisted counterparty.
    investor: Address,
    /// Deliberately never allowlisted.
    outsider: Address,
}

/// Deploys the token, allowlists `distributor` + `investor`, and mints the full
/// cap to the distributor — the state the deploy pipeline leaves behind.
fn setup() -> Setup<'static> {
    let env = Env::default();
    env.mock_all_auths();

    let admin = Address::generate(&env);
    let minter = Address::generate(&env);
    let distributor = Address::generate(&env);
    let investor = Address::generate(&env);
    let outsider = Address::generate(&env);

    let id = env.register(
        RwaToken,
        (
            admin.clone(),
            minter.clone(),
            String::from_str(&env, "Tokeshare forwill001"),
            String::from_str(&env, "TFW_001"),
            DECIMALS,
            CAP,
        ),
    );
    let token = RwaTokenClient::new(&env, &id);

    token.allow_user(&distributor, &admin);
    token.allow_user(&investor, &admin);
    token.mint(&distributor, &CAP, &minter);

    Setup { env, token, admin, minter, distributor, investor, outsider }
}

// ################## METADATA & CAP ##################

#[test]
fn constructor_sets_metadata_cap_and_roles() {
    let s = setup();

    assert_eq!(s.token.name(), String::from_str(&s.env, "Tokeshare forwill001"));
    assert_eq!(s.token.symbol(), String::from_str(&s.env, "TFW_001"));
    assert_eq!(s.token.decimals(), DECIMALS);
    assert_eq!(s.token.cap(), CAP);
    assert_eq!(s.token.admin(), Some(s.admin.clone()));
}

// ################## ISSUANCE ##################

#[test]
fn mint_up_to_cap() {
    let s = setup();

    assert_eq!(s.token.balance(&s.distributor), CAP);
    assert_eq!(s.token.total_supply(), CAP);
}

#[test]
#[should_panic(expected = "Error(Contract, #106)")]
fn mint_beyond_cap_rejected() {
    let s = setup();

    // The cap is already fully minted, so even one base unit more must fail.
    s.token.mint(&s.distributor, &1, &s.minter);
}

#[test]
#[should_panic(expected = "Error(Contract, #113)")]
fn mint_to_non_allowlisted_rejected() {
    let s = setup();

    // Burn first so the cap is not what stops us — the allowlist must be.
    s.token.burn(&s.distributor, &SHARE);
    s.token.mint(&s.outsider, &SHARE, &s.minter);
}

#[test]
#[should_panic(expected = "Error(Contract, #2000)")]
fn non_minter_mint_rejected() {
    let s = setup();

    s.token.burn(&s.distributor, &SHARE);
    // `admin` holds the admin role but not the minter role.
    s.token.mint(&s.distributor, &SHARE, &s.admin);
}

// ################## TRANSFERS & ALLOWLIST ##################

#[test]
fn transfer_between_allowlisted_succeeds() {
    let s = setup();

    s.token.transfer(&s.distributor, &s.investor, &(10 * SHARE));

    assert_eq!(s.token.balance(&s.investor), 10 * SHARE);
    assert_eq!(s.token.balance(&s.distributor), CAP - 10 * SHARE);
}

#[test]
#[should_panic(expected = "Error(Contract, #113)")]
fn transfer_to_non_allowlisted_rejected() {
    let s = setup();

    s.token.transfer(&s.distributor, &s.outsider, &SHARE);
}

#[test]
#[should_panic(expected = "Error(Contract, #113)")]
fn transfer_from_non_allowlisted_rejected() {
    let s = setup();

    // Fund the investor, then drop them from the allowlist: they can no longer
    // move what they hold.
    s.token.transfer(&s.distributor, &s.investor, &SHARE);
    s.token.disallow_user(&s.investor, &s.admin);

    s.token.transfer(&s.investor, &s.distributor, &SHARE);
}

#[test]
fn allow_then_disallow_flips_the_status() {
    let s = setup();

    assert!(s.token.allowed(&s.investor));
    assert!(!s.token.allowed(&s.outsider));

    s.token.disallow_user(&s.investor, &s.admin);
    assert!(!s.token.allowed(&s.investor));
}

// ################## BLOCKLIST ##################

#[test]
#[should_panic(expected = "Error(Contract, #114)")]
fn transfer_to_blocked_rejected() {
    let s = setup();

    // Allowlisted *and* blocked: the block must win.
    s.token.block_user(&s.investor, &s.admin);
    s.token.transfer(&s.distributor, &s.investor, &SHARE);
}

#[test]
#[should_panic(expected = "Error(Contract, #114)")]
fn transfer_from_blocked_rejected() {
    let s = setup();

    s.token.transfer(&s.distributor, &s.investor, &SHARE);
    s.token.block_user(&s.investor, &s.admin);

    s.token.transfer(&s.investor, &s.distributor, &SHARE);
}

#[test]
fn unblock_restores_transfers() {
    let s = setup();

    s.token.block_user(&s.investor, &s.admin);
    assert!(s.token.blocked(&s.investor));

    s.token.unblock_user(&s.investor, &s.admin);
    assert!(!s.token.blocked(&s.investor));

    s.token.transfer(&s.distributor, &s.investor, &SHARE);
    assert_eq!(s.token.balance(&s.investor), SHARE);
}

// ################## BURN ##################

#[test]
fn burn_reduces_balance_and_supply() {
    let s = setup();

    s.token.burn(&s.distributor, &(5 * SHARE));

    assert_eq!(s.token.balance(&s.distributor), CAP - 5 * SHARE);
    assert_eq!(s.token.total_supply(), CAP - 5 * SHARE);
    // Burning frees room under the cap again.
    s.token.mint(&s.distributor, &(5 * SHARE), &s.minter);
    assert_eq!(s.token.total_supply(), CAP);
}

#[test]
#[should_panic(expected = "Error(Contract, #100)")]
fn burn_beyond_balance_rejected() {
    let s = setup();

    s.token.transfer(&s.distributor, &s.investor, &SHARE);
    // InsufficientBalance = 100.
    s.token.burn(&s.investor, &(2 * SHARE));
}

// ################## PAUSE ##################

#[test]
#[should_panic(expected = "Error(Contract, #1000)")]
fn pause_halts_transfers() {
    let s = setup();

    s.token.pause(&s.admin);
    assert!(s.token.paused());

    s.token.transfer(&s.distributor, &s.investor, &SHARE);
}

#[test]
fn unpause_resumes_transfers() {
    let s = setup();

    s.token.pause(&s.admin);
    s.token.unpause(&s.admin);
    assert!(!s.token.paused());

    s.token.transfer(&s.distributor, &s.investor, &SHARE);
    assert_eq!(s.token.balance(&s.investor), SHARE);
}

// ################## FREEZE ##################

#[test]
#[should_panic(expected = "Error(Contract, #302)")]
fn frozen_address_cannot_send() {
    let s = setup();

    s.token.transfer(&s.distributor, &s.investor, &(2 * SHARE));
    s.token.set_address_frozen(&s.investor, &true, &s.admin);
    assert!(s.token.is_frozen(&s.investor));

    s.token.transfer(&s.investor, &s.distributor, &SHARE);
}

#[test]
#[should_panic(expected = "Error(Contract, #302)")]
fn frozen_address_cannot_receive() {
    let s = setup();

    s.token.set_address_frozen(&s.investor, &true, &s.admin);
    s.token.transfer(&s.distributor, &s.investor, &SHARE);
}

#[test]
fn unfreeze_restores_transfers() {
    let s = setup();

    s.token.set_address_frozen(&s.investor, &true, &s.admin);
    s.token.set_address_frozen(&s.investor, &false, &s.admin);

    s.token.transfer(&s.distributor, &s.investor, &SHARE);
    assert_eq!(s.token.balance(&s.investor), SHARE);
}

#[test]
fn partial_freeze_leaves_the_free_portion_transferable() {
    let s = setup();

    s.token.transfer(&s.distributor, &s.investor, &(10 * SHARE));
    s.token.freeze_partial_tokens(&s.investor, &(7 * SHARE), &s.admin);

    assert_eq!(s.token.frozen_tokens(&s.investor), 7 * SHARE);
    assert_eq!(s.token.free_tokens(&s.investor), 3 * SHARE);

    // The unfrozen 3 shares still move.
    s.token.transfer(&s.investor, &s.distributor, &(3 * SHARE));
    assert_eq!(s.token.balance(&s.investor), 7 * SHARE);
}

#[test]
#[should_panic(expected = "Error(Contract, #303)")]
fn partial_freeze_blocks_the_frozen_portion() {
    let s = setup();

    s.token.transfer(&s.distributor, &s.investor, &(10 * SHARE));
    s.token.freeze_partial_tokens(&s.investor, &(7 * SHARE), &s.admin);

    // 4 > the 3 free shares, even though the balance is 10.
    s.token.transfer(&s.investor, &s.distributor, &(4 * SHARE));
}

#[test]
fn unfreeze_partial_releases_the_reserve() {
    let s = setup();

    s.token.transfer(&s.distributor, &s.investor, &(10 * SHARE));
    s.token.freeze_partial_tokens(&s.investor, &(7 * SHARE), &s.admin);
    s.token.unfreeze_partial_tokens(&s.investor, &(7 * SHARE), &s.admin);

    assert_eq!(s.token.free_tokens(&s.investor), 10 * SHARE);
    s.token.transfer(&s.investor, &s.distributor, &(10 * SHARE));
    assert_eq!(s.token.balance(&s.investor), 0);
}

#[test]
#[should_panic(expected = "Error(Contract, #303)")]
fn partial_freeze_blocks_burning_the_frozen_portion() {
    let s = setup();

    s.token.transfer(&s.distributor, &s.investor, &(10 * SHARE));
    s.token.freeze_partial_tokens(&s.investor, &(7 * SHARE), &s.admin);

    s.token.burn(&s.investor, &(4 * SHARE));
}

// ################## ROLES ##################

#[test]
#[should_panic(expected = "Error(Contract, #2000)")]
fn non_admin_allow_rejected() {
    let s = setup();

    s.token.allow_user(&s.outsider, &s.investor);
}

#[test]
#[should_panic(expected = "Error(Contract, #2000)")]
fn non_admin_block_rejected() {
    let s = setup();

    s.token.block_user(&s.distributor, &s.investor);
}

#[test]
#[should_panic(expected = "Error(Contract, #2000)")]
fn non_admin_pause_rejected() {
    let s = setup();

    // The minter role does not carry the admin role.
    s.token.pause(&s.minter);
}

#[test]
#[should_panic(expected = "Error(Contract, #2000)")]
fn non_admin_freeze_rejected() {
    let s = setup();

    s.token.set_address_frozen(&s.distributor, &true, &s.investor);
}

// ################## SEP-41 INTEROP ##################

/// The tokeshare sale contract talks to this token through the generic
/// `soroban_sdk::token::TokenClient`, not through `RwaTokenClient`. That client
/// passes a plain `Address` where our `transfer` declares a `MuxedAddress`, so
/// this asserts the two are wire-compatible — if they were not, the whole
/// cross-repo handshake would break at the first sale.
#[test]
fn generic_sep41_client_can_move_tokens() {
    let s = setup();
    let sep41 = soroban_sdk::token::TokenClient::new(&s.env, &s.token.address);

    assert_eq!(sep41.balance(&s.distributor), CAP);
    assert_eq!(sep41.decimals(), DECIMALS);

    sep41.transfer(&s.distributor, &s.investor, &(4 * SHARE));
    assert_eq!(sep41.balance(&s.investor), 4 * SHARE);

    sep41.burn(&s.investor, &SHARE);
    assert_eq!(sep41.balance(&s.investor), 3 * SHARE);
}

/// And the compliance gate still applies when the caller is the generic client:
/// a sale contract cannot push shares to a buyer who is not allowlisted.
#[test]
#[should_panic(expected = "Error(Contract, #113)")]
fn generic_sep41_client_still_hits_the_allowlist() {
    let s = setup();
    let sep41 = soroban_sdk::token::TokenClient::new(&s.env, &s.token.address);

    sep41.transfer(&s.distributor, &s.outsider, &SHARE);
}
