use anchor_lang::prelude::*;

use crate::constants::MANDATE_SEED;
use crate::error::ErrorCode;
use crate::events::MandateFrozen;
use crate::state::Mandate;

#[event_cpi]
#[derive(Accounts)]
pub struct FreezeMandate<'info> {
    pub compliance_enforcer: Signer<'info>,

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
    )]
    pub mandate: Account<'info, Mandate>,
}

pub fn handle_freeze_mandate(ctx: Context<FreezeMandate>) -> Result<()> {
    let mandate = &mut ctx.accounts.mandate;
    let enforcer_key = ctx.accounts.compliance_enforcer.key();

    // Verify a compliance enforcer is configured and matches the signer.
    let expected_enforcer = mandate
        .compliance_enforcer
        .ok_or(ErrorCode::NoComplianceEnforcer)?;
    require!(
        enforcer_key == expected_enforcer,
        ErrorCode::UnauthorizedComplianceEnforcer
    );

    // Reject freezing revoked or already-frozen mandates.
    require!(!mandate.revoked, ErrorCode::MandateRevoked);
    require!(!mandate.frozen, ErrorCode::MandateAlreadyFrozen);

    // Mark frozen in place while preserving spend history and settings.
    mandate.frozen = true;

    let now = Clock::get()?.unix_timestamp;
    let event = MandateFrozen {
        mandate: mandate.key(),
        principal: mandate.principal,
        agent: mandate.agent,
        target_vault: mandate.target_vault,
        compliance_enforcer: enforcer_key,
        timestamp: now,
    };
    emit_cpi!(event);

    Ok(())
}
