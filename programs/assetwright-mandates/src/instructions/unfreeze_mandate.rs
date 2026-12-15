use anchor_lang::prelude::*;

use crate::constants::MANDATE_SEED;
use crate::error::ErrorCode;
use crate::events::MandateUnfrozen;
use crate::state::Mandate;

#[event_cpi]
#[derive(Accounts)]
pub struct UnfreezeMandate<'info> {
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

pub fn handle_unfreeze_mandate(ctx: Context<UnfreezeMandate>) -> Result<()> {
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

    // Reject if not currently frozen; clearing a freeze on a revoked mandate leaves it revoked
    // while allowing the principal to issue a replacement nonce once compliance clears the hold.
    require!(mandate.frozen, ErrorCode::MandateNotFrozen);

    // Clear the freeze flag in place while preserving spend history and settings.
    mandate.frozen = false;

    let now = Clock::get()?.unix_timestamp;
    let event = MandateUnfrozen {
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
