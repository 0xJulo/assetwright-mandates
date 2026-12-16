use anchor_lang::prelude::*;

use crate::constants::VAULT_SEED;
use crate::state::MockVault;

#[derive(Accounts)]
#[instruction(vault_id: u64)]
pub struct InitializeVault<'info> {
    #[account(mut)]
    pub authority: Signer<'info>,

    #[account(
        init,
        payer = authority,
        space = MockVault::DISCRIMINATOR.len() + MockVault::INIT_SPACE,
        seeds = [VAULT_SEED, &vault_id.to_le_bytes()],
        bump,
    )]
    pub vault: Account<'info, MockVault>,

    pub system_program: Program<'info, System>,
}

pub fn handle_initialize_vault(
    ctx: Context<InitializeVault>,
    vault_id: u64,
    required_compliance_enforcer: Option<Pubkey>,
    required_sas_credential: Option<Pubkey>,
    required_sas_schema: Option<Pubkey>,
) -> Result<()> {
    ctx.accounts.vault.set_inner(MockVault {
        vault_id,
        authority: ctx.accounts.authority.key(),
        total_deposited: 0,
        bump: ctx.bumps.vault,
        required_compliance_enforcer,
        required_sas_credential,
        required_sas_schema,
    });

    Ok(())
}
