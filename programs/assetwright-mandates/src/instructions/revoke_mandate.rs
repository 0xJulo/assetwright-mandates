use anchor_lang::prelude::*;

use crate::constants::MANDATE_SEED;
use crate::error::ErrorCode;
use crate::events::MandateRevoked;
use crate::state::Mandate;

#[event_cpi]
#[derive(Accounts)]
pub struct RevokeMandate<'info> {
    pub principal: Signer<'info>,

    // Derive seeds from the stored mandate fields so wrong-principal callers get UnauthorizedPrincipal.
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
        has_one = principal @ ErrorCode::UnauthorizedPrincipal,
    )]
    pub mandate: Account<'info, Mandate>,
}

pub fn handle_revoke_mandate(ctx: Context<RevokeMandate>) -> Result<()> {
    let mandate = &mut ctx.accounts.mandate;

    // Revocation is strictly one-way; reject if already revoked.
    require!(!mandate.revoked, ErrorCode::MandateAlreadyRevoked);

    // Mark revoked in place without closing the account or altering spend history.
    mandate.revoked = true;

    let now = Clock::get()?.unix_timestamp;
    let event = MandateRevoked {
        mandate: mandate.key(),
        principal: mandate.principal,
        agent: mandate.agent,
        target_vault: mandate.target_vault,
        spent: mandate.spent,
        timestamp: now,
    };
    emit_cpi!(event);

    Ok(())
}
