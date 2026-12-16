pub mod constants;
pub mod error;
pub mod instructions;
pub mod state;

use anchor_lang::prelude::*;

pub use constants::*;
pub use instructions::*;
pub use state::*;

declare_id!("GdPXs8w9aPsLbeihxx8DGMEDyhCCEH3sG9CEPcuLFAFi");

#[program]
pub mod mock_rwa_vault {
    use super::*;

    pub fn initialize_vault(
        ctx: Context<InitializeVault>,
        vault_id: u64,
        required_compliance_enforcer: Option<Pubkey>,
        required_sas_credential: Option<Pubkey>,
        required_sas_schema: Option<Pubkey>,
    ) -> Result<()> {
        crate::instructions::initialize_vault::handle_initialize_vault(
            ctx,
            vault_id,
            required_compliance_enforcer,
            required_sas_credential,
            required_sas_schema,
        )
    }

    pub fn deposit(
        ctx: Context<Deposit>,
        principal: Pubkey,
        amount: u64,
        token_mint: Pubkey,
    ) -> Result<()> {
        crate::instructions::deposit::handle_deposit(ctx, principal, amount, token_mint)
    }
}
