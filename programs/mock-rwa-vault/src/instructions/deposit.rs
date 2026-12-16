use anchor_lang::prelude::*;
use assetwright_mandates::program::AssetwrightMandates;

use crate::constants::VAULT_SEED;
use crate::error::ErrorCode;
use crate::state::MockVault;

#[derive(Accounts)]
pub struct Deposit<'info> {
    // AI agent signing the deposit transaction; forwarded as signer to assetwright_mandates.
    pub agent: Signer<'info>,

    // Vault PDA that signs the CPI via invoke_signed to authenticate itself as `target_vault`.
    #[account(
        mut,
        seeds = [VAULT_SEED, vault.authority.as_ref(), &vault.vault_id.to_le_bytes()],
        bump = vault.bump,
    )]
    pub vault: Account<'info, MockVault>,

    /// CHECK: Verified and updated by assetwright_mandates via Direct CPI.
    #[account(mut)]
    pub mandate: UncheckedAccount<'info>,

    /// CHECK: Optional SAS attestation PDA forwarded to assetwright_mandates for KYC verification.
    pub sas_attestation: Option<UncheckedAccount<'info>>,

    /// CHECK: Anchor event_authority PDA forwarded for assetwright_mandates `emit_cpi!`.
    pub event_authority: UncheckedAccount<'info>,

    pub mandates_program: Program<'info, AssetwrightMandates>,
}

// MOCK ONLY: This example accepts `principal` as an instruction arg and tracks a single
// `total_deposited` counter without SPL token transfers. In a real integrating RWA vault,
// ALWAYS derive `principal` from the verified owner of the investor's source token account
// or vault position, and account for balances per mint.
pub fn handle_deposit(
    ctx: Context<Deposit>,
    principal: Pubkey,
    amount: u64,
    token_mint: Pubkey,
) -> Result<()> {
    let vault_authority = ctx.accounts.vault.authority;
    let vault_id_bytes = ctx.accounts.vault.vault_id.to_le_bytes();
    let vault_bump = ctx.accounts.vault.bump;
    let required_enforcer = ctx.accounts.vault.required_compliance_enforcer;
    let required_sas_cred = ctx.accounts.vault.required_sas_credential;
    let required_sas_schema = ctx.accounts.vault.required_sas_schema;

    // Sign as `target_vault` using this vault's canonical PDA seeds (invoke_signed).
    let signer_seeds: &[&[&[u8]]] = &[&[
        VAULT_SEED,
        vault_authority.as_ref(),
        &vault_id_bytes,
        &[vault_bump],
    ]];
    let cpi_ctx = CpiContext::new_with_signer(
        ctx.accounts.mandates_program.key(),
        assetwright_mandates::cpi::accounts::VerifyAndRecord {
            agent: ctx.accounts.agent.to_account_info(),
            target_vault: ctx.accounts.vault.to_account_info(),
            mandate: ctx.accounts.mandate.to_account_info(),
            sas_attestation: ctx
                .accounts
                .sas_attestation
                .as_ref()
                .map(|acc| acc.to_account_info()),
            event_authority: ctx.accounts.event_authority.to_account_info(),
            program: ctx.accounts.mandates_program.to_account_info(),
        },
        signer_seeds,
    );

    assetwright_mandates::cpi::verify_and_record(
        cpi_ctx,
        principal,
        amount,
        token_mint,
        required_enforcer,
        required_sas_cred,
        required_sas_schema,
    )?;

    // Only record the deposit after assetwright_mandates approves the mandate and KYC.
    ctx.accounts.vault.total_deposited = ctx
        .accounts
        .vault
        .total_deposited
        .checked_add(amount)
        .ok_or(ErrorCode::DepositOverflow)?;

    Ok(())
}
