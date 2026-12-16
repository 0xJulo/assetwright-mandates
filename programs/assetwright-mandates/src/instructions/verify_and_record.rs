use anchor_lang::prelude::*;

use crate::constants::MANDATE_SEED;
use crate::error::ErrorCode;
use crate::events::MandateVerified;
use crate::sas::verify_sas_attestation;
use crate::state::Mandate;

#[event_cpi]
#[derive(Accounts)]
#[instruction(principal: Pubkey)]
pub struct VerifyAndRecord<'info> {
    // AI agent signing the transaction (forwarded via CPI from the integrating vault).
    pub agent: Signer<'info>,

    // Integrating vault's PDA authority authenticated via invoke_signed CPI.
    pub target_vault: Signer<'info>,

    // Derive seeds from stored mandate fields so identity mismatches return exact custom errors.
    #[account(
        mut,
        seeds = [
            MANDATE_SEED,
            mandate.principal.as_ref(),
            mandate.agent.as_ref(),
            mandate.target_vault.as_ref(),
            mandate.allowed_mint.as_ref(),
            &mandate.nonce.to_le_bytes(),
        ],
        bump = mandate.bump,
        has_one = agent @ ErrorCode::UnauthorizedAgent,
        has_one = target_vault @ ErrorCode::TargetVaultMismatch,
        constraint = mandate.principal == principal @ ErrorCode::PrincipalMismatch,
    )]
    pub mandate: Account<'info, Mandate>,

    /// CHECK: Verified manually in `sas::verify_sas_attestation` (hardcoded SAS program owner,
    /// non-closed account, canonical PDA derivation, 0x02 discriminator, fields, and expiry)
    /// whenever SAS KYC is enabled on the mandate.
    pub sas_attestation: Option<UncheckedAccount<'info>>,
}

#[allow(clippy::too_many_arguments)]
pub fn handle_verify_and_record(
    ctx: Context<VerifyAndRecord>,
    _principal: Pubkey,
    amount: u64,
    token_mint: Pubkey,
    required_compliance_enforcer: Option<Pubkey>,
    required_sas_credential: Option<Pubkey>,
    required_sas_schema: Option<Pubkey>,
) -> Result<()> {
    // Reject zero-value executions so recorded spend stays strictly monotonic.
    require!(amount > 0, ErrorCode::InvalidAmount);

    // Check mandate status in strict precedence order: revoked -> frozen -> expired.
    let now = Clock::get()?.unix_timestamp;
    require!(!ctx.accounts.mandate.revoked, ErrorCode::MandateRevoked);
    require!(!ctx.accounts.mandate.frozen, ErrorCode::MandateFrozen);
    require!(
        now < ctx.accounts.mandate.expires_at,
        ErrorCode::MandateExpired
    );

    // Verify the requested token mint matches the mandate's allowed mint.
    require_keys_eq!(
        token_mint,
        ctx.accounts.mandate.allowed_mint,
        ErrorCode::MintMismatch
    );

    // Enforce any compliance enforcer or SAS KYC policy required by the integrating vault.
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
    if let Some(expected_enforcer) = required_compliance_enforcer {
        require!(
            ctx.accounts.mandate.compliance_enforcer == Some(expected_enforcer),
            ErrorCode::CompliancePolicyMismatch
        );
    }
    if let (Some(expected_cred), Some(expected_schema)) =
        (required_sas_credential, required_sas_schema)
    {
        require!(
            ctx.accounts.mandate.sas_credential == Some(expected_cred)
                && ctx.accounts.mandate.sas_schema == Some(expected_schema),
            ErrorCode::SasPolicyMismatch
        );
    }

    // Verify the principal's live SAS KYC attestation whenever SAS is enabled on the mandate.
    if let (Some(cred), Some(schema)) = (
        ctx.accounts.mandate.sas_credential,
        ctx.accounts.mandate.sas_schema,
    ) {
        let sas_account = ctx
            .accounts
            .sas_attestation
            .as_ref()
            .ok_or(ErrorCode::SasAttestationRequired)?;
        verify_sas_attestation(
            &sas_account.to_account_info(),
            &cred,
            &schema,
            &ctx.accounts.mandate.principal,
            ctx.accounts.mandate.sas_bump,
            now,
        )?;
    }

    // Verify spend cap using checked arithmetic before recording the new cumulative spend.
    let new_spent = ctx
        .accounts
        .mandate
        .spent
        .checked_add(amount)
        .ok_or(ErrorCode::SpendCapExceeded)?;
    require!(
        new_spent <= ctx.accounts.mandate.max_amount,
        ErrorCode::SpendCapExceeded
    );
    let remaining = ctx
        .accounts
        .mandate
        .max_amount
        .checked_sub(new_spent)
        .ok_or(ErrorCode::SpendCapExceeded)?;

    ctx.accounts.mandate.spent = new_spent;

    let event = MandateVerified {
        mandate: ctx.accounts.mandate.key(),
        principal: ctx.accounts.mandate.principal,
        agent: ctx.accounts.mandate.agent,
        target_vault: ctx.accounts.mandate.target_vault,
        token_mint,
        amount,
        new_spent,
        remaining,
        timestamp: now,
    };
    emit_cpi!(event);

    Ok(())
}
