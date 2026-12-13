use anchor_lang::prelude::*;

#[event]
pub struct MandateCreated {
    pub mandate: Pubkey,
    pub principal: Pubkey,
    pub agent: Pubkey,
    pub target_vault: Pubkey,
    pub allowed_mint: Pubkey,
    pub nonce: u64,
    pub max_amount: u64,
    pub expires_at: i64,
    pub compliance_enforcer: Option<Pubkey>,
    pub sas_credential: Option<Pubkey>,
    pub sas_schema: Option<Pubkey>,
    pub timestamp: i64,
}

#[event]
pub struct MandateVerified {
    pub mandate: Pubkey,
    pub principal: Pubkey,
    pub agent: Pubkey,
    pub target_vault: Pubkey,
    pub token_mint: Pubkey,
    pub amount: u64,
    pub new_spent: u64,
    pub remaining: u64,
    pub timestamp: i64,
}

#[event]
pub struct MandateUpdated {
    pub mandate: Pubkey,
    pub principal: Pubkey,
    pub old_max_amount: u64,
    pub new_max_amount: u64,
    pub old_expires_at: i64,
    pub new_expires_at: i64,
    pub timestamp: i64,
}

#[event]
pub struct MandateRevoked {
    pub mandate: Pubkey,
    pub principal: Pubkey,
    pub agent: Pubkey,
    pub target_vault: Pubkey,
    pub spent: u64,
    pub timestamp: i64,
}

#[event]
pub struct MandateFrozen {
    pub mandate: Pubkey,
    pub principal: Pubkey,
    pub agent: Pubkey,
    pub target_vault: Pubkey,
    pub compliance_enforcer: Pubkey,
    pub timestamp: i64,
}

#[event]
pub struct MandateUnfrozen {
    pub mandate: Pubkey,
    pub principal: Pubkey,
    pub agent: Pubkey,
    pub target_vault: Pubkey,
    pub compliance_enforcer: Pubkey,
    pub timestamp: i64,
}
