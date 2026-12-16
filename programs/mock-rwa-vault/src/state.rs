use anchor_lang::prelude::*;

#[account]
#[derive(InitSpace)]
pub struct MockVault {
    pub vault_id: u64,
    pub authority: Pubkey,
    pub total_deposited: u64,
    pub bump: u8,
    // Optional vault-level policy enforced on every verify_and_record CPI call.
    pub required_compliance_enforcer: Option<Pubkey>,
    pub required_sas_credential: Option<Pubkey>,
    pub required_sas_schema: Option<Pubkey>,
}
