//! Centralized campaign storage access.
//!
//! Persistent storage is used for campaign identity, totals, admin, and status
//! keys because those values must survive ledger TTL changes for the life of a
//! campaign and may be needed after the funding window closes. The higher rent
//! is worthwhile for durable state: `CampaignData`, `TotalRaised`,
//! `RaisedPerAsset`, `Admin`, and `ContractStatus`.
//!
//! Temporary storage is used for execution-scoped values that later flows can
//! recreate, refresh, or safely let expire. This keeps rent lower for high-cardinality
//! or short-lived state: `MilestoneData`, `DonorData`, `Locked`, and `Frozen`.

use soroban_sdk::{Address, Env};

use crate::{CampaignData, DataKey, DonorRecord, MilestoneData};
use common::AssetInfo;

pub fn has_campaign_data(env: &Env) -> bool {
    env.storage().persistent().has(&DataKey::CampaignData)
}

pub fn set_campaign_data(env: &Env, campaign_data: &CampaignData) {
    env.storage()
        .persistent()
        .set(&DataKey::CampaignData, campaign_data);
}

pub fn get_campaign_data(env: &Env) -> Option<CampaignData> {
    env.storage().persistent().get(&DataKey::CampaignData)
}

pub fn set_total_raised(env: &Env, amount: i128) {
    env.storage()
        .persistent()
        .set(&DataKey::TotalRaised, &amount);
}

pub fn get_total_raised(env: &Env) -> Option<i128> {
    env.storage().persistent().get(&DataKey::TotalRaised)
}

pub fn set_raised_per_asset(env: &Env, asset: AssetInfo, amount: i128) {
    env.storage()
        .persistent()
        .set(&DataKey::RaisedPerAsset(asset), &amount);
}

pub fn get_raised_per_asset(env: &Env, asset: AssetInfo) -> Option<i128> {
    env.storage()
        .persistent()
        .get(&DataKey::RaisedPerAsset(asset))
}

pub fn set_admin(env: &Env, admin: &Address) {
    env.storage().persistent().set(&DataKey::Admin, admin);
}

pub fn get_admin(env: &Env) -> Option<Address> {
    env.storage().persistent().get(&DataKey::Admin)
}

/// Sets the locked state to prevent concurrent modifications.
/// Used to guard against re-entrant calls and concurrent state modifications.
pub fn set_locked(env: &Env, locked: bool) {
    env.storage().temporary().set(&DataKey::Locked, &locked);
}

/// Checks if the contract is locked (unable to accept concurrent modifications).
/// Returns false if the lock state has not been set (default state).
pub fn is_locked(env: &Env) -> bool {
    env.storage()
        .temporary()
        .get(&DataKey::Locked)
        .unwrap_or(false)
}

/// Acquires the contract lock for exclusive operation execution.
/// This prevents concurrent modifications and re-entrant calls.
/// Must be paired with a corresponding call to `release_lock()`.
pub fn acquire_lock(env: &Env) -> Result<(), crate::Error> {
    if is_locked(env) {
        return Err(crate::Error::Reentrant);
    }
    set_locked(env, true);
    Ok(())
}

/// Releases the contract lock to allow subsequent operations.
pub fn release_lock(env: &Env) {
    set_locked(env, false);
}

/// Sets the frozen state to prevent state transitions.
/// A frozen contract cannot accept new operations or state modifications.
pub fn set_frozen(env: &Env, frozen: bool) {
    env.storage().temporary().set(&DataKey::Frozen, &frozen);
}

/// Checks if the contract is frozen (unable to accept modifications).
/// Returns false if the frozen state has not been set (default state).
pub fn is_frozen(env: &Env) -> bool {
    env.storage()
        .temporary()
        .get(&DataKey::Frozen)
        .unwrap_or(false)
}

pub fn milestone_key(index: u32) -> DataKey {
    DataKey::MilestoneData(index)
}

pub fn donor_key(donor: Address) -> DataKey {
    DataKey::DonorData(donor)
}

pub fn set_milestone_data(env: &Env, index: u32, milestone: &MilestoneData) {
    env.storage()
        .temporary()
        .set(&milestone_key(index), milestone);
}

pub fn get_milestone_data(env: &Env, index: u32) -> Option<MilestoneData> {
    env.storage().temporary().get(&milestone_key(index))
}

pub fn set_donor_data(env: &Env, donor: &Address, data: &DonorRecord) {
    env.storage()
        .temporary()
        .set(&donor_key(donor.clone()), data);
}

pub fn get_donor_data(env: &Env, donor: &Address) -> Option<DonorRecord> {
    env.storage().temporary().get(&donor_key(donor.clone()))
}

/// Removes the donor's record entirely after a successful refund.
/// Clearing (rather than zeroing) keeps ledger entries minimal and makes a
/// subsequent refund request fail cleanly with `NoRefundAvailable`.
pub fn remove_donor_data(env: &Env, donor: &Address) {
    env.storage().temporary().remove(&donor_key(donor.clone()));
}

pub fn set_xlm_token(env: &Env, address: &Address) {
    env.storage()
        .persistent()
        .set(&DataKey::XlmTokenAddress, address);
}

pub fn get_xlm_token(env: &Env) -> Option<Address> {
    env.storage().persistent().get(&DataKey::XlmTokenAddress)
}

pub fn set_min_donation_amount(env: &Env, amount: &i128) {
    env.storage()
        .persistent()
        .set(&DataKey::MinDonationAmount, amount);
}

pub fn get_min_donation_amount(env: &Env) -> Option<i128> {
    env.storage().persistent().get(&DataKey::MinDonationAmount)
}

pub fn set_campaign_end_time(env: &Env, timestamp: u64) {
    env.storage()
        .persistent()
        .set(&DataKey::CampaignEndTime, &timestamp);
}

pub fn get_campaign_end_time(env: &Env) -> Option<u64> {
    env.storage().persistent().get(&DataKey::CampaignEndTime)
}
