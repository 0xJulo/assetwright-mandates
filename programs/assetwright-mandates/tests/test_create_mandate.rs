mod common;

use anchor_lang::prelude::Pubkey;
use assetwright_mandates::{
    error::ErrorCode,
    events::{MandateCreated, MandateRevoked},
};
use common::{
    assert_anchor_error, build_create_mandate_ix, build_create_mandate_ix_with_payer,
    build_revoke_mandate_ix, create_funded_keypair, derive_mandate_pda, extract_cpi_events,
    fetch_mandate, send_tx, setup_svm, DEFAULT_NOW, ONE_DAY_SECS,
};
use solana_keypair::Keypair;
use solana_signer::Signer;

// Creates a fresh nonce 0 mandate and verifies all fields are initialized correctly.
#[test]
fn test_create_mandate_nonce_zero() {
    let mut svm = setup_svm();
    let principal = create_funded_keypair(&mut svm);
    let agent = Pubkey::new_unique();
    let vault = Pubkey::new_unique();
    let usdc_mint = Pubkey::new_unique();
    let enforcer = Pubkey::new_unique();
    let sas_cred = Pubkey::new_unique();
    let sas_schema = Pubkey::new_unique();

    let max_amount = 5_000_000_000;
    let expires_at = DEFAULT_NOW + 30 * ONE_DAY_SECS;
    let (mandate_pda, expected_bump) =
        derive_mandate_pda(&principal.pubkey(), &agent, &vault, &usdc_mint, 0);

    let ix = build_create_mandate_ix(
        principal.pubkey(),
        agent,
        vault,
        usdc_mint,
        0,
        max_amount,
        expires_at,
        Some(enforcer),
        Some(sas_cred),
        Some(sas_schema),
        None,
    );

    let res = send_tx(&mut svm, &[ix], &principal, &[&principal]);
    assert!(res.is_ok(), "create_mandate failed: {:?}", res.err());

    let mandate = fetch_mandate(&svm, &mandate_pda);
    assert_eq!(mandate.principal, principal.pubkey());
    assert_eq!(mandate.agent, agent);
    assert_eq!(mandate.target_vault, vault);
    assert_eq!(mandate.allowed_mint, usdc_mint);
    assert_eq!(mandate.nonce, 0);
    assert_eq!(mandate.max_amount, max_amount);
    assert_eq!(mandate.spent, 0);
    assert_eq!(mandate.expires_at, expires_at);
    assert_eq!(mandate.compliance_enforcer, Some(enforcer));
    assert_eq!(mandate.sas_credential, Some(sas_cred));
    assert_eq!(mandate.sas_schema, Some(sas_schema));
    assert!(!mandate.frozen);
    assert!(!mandate.revoked);
    assert_eq!(mandate.created_at, DEFAULT_NOW);
    assert_eq!(mandate.bump, expected_bump);
}

// Replaces nonce 0 with nonce 1 and verifies nonce 0 is auto-revoked while nonce 1 starts active.
#[test]
fn test_create_mandate_replaces_and_auto_revokes_previous() {
    let mut svm = setup_svm();
    let principal = create_funded_keypair(&mut svm);
    let agent = Pubkey::new_unique();
    let vault = Pubkey::new_unique();
    let usdc_mint = Pubkey::new_unique();
    let expires_at = DEFAULT_NOW + 30 * ONE_DAY_SECS;

    let (pda_0, _) = derive_mandate_pda(&principal.pubkey(), &agent, &vault, &usdc_mint, 0);
    let (pda_1, _) = derive_mandate_pda(&principal.pubkey(), &agent, &vault, &usdc_mint, 1);

    // Create nonce 0.
    let ix_0 = build_create_mandate_ix(
        principal.pubkey(),
        agent,
        vault,
        usdc_mint,
        0,
        5_000_000_000,
        expires_at,
        None,
        None,
        None,
        None,
    );
    assert!(send_tx(&mut svm, &[ix_0], &principal, &[&principal]).is_ok());
    assert!(!fetch_mandate(&svm, &pda_0).revoked);

    // Create nonce 1 passing nonce 0 as previous_mandate; nonce 0 should be auto-revoked.
    let ix_1 = build_create_mandate_ix(
        principal.pubkey(),
        agent,
        vault,
        usdc_mint,
        1,
        10_000_000_000,
        expires_at + 30 * ONE_DAY_SECS,
        None,
        None,
        None,
        Some(pda_0),
    );
    let res = send_tx(&mut svm, &[ix_1], &principal, &[&principal]);
    assert!(res.is_ok(), "replacement mandate failed: {:?}", res.err());

    let prev = fetch_mandate(&svm, &pda_0);
    assert!(prev.revoked);
    assert_eq!(prev.max_amount, 5_000_000_000);

    let next = fetch_mandate(&svm, &pda_1);
    assert_eq!(next.nonce, 1);
    assert!(!next.revoked);
    assert_eq!(next.spent, 0);
    assert_eq!(next.max_amount, 10_000_000_000);
}

// Rejects duplicate nonces, unexpected/missing previous mandates, skipped nonces, and mismatched tuples.
#[test]
fn test_reject_duplicate_and_invalid_previous_mandate() {
    let mut svm = setup_svm();
    let principal = create_funded_keypair(&mut svm);
    let agent = Pubkey::new_unique();
    let vault = Pubkey::new_unique();
    let usdc_mint = Pubkey::new_unique();
    let other_mint = Pubkey::new_unique();
    let expires_at = DEFAULT_NOW + 30 * ONE_DAY_SECS;

    let (pda_0, _) = derive_mandate_pda(&principal.pubkey(), &agent, &vault, &usdc_mint, 0);
    let (other_pda_0, _) = derive_mandate_pda(&principal.pubkey(), &agent, &vault, &other_mint, 0);

    // Create valid nonce 0 mandates for two different mints.
    let ix_0 = build_create_mandate_ix(
        principal.pubkey(),
        agent,
        vault,
        usdc_mint,
        0,
        5_000,
        expires_at,
        None,
        None,
        None,
        None,
    );
    assert!(send_tx(&mut svm, &[ix_0], &principal, &[&principal]).is_ok());

    let ix_other = build_create_mandate_ix(
        principal.pubkey(),
        agent,
        vault,
        other_mint,
        0,
        5_000,
        expires_at,
        None,
        None,
        None,
        None,
    );
    assert!(send_tx(&mut svm, &[ix_other], &principal, &[&principal]).is_ok());

    // Duplicate nonce 0 must fail.
    let dup_ix = build_create_mandate_ix(
        principal.pubkey(),
        agent,
        vault,
        usdc_mint,
        0,
        9_000,
        expires_at,
        None,
        None,
        None,
        None,
    );
    assert!(send_tx(&mut svm, &[dup_ix], &principal, &[&principal]).is_err());

    // Nonce 0 with a previous_mandate supplied must fail.
    let third_mint = Pubkey::new_unique();
    let bad_zero_ix = build_create_mandate_ix(
        principal.pubkey(),
        agent,
        vault,
        third_mint,
        0,
        5_000,
        expires_at,
        None,
        None,
        None,
        Some(pda_0),
    );
    let res = send_tx(&mut svm, &[bad_zero_ix], &principal, &[&principal]);
    assert_anchor_error(&res, ErrorCode::InvalidPreviousMandate);

    // Nonce 1 without previous_mandate must fail.
    let missing_prev_ix = build_create_mandate_ix(
        principal.pubkey(),
        agent,
        vault,
        usdc_mint,
        1,
        5_000,
        expires_at,
        None,
        None,
        None,
        None,
    );
    let res = send_tx(&mut svm, &[missing_prev_ix], &principal, &[&principal]);
    assert_anchor_error(&res, ErrorCode::InvalidPreviousMandate);

    // Skipping to nonce 2 with nonce 0 as previous_mandate must fail.
    let skip_nonce_ix = build_create_mandate_ix(
        principal.pubkey(),
        agent,
        vault,
        usdc_mint,
        2,
        5_000,
        expires_at,
        None,
        None,
        None,
        Some(pda_0),
    );
    let res = send_tx(&mut svm, &[skip_nonce_ix], &principal, &[&principal]);
    assert_anchor_error(&res, ErrorCode::InvalidPreviousMandate);

    // Nonce 1 with a previous_mandate from a different mint tuple must fail.
    let wrong_tuple_ix = build_create_mandate_ix(
        principal.pubkey(),
        agent,
        vault,
        usdc_mint,
        1,
        5_000,
        expires_at,
        None,
        None,
        None,
        Some(other_pda_0),
    );
    let res = send_tx(&mut svm, &[wrong_tuple_ix], &principal, &[&principal]);
    assert_anchor_error(&res, ErrorCode::InvalidPreviousMandate);
}

// Rejects creating a mandate with a zero spend cap and leaves no account onchain.
#[test]
fn test_reject_zero_max_amount() {
    let mut svm = setup_svm();
    let principal = create_funded_keypair(&mut svm);
    let agent = Pubkey::new_unique();
    let vault = Pubkey::new_unique();
    let mint = Pubkey::new_unique();
    let (pda, _) = derive_mandate_pda(&principal.pubkey(), &agent, &vault, &mint, 0);

    let ix = build_create_mandate_ix(
        principal.pubkey(),
        agent,
        vault,
        mint,
        0,
        0,
        DEFAULT_NOW + ONE_DAY_SECS,
        None,
        None,
        None,
        None,
    );
    let res = send_tx(&mut svm, &[ix], &principal, &[&principal]);
    assert_anchor_error(&res, ErrorCode::InvalidMaxAmount);
    assert!(svm.get_account(&pda).is_none());
}

// Rejects an expiry timestamp equal to or earlier than the current onchain clock.
#[test]
fn test_reject_non_future_expiry() {
    let mut svm = setup_svm();
    let principal = create_funded_keypair(&mut svm);
    let agent = Pubkey::new_unique();
    let vault = Pubkey::new_unique();
    let mint = Pubkey::new_unique();
    let (pda, _) = derive_mandate_pda(&principal.pubkey(), &agent, &vault, &mint, 0);

    for bad_expiry in [DEFAULT_NOW, DEFAULT_NOW - 1] {
        let ix = build_create_mandate_ix(
            principal.pubkey(),
            agent,
            vault,
            mint,
            0,
            1_000,
            bad_expiry,
            None,
            None,
            None,
            None,
        );
        let res = send_tx(&mut svm, &[ix], &principal, &[&principal]);
        assert_anchor_error(&res, ErrorCode::InvalidExpiry);
    }

    assert!(svm.get_account(&pda).is_none());
}

// Rejects setting only sas_credential or only sas_schema without the matching pair.
#[test]
fn test_reject_half_configured_sas() {
    let mut svm = setup_svm();
    let principal = create_funded_keypair(&mut svm);
    let agent = Pubkey::new_unique();
    let vault = Pubkey::new_unique();
    let mint = Pubkey::new_unique();
    let expires_at = DEFAULT_NOW + ONE_DAY_SECS;

    let only_cred = build_create_mandate_ix(
        principal.pubkey(),
        agent,
        vault,
        mint,
        0,
        1_000,
        expires_at,
        None,
        Some(Pubkey::new_unique()),
        None,
        None,
    );
    let res = send_tx(&mut svm, &[only_cred], &principal, &[&principal]);
    assert_anchor_error(&res, ErrorCode::InvalidSasConfig);

    let only_schema = build_create_mandate_ix(
        principal.pubkey(),
        agent,
        vault,
        mint,
        0,
        1_000,
        expires_at,
        None,
        None,
        Some(Pubkey::new_unique()),
        None,
    );
    let res = send_tx(&mut svm, &[only_schema], &principal, &[&principal]);
    assert_anchor_error(&res, ErrorCode::InvalidSasConfig);
}

// Rejects the all-zero default pubkey on any required or optional address field.
#[test]
fn test_reject_default_pubkeys() {
    let mut svm = setup_svm();
    let principal = create_funded_keypair(&mut svm);
    let valid_agent = Pubkey::new_unique();
    let valid_vault = Pubkey::new_unique();
    let valid_mint = Pubkey::new_unique();
    let valid_cred = Pubkey::new_unique();
    let valid_schema = Pubkey::new_unique();
    let expires_at = DEFAULT_NOW + ONE_DAY_SECS;
    let zero = Pubkey::default();

    let cases = [
        (zero, valid_vault, valid_mint, None, None, None),
        (valid_agent, zero, valid_mint, None, None, None),
        (valid_agent, valid_vault, zero, None, None, None),
        (valid_agent, valid_vault, valid_mint, Some(zero), None, None),
        (
            valid_agent,
            valid_vault,
            valid_mint,
            None,
            Some(zero),
            Some(valid_schema),
        ),
        (
            valid_agent,
            valid_vault,
            valid_mint,
            None,
            Some(valid_cred),
            Some(zero),
        ),
    ];

    for (agent, vault, mint, enforcer, cred, schema) in cases {
        let ix = build_create_mandate_ix(
            principal.pubkey(),
            agent,
            vault,
            mint,
            0,
            1_000,
            expires_at,
            enforcer,
            cred,
            schema,
            None,
        );
        let res = send_tx(&mut svm, &[ix], &principal, &[&principal]);
        assert_anchor_error(&res, ErrorCode::InvalidPubkey);
    }
}

// Rejects creating a mandate under another wallet's principal without their signature.
#[test]
fn test_reject_unauthorized_principal_signer() {
    let mut svm = setup_svm();
    let victim = create_funded_keypair(&mut svm);
    let attacker = create_funded_keypair(&mut svm);
    let agent = Pubkey::new_unique();
    let vault = Pubkey::new_unique();
    let mint = Pubkey::new_unique();
    let (pda, _) = derive_mandate_pda(&victim.pubkey(), &agent, &vault, &mint, 0);

    // Build an instruction where `attacker` pays rent and names `victim` as principal,
    // but strip `victim`'s signer flag so only `attacker` signs.
    let mut ix = build_create_mandate_ix_with_payer(
        attacker.pubkey(),
        victim.pubkey(),
        agent,
        vault,
        mint,
        0,
        1_000,
        DEFAULT_NOW + ONE_DAY_SECS,
        None,
        None,
        None,
        None,
    );
    ix.accounts[1].is_signer = false;

    let res = send_tx(&mut svm, &[ix], &attacker, &[&attacker]);
    assert!(res.is_err(), "expected missing principal signature to fail");
    assert!(svm.get_account(&pda).is_none());
}

// Allows a separate sponsor wallet to pay rent while an unfunded principal signs authorization.
#[test]
fn test_create_mandate_with_separate_rent_payer() {
    let mut svm = setup_svm();
    let sponsor = create_funded_keypair(&mut svm);
    let unfunded_principal = Keypair::new(); // 0 SOL balance
    let agent = Pubkey::new_unique();
    let vault = Pubkey::new_unique();
    let mint = Pubkey::new_unique();
    let (pda, _) = derive_mandate_pda(&unfunded_principal.pubkey(), &agent, &vault, &mint, 0);

    let ix = build_create_mandate_ix_with_payer(
        sponsor.pubkey(),
        unfunded_principal.pubkey(),
        agent,
        vault,
        mint,
        0,
        5_000,
        DEFAULT_NOW + ONE_DAY_SECS,
        None,
        None,
        None,
        None,
    );

    let res = send_tx(&mut svm, &[ix], &sponsor, &[&sponsor, &unfunded_principal]);
    assert!(res.is_ok(), "sponsored create_mandate failed: {:?}", res.err());

    let mandate = fetch_mandate(&svm, &pda);
    assert_eq!(mandate.principal, unfunded_principal.pubkey());
    assert_eq!(mandate.max_amount, 5_000);
}

// Succeeds even if an attacker pre-funds the target Mandate PDA with lamports beforehand.
#[test]
fn test_create_mandate_succeeds_when_pda_is_prefunded() {
    let mut svm = setup_svm();
    let principal = create_funded_keypair(&mut svm);
    let agent = Pubkey::new_unique();
    let vault = Pubkey::new_unique();
    let mint = Pubkey::new_unique();
    let (pda, _) = derive_mandate_pda(&principal.pubkey(), &agent, &vault, &mint, 0);

    // Simulate lamport griefing by pre-funding the uninitialized PDA with 0.001 SOL.
    svm.airdrop(&pda, 1_000_000).unwrap();

    let ix = build_create_mandate_ix(
        principal.pubkey(),
        agent,
        vault,
        mint,
        0,
        5_000,
        DEFAULT_NOW + ONE_DAY_SECS,
        None,
        None,
        None,
        None,
    );
    let res = send_tx(&mut svm, &[ix], &principal, &[&principal]);
    assert!(res.is_ok(), "prefunded create_mandate failed: {:?}", res.err());
    assert_eq!(fetch_mandate(&svm, &pda).max_amount, 5_000);
}

// Handles multi-nonce chains (0 -> 1 -> 2) and skips duplicate MandateRevoked when previous is already revoked.
#[test]
fn test_replace_already_revoked_mandate_and_multi_nonce_chain() {
    let mut svm = setup_svm();
    let principal = create_funded_keypair(&mut svm);
    let agent = Pubkey::new_unique();
    let vault = Pubkey::new_unique();
    let mint = Pubkey::new_unique();
    let expires_at = DEFAULT_NOW + 30 * ONE_DAY_SECS;

    let (pda_0, _) = derive_mandate_pda(&principal.pubkey(), &agent, &vault, &mint, 0);
    let (pda_1, _) = derive_mandate_pda(&principal.pubkey(), &agent, &vault, &mint, 1);
    let (pda_2, _) = derive_mandate_pda(&principal.pubkey(), &agent, &vault, &mint, 2);

    // Create nonce 0 and explicitly revoke it.
    let ix_0 = build_create_mandate_ix(
        principal.pubkey(),
        agent,
        vault,
        mint,
        0,
        5_000,
        expires_at,
        None,
        None,
        None,
        None,
    );
    assert!(send_tx(&mut svm, &[ix_0], &principal, &[&principal]).is_ok());

    let revoke_0 = build_revoke_mandate_ix(principal.pubkey(), pda_0);
    assert!(send_tx(&mut svm, &[revoke_0], &principal, &[&principal]).is_ok());

    // Replace already-revoked nonce 0 with nonce 1: must emit MandateCreated only (no duplicate MandateRevoked).
    let ix_1 = build_create_mandate_ix(
        principal.pubkey(),
        agent,
        vault,
        mint,
        1,
        8_000,
        expires_at,
        None,
        None,
        None,
        Some(pda_0),
    );
    let meta_1 = send_tx(&mut svm, &[ix_1], &principal, &[&principal]).unwrap();
    assert_eq!(extract_cpi_events::<MandateRevoked>(&meta_1).len(), 0);
    let created_1 = extract_cpi_events::<MandateCreated>(&meta_1);
    assert_eq!(created_1.len(), 1);
    assert_eq!(created_1[0].nonce, 1);

    // Replace active nonce 1 with nonce 2: must auto-revoke nonce 1 and emit both events.
    let ix_2 = build_create_mandate_ix(
        principal.pubkey(),
        agent,
        vault,
        mint,
        2,
        12_000,
        expires_at,
        None,
        None,
        None,
        Some(pda_1),
    );
    let meta_2 = send_tx(&mut svm, &[ix_2], &principal, &[&principal]).unwrap();
    let revoked_1 = extract_cpi_events::<MandateRevoked>(&meta_2);
    assert_eq!(revoked_1.len(), 1);
    assert_eq!(revoked_1[0].mandate, pda_1);
    let created_2 = extract_cpi_events::<MandateCreated>(&meta_2);
    assert_eq!(created_2.len(), 1);
    assert_eq!(created_2[0].mandate, pda_2);
    assert_eq!(created_2[0].nonce, 2);

    assert!(fetch_mandate(&svm, &pda_1).revoked);
    assert!(!fetch_mandate(&svm, &pda_2).revoked);
}

// Rejects previous_mandate PDAs belonging to a different principal, agent, or target vault.
#[test]
fn test_reject_previous_mandate_wrong_principal_agent_or_vault() {
    let mut svm = setup_svm();
    let principal_a = create_funded_keypair(&mut svm);
    let principal_b = create_funded_keypair(&mut svm);
    let agent_a = Pubkey::new_unique();
    let agent_b = Pubkey::new_unique();
    let vault_a = Pubkey::new_unique();
    let vault_b = Pubkey::new_unique();
    let mint = Pubkey::new_unique();
    let expires_at = DEFAULT_NOW + ONE_DAY_SECS;

    // Create three valid nonce 0 mandates that each differ on one tuple dimension.
    let (diff_principal_pda, _) =
        derive_mandate_pda(&principal_b.pubkey(), &agent_a, &vault_a, &mint, 0);
    let (diff_agent_pda, _) =
        derive_mandate_pda(&principal_a.pubkey(), &agent_b, &vault_a, &mint, 0);
    let (diff_vault_pda, _) =
        derive_mandate_pda(&principal_a.pubkey(), &agent_a, &vault_b, &mint, 0);

    for (signer, agent, vault) in [
        (&principal_b, agent_a, vault_a),
        (&principal_a, agent_b, vault_a),
        (&principal_a, agent_a, vault_b),
    ] {
        let ix = build_create_mandate_ix(
            signer.pubkey(),
            agent,
            vault,
            mint,
            0,
            5_000,
            expires_at,
            None,
            None,
            None,
            None,
        );
        assert!(send_tx(&mut svm, &[ix], signer, &[signer]).is_ok());
    }

    // Attempting to create nonce 1 for (principal_a, agent_a, vault_a, mint) with any mismatched previous fails.
    for wrong_prev in [diff_principal_pda, diff_agent_pda, diff_vault_pda] {
        let ix = build_create_mandate_ix(
            principal_a.pubkey(),
            agent_a,
            vault_a,
            mint,
            1,
            5_000,
            expires_at,
            None,
            None,
            None,
            Some(wrong_prev),
        );
        let res = send_tx(&mut svm, &[ix], &principal_a, &[&principal_a]);
        assert_anchor_error(&res, ErrorCode::InvalidPreviousMandate);
    }
}
