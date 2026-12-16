#![allow(clippy::too_many_arguments)]

pub mod constants;
pub mod error;
pub mod events;
pub mod instructions;
pub mod sas;
pub mod state;

use anchor_lang::prelude::*;

pub use constants::*;
pub use events::*;
pub use instructions::*;
pub use state::*;

declare_id!("HkdBtyRFkaqiAbh9Q1xn6sL5QQxixHAAGh8gUnU2nmbS");

#[program]
pub mod assetwright_mandates {
    use super::*;

    #[allow(clippy::too_many_arguments)]
    pub fn create_mandate(
        ctx: Context<CreateMandate>,
        agent: Pubkey,
        target_vault: Pubkey,
        allowed_mint: Pubkey,
        nonce: u64,
        max_amount: u64,
        expires_at: i64,
        compliance_enforcer: Option<Pubkey>,
        sas_credential: Option<Pubkey>,
        sas_schema: Option<Pubkey>,
    ) -> Result<()> {
        crate::instructions::create_mandate::handle_create_mandate(
            ctx,
            agent,
            target_vault,
            allowed_mint,
            nonce,
            max_amount,
            expires_at,
            compliance_enforcer,
            sas_credential,
            sas_schema,
        )
    }

    pub fn revoke_mandate(ctx: Context<RevokeMandate>) -> Result<()> {
        crate::instructions::revoke_mandate::handle_revoke_mandate(ctx)
    }

    pub fn freeze_mandate(ctx: Context<FreezeMandate>) -> Result<()> {
        crate::instructions::freeze_mandate::handle_freeze_mandate(ctx)
    }

    pub fn unfreeze_mandate(ctx: Context<UnfreezeMandate>) -> Result<()> {
        crate::instructions::unfreeze_mandate::handle_unfreeze_mandate(ctx)
    }

    pub fn update_mandate(
        ctx: Context<UpdateMandate>,
        new_max_amount: Option<u64>,
        new_expires_at: Option<i64>,
    ) -> Result<()> {
        crate::instructions::update_mandate::handle_update_mandate(
            ctx,
            new_max_amount,
            new_expires_at,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn verify_and_record(
        ctx: Context<VerifyAndRecord>,
        principal: Pubkey,
        amount: u64,
        token_mint: Pubkey,
        required_compliance_enforcer: Option<Pubkey>,
        required_sas_credential: Option<Pubkey>,
        required_sas_schema: Option<Pubkey>,
    ) -> Result<()> {
        crate::instructions::verify_and_record::handle_verify_and_record(
            ctx,
            principal,
            amount,
            token_mint,
            required_compliance_enforcer,
            required_sas_credential,
            required_sas_schema,
        )
    }
}
