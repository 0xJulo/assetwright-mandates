mod common;

use anchor_lang::{prelude::Pubkey, AccountSerialize};
use assetwright_mandates::{error::ErrorCode, events::MandateUpdated, state::Mandate};
use common::{
    assert_anchor_error, build_create_mandate_ix, build_freeze_mandate_ix,
    build_revoke_mandate_ix, build_unfreeze_mandate_ix, build_update_mandate_ix,
    create_funded_keypair, derive_mandate_pda, extract_cpi_events, fetch_mandate, send_tx,
    set_mandate_spent, setup_svm, warp_clock, DEFAULT_NOW, ONE_DAY_SECS,
};
use litesvm::LiteSVM;
use solana_keypair::Keypair;
use solana_signer::Signer;

// Helper that creates an active nonce 0 mandate and returns its PDA and default settings.
fn create_active_mandate(
    svm: &mut LiteSVM,
    principal: &Keypair,
    enforcer: Option<Pubkey>,
) -> (Pubkey, Pubkey, Pubkey, Pubkey, i64) {
    let agent = Pubkey::new_unique();
    let vault = Pubkey::new_unique();
    let mint = Pubkey::new_unique();
    let expires_at = DEFAULT_NOW + 30 * ONE_DAY_SECS;
    let (pda, _) = derive_mandate_pda(&principal.pubkey(), &agent, &vault, &mint, 0);

    let ix = build_create_mandate_ix(
        principal.pubkey(),
        agent,
        vault,
        mint,
        0,
        5_000,
        expires_at,
        enforcer,
        None,
        None,
        None,
    );
    assert!(send_tx(svm, &[ix], principal, &[principal]).is_ok());

    (pda, agent, vault, mint, expires_at)
}

// Revoking a mandate marks it permanently revoked while keeping the account and spent history onchain.
#[test]
fn test_revoke_mandate_preserves_account_and_spend_history() {
    let mut svm = setup_svm();
    let principal = create_funded_keypair(&mut svm);
    let (pda, _, _, _, expires_at) = create_active_mandate(&mut svm, &principal, None);
    set_mandate_spent(&mut svm, &pda, 1_500);

    let ix = build_revoke_mandate_ix(principal.pubkey(), pda);
    assert!(send_tx(&mut svm, &[ix], &principal, &[&principal]).is_ok());

    let mandate = fetch_mandate(&svm, &pda);
    assert!(mandate.revoked);
    assert_eq!(mandate.spent, 1_500);
    assert_eq!(mandate.max_amount, 5_000);
    assert_eq!(mandate.expires_at, expires_at);
}

// Rejects revoking an already-revoked mandate and blocks non-principal wallets from revoking.
#[test]
fn test_reject_double_revoke_and_unauthorized_revoke() {
    let mut svm = setup_svm();
    let principal = create_funded_keypair(&mut svm);
    let enforcer = create_funded_keypair(&mut svm);
    let stranger = create_funded_keypair(&mut svm);
    let (pda, _, _, _, _) = create_active_mandate(&mut svm, &principal, Some(enforcer.pubkey()));

    // Non-principals (compliance enforcer or stranger) must get UnauthorizedPrincipal.
    for caller in [&enforcer, &stranger] {
        let ix = build_revoke_mandate_ix(caller.pubkey(), pda);
        let res = send_tx(&mut svm, &[ix], caller, &[caller]);
        assert_anchor_error(&res, ErrorCode::UnauthorizedPrincipal);
    }
    assert!(!fetch_mandate(&svm, &pda).revoked);

    // Principal revokes once (succeeds), then revoking a second time must fail.
    let revoke_1 = build_revoke_mandate_ix(principal.pubkey(), pda);
    assert!(send_tx(&mut svm, &[revoke_1], &principal, &[&principal]).is_ok());

    let revoke_2 = build_revoke_mandate_ix(principal.pubkey(), pda);
    let res = send_tx(&mut svm, &[revoke_2], &principal, &[&principal]);
    assert_anchor_error(&res, ErrorCode::MandateAlreadyRevoked);
}

// Designated compliance enforcer can freeze and unfreeze a mandate while preserving cap, expiry, and spent.
#[test]
fn test_freeze_and_unfreeze_mandate_preserves_history() {
    let mut svm = setup_svm();
    let principal = create_funded_keypair(&mut svm);
    let enforcer = create_funded_keypair(&mut svm);
    let (pda, _, _, _, expires_at) =
        create_active_mandate(&mut svm, &principal, Some(enforcer.pubkey()));
    set_mandate_spent(&mut svm, &pda, 1_500);

    let freeze_ix = build_freeze_mandate_ix(enforcer.pubkey(), pda);
    assert!(send_tx(&mut svm, &[freeze_ix], &enforcer, &[&enforcer]).is_ok());

    let frozen = fetch_mandate(&svm, &pda);
    assert!(frozen.frozen);
    assert!(!frozen.revoked);
    assert_eq!(frozen.spent, 1_500);
    assert_eq!(frozen.max_amount, 5_000);
    assert_eq!(frozen.expires_at, expires_at);

    let unfreeze_ix = build_unfreeze_mandate_ix(enforcer.pubkey(), pda);
    assert!(send_tx(&mut svm, &[unfreeze_ix], &enforcer, &[&enforcer]).is_ok());

    let unfrozen = fetch_mandate(&svm, &pda);
    assert!(!unfrozen.frozen);
    assert_eq!(unfrozen.spent, 1_500);
    assert_eq!(unfrozen.max_amount, 5_000);
    assert_eq!(unfrozen.expires_at, expires_at);
}

// Rejects double-freeze, unfreezing an active mandate, and freezing or unfreezing a revoked mandate.
#[test]
fn test_reject_invalid_freeze_and_unfreeze_transitions() {
    let mut svm = setup_svm();
    let principal = create_funded_keypair(&mut svm);
    let enforcer = create_funded_keypair(&mut svm);
    let (pda, _, _, _, _) = create_active_mandate(&mut svm, &principal, Some(enforcer.pubkey()));

    // Cannot unfreeze when not frozen.
    let unfreeze_active = build_unfreeze_mandate_ix(enforcer.pubkey(), pda);
    let res = send_tx(&mut svm, &[unfreeze_active], &enforcer, &[&enforcer]);
    assert_anchor_error(&res, ErrorCode::MandateNotFrozen);

    // Freeze once, then double-freeze must fail.
    let freeze_1 = build_freeze_mandate_ix(enforcer.pubkey(), pda);
    assert!(send_tx(&mut svm, &[freeze_1], &enforcer, &[&enforcer]).is_ok());

    let freeze_2 = build_freeze_mandate_ix(enforcer.pubkey(), pda);
    let res = send_tx(&mut svm, &[freeze_2], &enforcer, &[&enforcer]);
    assert_anchor_error(&res, ErrorCode::MandateAlreadyFrozen);

    // Principal revokes the frozen mandate; re-freezing must fail with MandateRevoked,
    // while unfreezing is permitted to clear the compliance hold (keeping revoked = true).
    let revoke_ix = build_revoke_mandate_ix(principal.pubkey(), pda);
    assert!(send_tx(&mut svm, &[revoke_ix], &principal, &[&principal]).is_ok());

    let freeze_revoked = build_freeze_mandate_ix(enforcer.pubkey(), pda);
    let res = send_tx(&mut svm, &[freeze_revoked], &enforcer, &[&enforcer]);
    assert_anchor_error(&res, ErrorCode::MandateRevoked);

    let unfreeze_revoked = build_unfreeze_mandate_ix(enforcer.pubkey(), pda);
    assert!(send_tx(&mut svm, &[unfreeze_revoked], &enforcer, &[&enforcer]).is_ok());

    let after_clear = fetch_mandate(&svm, &pda);
    assert!(after_clear.revoked);
    assert!(!after_clear.frozen);

    // Once cleared, unfreezing again must fail with MandateNotFrozen.
    let unfreeze_again = build_unfreeze_mandate_ix(enforcer.pubkey(), pda);
    let res = send_tx(&mut svm, &[unfreeze_again], &enforcer, &[&enforcer]);
    assert_anchor_error(&res, ErrorCode::MandateNotFrozen);
}

// Blocks replacing a frozen mandate (even if revoked first) until the compliance enforcer unfreezes it.
#[test]
fn test_reject_replacing_frozen_mandate_until_unfrozen() {
    let mut svm = setup_svm();
    let principal = create_funded_keypair(&mut svm);
    let enforcer = create_funded_keypair(&mut svm);
    let (pda_0, agent, vault, mint, expires_at) =
        create_active_mandate(&mut svm, &principal, Some(enforcer.pubkey()));
    let (pda_1, _) = derive_mandate_pda(&principal.pubkey(), &agent, &vault, &mint, 1);

    // Compliance enforcer freezes nonce 0.
    let freeze_ix = build_freeze_mandate_ix(enforcer.pubkey(), pda_0);
    assert!(send_tx(&mut svm, &[freeze_ix], &enforcer, &[&enforcer]).is_ok());

    // Direct replacement with nonce 1 must fail with MandateFrozen.
    let replace_ix = build_create_mandate_ix(
        principal.pubkey(),
        agent,
        vault,
        mint,
        1,
        5_000,
        expires_at,
        Some(enforcer.pubkey()),
        None,
        None,
        Some(pda_0),
    );
    let res = send_tx(&mut svm, &[replace_ix.clone()], &principal, &[&principal]);
    assert_anchor_error(&res, ErrorCode::MandateFrozen);

    // Even if the principal revokes nonce 0 first, replacement must still fail while frozen.
    let revoke_ix = build_revoke_mandate_ix(principal.pubkey(), pda_0);
    assert!(send_tx(&mut svm, &[revoke_ix], &principal, &[&principal]).is_ok());

    let res = send_tx(&mut svm, &[replace_ix.clone()], &principal, &[&principal]);
    assert_anchor_error(&res, ErrorCode::MandateFrozen);

    // Once compliance clears the freeze hold, nonce 0 stays revoked and nonce 1 succeeds.
    let unfreeze_ix = build_unfreeze_mandate_ix(enforcer.pubkey(), pda_0);
    assert!(send_tx(&mut svm, &[unfreeze_ix], &enforcer, &[&enforcer]).is_ok());

    assert!(send_tx(&mut svm, &[replace_ix], &principal, &[&principal]).is_ok());
    assert!(fetch_mandate(&svm, &pda_0).revoked);
    assert!(!fetch_mandate(&svm, &pda_1).revoked);
    assert!(!fetch_mandate(&svm, &pda_1).frozen);
}

// Rejects freeze/unfreeze calls when no enforcer is set or when signed by any other wallet.
#[test]
fn test_reject_unauthorized_or_missing_compliance_enforcer() {
    let mut svm = setup_svm();
    let principal = create_funded_keypair(&mut svm);
    let enforcer = create_funded_keypair(&mut svm);
    let stranger = create_funded_keypair(&mut svm);

    // Mandate with no compliance enforcer set.
    let (pda_no_enforcer, _, _, _, _) = create_active_mandate(&mut svm, &principal, None);
    let freeze_none = build_freeze_mandate_ix(principal.pubkey(), pda_no_enforcer);
    let res = send_tx(&mut svm, &[freeze_none], &principal, &[&principal]);
    assert_anchor_error(&res, ErrorCode::NoComplianceEnforcer);

    let unfreeze_none = build_unfreeze_mandate_ix(stranger.pubkey(), pda_no_enforcer);
    let res = send_tx(&mut svm, &[unfreeze_none], &stranger, &[&stranger]);
    assert_anchor_error(&res, ErrorCode::NoComplianceEnforcer);

    // Mandate with an enforcer set: principal and stranger cannot freeze or unfreeze it.
    let (pda_with_enforcer, _, _, _, _) =
        create_active_mandate(&mut svm, &principal, Some(enforcer.pubkey()));

    for caller in [&principal, &stranger] {
        let ix = build_freeze_mandate_ix(caller.pubkey(), pda_with_enforcer);
        let res = send_tx(&mut svm, &[ix], caller, &[caller]);
        assert_anchor_error(&res, ErrorCode::UnauthorizedComplianceEnforcer);
    }

    let freeze_ok = build_freeze_mandate_ix(enforcer.pubkey(), pda_with_enforcer);
    assert!(send_tx(&mut svm, &[freeze_ok], &enforcer, &[&enforcer]).is_ok());

    for caller in [&principal, &stranger] {
        let ix = build_unfreeze_mandate_ix(caller.pubkey(), pda_with_enforcer);
        let res = send_tx(&mut svm, &[ix], caller, &[caller]);
        assert_anchor_error(&res, ErrorCode::UnauthorizedComplianceEnforcer);
    }
}

// Principal can raise max_amount and extend expires_at in place without altering spent or immutable fields.
#[test]
fn test_update_mandate_cap_and_expiry() {
    let mut svm = setup_svm();
    let principal = create_funded_keypair(&mut svm);
    let enforcer = Pubkey::new_unique();
    let (pda, agent, vault, mint, expires_at) =
        create_active_mandate(&mut svm, &principal, Some(enforcer));
    set_mandate_spent(&mut svm, &pda, 1_500);

    let new_expiry = expires_at + 30 * ONE_DAY_SECS;
    let ix = build_update_mandate_ix(principal.pubkey(), pda, Some(10_000), Some(new_expiry));
    assert!(send_tx(&mut svm, &[ix], &principal, &[&principal]).is_ok());

    let mandate = fetch_mandate(&svm, &pda);
    assert_eq!(mandate.max_amount, 10_000);
    assert_eq!(mandate.expires_at, new_expiry);
    assert_eq!(mandate.spent, 1_500);
    assert_eq!(mandate.agent, agent);
    assert_eq!(mandate.target_vault, vault);
    assert_eq!(mandate.allowed_mint, mint);
    assert_eq!(mandate.compliance_enforcer, Some(enforcer));
}

// Lowering max_amount to a positive value below spent clamps max_amount to spent instead of reverting.
#[test]
fn test_update_mandate_clamps_cap_below_spent() {
    let mut svm = setup_svm();
    let principal = create_funded_keypair(&mut svm);
    let (pda, _, _, _, _) = create_active_mandate(&mut svm, &principal, None);
    set_mandate_spent(&mut svm, &pda, 1_500);

    let ix = build_update_mandate_ix(principal.pubkey(), pda, Some(1_000), None);
    assert!(send_tx(&mut svm, &[ix], &principal, &[&principal]).is_ok());

    let mandate = fetch_mandate(&svm, &pda);
    assert_eq!(mandate.max_amount, 1_500);
    assert_eq!(mandate.spent, 1_500);
}

// Rejects empty updates, zero spend caps, and expiry timestamps equal to or earlier than current time.
#[test]
fn test_update_mandate_rejects_empty_zero_and_past_expiry() {
    let mut svm = setup_svm();
    let principal = create_funded_keypair(&mut svm);
    let (pda, _, _, _, expires_at) = create_active_mandate(&mut svm, &principal, None);

    let empty_ix = build_update_mandate_ix(principal.pubkey(), pda, None, None);
    assert_anchor_error(
        &send_tx(&mut svm, &[empty_ix], &principal, &[&principal]),
        ErrorCode::EmptyUpdate,
    );

    let zero_cap_ix = build_update_mandate_ix(principal.pubkey(), pda, Some(0), None);
    assert_anchor_error(
        &send_tx(&mut svm, &[zero_cap_ix], &principal, &[&principal]),
        ErrorCode::InvalidMaxAmount,
    );

    for bad_expiry in [DEFAULT_NOW, DEFAULT_NOW - 1] {
        let past_ix = build_update_mandate_ix(principal.pubkey(), pda, None, Some(bad_expiry));
        assert_anchor_error(
            &send_tx(&mut svm, &[past_ix], &principal, &[&principal]),
            ErrorCode::InvalidExpiry,
        );
    }

    let mandate = fetch_mandate(&svm, &pda);
    assert_eq!(mandate.max_amount, 5_000);
    assert_eq!(mandate.expires_at, expires_at);
}

// Blocks cap-only updates on an already-expired mandate while allowing renewal with a new future expiry.
#[test]
fn test_update_expired_mandate_requires_new_expiry() {
    let mut svm = setup_svm();
    let principal = create_funded_keypair(&mut svm);
    let (pda, _, _, _, expires_at) = create_active_mandate(&mut svm, &principal, None);

    // Warp clock past the mandate's expiry timestamp.
    warp_clock(&mut svm, expires_at);

    // Cap-only update on an expired mandate must fail.
    let cap_only_ix = build_update_mandate_ix(principal.pubkey(), pda, Some(8_000), None);
    assert_anchor_error(
        &send_tx(&mut svm, &[cap_only_ix], &principal, &[&principal]),
        ErrorCode::MandateExpired,
    );

    // Providing a new future expiry succeeds and revives the mandate.
    let renewed_expiry = expires_at + 15 * ONE_DAY_SECS;
    let renew_ix =
        build_update_mandate_ix(principal.pubkey(), pda, Some(8_000), Some(renewed_expiry));
    assert!(send_tx(&mut svm, &[renew_ix], &principal, &[&principal]).is_ok());

    let mandate = fetch_mandate(&svm, &pda);
    assert_eq!(mandate.max_amount, 8_000);
    assert_eq!(mandate.expires_at, renewed_expiry);
}

// Rejects updates while frozen or revoked, and blocks non-principal callers with UnauthorizedPrincipal.
#[test]
fn test_reject_update_on_frozen_revoked_or_unauthorized_caller() {
    let mut svm = setup_svm();
    let principal = create_funded_keypair(&mut svm);
    let enforcer = create_funded_keypair(&mut svm);
    let stranger = create_funded_keypair(&mut svm);
    let (pda, _, _, _, _) = create_active_mandate(&mut svm, &principal, Some(enforcer.pubkey()));

    // Non-principals cannot update.
    for caller in [&enforcer, &stranger] {
        let ix = build_update_mandate_ix(caller.pubkey(), pda, Some(9_000), None);
        let res = send_tx(&mut svm, &[ix], caller, &[caller]);
        assert_anchor_error(&res, ErrorCode::UnauthorizedPrincipal);
    }

    // Freeze mandate -> Principal cannot update while frozen.
    let freeze_ix = build_freeze_mandate_ix(enforcer.pubkey(), pda);
    assert!(send_tx(&mut svm, &[freeze_ix], &enforcer, &[&enforcer]).is_ok());

    let update_frozen = build_update_mandate_ix(principal.pubkey(), pda, Some(9_000), None);
    assert_anchor_error(
        &send_tx(&mut svm, &[update_frozen], &principal, &[&principal]),
        ErrorCode::MandateFrozen,
    );

    // Revoke mandate -> Principal cannot update once revoked.
    let revoke_ix = build_revoke_mandate_ix(principal.pubkey(), pda);
    assert!(send_tx(&mut svm, &[revoke_ix], &principal, &[&principal]).is_ok());

    let update_revoked = build_update_mandate_ix(principal.pubkey(), pda, Some(9_000), None);
    assert_anchor_error(
        &send_tx(&mut svm, &[update_revoked], &principal, &[&principal]),
        ErrorCode::MandateRevoked,
    );
}

// Rejects lifecycle instructions when the genuine authority pubkey is passed with is_signer = false.
#[test]
fn test_reject_missing_signer_flags_on_lifecycle_instructions() {
    let mut svm = setup_svm();
    let principal = create_funded_keypair(&mut svm);
    let enforcer = create_funded_keypair(&mut svm);
    let attacker = create_funded_keypair(&mut svm);
    let (pda, _, _, _, _) = create_active_mandate(&mut svm, &principal, Some(enforcer.pubkey()));

    // Strip signer bit on update, revoke, and freeze while attacker pays/signs.
    let mut update_ix = build_update_mandate_ix(principal.pubkey(), pda, Some(9_000), None);
    update_ix.accounts[0].is_signer = false;
    assert!(send_tx(&mut svm, &[update_ix], &attacker, &[&attacker]).is_err());

    let mut revoke_ix = build_revoke_mandate_ix(principal.pubkey(), pda);
    revoke_ix.accounts[0].is_signer = false;
    assert!(send_tx(&mut svm, &[revoke_ix], &attacker, &[&attacker]).is_err());

    let mut freeze_ix = build_freeze_mandate_ix(enforcer.pubkey(), pda);
    freeze_ix.accounts[0].is_signer = false;
    assert!(send_tx(&mut svm, &[freeze_ix], &attacker, &[&attacker]).is_err());

    // Legitimately freeze, then strip signer bit on unfreeze.
    let real_freeze = build_freeze_mandate_ix(enforcer.pubkey(), pda);
    assert!(send_tx(&mut svm, &[real_freeze], &enforcer, &[&enforcer]).is_ok());

    let mut unfreeze_ix = build_unfreeze_mandate_ix(enforcer.pubkey(), pda);
    unfreeze_ix.accounts[0].is_signer = false;
    assert!(send_tx(&mut svm, &[unfreeze_ix], &attacker, &[&attacker]).is_err());
    assert!(fetch_mandate(&svm, &pda).frozen);
}

// Rejects counterfeit foreign-owned accounts containing forged Mandate bytes on lifecycle calls.
#[test]
fn test_reject_counterfeit_mandate_account() {
    let mut svm = setup_svm();
    let principal = create_funded_keypair(&mut svm);
    let enforcer = create_funded_keypair(&mut svm);
    let fake_pda = Pubkey::new_unique();

    // Serialize a genuine-looking Mandate struct into a System-owned fake account.
    let forged = Mandate {
        principal: principal.pubkey(),
        agent: Pubkey::new_unique(),
        target_vault: Pubkey::new_unique(),
        allowed_mint: Pubkey::new_unique(),
        nonce: 0,
        max_amount: 5_000,
        spent: 0,
        expires_at: DEFAULT_NOW + 30 * ONE_DAY_SECS,
        created_at: DEFAULT_NOW,
        frozen: false,
        revoked: false,
        bump: 255,
        sas_bump: 0,
        _reserved: [0u8; 31],
        compliance_enforcer: Some(enforcer.pubkey()),
        sas_credential: None,
        sas_schema: None,
    };
    let mut data = Vec::new();
    forged.try_serialize(&mut data).unwrap();
    svm.airdrop(&fake_pda, 10_000_000).unwrap();
    let mut fake_account = svm.get_account(&fake_pda).unwrap();
    fake_account.data = data;
    svm.set_account(fake_pda, fake_account).unwrap();

    let update_ix = build_update_mandate_ix(principal.pubkey(), fake_pda, Some(9_000), None);
    assert!(send_tx(&mut svm, &[update_ix], &principal, &[&principal]).is_err());

    let revoke_ix = build_revoke_mandate_ix(principal.pubkey(), fake_pda);
    assert!(send_tx(&mut svm, &[revoke_ix], &principal, &[&principal]).is_err());

    let freeze_ix = build_freeze_mandate_ix(enforcer.pubkey(), fake_pda);
    assert!(send_tx(&mut svm, &[freeze_ix], &enforcer, &[&enforcer]).is_err());
}

// Verifies MandateUpdated self-CPI event payloads (including clamped caps), expiry-only updates, and unclamped reductions.
#[test]
fn test_update_mandate_emits_clamped_event_and_supports_expiry_only() {
    let mut svm = setup_svm();
    let principal = create_funded_keypair(&mut svm);
    let (pda, _, _, _, expires_at) = create_active_mandate(&mut svm, &principal, None);
    set_mandate_spent(&mut svm, &pda, 1_500);

    // Unclamped cap reduction above spent (5,000 -> 2,500).
    let reduce_ix = build_update_mandate_ix(principal.pubkey(), pda, Some(2_500), None);
    let meta = send_tx(&mut svm, &[reduce_ix], &principal, &[&principal]).unwrap();
    let events = extract_cpi_events::<MandateUpdated>(&meta);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].old_max_amount, 5_000);
    assert_eq!(events[0].new_max_amount, 2_500);
    assert_eq!(events[0].old_expires_at, expires_at);
    assert_eq!(events[0].new_expires_at, expires_at);

    // Clamped cap reduction below spent (2,500 -> requested 1,000, clamped to 1,500).
    let clamp_ix = build_update_mandate_ix(principal.pubkey(), pda, Some(1_000), None);
    let meta = send_tx(&mut svm, &[clamp_ix], &principal, &[&principal]).unwrap();
    let events = extract_cpi_events::<MandateUpdated>(&meta);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].old_max_amount, 2_500);
    assert_eq!(events[0].new_max_amount, 1_500);

    // Expiry-only update (shortening expiry while still in the future).
    let shorter_expiry = DEFAULT_NOW + 5 * ONE_DAY_SECS;
    let expiry_ix = build_update_mandate_ix(principal.pubkey(), pda, None, Some(shorter_expiry));
    let meta = send_tx(&mut svm, &[expiry_ix], &principal, &[&principal]).unwrap();
    let events = extract_cpi_events::<MandateUpdated>(&meta);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].old_expires_at, expires_at);
    assert_eq!(events[0].new_expires_at, shorter_expiry);
}

// Verifies freezing an expired mandate blocks renewal until unfrozen, and revoking an expired mandate permanently blocks renewal.
#[test]
fn test_expired_mandate_freeze_and_revoke_interactions() {
    let mut svm = setup_svm();
    let principal = create_funded_keypair(&mut svm);
    let enforcer = create_funded_keypair(&mut svm);
    let (pda, _, _, _, expires_at) =
        create_active_mandate(&mut svm, &principal, Some(enforcer.pubkey()));

    // Warp clock past expiry, then compliance freezes the expired mandate.
    warp_clock(&mut svm, expires_at + 10);
    let freeze_ix = build_freeze_mandate_ix(enforcer.pubkey(), pda);
    assert!(send_tx(&mut svm, &[freeze_ix], &enforcer, &[&enforcer]).is_ok());

    // Principal cannot revive an expired mandate while frozen.
    let future_expiry = expires_at + 10 * ONE_DAY_SECS;
    let renew_ix = build_update_mandate_ix(principal.pubkey(), pda, None, Some(future_expiry));
    assert_anchor_error(
        &send_tx(&mut svm, &[renew_ix.clone()], &principal, &[&principal]),
        ErrorCode::MandateFrozen,
    );

    // Unfreezing lets principal revoke; once revoked, renewal is permanently blocked.
    let unfreeze_ix = build_unfreeze_mandate_ix(enforcer.pubkey(), pda);
    assert!(send_tx(&mut svm, &[unfreeze_ix], &enforcer, &[&enforcer]).is_ok());

    let revoke_ix = build_revoke_mandate_ix(principal.pubkey(), pda);
    assert!(send_tx(&mut svm, &[revoke_ix], &principal, &[&principal]).is_ok());

    assert_anchor_error(
        &send_tx(&mut svm, &[renew_ix], &principal, &[&principal]),
        ErrorCode::MandateRevoked,
    );
}
