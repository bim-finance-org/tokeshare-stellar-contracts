#![cfg(test)]

use super::*;
use soroban_sdk::{testutils::Address as _, token, Address, Env};

const ONE: i128 = 10_000_000; // one whole unit (7 decimals)
const FEE_BPS: u32 = 500; // 5%

struct Setup<'a> {
    _env: Env, // kept alive so the token/contract clients stay valid
    admin: Address,
    treasury: Address,
    buyer: Address,
    sale_id: Address,
    sale: SaleContractClient<'a>,
    pay: token::TokenClient<'a>,
    tres: token::TokenClient<'a>,
}

/// Deploys the payment-asset + share SACs and the sale contract, funds the
/// buyer with the payment asset and the contract with shares.
///
/// `auto_allow` is off here: a plain SAC has no allowlist to call. The
/// allowlist path is covered separately, against a mock RWA token.
fn setup_with(
    price: i128,
    buyback_price: i128,
    buyer_pay: i128,
    contract_tres: i128,
) -> Setup<'static> {
    let env = Env::default();
    env.mock_all_auths();

    let admin = Address::generate(&env);
    let treasury = Address::generate(&env);
    let buyer = Address::generate(&env);

    let pay_issuer = Address::generate(&env);
    let pay_sac = env.register_stellar_asset_contract_v2(pay_issuer);
    let pay = token::TokenClient::new(&env, &pay_sac.address());
    token::StellarAssetClient::new(&env, &pay_sac.address()).mint(&buyer, &buyer_pay);

    let tres_issuer = Address::generate(&env);
    let tres_sac = env.register_stellar_asset_contract_v2(tres_issuer);
    let tres = token::TokenClient::new(&env, &tres_sac.address());

    let sale_id = env.register(
        SaleContract,
        (
            admin.clone(),
            tres_sac.address(),
            pay_sac.address(),
            treasury.clone(),
            price,
            buyback_price,
            FEE_BPS,
            false,
        ),
    );
    let sale = SaleContractClient::new(&env, &sale_id);

    token::StellarAssetClient::new(&env, &tres_sac.address()).mint(&sale_id, &contract_tres);

    Setup { _env: env, admin, treasury, buyer, sale_id, sale, pay, tres }
}

/// Buyback open at the same price as the sale.
fn setup(price: i128, buyer_pay: i128, contract_tres: i128) -> Setup<'static> {
    setup_with(price, price, buyer_pay, contract_tres)
}

// ################## BUY ##################

#[test]
fn buy_keeps_payment_in_the_contract() {
    // 1 share = 50 USDC, buyer has 1000 USDC, contract holds 100 shares.
    let s = setup(50 * ONE, 1000 * ONE, 100 * ONE);

    let cost = s.sale.buy(&s.buyer, &(2 * ONE)); // 2 shares => 100 USDC

    assert_eq!(cost, 100 * ONE);
    assert_eq!(s.tres.balance(&s.buyer), 2 * ONE);
    assert_eq!(s.tres.balance(&s.sale_id), 98 * ONE);
    assert_eq!(s.pay.balance(&s.buyer), 900 * ONE);
    // The proceeds stay here — this is the buyback float, not the treasury's.
    assert_eq!(s.pay.balance(&s.sale_id), 100 * ONE);
    assert_eq!(s.pay.balance(&s.treasury), 0);
}

#[test]
fn quote_rounds_up() {
    // price 3 stroops per whole share; buying 1 base unit costs ceil(3/1e7) = 1.
    let s = setup(3, 1000 * ONE, 100 * ONE);
    assert_eq!(s.sale.quote(&1), 1);
    assert_eq!(s.sale.quote(&ONE), 3);
}

#[test]
fn available_reflects_inventory() {
    let s = setup(50 * ONE, 1000 * ONE, 100 * ONE);
    assert_eq!(s.sale.available(), 100 * ONE);
    s.sale.buy(&s.buyer, &(10 * ONE));
    assert_eq!(s.sale.available(), 90 * ONE);
}

#[test]
fn set_price_changes_quote() {
    let s = setup(50 * ONE, 1000 * ONE, 100 * ONE);
    s.sale.set_price(&(60 * ONE));
    assert_eq!(s.sale.price(), 60 * ONE);
    assert_eq!(s.sale.quote(&ONE), 60 * ONE);
}

#[test]
fn buy_rejects_non_positive_amount() {
    let s = setup(50 * ONE, 1000 * ONE, 100 * ONE);
    assert_eq!(s.sale.try_buy(&s.buyer, &0).err().unwrap().unwrap(), Error::InvalidAmount.into());
}

#[test]
fn buy_rejects_when_inventory_too_low() {
    let s = setup(50 * ONE, 10_000 * ONE, ONE); // only 1 share in contract
    assert_eq!(
        s.sale.try_buy(&s.buyer, &(2 * ONE)).err().unwrap().unwrap(),
        Error::InsufficientInventory.into(),
    );
}

// ################## SELL / BUYBACK ##################

#[test]
fn sell_returns_shares_and_pays_net_of_fee() {
    let s = setup(50 * ONE, 1000 * ONE, 100 * ONE);
    s.sale.buy(&s.buyer, &(4 * ONE)); // 200 USDC into the contract

    let net = s.sale.sell(&s.buyer, &(2 * ONE)); // gross 100, fee 5, net 95

    assert_eq!(net, 95 * ONE);
    assert_eq!(s.tres.balance(&s.buyer), 2 * ONE);
    // Shares are back in inventory and sellable again.
    assert_eq!(s.sale.available(), 98 * ONE);
    assert_eq!(s.pay.balance(&s.buyer), 800 * ONE + 95 * ONE);
    assert_eq!(s.pay.balance(&s.treasury), 5 * ONE); // the fee, and only the fee
    assert_eq!(s.pay.balance(&s.sale_id), 100 * ONE); // 200 - 95 - 5
}

#[test]
fn quote_sell_matches_what_sell_pays() {
    let s = setup(50 * ONE, 1000 * ONE, 100 * ONE);
    s.sale.buy(&s.buyer, &(4 * ONE));

    let quoted = s.sale.quote_sell(&(2 * ONE));
    let paid = s.sale.sell(&s.buyer, &(2 * ONE));

    assert_eq!(quoted, 95 * ONE);
    assert_eq!(quoted, paid);
}

#[test]
fn sell_rejected_when_buyback_closed() {
    // buyback_price = 0 -> window closed
    let s = setup_with(50 * ONE, 0, 1000 * ONE, 100 * ONE);
    s.sale.buy(&s.buyer, &(4 * ONE));

    assert_eq!(
        s.sale.try_sell(&s.buyer, &ONE).err().unwrap().unwrap(),
        Error::BuybackClosed.into(),
    );
    assert_eq!(s.sale.buyback_available(), 0);
}

#[test]
fn sell_rejected_when_underfunded() {
    let s = setup(50 * ONE, 1000 * ONE, 100 * ONE);
    s.sale.buy(&s.buyer, &(4 * ONE)); // 200 USDC into the contract
                                      // The admin takes the proceeds out, leaving the window dry.
    s.sale.withdraw_pay(&s.admin, &(200 * ONE));

    assert_eq!(s.sale.pay_balance(), 0);
    assert_eq!(
        s.sale.try_sell(&s.buyer, &ONE).err().unwrap().unwrap(),
        Error::InsufficientBuybackFunds.into(),
    );
    // The failed attempt costs the seller nothing.
    assert_eq!(s.tres.balance(&s.buyer), 4 * ONE);
}

#[test]
fn buyback_available_tracks_the_float() {
    let s = setup(50 * ONE, 1000 * ONE, 100 * ONE);
    assert_eq!(s.sale.buyback_available(), 0); // no float yet

    // 200 USDC in, at 50 per share, covers exactly 4 shares.
    s.sale.buy(&s.buyer, &(4 * ONE));
    assert_eq!(s.sale.buyback_available(), 4 * ONE);

    s.sale.withdraw_pay(&s.admin, &(100 * ONE));
    assert_eq!(s.sale.buyback_available(), 2 * ONE);
}

#[test]
fn sell_rejects_non_positive_amount() {
    let s = setup(50 * ONE, 1000 * ONE, 100 * ONE);
    assert_eq!(s.sale.try_sell(&s.buyer, &0).err().unwrap().unwrap(), Error::InvalidAmount.into());
}

#[test]
fn buyback_price_can_differ_from_the_sale_price() {
    // Sold at 50, bought back at 40: the seller takes the discount, then the fee.
    let s = setup_with(50 * ONE, 40 * ONE, 1000 * ONE, 100 * ONE);
    s.sale.buy(&s.buyer, &(4 * ONE));

    let net = s.sale.sell(&s.buyer, &(2 * ONE)); // gross 80, fee 4, net 76
    assert_eq!(net, 76 * ONE);
    assert_eq!(s.pay.balance(&s.treasury), 4 * ONE);
}

#[test]
fn closing_and_reopening_the_window() {
    let s = setup(50 * ONE, 1000 * ONE, 100 * ONE);
    s.sale.buy(&s.buyer, &(4 * ONE));

    s.sale.set_buyback_price(&0);
    assert_eq!(s.sale.buyback_price(), 0);
    assert!(s.sale.try_sell(&s.buyer, &ONE).is_err());

    s.sale.set_buyback_price(&(50 * ONE));
    assert_eq!(s.sale.sell(&s.buyer, &ONE), 475 * ONE / 10); // 50 - 5% = 47.5
}

// ################## FEES ##################

#[test]
fn fee_is_configurable_and_capped() {
    let s = setup(50 * ONE, 1000 * ONE, 100 * ONE);
    assert_eq!(s.sale.fee_bps(), FEE_BPS);

    s.sale.set_fee_bps(&0);
    assert_eq!(s.sale.quote_sell(&ONE), 50 * ONE); // no fee -> full price

    assert_eq!(
        s.sale.try_set_fee_bps(&(MAX_FEE_BPS + 1)).err().unwrap().unwrap(),
        Error::InvalidFee.into(),
    );
}

#[test]
fn rounding_favours_the_contract() {
    // 3 stroops per whole share: selling 1 base unit grosses floor(3/1e7) = 0,
    // so the seller gets nothing rather than the contract paying a stroop it
    // did not owe.
    let s = setup(3, 1000 * ONE, 100 * ONE);
    assert_eq!(s.sale.quote_sell(&1), 0);

    // A gross of 1 stroop with a 5% fee rounds the fee up to 1, leaving 0 net.
    let s2 = setup(10_000_000 / 5, 1000 * ONE, 100 * ONE); // 0.2 stroop/unit
    assert_eq!(s2.sale.quote_sell(&5), 0);
}

// ################## ADMIN ##################

#[test]
fn withdraw_returns_unsold_tres_to_admin() {
    let s = setup(50 * ONE, 1000 * ONE, 100 * ONE);
    s.sale.withdraw_tres(&s.admin, &(40 * ONE));
    assert_eq!(s.tres.balance(&s.admin), 40 * ONE);
    assert_eq!(s.sale.available(), 60 * ONE);
}

#[test]
fn withdraw_pay_moves_proceeds_out() {
    let s = setup(50 * ONE, 1000 * ONE, 100 * ONE);
    s.sale.buy(&s.buyer, &(4 * ONE));

    s.sale.withdraw_pay(&s.admin, &(150 * ONE));
    assert_eq!(s.pay.balance(&s.admin), 150 * ONE);
    assert_eq!(s.sale.pay_balance(), 50 * ONE);
}

#[test]
#[should_panic]
fn constructor_rejects_non_positive_price() {
    let env = Env::default();
    let admin = Address::generate(&env);
    let a = Address::generate(&env);
    let b = Address::generate(&env);
    let t = Address::generate(&env);
    env.register(SaleContract, (admin, a, b, t, 0i128, 0i128, FEE_BPS, false));
}

#[test]
#[should_panic]
fn constructor_rejects_excessive_fee() {
    let env = Env::default();
    let admin = Address::generate(&env);
    let a = Address::generate(&env);
    let b = Address::generate(&env);
    let t = Address::generate(&env);
    env.register(SaleContract, (admin, a, b, t, ONE, ONE, MAX_FEE_BPS + 1, false));
}

// ################## AUTO-ALLOWLIST ##################
//
// The riskiest new behaviour: a cross-contract call where the sale acts as the
// token's operator. Exercised against a mock exposing just the surface `buy`
// touches — the real token's own allowlist rules are tested in its repo.

mod mock_rwa_token {
    use soroban_sdk::{contract, contractimpl, contracttype, Address, Env};

    #[contracttype]
    pub enum Key {
        Balance(Address),
        Allowed(Address),
    }

    #[contract]
    pub struct MockRwaToken;

    #[contractimpl]
    impl MockRwaToken {
        pub fn mint(env: Env, to: Address, amount: i128) {
            let prev = Self::balance(env.clone(), to.clone());
            env.storage().persistent().set(&Key::Balance(to), &(prev + amount));
        }

        pub fn balance(env: Env, id: Address) -> i128 {
            env.storage().persistent().get(&Key::Balance(id)).unwrap_or(0)
        }

        pub fn allowed(env: Env, account: Address) -> bool {
            env.storage().persistent().get(&Key::Allowed(account)).unwrap_or(false)
        }

        pub fn allow_user(env: Env, user: Address, operator: Address) {
            operator.require_auth();
            env.storage().persistent().set(&Key::Allowed(user), &true);
        }

        pub fn transfer(env: Env, from: Address, to: Address, amount: i128) {
            from.require_auth();
            // The point of the mock: refuse anyone not on the list, like the
            // real token does.
            assert!(Self::allowed(env.clone(), to.clone()), "recipient not allowed");
            let from_bal = Self::balance(env.clone(), from.clone());
            assert!(from_bal >= amount, "insufficient balance");
            env.storage().persistent().set(&Key::Balance(from), &(from_bal - amount));
            Self::mint(env, to, amount);
        }
    }
}
use mock_rwa_token::{MockRwaToken, MockRwaTokenClient};

#[test]
fn buy_allowlists_the_buyer_when_auto_allow_is_on() {
    let env = Env::default();
    env.mock_all_auths();

    let admin = Address::generate(&env);
    let treasury = Address::generate(&env);
    let buyer = Address::generate(&env);

    let pay_issuer = Address::generate(&env);
    let pay_sac = env.register_stellar_asset_contract_v2(pay_issuer);
    token::StellarAssetClient::new(&env, &pay_sac.address()).mint(&buyer, &(1000 * ONE));

    let token_id = env.register(MockRwaToken, ());
    let rwa = MockRwaTokenClient::new(&env, &token_id);

    let sale_id = env.register(
        SaleContract,
        (
            admin,
            token_id.clone(),
            pay_sac.address(),
            treasury,
            50 * ONE,
            50 * ONE,
            FEE_BPS,
            true, // auto_allow
        ),
    );
    let sale = SaleContractClient::new(&env, &sale_id);

    // The sale contract must be able to hold shares itself.
    rwa.allow_user(&sale_id, &sale_id);
    rwa.mint(&sale_id, &(100 * ONE));

    assert!(!rwa.allowed(&buyer), "buyer starts off the list");

    sale.buy(&buyer, &(2 * ONE));

    assert!(rwa.allowed(&buyer), "buy must put the buyer on the allowlist");
    assert_eq!(rwa.balance(&buyer), 2 * ONE);
}
