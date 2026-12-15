use anchor_lang::prelude::*;

use crate::constants::MANDATE_SEED;
use crate::error::ErrorCode;
use crate::events::MandateUpdated;
use crate::state::Mandate;

#[event_cpi]
#[derive(Accounts)]
pub struct UpdateMandate<'info> {
    pub principal: Signer<'info>,

    // Derive seeds from stored fields so wrong-principal signers get UnauthorizedPrincipal.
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

pub fn handle_update_mandate(
    ctx: Context<UpdateMandate>,
    new_max_amount: Option<u64>,
    new_expires_at: Option<i64>,
) -> Result<()> {
    let mandate = &mut ctx.accounts.mandate;

    // Reject updates on revoked or frozen mandates, or calls with no fields provided.
    require!(!mandate.revoked, ErrorCode::MandateRevoked);
    require!(!mandate.frozen, ErrorCode::MandateFrozen);
    require!(
        new_max_amount.is_some() || new_expires_at.is_some(),
        ErrorCode::EmptyUpdate
    );

    // Require any new expiry to be in the future; block cap-only edits on already-expired mandates.
    let now = Clock::get()?.unix_timestamp;
    match new_expires_at {
        Some(expires_at) => require!(expires_at > now, ErrorCode::InvalidExpiry),
        None => require!(mandate.expires_at > now, ErrorCode::MandateExpired),
    }

    // Reject a zero cap; positive values below `spent` are clamped instead of reverting.
    if let Some(cap) = new_max_amount {
        require!(cap > 0, ErrorCode::InvalidMaxAmount);
    }

    let old_max_amount = mandate.max_amount;
    let old_expires_at = mandate.expires_at;

    // Apply updates in place while preserving spent and all immutable identity/compliance fields.
    if let Some(cap) = new_max_amount {
        mandate.max_amount = cap.max(mandate.spent);
    }
    if let Some(expires_at) = new_expires_at {
        mandate.expires_at = expires_at;
    }

    let event = MandateUpdated {
        mandate: mandate.key(),
        principal: mandate.principal,
        old_max_amount,
        new_max_amount: mandate.max_amount,
        old_expires_at,
        new_expires_at: mandate.expires_at,
        timestamp: now,
    };
    emit_cpi!(event);

    Ok(())
}
