use anchor_lang::prelude::*;

use crate::constants::VAULT_SEED;
use crate::error::ErrorCode;
use crate::state::MockVault;

#[derive(Accounts)]
#[instruction(vault_id: u64)]
pub struct InitializeVault<'info> {
    #[account(mut)]
    pub authority: Signer<'info>,

    // Scoped by authority so each vault operator owns their own vault_id namespace.
    #[account(
        init,
        payer = authority,
        space = MockVault::DISCRIMINATOR.len() + MockVault::INIT_SPACE,
        seeds = [VAULT_SEED, authority.key().as_ref(), &vault_id.to_le_bytes()],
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
    // Reject blank policy addresses or half-configured SAS policy that would brick deposits.
    require!(
        required_compliance_enforcer != Some(Pubkey::default())
            && required_sas_credential != Some(Pubkey::default())
            && required_sas_schema != Some(Pubkey::default()),
        ErrorCode::InvalidPubkey
    );
    require!(
        required_sas_credential.is_some() == required_sas_schema.is_some(),
        ErrorCode::InvalidSasConfig
    );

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
