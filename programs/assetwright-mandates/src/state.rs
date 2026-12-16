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
    pub created_at: i64,
    pub frozen: bool,
    pub revoked: bool,
    pub bump: u8,
    // Canonical SAS Attestation PDA bump cached at creation to save CU on verify_and_record CPIs.
    pub sas_bump: u8,
    pub _reserved: [u8; 31],
    // Variable-size Borsh Option<Pubkey> fields placed last so fixed fields keep stable offsets.
    pub compliance_enforcer: Option<Pubkey>,
    pub sas_credential: Option<Pubkey>,
    pub sas_schema: Option<Pubkey>,
}
