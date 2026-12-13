use anchor_lang::prelude::*;

#[account]
#[derive(InitSpace)]
pub struct Mandate {
    pub principal: Pubkey,
    pub agent: Pubkey,
    pub target_vault: Pubkey,
    pub allowed_mint: Pubkey,
    pub nonce: u64,
    pub max_amount: u64,
    pub spent: u64,
    pub expires_at: i64,
    pub compliance_enforcer: Option<Pubkey>,
    pub sas_credential: Option<Pubkey>,
    pub sas_schema: Option<Pubkey>,
    pub frozen: bool,
    pub revoked: bool,
    pub created_at: i64,
    pub bump: u8,
}
