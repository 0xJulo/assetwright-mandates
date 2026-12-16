use anchor_lang::prelude::*;

use crate::constants::{MANDATE_SEED, SAS_ATTESTATION_SEED, SAS_PROGRAM_ID};
use crate::state::Mandate;
use crate::error::ErrorCode;
use crate::events::{MandateCreated, MandateRevoked};

#[event_cpi]
#[derive(Accounts)]
#[instruction(
    agent: Pubkey, 
    target_vault: Pubkey,
    allowed_mint: Pubkey,
    nonce: u64,
)]
pub struct CreateMandate<'info> {
    // Funds rent for the new Mandate PDA; may match `principal` or be a separate fee sponsor.
    #[account(mut)]
    pub payer: Signer<'info>,

    // Investor who authorizes and owns the mandate; kept read-only for multisig/PDA principals.
    pub principal: Signer<'info>,

    #[account(
        init,
        payer = payer,
        space = Mandate::DISCRIMINATOR.len() + Mandate::INIT_SPACE,
        seeds = [
            MANDATE_SEED, 
            principal.key().as_ref(), 
            agent.as_ref(), 
            target_vault.as_ref(),
            allowed_mint.as_ref(),
            &nonce.to_le_bytes()
        ],
        bump,
    )]
    pub mandate: Account<'info, Mandate>,
    #[account(mut)]
    pub previous_mandate: Option<Account<'info, Mandate>>,
    pub system_program: Program<'info, System>,
}

#[allow(clippy::too_many_arguments)]
pub fn handle_create_mandate(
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
    // Reject blank (all-zero) addresses on any required or optional pubkey.
    require!(
        agent != Pubkey::default()
            && target_vault != Pubkey::default()
            && allowed_mint != Pubkey::default()
            && compliance_enforcer != Some(Pubkey::default())
            && sas_credential != Some(Pubkey::default())
            && sas_schema != Some(Pubkey::default()),
        ErrorCode::InvalidPubkey
    );

    // Spend cap must be strictly greater than zero.
    require!(max_amount > 0, ErrorCode::InvalidMaxAmount);

    // Expiry must be strictly in the future according to Solana's onchain clock.
    let now = Clock::get()?.unix_timestamp;
    require!(expires_at > now, ErrorCode::InvalidExpiry);
    
    // SAS KYC must have both credential and schema set, or both omitted.
    require!(
        sas_credential.is_some() == sas_schema.is_some(),
        ErrorCode::InvalidSasConfig
    );

    // Enforce sequential nonces and auto-revoke the previous mandate when replacing one.
    let principal_key = ctx.accounts.principal.key();
    let mut auto_revoked_event: Option<MandateRevoked> = None;
    if nonce == 0 {
        require!(
            ctx.accounts.previous_mandate.is_none(),
            ErrorCode::InvalidPreviousMandate
        );
    } else {
        let prev = ctx
            .accounts
            .previous_mandate
            .as_mut()
            .ok_or(ErrorCode::InvalidPreviousMandate)?;

        let prev_nonce_bytes = nonce
            .checked_sub(1)
            .ok_or(ErrorCode::InvalidPreviousMandate)?
            .to_le_bytes();
        let (expected_prev, expected_bump) = Pubkey::find_program_address(
            &[
                MANDATE_SEED,
                principal_key.as_ref(),
                agent.as_ref(),
                target_vault.as_ref(),
                allowed_mint.as_ref(),
                &prev_nonce_bytes,
            ],
            ctx.program_id,
        );

        require!(
            prev.key() == expected_prev && prev.bump == expected_bump,
            ErrorCode::InvalidPreviousMandate
        );

        // Block replacing a mandate while it is under an active compliance freeze.
        require!(!prev.frozen, ErrorCode::MandateFrozen);

        if !prev.revoked {
            prev.revoked = true;
            auto_revoked_event = Some(MandateRevoked {
                mandate: prev.key(),
                principal: prev.principal,
                agent: prev.agent,
                target_vault: prev.target_vault,
                spent: prev.spent,
                timestamp: now,
            });
        }
    }

    if let Some(revoked_event) = auto_revoked_event {
        emit_cpi!(revoked_event);
    }

    // Cache the canonical SAS Attestation PDA bump once at creation so verify_and_record uses O(1) CU.
    let sas_bump = match (sas_credential, sas_schema) {
        (Some(cred), Some(schema)) => {
            Pubkey::find_program_address(
                &[
                    SAS_ATTESTATION_SEED,
                    cred.as_ref(),
                    schema.as_ref(),
                    principal_key.as_ref(),
                ],
                &SAS_PROGRAM_ID,
            )
            .1
        }
        _ => 0,
    };

    // Initialize the new mandate account state.
    let mandate_key = ctx.accounts.mandate.key();
    ctx.accounts.mandate.set_inner(Mandate {
        principal: principal_key,
        agent,
        target_vault,
        allowed_mint,
        nonce,
        max_amount,
        spent: 0,
        expires_at,
        created_at: now,
        frozen: false,
        revoked: false,
        bump: ctx.bumps.mandate,
        sas_bump,
        _reserved: [0u8; 31],
        compliance_enforcer,
        sas_credential,
        sas_schema,
    });

    // Emit a self-CPI audit event for the newly created mandate.
    emit_cpi!(MandateCreated {
        mandate: mandate_key,
        principal: principal_key,
        agent,
        target_vault,
        allowed_mint,
        nonce,
        max_amount,
        expires_at,
        compliance_enforcer,
        sas_credential,
        sas_schema,
        timestamp: now,
    });

    Ok(())
}