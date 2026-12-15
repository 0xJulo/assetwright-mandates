pub mod constants;
pub mod error;
pub mod events;
pub mod instructions;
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
}
