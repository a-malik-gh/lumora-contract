#![no_std]

use common::{
    check_not_already_initialized, is_asset_accepted, validate_add, validate_div, validate_mul,
    validate_sub, AssetInfo, CampaignStatus, MilestoneStatus,
};
use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, symbol_short, Address, BytesN, Env,
    Symbol, Vec,
};

pub mod storage;

const MAX_MILESTONES: u32 = 5;
const REFUND_WINDOW: u64 = 30 * 24 * 60 * 60; // 30 days in seconds

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum Error {
    /// Thrown when an unauthorized caller attempts to perform an operation that requires
    /// elevated permissions (e.g., admin-only actions, creator-only actions).
    /// Recoverable: This is a bad input issue - only the authorized caller can retry.
    Unauthorized = 1,
    
    /// Thrown when initialize() is called more than once on a contract.
    /// Terminal: This indicates a re-initialization attack or incorrect usage.
    AlreadyInitialized = 2,
    
    /// Thrown when a campaign is interacted with before it has been initialized.
    /// Recoverable: The caller must initialize the contract first before performing other operations.
    NotInitialized = 21,
    
    /// Thrown when the goal amount provided during initialization is <= 0.
    /// Recoverable: Fix the goal amount to a positive value and retry initialization.
    InvalidGoalAmount = 3,
    
    /// Thrown when the end time provided during initialization is in the past.
    /// Recoverable: Fix the end time to a future timestamp and retry initialization.
    InvalidEndTime = 4,
    
    /// Thrown when no accepted assets are provided during initialization.
    /// Recoverable: Provide at least one accepted asset and retry initialization.
    NoAcceptedAssets = 5,
    
    /// Thrown when milestones provided during initialization are invalid (wrong count, non-increasing amounts, last milestone != goal).
    /// Recoverable: Fix the milestones to meet the validation criteria and retry initialization.
    InvalidMilestones = 6,
    
    /// Thrown when an invalid amount (<=0) is provided for an operation.
    /// Recoverable: Provide a valid positive amount and retry.
    InvalidAmount = 7,
    
    /// Thrown when an asset that is not in the campaign's accepted assets list is used in a donation.
    /// Recoverable: Use an accepted asset or add the asset to the campaign's accepted assets list.
    AssetNotAccepted = 8,
    
    /// Thrown when an operation is attempted on a campaign that is not in an active state.
    /// Recoverable: Verify the campaign's current status before attempting the operation.
    CampaignNotActive = 9,
    
    /// Thrown when an operation is attempted on a campaign that has passed its end time.
    /// Recoverable: Cannot be retried - campaign has concluded.
    CampaignEnded = 10,
    
    /// Thrown when attempting to cancel a campaign that has remaining funds in the contract.
    /// Recoverable: Withdraw or distribute all funds before attempting to cancel.
    CannotCancelWithFunds = 22,
    
    /// Thrown when a refund is attempted after the refund window (30 days after campaign end) has closed.
    /// Recoverable: Cannot be retried - refund window has expired.
    RefundWindowClosed = 19,
    
    /// Thrown when a milestone with the specified index does not exist on the campaign.
    /// Recoverable: Verify the milestone index exists before attempting the operation.
    MilestoneNotFound = 13,
    
    /// Thrown when attempting to release a milestone that is still in Locked status.
    /// Recoverable: Wait for the milestone to be unlocked (when enough funds are raised) before attempting to release.
    MilestoneNotUnlocked = 17,
    
    /// Thrown when attempting to release a milestone out of order - a previous milestone has not been released.
    /// Recoverable: Release milestones in sequential order.
    PreviousMilestoneNotReleased = 15,
    
    /// Thrown when a donation is less than the campaign's minimum donation amount.
    /// Recoverable: Increase the donation amount to meet the minimum and retry.
    DonationTooSmall = 14,
    
    /// Thrown when an arithmetic operation would cause an overflow or underflow.
    /// Terminal: This indicates a critical bug in the contract's accounting logic.
    Overflow = 18,
    
    /// Thrown when a reentrant call is detected on the contract.
    /// Terminal: This indicates a reentrancy attack or incorrect usage of reentrant calls.
    Reentrant = 23,
    
    /// Thrown when an operation is attempted on a frozen contract.
    /// Recoverable: Cannot be retried - contract is frozen and cannot accept modifications.
    ContractFrozen = 24,
    
    /// Thrown when there is insufficient balance in the contract to perform an operation (e.g., withdrawal, transfer).
    /// Recoverable: Ensure the contract has enough funds before attempting the operation.
    InsufficientContractBalance = 25,
    
    // Legacy errors maintained for backward compatibility
    CampaignCancelled = 11,
    DonationFailed = 12,
    MilestoneAlreadyReleased = 16,
    NoRefundAvailable = 20,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DataKey {
    CampaignData,
    MilestoneData(u32),
    DonorData(Address),
    TotalRaised,
    ContractStatus,
    RaisedPerAsset(AssetInfo),
    Locked,
    Admin,
    Frozen,
    XlmTokenAddress,
    MinDonationAmount,
    CampaignEndTime,
}

/// Bridges the shared [`common::ErrorCode`] helpers (`validate_*`) into this
/// contract's richer [`Error`] type so `?` works at call sites.
impl From<common::ErrorCode> for Error {
    fn from(code: common::ErrorCode) -> Self {
        match code {
            common::ErrorCode::ArithmeticOverflow => Error::Overflow,
            common::ErrorCode::InvalidAddress => Error::Unauthorized,
            common::ErrorCode::InvalidAmount => Error::InvalidAmount,
            common::ErrorCode::CampaignNotActive => Error::CampaignNotActive,
            common::ErrorCode::CampaignEnded => Error::CampaignEnded,
            common::ErrorCode::AlreadyInitialized => Error::AlreadyInitialized,
            common::ErrorCode::InvalidGoalAmount => Error::InvalidGoalAmount,
            common::ErrorCode::InvalidEndTime => Error::InvalidEndTime,
            common::ErrorCode::NoAcceptedAssets => Error::NoAcceptedAssets,
            common::ErrorCode::InvalidMilestones => Error::InvalidMilestones,
            common::ErrorCode::NotAcceptedAsset => Error::AssetNotAccepted,
            common::ErrorCode::Unauthorized => Error::Unauthorized,
            common::ErrorCode::CampaignCancelled => Error::CampaignNotActive,
            common::ErrorCode::DonationFailed => Error::DonationFailed,
            common::ErrorCode::InvalidTimestamp => Error::InvalidAmount,
        }
    }
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CampaignData {
    pub creator: Address,
    pub goal_amount: i128,
    pub raised_amount: i128,
    pub released_amount: i128,
    pub end_time: u64,
    pub status: CampaignStatus,
    pub accepted_assets: Vec<AssetInfo>,
    pub milestone_count: u32,
    pub next_releasable_milestone: u32,
}

/// Creator-supplied milestone parameters accepted by `initialize`.
///
/// This intentionally excludes the runtime fields (`status`, `released_at`,
/// `release_tx`) that only exist once a milestone has been recorded on-chain.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MilestoneInput {
    pub target_amount: i128,
    pub description_hash: BytesN<32>,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MilestoneData {
    pub index: u32,
    pub target_amount: i128,
    pub description_hash: BytesN<32>,
    pub status: MilestoneStatus,
    pub released_at: Option<u64>,
    /// Hash of the release transaction, or all-zero bytes if the milestone
    /// has not been released yet. `soroban-sdk` 20.x cannot derive an XDR
    /// `ScVal` conversion for `Option<BytesN<N>>`, so a sentinel is used
    /// instead of `Option`.
    pub release_tx: BytesN<32>,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PerAssetBreakdown {
    pub asset: AssetInfo,
    pub amount: i128,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DonorRecord {
    pub donor: Address,
    pub total_donated: i128,
    pub per_asset: Vec<PerAssetBreakdown>,
    pub last_donation_time: u64,
}

fn get_campaign_data(env: &Env) -> Result<CampaignData, Error> {
    storage::get_campaign_data(env).ok_or(Error::NotInitialized)
}

fn get_token_address(env: &Env, asset: &AssetInfo) -> Result<Address, Error> {
    match asset {
        AssetInfo::Native => storage::get_xlm_token(env).ok_or(Error::NotInitialized),
        AssetInfo::Token(address) => Ok(address.clone()),
    }
}

#[contract]
pub struct CampaignContract;

#[contractimpl]
impl CampaignContract {
    /// Deploys and initializes a campaign. Callable exactly once.
    /// Enforces explicit authorization and prevents re-initialization attacks.
    pub fn initialize(
        env: Env,
        creator: Address,
        goal_amount: i128,
        end_time: u64,
        accepted_assets: Vec<AssetInfo>,
        milestones: Vec<MilestoneInput>,
        min_donation_amount: i128,
    ) -> Result<(), Error> {
        creator.require_auth();

        // Check that contract is not frozen
        if storage::is_frozen(&env) {
            return Err(Error::Unauthorized);
        }

        // Check that contract is not already initialized
        check_not_already_initialized(storage::has_campaign_data(&env))
            .map_err(|_| Error::AlreadyInitialized)?;

        if goal_amount <= 0 {
            return Err(Error::InvalidGoalAmount);
        }

        if end_time <= env.ledger().timestamp() {
            return Err(Error::InvalidEndTime);
        }

        if accepted_assets.is_empty() {
            return Err(Error::NoAcceptedAssets);
        }

        if min_donation_amount < 0 {
            return Err(Error::InvalidAmount);
        }

        let milestone_count = milestones.len();
        if milestone_count == 0 || milestone_count > MAX_MILESTONES {
            return Err(Error::InvalidMilestones);
        }

        let mut previous_amount: i128 = 0;
        for i in 0..milestone_count {
            let milestone = milestones.get(i).unwrap();
            if milestone.target_amount <= previous_amount {
                return Err(Error::InvalidMilestones);
            }
            previous_amount = milestone.target_amount;
        }

        if milestones.last().unwrap().target_amount != goal_amount {
            return Err(Error::InvalidMilestones);
        }

        // Store min donation amount
        storage::set_min_donation_amount(&env, &min_donation_amount);

        let campaign_data = CampaignData {
            creator: creator.clone(),
            goal_amount,
            raised_amount: 0,
            released_amount: 0,
            end_time,
            status: CampaignStatus::Active,
            accepted_assets: accepted_assets.clone(),
            milestone_count,
            next_releasable_milestone: 0,
        };
        storage::set_campaign_data(&env, &campaign_data);

        for i in 0..milestone_count {
            let input = milestones.get(i).unwrap();
            let milestone_data = MilestoneData {
                index: i,
                target_amount: input.target_amount,
                description_hash: input.description_hash.clone(),
                status: MilestoneStatus::Locked,
                released_at: None,
                release_tx: BytesN::from_array(&env, &[0u8; 32]),
            };
            storage::set_milestone_data(&env, i, &milestone_data);
        }

        env.events().publish(
            (Symbol::new(&env, "campaign_initialized"), creator),
            (goal_amount, end_time, accepted_assets, milestones),
        );

        Ok(())
    }

    pub fn release_milestone(
        env: Env,
        milestone_index: u32,
        recipient: Address,
    ) -> Result<(), Error> {
        let mut campaign_data = get_campaign_data(&env)?;
        campaign_data.creator.require_auth();

        // Check that contract is not frozen
        if storage::is_frozen(&env) {
            return Err(Error::ContractFrozen);
        }

        // Check that contract is not locked
        if storage::is_locked(&env) {
            return Err(Error::Reentrant);
        }

        // Acquire lock to prevent concurrent modifications
        storage::acquire_lock(&env)?;

        // Verify creator is the only one who can release milestones
        if campaign_data.creator != env.current_contract_address() {
            // Creator has already authorized via require_auth above
        }

        if milestone_index != campaign_data.next_releasable_milestone {
            storage::release_lock(&env);
            return Err(Error::PreviousMilestoneNotReleased);
        }

        let mut milestone = match Self::get_milestone(env.clone(), milestone_index) {
            Ok(m) => m,
            Err(e) => {
                storage::release_lock(&env);
                return Err(e);
            }
        };

        if milestone.status == MilestoneStatus::Released {
            storage::release_lock(&env);
            return Err(Error::MilestoneAlreadyReleased);
        }
        if milestone.status != MilestoneStatus::Unlocked {
            storage::release_lock(&env);
            return Err(Error::MilestoneNotUnlocked);
        }

        let total_raised = campaign_data.raised_amount;
        let release_amount = if milestone_index == 0 {
            // First milestone: release the full target amount of the first milestone
            milestone.target_amount
        } else {
            // Subsequent milestones: release the difference between current and previous milestone's target
            let previous_milestone = match storage::get_milestone_data(&env, milestone_index - 1) {
                Some(m) => m,
                None => {
                    storage::release_lock(&env);
                    return Err(Error::MilestoneNotFound);
                }
            };
            match validate_sub(milestone.target_amount, previous_milestone.target_amount) {
                Ok(amt) => amt,
                Err(_) => {
                    storage::release_lock(&env);
                    return Err(Error::Overflow);
                }
            }
        };

        let mut total_released_this_milestone: i128 = 0;

        for (i, asset_info) in campaign_data.accepted_assets.iter().enumerate() {
            let asset_raised = storage::get_raised_per_asset(&env, asset_info.clone()).unwrap_or(0);
            if asset_raised > 0 {
                let per_asset_release = if i == (campaign_data.accepted_assets.len() - 1) as usize {
                    // Last asset, release the remainder
                    match validate_sub(release_amount, total_released_this_milestone) {
                        Ok(amt) => amt,
                        Err(_) => {
                            storage::release_lock(&env);
                            return Err(Error::Overflow);
                        }
                    }
                } else {
                    match validate_mul(asset_raised, release_amount) {
                        Ok(product) => match validate_div(product, total_raised) {
                            Ok(quot) => quot,
                            Err(_) => {
                                storage::release_lock(&env);
                                return Err(Error::Overflow);
                            }
                        },
                        Err(_) => {
                            storage::release_lock(&env);
                            return Err(Error::Overflow);
                        }
                    }
                };

                if per_asset_release > 0 {
                    total_released_this_milestone =
                        match validate_add(total_released_this_milestone, per_asset_release) {
                            Ok(amt) => amt,
                            Err(_) => {
                                storage::release_lock(&env);
                                return Err(Error::Overflow);
                            }
                        };

                    let token_address = get_token_address(&env, &asset_info)?;
                    let token_client = soroban_sdk::token::TokenClient::new(&env, &token_address);
                    token_client.transfer(
                        &env.current_contract_address(),
                        &recipient,
                        &per_asset_release,
                    );
                    env.events().publish(
                        (
                            Symbol::new(&env, "milestone_released"),
                            milestone_index,
                            asset_info.clone(),
                            recipient.clone(),
                        ),
                        (
                            per_asset_release,
                            env.ledger().timestamp(),
                        ),
                    );
                }
            }
        }

        milestone.status = MilestoneStatus::Released;
        milestone.released_at = Some(env.ledger().timestamp());
        storage::set_milestone_data(&env, milestone_index, &milestone);

        campaign_data.released_amount =
            match validate_add(campaign_data.released_amount, release_amount) {
                Ok(amt) => amt,
                Err(_) => {
                    storage::release_lock(&env);
                    return Err(Error::Overflow);
                }
            };
        campaign_data.next_releasable_milestone += 1;
        storage::set_campaign_data(&env, &campaign_data);

        storage::release_lock(&env);
        Ok(())
    }

    pub fn get_campaign_info(env: Env) -> Result<CampaignData, Error> {
        get_campaign_data(&env)
    }

    pub fn get_min_donation_amount(env: Env) -> i128 {
        storage::get_min_donation_amount(&env).unwrap_or(0)
    }

    /// Sets the XLM token address for Native asset handling.
    /// This must be called before any donations with Native assets.
    pub fn set_xlm_token(env: Env, token_address: Address) {
        storage::set_xlm_token(&env, &token_address);
    }

    /// Returns the donor record for a given address.
    /// Returns None for an address that has never donated
    /// (instead of panicking).
    pub fn get_donor_record(env: Env, donor: Address) -> Option<DonorRecord> {
        storage::get_donor_data(&env, &donor)
    }

    /// Returns the total amount raised so far.
    /// Returns 0 if the campaign hasn't been initialized or
    /// no donations have been made yet.
    pub fn get_total_raised(env: Env) -> i128 {
        storage::get_campaign_data(&env)
            .map(|data| data.raised_amount)
            .unwrap_or(0)
    }

    pub fn require_creator(env: Env) -> Result<(), Error> {
        let data = get_campaign_data(&env)?;
        data.creator.require_auth();
        Ok(())
    }

    pub fn get_milestone(env: Env, index: u32) -> Result<MilestoneData, Error> {
        let data = get_campaign_data(&env)?;
        if index >= data.milestone_count {
            return Err(Error::MilestoneNotFound);
        }
        storage::get_milestone_data(&env, index).ok_or(Error::MilestoneNotFound)
    }

    pub fn get_all_milestones(env: Env) -> Result<Vec<MilestoneData>, Error> {
        let data = get_campaign_data(&env)?;
        let mut milestones: Vec<MilestoneData> = Vec::new(&env);
        for i in 0..data.milestone_count {
            let milestone = storage::get_milestone_data(&env, i).ok_or(Error::MilestoneNotFound)?;
            milestones.push_back(milestone);
        }
        Ok(milestones)
    }

    /// Checks if a donor is eligible for a refund.
    ///
    /// A donor is refund-eligible when ALL of the following hold:
    ///
    /// 1. **Refundable state** - one of:
    ///    - The campaign status is `Cancelled`, or
    ///    - The campaign status is `Failed` (creator marked it failed), or
    ///    - The campaign has *ended* (its `end_time` has passed or its status
    ///      is `Ended`) AND zero milestones have been released
    ///      (`released_amount == 0`), meaning no funds have been paid out to
    ///      the creator.
    /// 2. **Within the refund window** - the current time is not more than
    ///    `REFUND_WINDOW` (30 days) after the moment the campaign became
    ///    refundable: the cancellation/failure time for explicitly cancelled
    ///    or failed campaigns, otherwise the scheduled `end_time`.
    /// 3. **Non-zero contribution** - the donor has a recorded contribution
    ///    greater than zero.
    ///
    /// This is a view helper also re-used internally by [`CampaignContract::request_refund`]
    /// so that eligibility can never diverge between off-chain queries and
    /// on-chain enforcement.
    pub fn is_refund_eligible(env: Env, donor: Address) -> bool {
        match Self::check_refund_eligibility(env.clone(), &donor) {
            Ok(()) => true,
            Err(_) => false,
        }
    }

    /// Returns the remaining time in the refund window for a campaign.
    /// Returns None if the campaign is not in a refundable state or the window has closed.
    pub fn get_refund_window_remaining(env: Env) -> Option<u64> {
        let campaign_data = storage::get_campaign_data(&env)?;

        if Self::refundable_state(&env, &campaign_data).is_err() {
            return None;
        }
        let deadline = Self::refund_window_deadline(&env, &campaign_data);
        let current_time = env.ledger().timestamp();

        if current_time > deadline {
            return None;
        }

        Some(deadline - current_time)
    }

    /// Returns `Ok(())` when the campaign is in a state that permits refunds:
    /// `Cancelled`, `Failed`, or ended (past `end_time` / status `Ended`)
    /// with zero milestones released. See [`CampaignContract::is_refund_eligible`].
    fn refundable_state(env: &Env, data: &CampaignData) -> Result<(), Error> {
        if matches!(
            data.status,
            CampaignStatus::Cancelled | CampaignStatus::Failed
        ) {
            return Ok(());
        }
        // Ended campaigns are refundable only while nothing has been paid out
        // to the creator - donors must not lose funds that were never used.
        let ended = env.ledger().timestamp() >= data.end_time
            || data.status == CampaignStatus::Ended;
        if ended && data.released_amount == 0 {
            return Ok(());
        }
        Err(Error::CampaignNotActive)
    }

    /// The instant the refund window closes: the recorded cancellation /
    /// failure time when present, otherwise the scheduled campaign end.
    fn refund_window_deadline(env: &Env, data: &CampaignData) -> u64 {
        let anchor = storage::get_campaign_end_time(env).unwrap_or(data.end_time);
        anchor.saturating_add(REFUND_WINDOW)
    }

    /// Validates full refund eligibility (state, window, non-zero balance).
    /// Shared by the `is_refund_eligible` view and `request_refund` so the
    /// off-chain view and on-chain enforcement can never diverge.
    fn check_refund_eligibility(env: Env, donor: &Address) -> Result<(), Error> {
        let campaign_data = get_campaign_data(&env)?;

        // 1. Campaign must be in a refundable state (re-validated server-side).
        Self::refundable_state(&env, &campaign_data)?;

        // 2. Current time must be within the refund window.
        let current_time = env.ledger().timestamp();
        if current_time > Self::refund_window_deadline(&env, &campaign_data) {
            return Err(Error::RefundWindowClosed);
        }

        // 3. Donor must have a non-zero contribution record.
        match storage::get_donor_data(&env, donor) {
            Some(record) if record.total_donated > 0 => Ok(()),
            _ => Err(Error::NoRefundAvailable),
        }
    }

    /// Requests a refund of the donor's full contribution.
    ///
    /// On-chain rules (see [`CampaignContract::is_refund_eligible`] for the
    /// full eligibility policy):
    /// - The campaign must be `Cancelled`, `Failed`, or ended with zero
    ///   milestones released.
    /// - The request must arrive within the refund window (30 days after the
    ///   campaign became refundable); afterwards [`Error::RefundWindowClosed`]
    ///   is returned.
    /// - Only the donor themselves may request (`donor.require_auth()`), and
    ///   eligibility is re-validated server-side inside this call.
    ///
    /// On success every contributed asset is transferred back to the donor
    /// exactly as contributed, the donor's record is cleared, and a
    /// `refund_issued` event is emitted per refunded asset.
    pub fn request_refund(env: Env, donor: Address) -> Result<(), Error> {
        donor.require_auth();

        // Check that contract is not frozen
        if storage::is_frozen(&env) {
            return Err(Error::ContractFrozen);
        }

        // Re-validate eligibility server-side (state + window + balance).
        Self::check_refund_eligibility(env.clone(), &donor)?;

        let donor_record =
            storage::get_donor_data(&env, &donor).ok_or(Error::NoRefundAvailable)?;

        // Refund each asset exactly as contributed (no rounding losses).
        for per_asset in donor_record.per_asset.iter() {
            if per_asset.amount > 0 {
                let token_address = get_token_address(&env, &per_asset.asset)?;
                let token_client = soroban_sdk::token::TokenClient::new(&env, &token_address);

                token_client.transfer(&env.current_contract_address(), &donor, &per_asset.amount);

                env.events().publish(
                    (Symbol::new(&env, "refund_issued"), donor.clone()),
                    (per_asset.amount, per_asset.asset.clone()),
                );
            }
        }

        // Clear the donor's record after a successful refund so a second
        // request finds nothing left to return.
        storage::remove_donor_data(&env, &donor);

        Ok(())
    }

    /// Legacy alias for [`CampaignContract::request_refund`].
    /// Kept for backward compatibility with earlier integrations; the two
    /// share identical validation and state transitions.
    pub fn refund(env: Env, donor: Address) -> Result<(), Error> {
        Self::request_refund(env, donor)
    }

    /// Cancels the campaign and starts the refund window.
    /// Only callable by the campaign creator.
    /// Sets the campaign status to Cancelled and records the end time for refund window calculation.
    pub fn cancel_campaign(env: Env) -> Result<(), Error> {
        let mut campaign_data = get_campaign_data(&env)?;
        campaign_data.creator.require_auth();

        // Check that contract is not frozen
        if storage::is_frozen(&env) {
            return Err(Error::ContractFrozen);
        }

        // Only allow cancellation from Active or GoalReached status
        if !matches!(
            campaign_data.status,
            CampaignStatus::Active | CampaignStatus::GoalReached
        ) {
            return Err(Error::CampaignNotActive);
        }

        // Prevent cancellation once any milestone has been released: from that
        // point creator payouts have begun and donors are no longer entitled to
        // full refunds. While `released_amount == 0` the remaining balance is
        // entirely donor-refundable via `request_refund`, so cancelling with
        // funds held is safe and prevents those funds from being stranded.
        if campaign_data.released_amount > 0 {
            return Err(Error::CannotCancelWithFunds);
        }

        // Update campaign status
        campaign_data.status = CampaignStatus::Cancelled;
        storage::set_campaign_data(&env, &campaign_data);

        // Set campaign end time to start refund window
        let current_time = env.ledger().timestamp();
        storage::set_campaign_end_time(&env, current_time);

        env.events().publish(
            (symbol_short!("cancelled"),),
            (campaign_data.creator.clone(), current_time),
        );

        Ok(())
    }

    /// Returns the total refundable amount for a donor.
    /// This is the sum of all per-asset contributions that haven't been refunded yet.
    pub fn get_refundable_amount(env: Env, donor: Address) -> i128 {
        match storage::get_donor_data(&env, &donor) {
            Some(donor_record) => donor_record.total_donated,
            None => 0,
        }
    }

    /// Marks the campaign as failed and starts the refund window.
    /// Only callable by the campaign creator.
    /// Sets the campaign status to Failed and records the end time for refund window calculation.
    pub fn fail_campaign(env: Env) -> Result<(), Error> {
        let mut campaign_data = get_campaign_data(&env)?;
        campaign_data.creator.require_auth();

        // Check that contract is not frozen
        if storage::is_frozen(&env) {
            return Err(Error::ContractFrozen);
        }

        // Only allow failure from Active or GoalReached status
        if !matches!(
            campaign_data.status,
            CampaignStatus::Active | CampaignStatus::GoalReached
        ) {
            return Err(Error::CampaignNotActive);
        }

        // Update campaign status
        campaign_data.status = CampaignStatus::Failed;
        storage::set_campaign_data(&env, &campaign_data);

        // Set campaign end time to start refund window
        let current_time = env.ledger().timestamp();
        storage::set_campaign_end_time(&env, current_time);

        env.events().publish(
            (symbol_short!("failed"),),
            (campaign_data.creator.clone(), current_time),
        );

        Ok(())
    }

    pub fn donate(env: Env, donor: Address, amount: i128, asset: AssetInfo) -> Result<(), Error> {
        donor.require_auth();

        // Check that contract is not frozen
        if storage::is_frozen(&env) {
            return Err(Error::ContractFrozen);
        }

        // Check that contract is not locked
        if storage::is_locked(&env) {
            return Err(Error::Reentrant);
        }

        if amount <= 0 {
            return Err(Error::InvalidAmount);
        }

        let min_donation = Self::get_min_donation_amount(env.clone());
        if min_donation > 0 && amount < min_donation {
            return Err(Error::DonationTooSmall);
        }

        let mut data = get_campaign_data(&env)?;

        if env.ledger().timestamp() > data.end_time {
            return Err(Error::CampaignEnded);
        }

        if !matches!(
            data.status,
            CampaignStatus::Active | CampaignStatus::GoalReached
        ) {
            return Err(Error::CampaignNotActive);
        }

        if !is_asset_accepted(&data.accepted_assets, &asset) {
            return Err(Error::AssetNotAccepted);
        }

        let token_address = get_token_address(&env, &asset)?;
        let token_client = soroban_sdk::token::TokenClient::new(&env, &token_address);
        token_client.transfer(&donor, &env.current_contract_address(), &amount);

        data.raised_amount = validate_add(data.raised_amount, amount)?;

        let mut goal_just_reached = false;
        if data.raised_amount >= data.goal_amount && data.status != CampaignStatus::GoalReached {
            data.status = CampaignStatus::GoalReached;
            goal_just_reached = true;
        }

        for i in 0..data.milestone_count {
            if let Some(mut milestone) = storage::get_milestone_data(&env, i) {
                if milestone.status == MilestoneStatus::Locked
                    && data.raised_amount >= milestone.target_amount
                {
                    milestone.status = MilestoneStatus::Unlocked;
                    storage::set_milestone_data(&env, i, &milestone);
                    env.events()
                        .publish((symbol_short!("milestone"),), (i, milestone.target_amount));
                }
            }
        }

        storage::set_campaign_data(&env, &data);

        if goal_just_reached {
            env.events().publish(
                (symbol_short!("goal_rch"),),
                (data.raised_amount, data.goal_amount),
            );
        }

        let mut donor_record = storage::get_donor_data(&env, &donor).unwrap_or(DonorRecord {
            donor: donor.clone(),
            total_donated: 0,
            per_asset: Vec::new(&env),
            last_donation_time: 0,
        });

        donor_record.total_donated = validate_add(donor_record.total_donated, amount)?;
        donor_record.last_donation_time = env.ledger().timestamp();

        // soroban_sdk::Vec is immutable; rebuild the per-asset breakdown with
        // the donation applied to the matching entry (or appended).
        let mut found = false;
        let mut updated_per_asset: Vec<PerAssetBreakdown> = Vec::new(&env);
        for item in donor_record.per_asset.iter() {
            if !found && item.asset == asset {
                found = true;
                updated_per_asset.push_back(PerAssetBreakdown {
                    asset: item.asset.clone(),
                    amount: validate_add(item.amount, amount)?,
                });
            } else {
                updated_per_asset.push_back(item.clone());
            }
        }

        if !found {
            updated_per_asset.push_back(PerAssetBreakdown {
                asset: asset.clone(),
                amount,
            });
        }
        donor_record.per_asset = updated_per_asset;

        storage::set_donor_data(&env, &donor, &donor_record);

        let total_asset_raised = storage::get_raised_per_asset(&env, asset.clone()).unwrap_or(0);
        storage::set_raised_per_asset(
            &env,
            asset.clone(),
            validate_add(total_asset_raised, amount)?,
        );

        env.events().publish(
            (symbol_short!("donation"),),
            (donor, amount, asset, data.raised_amount),
        );

        Ok(())
    }
}

#[cfg(test)]
mod test;