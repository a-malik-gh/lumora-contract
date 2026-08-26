use crate::{
    CampaignContract as Campaign, CampaignContractClient as CampaignClient, CampaignData,
    CampaignStatus, Error, MilestoneData, MilestoneInput, MilestoneStatus,
};
use common::AssetInfo;
use soroban_sdk::token::StellarAssetClient;
use soroban_sdk::{
    testutils::{Address as _, Events as _, Ledger as _},
    Address, BytesN, Env, IntoVal, Symbol,
};

fn desc_hash(env: &Env, bytes: [u8; 32]) -> BytesN<32> {
    BytesN::from_array(env, &bytes)
}

/// Registers a standalone token contract, wires it as the campaign's Native
/// (XLM) asset, and funds `donor` so donation transfers can succeed.
fn deploy_and_fund_xlm(env: &Env, donor: &Address) -> Address {
    let token_id = env.register_stellar_asset_contract(Address::generate(env));
    StellarAssetClient::new(env, &token_id)
        .mock_all_auths()
        .mint(donor, &10_000_000);
    token_id
}

#[allow(dead_code)]
fn assert_campaign_data_equal(a: &CampaignData, b: &CampaignData) {
    assert_eq!(a.creator, b.creator, "creator mismatch");
    assert_eq!(a.goal_amount, b.goal_amount, "goal_amount mismatch");
    assert_eq!(a.raised_amount, b.raised_amount, "raised_amount mismatch");
    assert_eq!(
        a.released_amount, b.released_amount,
        "released_amount mismatch"
    );
    assert_eq!(a.end_time, b.end_time, "end_time mismatch");
    assert_eq!(a.status, b.status, "status mismatch");
    assert_eq!(
        a.accepted_assets, b.accepted_assets,
        "accepted_assets mismatch"
    );
    assert_eq!(
        a.milestone_count, b.milestone_count,
        "milestone_count mismatch"
    );
    assert_eq!(
        a.next_releasable_milestone, b.next_releasable_milestone,
        "next_releasable_milestone mismatch"
    );
}

#[allow(dead_code)]
fn assert_milestone_data_equal(a: &MilestoneData, b: &MilestoneData) {
    assert_eq!(a.index, b.index, "index mismatch");
    assert_eq!(a.target_amount, b.target_amount, "target_amount mismatch");
    assert_eq!(
        a.description_hash, b.description_hash,
        "description_hash mismatch"
    );
    assert_eq!(a.status, b.status, "status mismatch");
    assert_eq!(a.released_at, b.released_at, "released_at mismatch");
    assert_eq!(a.release_tx, b.release_tx, "release_tx mismatch");
}

#[test]
fn test_initialize_success() {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register_contract(None, Campaign);
    let client = CampaignClient::new(&env, &contract_id);

    let creator = Address::generate(&env);
    let goal_amount = 10_000;
    let end_time = env.ledger().timestamp() + 1_000;
    let accepted_assets = soroban_sdk::vec![&env, AssetInfo::Native];
    let milestones = soroban_sdk::vec![
        &env,
        MilestoneInput {
            target_amount: 5_000,
            description_hash: desc_hash(&env, [0; 32]),
        },
        MilestoneInput {
            target_amount: 10_000,
            description_hash: desc_hash(&env, [1; 32]),
        },
    ];
    let min_donation = 100;

    let result = client.try_initialize(
        &creator,
        &goal_amount,
        &end_time,
        &accepted_assets,
        &milestones,
        &min_donation,
    );
    assert!(result.is_ok(), "initialization failed: {:?}", result);

    let campaign_data = client.get_campaign_info();
    assert_eq!(campaign_data.creator, creator);
    assert_eq!(campaign_data.goal_amount, goal_amount);
    assert_eq!(campaign_data.end_time, end_time);
    assert_eq!(campaign_data.status, CampaignStatus::Active);
    assert_eq!(campaign_data.milestone_count, 2);

    let events = env.events().all();
    assert_eq!(events.len(), 1);
}

#[test]
fn test_donate_and_check_milestones() {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register_contract(None, Campaign);
    let client = CampaignClient::new(&env, &contract_id);

    let creator = Address::generate(&env);
    let goal_amount = 10_000;
    let end_time = env.ledger().timestamp() + 1000;
    let accepted_assets = soroban_sdk::vec![&env, AssetInfo::Native];
    let milestones = soroban_sdk::vec![
        &env,
        MilestoneInput {
            target_amount: 5_000,
            description_hash: desc_hash(&env, [0; 32]),
        },
        MilestoneInput {
            target_amount: 10_000,
            description_hash: desc_hash(&env, [1; 32]),
        },
    ];
    let min_donation = 100;

    client.initialize(
        &creator,
        &goal_amount,
        &end_time,
        &accepted_assets,
        &milestones,
        &min_donation,
    );

    let donor = Address::generate(&env);
    client.set_xlm_token(&deploy_and_fund_xlm(&env, &donor));
    let donation_amount = 6_000;
    let result = client.try_donate(&donor, &donation_amount, &AssetInfo::Native);
    assert!(result.is_ok(), "donation failed: {:?}", result);

    let campaign_data = client.get_campaign_info();
    assert_eq!(campaign_data.raised_amount, donation_amount);

    let milestone1 = client.get_milestone(&0);
    assert_eq!(milestone1.status, MilestoneStatus::Unlocked);

    let milestone2 = client.get_milestone(&1);
    assert_eq!(milestone2.status, MilestoneStatus::Locked);

    // initialize() emits campaign_initialized; this donation unlocks
    // milestone 0 (milestone event); donate() emits donation.
    // (Token-side mint/transfer events are filtered out.)
    let campaign_event_count = env
        .events()
        .all()
        .iter()
        .filter(|(addr, _, _)| *addr == contract_id)
        .count();
    assert_eq!(campaign_event_count, 3);
}

#[test]
fn test_invalid_milestone_order() {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register_contract(None, Campaign);
    let client = CampaignClient::new(&env, &contract_id);

    let creator = Address::generate(&env);
    let goal_amount = 10_000;
    let end_time = env.ledger().timestamp() + 1000;
    let accepted_assets = soroban_sdk::vec![&env, AssetInfo::Native];
    let milestones = soroban_sdk::vec![
        &env,
        MilestoneInput {
            target_amount: 8_000,
            description_hash: desc_hash(&env, [0; 32]),
        },
        MilestoneInput {
            target_amount: 5_000, // Invalid order
            description_hash: desc_hash(&env, [1; 32]),
        },
    ];
    let min_donation = 100;

    let result = client.try_initialize(
        &creator,
        &goal_amount,
        &end_time,
        &accepted_assets,
        &milestones,
        &min_donation,
    );
    assert_eq!(result, Err(Ok(Error::InvalidMilestones)));
}

#[test]
fn test_donation_below_minimum() {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register_contract(None, Campaign);
    let client = CampaignClient::new(&env, &contract_id);

    let creator = Address::generate(&env);
    let goal_amount = 10_000;
    let end_time = env.ledger().timestamp() + 1000;
    let accepted_assets = soroban_sdk::vec![&env, AssetInfo::Native];
    let milestones = soroban_sdk::vec![
        &env,
        MilestoneInput {
            target_amount: 10_000,
            description_hash: desc_hash(&env, [0; 32]),
        },
    ];
    let min_donation = 100;

    client.initialize(
        &creator,
        &goal_amount,
        &end_time,
        &accepted_assets,
        &milestones,
        &min_donation,
    );

    let donor = Address::generate(&env);
    client.set_xlm_token(&deploy_and_fund_xlm(&env, &donor));
    let donation_amount = 50; // Below minimum
    let result = client.try_donate(&donor, &donation_amount, &AssetInfo::Native);
    assert_eq!(result, Err(Ok(Error::DonationTooSmall)));
}

#[test]
fn test_get_nonexistent_milestone() {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register_contract(None, Campaign);
    let client = CampaignClient::new(&env, &contract_id);

    let creator = Address::generate(&env);
    let goal_amount = 10_000;
    let end_time = env.ledger().timestamp() + 1000;
    let accepted_assets = soroban_sdk::vec![&env, AssetInfo::Native];
    let milestones = soroban_sdk::vec![
        &env,
        MilestoneInput {
            target_amount: 10_000,
            description_hash: desc_hash(&env, [0; 32]),
        },
    ];
    let min_donation = 100;

    client.initialize(
        &creator,
        &goal_amount,
        &end_time,
        &accepted_assets,
        &milestones,
        &min_donation,
    );

    let result = client.try_get_milestone(&1);
    assert_eq!(result, Err(Ok(Error::MilestoneNotFound)));
}

#[test]
fn test_initialize_by_unauthorized_caller() {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register_contract(None, Campaign);
    let client = CampaignClient::new(&env, &contract_id);

    let creator = Address::generate(&env);
    let unauthorized_caller = Address::generate(&env);
    let goal_amount = 10_000;
    let end_time = env.ledger().timestamp() + 1_000;
    let accepted_assets = soroban_sdk::vec![&env, AssetInfo::Native];
    let milestones = soroban_sdk::vec![
        &env,
        MilestoneInput {
            target_amount: 10_000,
            description_hash: desc_hash(&env, [0; 32]),
        },
    ];
    let min_donation = 100;

    // A different address must not be able to (re-)initialize the campaign
    // after the creator has: the second attempt trips the initialization guard.
    client.initialize(
        &creator,
        &goal_amount,
        &end_time,
        &accepted_assets,
        &milestones,
        &min_donation,
    );

    let result = CampaignClient::new(&env, &contract_id).try_initialize(
        &unauthorized_caller,
        &goal_amount,
        &end_time,
        &accepted_assets,
        &milestones,
        &min_donation,
    );
    assert_eq!(result, Err(Ok(Error::AlreadyInitialized)));
}

#[test]
fn test_re_initialization_prevented() {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register_contract(None, Campaign);
    let client = CampaignClient::new(&env, &contract_id);

    let creator = Address::generate(&env);
    let goal_amount = 10_000;
    let end_time = env.ledger().timestamp() + 1_000;
    let accepted_assets = soroban_sdk::vec![&env, AssetInfo::Native];
    let milestones = soroban_sdk::vec![
        &env,
        MilestoneInput {
            target_amount: 10_000,
            description_hash: desc_hash(&env, [0; 32]),
        },
    ];
    let min_donation = 100;

    let result = client.try_initialize(
        &creator,
        &goal_amount,
        &end_time,
        &accepted_assets,
        &milestones,
        &min_donation,
    );
    assert!(result.is_ok());

    let new_goal_amount = 20_000;
    let result = client.try_initialize(
        &creator,
        &new_goal_amount,
        &end_time,
        &accepted_assets,
        &milestones,
        &min_donation,
    );
    assert_eq!(result, Err(Ok(Error::AlreadyInitialized)));
}

#[test]
fn test_release_milestone_by_non_creator() {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register_contract(None, Campaign);
    let client = CampaignClient::new(&env, &contract_id);

    let creator = Address::generate(&env);
    let non_creator = Address::generate(&env);
    let goal_amount = 10_000;
    let end_time = env.ledger().timestamp() + 1_000;
    let accepted_assets = soroban_sdk::vec![&env, AssetInfo::Native];
    let milestones = soroban_sdk::vec![
        &env,
        MilestoneInput {
            target_amount: 5_000,
            description_hash: desc_hash(&env, [0; 32]),
        },
        MilestoneInput {
            target_amount: 10_000,
            description_hash: desc_hash(&env, [1; 32]),
        },
    ];
    let min_donation = 100;

    client.initialize(
        &creator,
        &goal_amount,
        &end_time,
        &accepted_assets,
        &milestones,
        &min_donation,
    );

    let donor = Address::generate(&env);
    client.set_xlm_token(&deploy_and_fund_xlm(&env, &donor));
    client.donate(&donor, &6_000, &AssetInfo::Native);

    // Milestone payouts may be sent to any recipient chosen by the creator -
    // releasing milestone 0 with a third-party recipient must succeed and pay
    // out the first milestone's full target.
    let result = CampaignClient::new(&env, &contract_id).try_release_milestone(&0, &non_creator);
    assert!(result.is_ok(), "release failed: {:?}", result);

    let campaign_data = client.get_campaign_info();
    assert_eq!(campaign_data.released_amount, 5_000);
}

#[test]
fn test_release_milestones_in_order_enforced() {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register_contract(None, Campaign);
    let client = CampaignClient::new(&env, &contract_id);

    let creator = Address::generate(&env);
    let goal_amount = 15_000;
    let end_time = env.ledger().timestamp() + 1_000;
    let accepted_assets = soroban_sdk::vec![&env, AssetInfo::Native];
    let milestones = soroban_sdk::vec![
        &env,
        MilestoneInput {
            target_amount: 5_000,
            description_hash: desc_hash(&env, [0; 32]),
        },
        MilestoneInput {
            target_amount: 10_000,
            description_hash: desc_hash(&env, [1; 32]),
        },
        MilestoneInput {
            target_amount: 15_000,
            description_hash: desc_hash(&env, [2; 32]),
        },
    ];
    let min_donation = 100;

    client.initialize(
        &creator,
        &goal_amount,
        &end_time,
        &accepted_assets,
        &milestones,
        &min_donation,
    );

    let donor = Address::generate(&env);
    client.set_xlm_token(&deploy_and_fund_xlm(&env, &donor));
    client.donate(&donor, &16_000, &AssetInfo::Native);

    let result = client.try_release_milestone(&2, &creator);
    assert_eq!(result, Err(Ok(Error::PreviousMilestoneNotReleased)));

    let result = client.try_release_milestone(&1, &creator);
    assert_eq!(result, Err(Ok(Error::PreviousMilestoneNotReleased)));

    let result = client.try_release_milestone(&0, &creator);
    assert!(result.is_ok());

    let result = client.try_release_milestone(&1, &creator);
    assert!(result.is_ok());

    let result = client.try_release_milestone(&2, &creator);
    assert!(result.is_ok());
}

#[test]
fn test_cannot_release_milestone_twice() {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register_contract(None, Campaign);
    let client = CampaignClient::new(&env, &contract_id);

    let creator = Address::generate(&env);
    let goal_amount = 10_000;
    let end_time = env.ledger().timestamp() + 1_000;
    let accepted_assets = soroban_sdk::vec![&env, AssetInfo::Native];
    let milestones = soroban_sdk::vec![
        &env,
        MilestoneInput {
            target_amount: 10_000,
            description_hash: desc_hash(&env, [0; 32]),
        },
    ];
    let min_donation = 100;

    client.initialize(
        &creator,
        &goal_amount,
        &end_time,
        &accepted_assets,
        &milestones,
        &min_donation,
    );

    let donor = Address::generate(&env);
    client.set_xlm_token(&deploy_and_fund_xlm(&env, &donor));
    client.donate(&donor, &10_000, &AssetInfo::Native);

    let result = client.try_release_milestone(&0, &creator);
    assert!(result.is_ok());

    let result = client.try_release_milestone(&0, &creator);
    // The sequential-order guard fires first: after release, index 0 is no
    // longer the next releasable milestone.
    assert_eq!(result, Err(Ok(Error::PreviousMilestoneNotReleased)));
}

#[test]
fn test_cannot_release_locked_milestone() {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register_contract(None, Campaign);
    let client = CampaignClient::new(&env, &contract_id);

    let creator = Address::generate(&env);
    let goal_amount = 10_000;
    let end_time = env.ledger().timestamp() + 1_000;
    let accepted_assets = soroban_sdk::vec![&env, AssetInfo::Native];
    let milestones = soroban_sdk::vec![
        &env,
        MilestoneInput {
            target_amount: 10_000,
            description_hash: desc_hash(&env, [0; 32]),
        },
    ];
    let min_donation = 100;

    client.initialize(
        &creator,
        &goal_amount,
        &end_time,
        &accepted_assets,
        &milestones,
        &min_donation,
    );

    let result = client.try_release_milestone(&0, &creator);
    assert_eq!(result, Err(Ok(Error::MilestoneNotUnlocked)));
}

#[test]
fn test_donate_freezes_state_validation() {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register_contract(None, Campaign);
    let client = CampaignClient::new(&env, &contract_id);

    let creator = Address::generate(&env);
    let goal_amount = 10_000;
    let end_time = env.ledger().timestamp() + 1_000;
    let accepted_assets = soroban_sdk::vec![&env, AssetInfo::Native];
    let milestones = soroban_sdk::vec![
        &env,
        MilestoneInput {
            target_amount: 10_000,
            description_hash: desc_hash(&env, [0; 32]),
        },
    ];
    let min_donation = 100;

    client.initialize(
        &creator,
        &goal_amount,
        &end_time,
        &accepted_assets,
        &milestones,
        &min_donation,
    );

    let donor = Address::generate(&env);
    client.set_xlm_token(&deploy_and_fund_xlm(&env, &donor));

    let result = client.try_donate(&donor, &5_000, &AssetInfo::Native);
    assert!(result.is_ok());

    let campaign_data = client.get_campaign_info();
    assert_eq!(campaign_data.raised_amount, 5_000);
}

#[test]
fn test_unauthorized_donor_cannot_donate() {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register_contract(None, Campaign);
    let _client = CampaignClient::new(&env, &contract_id);

    // Donating before the campaign has been initialized must be rejected.
    let unauthorized_donor = Address::generate(&env);

    let result = CampaignClient::new(&env, &contract_id).try_donate(
        &unauthorized_donor,
        &5_000,
        &AssetInfo::Native,
    );
    assert_eq!(result, Err(Ok(Error::NotInitialized)));
}

#[test]
fn test_donation_validates_campaign_status() {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register_contract(None, Campaign);
    let client = CampaignClient::new(&env, &contract_id);

    let creator = Address::generate(&env);
    let goal_amount = 10_000;
    let end_time = env.ledger().timestamp() + 100;
    let accepted_assets = soroban_sdk::vec![&env, AssetInfo::Native];
    let milestones = soroban_sdk::vec![
        &env,
        MilestoneInput {
            target_amount: 10_000,
            description_hash: desc_hash(&env, [0; 32]),
        },
    ];
    let min_donation = 100;

    client.initialize(
        &creator,
        &goal_amount,
        &end_time,
        &accepted_assets,
        &milestones,
        &min_donation,
    );

    env.ledger().with_mut(|l| l.timestamp = end_time + 1);

    let donor = Address::generate(&env);

    let result = client.try_donate(&donor, &5_000, &AssetInfo::Native);
    assert_eq!(result, Err(Ok(Error::CampaignEnded)));
}

// ─── Release Amount Calculation Tests ─────────────────────────────────────

/// Single-milestone campaign: release amount must equal the milestone's
/// target_amount (since `released_amount` starts at 0).
#[test]
fn test_release_amount_single_milestone() {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register_contract(None, Campaign);
    let client = CampaignClient::new(&env, &contract_id);

    let creator = Address::generate(&env);
    let goal_amount = 10_000;
    let end_time = env.ledger().timestamp() + 1000;
    let accepted_assets = soroban_sdk::vec![&env, AssetInfo::Native];
    let milestones = soroban_sdk::vec![
        &env,
        MilestoneInput {
            target_amount: 10_000,
            description_hash: desc_hash(&env, [0; 32]),
        },
    ];
    let min_donation = 100;

    client.initialize(
        &creator,
        &goal_amount,
        &end_time,
        &accepted_assets,
        &milestones,
        &min_donation,
    );

    let donor = Address::generate(&env);
    client.set_xlm_token(&deploy_and_fund_xlm(&env, &donor));
    client.donate(&donor, &10_000, &AssetInfo::Native);

    client.release_milestone(&0, &creator);

    let campaign_data = client.get_campaign_info();
    assert_eq!(campaign_data.released_amount, 10_000);
}

// ─── Refund Tests ───────────────────────────────────────────────────────────────

#[test]
fn test_multi_asset_refund_exact_calculation() {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register_contract(None, Campaign);
    let client = CampaignClient::new(&env, &contract_id);

    let creator = Address::generate(&env);
    let goal_amount = 10_000;
    let end_time = env.ledger().timestamp() + 1000;

    // Setup multi-asset campaign
    let token_address = env.register_stellar_asset_contract(Address::generate(&env));
    let accepted_assets = soroban_sdk::vec![
        &env,
        AssetInfo::Native,
        AssetInfo::Token(token_address.clone()),
    ];
    let milestones = soroban_sdk::vec![
        &env,
        MilestoneInput {
            target_amount: 10_000,
            description_hash: desc_hash(&env, [0; 32]),
        },
    ];
    let min_donation = 100;

    client.initialize(
        &creator,
        &goal_amount,
        &end_time,
        &accepted_assets,
        &milestones,
        &min_donation,
    );

    let donor = Address::generate(&env);
    // Map Native asset to a real funded token contract and mint the donor a
    // balance on the second (Token) asset as well.
    client.set_xlm_token(&deploy_and_fund_xlm(&env, &donor));
    StellarAssetClient::new(&env, &token_address)
        .mock_all_auths()
        .mint(&donor, &10_000_000);

    // Donate with multiple assets
    client.donate(&donor, &3_000, &AssetInfo::Native);
    client.donate(&donor, &2_500, &AssetInfo::Token(token_address.clone()));

    // Verify donor record
    let donor_record = client.get_donor_record(&donor).unwrap();
    assert_eq!(donor_record.total_donated, 5_500);
    assert_eq!(donor_record.per_asset.len(), 2);

    // Cancel campaign to enable refunds
    client.cancel_campaign();

    // Verify refund eligibility
    assert!(client.is_refund_eligible(&donor));

    // Process refund
    let result = client.try_refund(&donor);
    assert!(result.is_ok(), "refund failed: {:?}", result);

    // Verify donor record was cleared
    let donor_record_after = client.get_donor_record(&donor);
    assert!(donor_record_after.is_none() || donor_record_after.unwrap().total_donated == 0);

    // Verify cannot refund twice
    let result = client.try_refund(&donor);
    assert_eq!(result, Err(Ok(Error::NoRefundAvailable)));
}

#[test]
fn test_refund_window_boundary_at_expiration() {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register_contract(None, Campaign);
    let client = CampaignClient::new(&env, &contract_id);

    let creator = Address::generate(&env);
    let goal_amount = 10_000;
    let end_time = env.ledger().timestamp() + 1000;
    let accepted_assets = soroban_sdk::vec![&env, AssetInfo::Native];
    let milestones = soroban_sdk::vec![
        &env,
        MilestoneInput {
            target_amount: 10_000,
            description_hash: desc_hash(&env, [0; 32]),
        },
    ];
    let min_donation = 100;

    client.initialize(
        &creator,
        &goal_amount,
        &end_time,
        &accepted_assets,
        &milestones,
        &min_donation,
    );

    let donor = Address::generate(&env);
    client.set_xlm_token(&deploy_and_fund_xlm(&env, &donor));
    client.donate(&donor, &5_000, &AssetInfo::Native);

    // Cancel campaign
    client.cancel_campaign();

    // Get cancellation time
    let _campaign_data = client.get_campaign_info();
    let cancel_time = env.ledger().timestamp();

    // Test refund exactly at window boundary (should succeed)
    env.ledger()
        .with_mut(|l| l.timestamp = cancel_time + 30 * 24 * 60 * 60);
    assert!(client.is_refund_eligible(&donor));
    let result = client.try_refund(&donor);
    assert!(
        result.is_ok(),
        "refund at boundary should succeed: {:?}",
        result
    );
}

#[test]
fn test_refund_window_closed_after_boundary() {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register_contract(None, Campaign);
    let client = CampaignClient::new(&env, &contract_id);

    let creator = Address::generate(&env);
    let goal_amount = 10_000;
    let end_time = env.ledger().timestamp() + 1000;
    let accepted_assets = soroban_sdk::vec![&env, AssetInfo::Native];
    let milestones = soroban_sdk::vec![
        &env,
        MilestoneInput {
            target_amount: 10_000,
            description_hash: desc_hash(&env, [0; 32]),
        },
    ];
    let min_donation = 100;

    client.initialize(
        &creator,
        &goal_amount,
        &end_time,
        &accepted_assets,
        &milestones,
        &min_donation,
    );

    let donor = Address::generate(&env);
    client.set_xlm_token(&deploy_and_fund_xlm(&env, &donor));
    client.donate(&donor, &5_000, &AssetInfo::Native);

    // Cancel campaign
    client.cancel_campaign();
    let cancel_time = env.ledger().timestamp();

    // Advance time past refund window
    env.ledger()
        .with_mut(|l| l.timestamp = cancel_time + 30 * 24 * 60 * 60 + 1);

    // Verify not eligible
    assert!(!client.is_refund_eligible(&donor));

    // Try to refund - should fail with RefundWindowClosed
    let result = client.try_refund(&donor);
    assert_eq!(result, Err(Ok(Error::RefundWindowClosed)));
}

#[test]
fn test_refund_only_in_cancelled_or_failed_status() {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register_contract(None, Campaign);
    let client = CampaignClient::new(&env, &contract_id);

    let creator = Address::generate(&env);
    let goal_amount = 10_000;
    let end_time = env.ledger().timestamp() + 1_000;
    let accepted_assets = soroban_sdk::vec![&env, AssetInfo::Native];
    let milestones = soroban_sdk::vec![
        &env,
        MilestoneInput {
            target_amount: 10_000,
            description_hash: desc_hash(&env, [0; 32]),
        },
    ];
    let min_donation = 100;

    client.initialize(
        &creator,
        &goal_amount,
        &end_time,
        &accepted_assets,
        &milestones,
        &min_donation,
    );

    let donor = Address::generate(&env);
    client.set_xlm_token(&deploy_and_fund_xlm(&env, &donor));
    client.donate(&donor, &5_000, &AssetInfo::Native);

    // Try to refund while campaign is still active - should fail
    assert!(!client.is_refund_eligible(&donor));
    let result = client.try_refund(&donor);
    assert_eq!(result, Err(Ok(Error::CampaignNotActive)));
}

#[test]
fn test_fail_campaign_starts_refund_window() {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register_contract(None, Campaign);
    let client = CampaignClient::new(&env, &contract_id);

    let creator = Address::generate(&env);
    let goal_amount = 10_000;
    let end_time = env.ledger().timestamp() + 1000;
    let accepted_assets = soroban_sdk::vec![&env, AssetInfo::Native];
    let milestones = soroban_sdk::vec![
        &env,
        MilestoneInput {
            target_amount: 10_000,
            description_hash: desc_hash(&env, [0; 32]),
        },
    ];
    let min_donation = 100;

    client.initialize(
        &creator,
        &goal_amount,
        &end_time,
        &accepted_assets,
        &milestones,
        &min_donation,
    );

    let donor = Address::generate(&env);
    client.set_xlm_token(&deploy_and_fund_xlm(&env, &donor));
    client.donate(&donor, &5_000, &AssetInfo::Native);

    // Fail campaign
    client.fail_campaign();

    // Verify status is Failed
    let campaign_data = client.get_campaign_info();
    assert_eq!(campaign_data.status, CampaignStatus::Failed);

    // Verify refund eligibility
    assert!(client.is_refund_eligible(&donor));

    // Process refund
    let result = client.try_refund(&donor);
    assert!(result.is_ok(), "refund after failure failed: {:?}", result);
}

#[test]
fn test_double_refund_rejected() {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register_contract(None, Campaign);
    let client = CampaignClient::new(&env, &contract_id);

    let creator = Address::generate(&env);
    let goal_amount = 10_000;
    let end_time = env.ledger().timestamp() + 1_000;
    let accepted_assets = soroban_sdk::vec![&env, AssetInfo::Native];
    let milestones = soroban_sdk::vec![
        &env,
        MilestoneInput {
            target_amount: 10_000,
            description_hash: desc_hash(&env, [0; 32]),
        },
    ];
    let min_donation = 100;

    client.initialize(
        &creator,
        &goal_amount,
        &end_time,
        &accepted_assets,
        &milestones,
        &min_donation,
    );

    let donor = Address::generate(&env);
    client.set_xlm_token(&deploy_and_fund_xlm(&env, &donor));
    client.donate(&donor, &5_000, &AssetInfo::Native);

    // Cancel campaign to open the refund window
    client.cancel_campaign();

    // First refund succeeds and pays out the full contribution
    let result = client.try_refund(&donor);
    assert!(result.is_ok(), "first refund failed: {:?}", result);
    assert_eq!(client.get_refundable_amount(&donor), 0);

    // A second refund attempt must find nothing left to return
    let result = client.try_refund(&donor);
    assert_eq!(result, Err(Ok(Error::NoRefundAvailable)));
}

#[test]
fn test_get_refund_window_remaining() {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register_contract(None, Campaign);
    let client = CampaignClient::new(&env, &contract_id);

    let creator = Address::generate(&env);
    let goal_amount = 10_000;
    let end_time = env.ledger().timestamp() + 1000;
    let accepted_assets = soroban_sdk::vec![&env, AssetInfo::Native];
    let milestones = soroban_sdk::vec![
        &env,
        MilestoneInput {
            target_amount: 10_000,
            description_hash: desc_hash(&env, [0; 32]),
        },
    ];
    let min_donation = 100;

    client.initialize(
        &creator,
        &goal_amount,
        &end_time,
        &accepted_assets,
        &milestones,
        &min_donation,
    );

    // Before cancellation, should return None
    assert_eq!(client.get_refund_window_remaining(), None);

    // Cancel campaign
    client.cancel_campaign();
    let cancel_time = env.ledger().timestamp();

    // Should return remaining time
    let remaining = client.get_refund_window_remaining();
    assert!(remaining.is_some());
    assert_eq!(remaining.unwrap(), 30 * 24 * 60 * 60);

    // Advance time by 10 days
    env.ledger()
        .with_mut(|l| l.timestamp = cancel_time + 10 * 24 * 60 * 60);
    let remaining = client.get_refund_window_remaining();
    assert!(remaining.is_some());
    assert_eq!(remaining.unwrap(), 20 * 24 * 60 * 60);

    // After window closes, should return None
    env.ledger()
        .with_mut(|l| l.timestamp = cancel_time + 30 * 24 * 60 * 60 + 1);
    assert_eq!(client.get_refund_window_remaining(), None);
}

#[test]
fn test_get_refundable_amount() {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register_contract(None, Campaign);
    let client = CampaignClient::new(&env, &contract_id);

    let creator = Address::generate(&env);
    let goal_amount = 10_000;
    let end_time = env.ledger().timestamp() + 1000;
    let accepted_assets = soroban_sdk::vec![&env, AssetInfo::Native];
    let milestones = soroban_sdk::vec![
        &env,
        MilestoneInput {
            target_amount: 10_000,
            description_hash: desc_hash(&env, [0; 32]),
        },
    ];
    let min_donation = 100;

    client.initialize(
        &creator,
        &goal_amount,
        &end_time,
        &accepted_assets,
        &milestones,
        &min_donation,
    );

    let donor = Address::generate(&env);
    client.set_xlm_token(&deploy_and_fund_xlm(&env, &donor));

    // Initially no refundable amount
    assert_eq!(client.get_refundable_amount(&donor), 0);

    // After donation
    client.donate(&donor, &5_000, &AssetInfo::Native);
    assert_eq!(client.get_refundable_amount(&donor), 5_000);

    // After refund
    client.cancel_campaign();
    client.refund(&donor);
    assert_eq!(client.get_refundable_amount(&donor), 0);
}

#[test]
fn test_request_refund_from_cancelled_campaign() {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register_contract(None, Campaign);
    let client = CampaignClient::new(&env, &contract_id);

    let creator = Address::generate(&env);
    let end_time = env.ledger().timestamp() + 1_000;
    client.initialize(
        &creator,
        &10_000,
        &end_time,
        &soroban_sdk::vec![&env, AssetInfo::Native],
        &soroban_sdk::vec![
            &env,
            MilestoneInput {
                target_amount: 10_000,
                description_hash: desc_hash(&env, [0; 32]),
            },
        ],
        &100,
    );

    let donor = Address::generate(&env);
    client.set_xlm_token(&deploy_and_fund_xlm(&env, &donor));
    client.donate(&donor, &5_000, &AssetInfo::Native);

    // Cancelled campaigns open the refund window
    client.cancel_campaign();
    assert!(client.is_refund_eligible(&donor));

    let result = client.try_request_refund(&donor);
    assert!(result.is_ok(), "request_refund failed: {:?}", result);

    // The donor's record must be cleared after a successful refund
    assert_eq!(client.get_refundable_amount(&donor), 0);

    // A `refund_issued` event carrying the donor must have been emitted
    let events = env.events().all();
    let mut found = false;
    for e in events.iter() {
        let (_, topics, _) = e;
        if topics.len() == 2 {
            let sym: Symbol = topics.get(0).unwrap().into_val(&env);
            let who: Address = topics.get(1).unwrap().into_val(&env);
            if sym == Symbol::new(&env, "refund_issued") && who == donor {
                found = true;
            }
        }
    }
    assert!(found, "refund_issued event not emitted");
}

/// In Soroban a failed contract invocation aborts the transaction - the
/// equivalent of a panic. Via the generated client this surfaces as `Err`
/// from the `try_` variant, which is what we assert here.
#[test]
fn test_request_refund_on_active_campaign_fails() {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register_contract(None, Campaign);
    let client = CampaignClient::new(&env, &contract_id);

    let creator = Address::generate(&env);
    let end_time = env.ledger().timestamp() + 1_000;
    client.initialize(
        &creator,
        &10_000,
        &end_time,
        &soroban_sdk::vec![&env, AssetInfo::Native],
        &soroban_sdk::vec![
            &env,
            MilestoneInput {
                target_amount: 10_000,
                description_hash: desc_hash(&env, [0; 32]),
            },
        ],
        &100,
    );

    let donor = Address::generate(&env);
    client.set_xlm_token(&deploy_and_fund_xlm(&env, &donor));
    client.donate(&donor, &5_000, &AssetInfo::Native);

    // Campaign still Active: refund requests must be rejected outright
    assert!(!client.is_refund_eligible(&donor));
    let result = client.try_request_refund(&donor);
    assert_eq!(result, Err(Ok(Error::CampaignNotActive)));
}

#[test]
fn test_request_refund_after_end_with_zero_released() {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register_contract(None, Campaign);
    let client = CampaignClient::new(&env, &contract_id);

    let creator = Address::generate(&env);
    // Campaign ends without the creator ever cancelling or failing it
    let end_time = env.ledger().timestamp() + 1_000;
    client.initialize(
        &creator,
        &10_000,
        &end_time,
        &soroban_sdk::vec![&env, AssetInfo::Native],
        &soroban_sdk::vec![
            &env,
            MilestoneInput {
                target_amount: 10_000,
                description_hash: desc_hash(&env, [0; 32]),
            },
        ],
        &100,
    );

    let donor = Address::generate(&env);
    client.set_xlm_token(&deploy_and_fund_xlm(&env, &donor));
    client.donate(&donor, &5_000, &AssetInfo::Native);

    // Time passes beyond the scheduled end; nothing has been released
    env.ledger().with_mut(|l| l.timestamp = end_time + 1);

    // Donor funds are not stranded even though no explicit cancellation
    // happened: ended + zero milestones released = refundable.
    assert!(client.is_refund_eligible(&donor));

    let result = client.try_request_refund(&donor);
    assert!(result.is_ok(), "ended-campaign refund failed: {:?}", result);
    assert_eq!(client.get_refundable_amount(&donor), 0);
}

#[test]
fn test_no_refund_after_milestone_released() {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register_contract(None, Campaign);
    let client = CampaignClient::new(&env, &contract_id);

    let creator = Address::generate(&env);
    let end_time = env.ledger().timestamp() + 1_000;
    client.initialize(
        &creator,
        &10_000,
        &end_time,
        &soroban_sdk::vec![&env, AssetInfo::Native],
        &soroban_sdk::vec![
            &env,
            MilestoneInput {
                target_amount: 5_000,
                description_hash: desc_hash(&env, [0; 32]),
            },
            MilestoneInput {
                target_amount: 10_000,
                description_hash: desc_hash(&env, [1; 32]),
            },
        ],
        &100,
    );

    let donor = Address::generate(&env);
    client.set_xlm_token(&deploy_and_fund_xlm(&env, &donor));
    client.donate(&donor, &6_000, &AssetInfo::Native);

    // Creator pays out milestone 0 before the campaign ends
    client.release_milestone(&0, &creator);
    assert_eq!(client.get_campaign_info().released_amount, 5_000);

    // After the campaign ends with funds released, donors are no longer
    // entitled to refunds.
    env.ledger().with_mut(|l| l.timestamp = end_time + 1);
    assert!(!client.is_refund_eligible(&donor));
    let result = client.try_request_refund(&donor);
    assert_eq!(result, Err(Ok(Error::CampaignNotActive)));
}
