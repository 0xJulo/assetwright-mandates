mod common;

use anchor_lang::{prelude::Pubkey, solana_program::system_program};
use assetwright_mandates::{
    constants::{SAS_ATTESTATION_DISCRIMINATOR, SAS_PROGRAM_ID},
    error::ErrorCode,
    events::MandateVerified,
};
use common::{
    assert_anchor_error, build_create_mandate_ix, build_direct_verify_and_record_ix,
    build_freeze_mandate_ix, build_initialize_vault_ix, build_mock_deposit_ix,
    build_revoke_mandate_ix, build_unfreeze_mandate_ix, build_update_mandate_ix,
    create_funded_keypair, derive_mandate_pda, derive_mock_vault_pda, derive_sas_attestation_pda,
    extract_cpi_events, fetch_mandate, fetch_mock_vault, inject_sas_attestation, send_tx,
    setup_svm, warp_clock, DEFAULT_NOW, ONE_DAY_SECS,
};
use solana_signer::Signer;

// Executes valid deposits via MockVault Direct CPI with live SAS KYC and verifies state updates and events.
#[test]
fn test_verify_and_record_happy_path_with_sas_and_event() {
    let mut svm = setup_svm();
    let admin = create_funded_keypair(&mut svm);
    let principal = create_funded_keypair(&mut svm);
    let agent = create_funded_keypair(&mut svm);
    let enforcer = Pubkey::new_unique();
    let sas_cred = Pubkey::new_unique();
    let sas_schema = Pubkey::new_unique();
    let usdc_mint = Pubkey::new_unique();

    // Initialize regulated MockVault 0 requiring enforcer + SAS KYC.
    let (vault_pda, _) = derive_mock_vault_pda(&admin.pubkey(), 0);
    let init_vault_ix = build_initialize_vault_ix(
        admin.pubkey(),
        0,
        Some(enforcer),
        Some(sas_cred),
        Some(sas_schema),
    );
    assert!(send_tx(&mut svm, &[init_vault_ix], &admin, &[&admin]).is_ok());

    // Inject a valid SAS attestation for Principal with a future expiry.
    let (sas_pda, _) = derive_sas_attestation_pda(&sas_cred, &sas_schema, &principal.pubkey());
    inject_sas_attestation(
        &mut svm,
        sas_pda,
        SAS_PROGRAM_ID,
        SAS_ATTESTATION_DISCRIMINATOR,
        principal.pubkey(),
        sas_cred,
        sas_schema,
        b"kyc_verified",
        DEFAULT_NOW + 60 * ONE_DAY_SECS,
    );

    // Principal creates a 5,000 USDC mandate scoped to Vault 0.
    let (mandate_pda, _) = derive_mandate_pda(
        &principal.pubkey(),
        &agent.pubkey(),
        &vault_pda,
        &usdc_mint,
        0,
    );
    let create_ix = build_create_mandate_ix(
        principal.pubkey(),
        agent.pubkey(),
        vault_pda,
        usdc_mint,
        0,
        5_000,
        DEFAULT_NOW + 30 * ONE_DAY_SECS,
        Some(enforcer),
        Some(sas_cred),
        Some(sas_schema),
        None,
    );
    assert!(send_tx(&mut svm, &[create_ix], &principal, &[&principal]).is_ok());

    // Agent deposits 1,000 USDC, then 500 USDC via MockVault CPI.
    let dep_1 = build_mock_deposit_ix(
        agent.pubkey(),
        vault_pda,
        mandate_pda,
        principal.pubkey(),
        1_000,
        usdc_mint,
        Some(sas_pda),
    );
    assert!(send_tx(&mut svm, &[dep_1], &agent, &[&agent]).is_ok());

    let dep_2 = build_mock_deposit_ix(
        agent.pubkey(),
        vault_pda,
        mandate_pda,
        principal.pubkey(),
        500,
        usdc_mint,
        Some(sas_pda),
    );
    let meta = send_tx(&mut svm, &[dep_2], &agent, &[&agent]).unwrap();

    // Confirm mandate spent, vault deposit total, and emitted MandateVerified event.
    let mandate = fetch_mandate(&svm, &mandate_pda);
    assert_eq!(mandate.spent, 1_500);
    assert_eq!(fetch_mock_vault(&svm, &vault_pda).total_deposited, 1_500);

    let events = extract_cpi_events::<MandateVerified>(&meta);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].mandate, mandate_pda);
    assert_eq!(events[0].principal, principal.pubkey());
    assert_eq!(events[0].agent, agent.pubkey());
    assert_eq!(events[0].target_vault, vault_pda);
    assert_eq!(events[0].token_mint, usdc_mint);
    assert_eq!(events[0].amount, 500);
    assert_eq!(events[0].new_spent, 1_500);
    assert_eq!(events[0].remaining, 3_500);
}

// Accepts non-expiring SAS attestations (expiry == 0) and mandates that do not require SAS KYC.
#[test]
fn test_verify_and_record_accepts_non_expiring_sas_and_no_sas_mandates() {
    let mut svm = setup_svm();
    let admin = create_funded_keypair(&mut svm);
    let principal = create_funded_keypair(&mut svm);
    let agent = create_funded_keypair(&mut svm);
    let usdc_mint = Pubkey::new_unique();
    let sas_cred = Pubkey::new_unique();
    let sas_schema = Pubkey::new_unique();

    // Unregulated Vault 0 (no required enforcer or SAS).
    let (vault_0, _) = derive_mock_vault_pda(&admin.pubkey(), 0);
    let init_0 = build_initialize_vault_ix(admin.pubkey(), 0, None, None, None);
    assert!(send_tx(&mut svm, &[init_0], &admin, &[&admin]).is_ok());

    // Mandate without SAS succeeds with sas_attestation = None.
    let (mandate_no_sas, _) = derive_mandate_pda(
        &principal.pubkey(),
        &agent.pubkey(),
        &vault_0,
        &usdc_mint,
        0,
    );
    let create_no_sas = build_create_mandate_ix(
        principal.pubkey(),
        agent.pubkey(),
        vault_0,
        usdc_mint,
        0,
        5_000,
        DEFAULT_NOW + 30 * ONE_DAY_SECS,
        None,
        None,
        None,
        None,
    );
    assert!(send_tx(&mut svm, &[create_no_sas], &principal, &[&principal]).is_ok());

    let dep_no_sas = build_mock_deposit_ix(
        agent.pubkey(),
        vault_0,
        mandate_no_sas,
        principal.pubkey(),
        250,
        usdc_mint,
        None,
    );
    assert!(send_tx(&mut svm, &[dep_no_sas], &agent, &[&agent]).is_ok());
    assert_eq!(fetch_mandate(&svm, &mandate_no_sas).spent, 250);

    // Vault 1 requiring SAS with a non-expiring (expiry == 0) attestation succeeds.
    let (vault_1, _) = derive_mock_vault_pda(&admin.pubkey(), 1);
    let init_1 =
        build_initialize_vault_ix(admin.pubkey(), 1, None, Some(sas_cred), Some(sas_schema));
    assert!(send_tx(&mut svm, &[init_1], &admin, &[&admin]).is_ok());

    let (sas_pda, _) = derive_sas_attestation_pda(&sas_cred, &sas_schema, &principal.pubkey());
    inject_sas_attestation(
        &mut svm,
        sas_pda,
        SAS_PROGRAM_ID,
        SAS_ATTESTATION_DISCRIMINATOR,
        principal.pubkey(),
        sas_cred,
        sas_schema,
        &[],
        0, // Never expires
    );

    let (mandate_sas, _) = derive_mandate_pda(
        &principal.pubkey(),
        &agent.pubkey(),
        &vault_1,
        &usdc_mint,
        0,
    );
    let create_sas = build_create_mandate_ix(
        principal.pubkey(),
        agent.pubkey(),
        vault_1,
        usdc_mint,
        0,
        5_000,
        DEFAULT_NOW + 30 * ONE_DAY_SECS,
        None,
        Some(sas_cred),
        Some(sas_schema),
        None,
    );
    assert!(send_tx(&mut svm, &[create_sas], &principal, &[&principal]).is_ok());

    let dep_sas = build_mock_deposit_ix(
        agent.pubkey(),
        vault_1,
        mandate_sas,
        principal.pubkey(),
        400,
        usdc_mint,
        Some(sas_pda),
    );
    assert!(send_tx(&mut svm, &[dep_sas], &agent, &[&agent]).is_ok());
    assert_eq!(fetch_mandate(&svm, &mandate_sas).spent, 400);
}

// Rejects zero-amount deposits, over-cap deposits, and u64 overflow without mutating spent or vault balance.
#[test]
fn test_reject_zero_amount_and_spend_cap_exceeded() {
    let mut svm = setup_svm();
    let admin = create_funded_keypair(&mut svm);
    let principal = create_funded_keypair(&mut svm);
    let agent = create_funded_keypair(&mut svm);
    let usdc_mint = Pubkey::new_unique();

    let (vault_pda, _) = derive_mock_vault_pda(&admin.pubkey(), 0);
    let init_ix = build_initialize_vault_ix(admin.pubkey(), 0, None, None, None);
    assert!(send_tx(&mut svm, &[init_ix], &admin, &[&admin]).is_ok());

    let (mandate_pda, _) = derive_mandate_pda(
        &principal.pubkey(),
        &agent.pubkey(),
        &vault_pda,
        &usdc_mint,
        0,
    );
    let create_ix = build_create_mandate_ix(
        principal.pubkey(),
        agent.pubkey(),
        vault_pda,
        usdc_mint,
        0,
        5_000,
        DEFAULT_NOW + 30 * ONE_DAY_SECS,
        None,
        None,
        None,
        None,
    );
    assert!(send_tx(&mut svm, &[create_ix], &principal, &[&principal]).is_ok());

    // Zero amount must fail with InvalidAmount.
    let zero_ix = build_mock_deposit_ix(
        agent.pubkey(),
        vault_pda,
        mandate_pda,
        principal.pubkey(),
        0,
        usdc_mint,
        None,
    );
    assert_anchor_error(
        &send_tx(&mut svm, &[zero_ix], &agent, &[&agent]),
        ErrorCode::InvalidAmount,
    );

    // Spend 4,500 (succeeds), then 600 (exceeds 5,000 cap) and u64::MAX (overflow) must fail.
    let ok_ix = build_mock_deposit_ix(
        agent.pubkey(),
        vault_pda,
        mandate_pda,
        principal.pubkey(),
        4_500,
        usdc_mint,
        None,
    );
    assert!(send_tx(&mut svm, &[ok_ix], &agent, &[&agent]).is_ok());

    for bad_amount in [600, u64::MAX] {
        let over_ix = build_mock_deposit_ix(
            agent.pubkey(),
            vault_pda,
            mandate_pda,
            principal.pubkey(),
            bad_amount,
            usdc_mint,
            None,
        );
        assert_anchor_error(
            &send_tx(&mut svm, &[over_ix], &agent, &[&agent]),
            ErrorCode::SpendCapExceeded,
        );
    }

    assert_eq!(fetch_mandate(&svm, &mandate_pda).spent, 4_500);
    assert_eq!(fetch_mock_vault(&svm, &vault_pda).total_deposited, 4_500);
}

// Rejects deposits against frozen, expired, or revoked mandates and leaves spent and vault balance untouched.
#[test]
fn test_reject_frozen_expired_and_revoked_mandates() {
    let mut svm = setup_svm();
    let admin = create_funded_keypair(&mut svm);
    let principal = create_funded_keypair(&mut svm);
    let agent = create_funded_keypair(&mut svm);
    let enforcer = create_funded_keypair(&mut svm);
    let usdc_mint = Pubkey::new_unique();
    let expires_at = DEFAULT_NOW + 30 * ONE_DAY_SECS;

    let (vault_pda, _) = derive_mock_vault_pda(&admin.pubkey(), 0);
    let init_ix = build_initialize_vault_ix(admin.pubkey(), 0, Some(enforcer.pubkey()), None, None);
    assert!(send_tx(&mut svm, &[init_ix], &admin, &[&admin]).is_ok());

    let (mandate_pda, _) = derive_mandate_pda(
        &principal.pubkey(),
        &agent.pubkey(),
        &vault_pda,
        &usdc_mint,
        0,
    );
    let create_ix = build_create_mandate_ix(
        principal.pubkey(),
        agent.pubkey(),
        vault_pda,
        usdc_mint,
        0,
        5_000,
        expires_at,
        Some(enforcer.pubkey()),
        None,
        None,
        None,
    );
    assert!(send_tx(&mut svm, &[create_ix], &principal, &[&principal]).is_ok());

    let deposit_ix = build_mock_deposit_ix(
        agent.pubkey(),
        vault_pda,
        mandate_pda,
        principal.pubkey(),
        500,
        usdc_mint,
        None,
    );

    // Freeze blocks deposit with MandateFrozen; unfreezing restores access.
    let freeze_ix = build_freeze_mandate_ix(enforcer.pubkey(), mandate_pda);
    assert!(send_tx(&mut svm, &[freeze_ix], &enforcer, &[&enforcer]).is_ok());
    assert_anchor_error(
        &send_tx(&mut svm, &[deposit_ix.clone()], &agent, &[&agent]),
        ErrorCode::MandateFrozen,
    );

    let unfreeze_ix = build_unfreeze_mandate_ix(enforcer.pubkey(), mandate_pda);
    assert!(send_tx(&mut svm, &[unfreeze_ix], &enforcer, &[&enforcer]).is_ok());
    assert!(send_tx(&mut svm, &[deposit_ix.clone()], &agent, &[&agent]).is_ok());
    assert_eq!(fetch_mandate(&svm, &mandate_pda).spent, 500);

    // Warp clock to expiry -> deposit rejected with MandateExpired.
    warp_clock(&mut svm, expires_at);
    assert_anchor_error(
        &send_tx(&mut svm, &[deposit_ix.clone()], &agent, &[&agent]),
        ErrorCode::MandateExpired,
    );

    // Warp back before expiry and revoke -> deposit rejected with MandateRevoked.
    warp_clock(&mut svm, DEFAULT_NOW + ONE_DAY_SECS);
    let revoke_ix = build_revoke_mandate_ix(principal.pubkey(), mandate_pda);
    assert!(send_tx(&mut svm, &[revoke_ix], &principal, &[&principal]).is_ok());
    assert_anchor_error(
        &send_tx(&mut svm, &[deposit_ix], &agent, &[&agent]),
        ErrorCode::MandateRevoked,
    );

    assert_eq!(fetch_mandate(&svm, &mandate_pda).spent, 500);
    assert_eq!(fetch_mock_vault(&svm, &vault_pda).total_deposited, 500);
}

// Rejects deposits using a token mint different from the mandate's allowed_mint.
#[test]
fn test_reject_mint_mismatch() {
    let mut svm = setup_svm();
    let admin = create_funded_keypair(&mut svm);
    let principal = create_funded_keypair(&mut svm);
    let agent = create_funded_keypair(&mut svm);
    let usdc_mint = Pubkey::new_unique();
    let usdt_mint = Pubkey::new_unique();

    let (vault_pda, _) = derive_mock_vault_pda(&admin.pubkey(), 0);
    let init_ix = build_initialize_vault_ix(admin.pubkey(), 0, None, None, None);
    assert!(send_tx(&mut svm, &[init_ix], &admin, &[&admin]).is_ok());

    let (mandate_pda, _) = derive_mandate_pda(
        &principal.pubkey(),
        &agent.pubkey(),
        &vault_pda,
        &usdc_mint,
        0,
    );
    let create_ix = build_create_mandate_ix(
        principal.pubkey(),
        agent.pubkey(),
        vault_pda,
        usdc_mint,
        0,
        5_000,
        DEFAULT_NOW + 30 * ONE_DAY_SECS,
        None,
        None,
        None,
        None,
    );
    assert!(send_tx(&mut svm, &[create_ix], &principal, &[&principal]).is_ok());

    let wrong_mint_ix = build_mock_deposit_ix(
        agent.pubkey(),
        vault_pda,
        mandate_pda,
        principal.pubkey(),
        500,
        usdt_mint,
        None,
    );
    assert_anchor_error(
        &send_tx(&mut svm, &[wrong_mint_ix], &agent, &[&agent]),
        ErrorCode::MintMismatch,
    );
    assert_eq!(fetch_mandate(&svm, &mandate_pda).spent, 0);
    assert_eq!(fetch_mock_vault(&svm, &vault_pda).total_deposited, 0);
}

// Blocks a rogue agent from substituting a Sybil mandate belonging to a different principal.
#[test]
fn test_reject_principal_mismatch_sybil_mandate() {
    let mut svm = setup_svm();
    let admin = create_funded_keypair(&mut svm);
    let victim_principal = create_funded_keypair(&mut svm);
    let sybil_principal = create_funded_keypair(&mut svm);
    let agent = create_funded_keypair(&mut svm);
    let usdc_mint = Pubkey::new_unique();

    let (vault_pda, _) = derive_mock_vault_pda(&admin.pubkey(), 0);
    let init_ix = build_initialize_vault_ix(admin.pubkey(), 0, None, None, None);
    assert!(send_tx(&mut svm, &[init_ix], &admin, &[&admin]).is_ok());

    // Agent obtains an unlimited Sybil mandate under a secondary principal.
    let (sybil_mandate_pda, _) = derive_mandate_pda(
        &sybil_principal.pubkey(),
        &agent.pubkey(),
        &vault_pda,
        &usdc_mint,
        0,
    );
    let create_sybil = build_create_mandate_ix(
        sybil_principal.pubkey(),
        agent.pubkey(),
        vault_pda,
        usdc_mint,
        0,
        u64::MAX,
        DEFAULT_NOW + 30 * ONE_DAY_SECS,
        None,
        None,
        None,
        None,
    );
    assert!(send_tx(&mut svm, &[create_sybil], &sybil_principal, &[&sybil_principal]).is_ok());

    // Agent passes the Sybil mandate while telling the vault it acts for victim_principal.
    let attack_ix = build_mock_deposit_ix(
        agent.pubkey(),
        vault_pda,
        sybil_mandate_pda,
        victim_principal.pubkey(),
        500,
        usdc_mint,
        None,
    );
    assert_anchor_error(
        &send_tx(&mut svm, &[attack_ix], &agent, &[&agent]),
        ErrorCode::PrincipalMismatch,
    );
    assert_eq!(fetch_mock_vault(&svm, &vault_pda).total_deposited, 0);
}

// Rejects deposits signed by any wallet other than the mandate's recorded agent.
#[test]
fn test_reject_unauthorized_agent() {
    let mut svm = setup_svm();
    let admin = create_funded_keypair(&mut svm);
    let principal = create_funded_keypair(&mut svm);
    let agent_a = create_funded_keypair(&mut svm);
    let agent_b = create_funded_keypair(&mut svm);
    let usdc_mint = Pubkey::new_unique();

    let (vault_pda, _) = derive_mock_vault_pda(&admin.pubkey(), 0);
    let init_ix = build_initialize_vault_ix(admin.pubkey(), 0, None, None, None);
    assert!(send_tx(&mut svm, &[init_ix], &admin, &[&admin]).is_ok());

    let (mandate_pda, _) = derive_mandate_pda(
        &principal.pubkey(),
        &agent_a.pubkey(),
        &vault_pda,
        &usdc_mint,
        0,
    );
    let create_ix = build_create_mandate_ix(
        principal.pubkey(),
        agent_a.pubkey(),
        vault_pda,
        usdc_mint,
        0,
        5_000,
        DEFAULT_NOW + 30 * ONE_DAY_SECS,
        None,
        None,
        None,
        None,
    );
    assert!(send_tx(&mut svm, &[create_ix], &principal, &[&principal]).is_ok());

    let wrong_agent_ix = build_mock_deposit_ix(
        agent_b.pubkey(),
        vault_pda,
        mandate_pda,
        principal.pubkey(),
        500,
        usdc_mint,
        None,
    );
    assert_anchor_error(
        &send_tx(&mut svm, &[wrong_agent_ix], &agent_b, &[&agent_b]),
        ErrorCode::UnauthorizedAgent,
    );
    assert_eq!(fetch_mandate(&svm, &mandate_pda).spent, 0);
}

// Blocks another vault (Vault B) from using Vault A's mandate and blocks direct calls without Vault A's signature.
#[test]
fn test_reject_wrong_vault_and_unauthenticated_direct_call() {
    let mut svm = setup_svm();
    let admin = create_funded_keypair(&mut svm);
    let principal = create_funded_keypair(&mut svm);
    let agent = create_funded_keypair(&mut svm);
    let usdc_mint = Pubkey::new_unique();

    let (vault_a, _) = derive_mock_vault_pda(&admin.pubkey(), 0);
    let (vault_b, _) = derive_mock_vault_pda(&admin.pubkey(), 1);
    for id in [0u64, 1u64] {
        let ix = build_initialize_vault_ix(admin.pubkey(), id, None, None, None);
        assert!(send_tx(&mut svm, &[ix], &admin, &[&admin]).is_ok());
    }

    // Mandate is scoped strictly to Vault A.
    let (mandate_pda, _) = derive_mandate_pda(
        &principal.pubkey(),
        &agent.pubkey(),
        &vault_a,
        &usdc_mint,
        0,
    );
    let create_ix = build_create_mandate_ix(
        principal.pubkey(),
        agent.pubkey(),
        vault_a,
        usdc_mint,
        0,
        5_000,
        DEFAULT_NOW + 30 * ONE_DAY_SECS,
        None,
        None,
        None,
        None,
    );
    assert!(send_tx(&mut svm, &[create_ix], &principal, &[&principal]).is_ok());

    // Vault B calling verify_and_record via CPI with Vault B's PDA must fail with TargetVaultMismatch.
    let vault_b_ix = build_mock_deposit_ix(
        agent.pubkey(),
        vault_b,
        mandate_pda,
        principal.pubkey(),
        500,
        usdc_mint,
        None,
    );
    assert_anchor_error(
        &send_tx(&mut svm, &[vault_b_ix], &agent, &[&agent]),
        ErrorCode::TargetVaultMismatch,
    );

    // Rogue agent calling verify_and_record directly without Vault A's PDA signature must fail.
    let mut direct_ix = build_direct_verify_and_record_ix(
        agent.pubkey(),
        vault_a,
        mandate_pda,
        principal.pubkey(),
        500,
        usdc_mint,
        None,
        None,
        None,
        None,
    );
    direct_ix.accounts[1].is_signer = false;
    assert!(send_tx(&mut svm, &[direct_ix], &agent, &[&agent]).is_err());

    assert_eq!(fetch_mandate(&svm, &mandate_pda).spent, 0);
    assert_eq!(fetch_mock_vault(&svm, &vault_b).total_deposited, 0);
}

// Rejects mandates that omit or mismatch the integrating vault's required compliance enforcer or SAS policy.
#[test]
fn test_reject_vault_compliance_and_sas_policy_mismatch() {
    let mut svm = setup_svm();
    let admin = create_funded_keypair(&mut svm);
    let principal = create_funded_keypair(&mut svm);
    let agent = create_funded_keypair(&mut svm);
    let vault_enforcer = Pubkey::new_unique();
    let other_enforcer = Pubkey::new_unique();
    let vault_cred = Pubkey::new_unique();
    let vault_schema = Pubkey::new_unique();
    let mint_no_enforcer = Pubkey::new_unique();
    let mint_wrong_enforcer = Pubkey::new_unique();
    let mint_no_sas = Pubkey::new_unique();

    // Regulated vault requiring both vault_enforcer and (vault_cred, vault_schema).
    let (vault_pda, _) = derive_mock_vault_pda(&admin.pubkey(), 0);
    let init_ix = build_initialize_vault_ix(
        admin.pubkey(),
        0,
        Some(vault_enforcer),
        Some(vault_cred),
        Some(vault_schema),
    );
    assert!(send_tx(&mut svm, &[init_ix], &admin, &[&admin]).is_ok());

    // 1. Mandate with compliance_enforcer = None -> CompliancePolicyMismatch.
    let (pda_1, _) = derive_mandate_pda(
        &principal.pubkey(),
        &agent.pubkey(),
        &vault_pda,
        &mint_no_enforcer,
        0,
    );
    let create_1 = build_create_mandate_ix(
        principal.pubkey(),
        agent.pubkey(),
        vault_pda,
        mint_no_enforcer,
        0,
        5_000,
        DEFAULT_NOW + 30 * ONE_DAY_SECS,
        None,
        Some(vault_cred),
        Some(vault_schema),
        None,
    );
    assert!(send_tx(&mut svm, &[create_1], &principal, &[&principal]).is_ok());

    let dep_1 = build_mock_deposit_ix(
        agent.pubkey(),
        vault_pda,
        pda_1,
        principal.pubkey(),
        500,
        mint_no_enforcer,
        None,
    );
    assert_anchor_error(
        &send_tx(&mut svm, &[dep_1], &agent, &[&agent]),
        ErrorCode::CompliancePolicyMismatch,
    );

    // 2. Mandate with a different compliance enforcer -> CompliancePolicyMismatch.
    let (pda_2, _) = derive_mandate_pda(
        &principal.pubkey(),
        &agent.pubkey(),
        &vault_pda,
        &mint_wrong_enforcer,
        0,
    );
    let create_2 = build_create_mandate_ix(
        principal.pubkey(),
        agent.pubkey(),
        vault_pda,
        mint_wrong_enforcer,
        0,
        5_000,
        DEFAULT_NOW + 30 * ONE_DAY_SECS,
        Some(other_enforcer),
        Some(vault_cred),
        Some(vault_schema),
        None,
    );
    assert!(send_tx(&mut svm, &[create_2], &principal, &[&principal]).is_ok());

    let dep_2 = build_mock_deposit_ix(
        agent.pubkey(),
        vault_pda,
        pda_2,
        principal.pubkey(),
        500,
        mint_wrong_enforcer,
        None,
    );
    assert_anchor_error(
        &send_tx(&mut svm, &[dep_2], &agent, &[&agent]),
        ErrorCode::CompliancePolicyMismatch,
    );

    // 3. Mandate with right enforcer but SAS omitted -> SasPolicyMismatch.
    let (pda_3, _) = derive_mandate_pda(
        &principal.pubkey(),
        &agent.pubkey(),
        &vault_pda,
        &mint_no_sas,
        0,
    );
    let create_3 = build_create_mandate_ix(
        principal.pubkey(),
        agent.pubkey(),
        vault_pda,
        mint_no_sas,
        0,
        5_000,
        DEFAULT_NOW + 30 * ONE_DAY_SECS,
        Some(vault_enforcer),
        None,
        None,
        None,
    );
    assert!(send_tx(&mut svm, &[create_3], &principal, &[&principal]).is_ok());

    let dep_3 = build_mock_deposit_ix(
        agent.pubkey(),
        vault_pda,
        pda_3,
        principal.pubkey(),
        500,
        mint_no_sas,
        None,
    );
    assert_anchor_error(
        &send_tx(&mut svm, &[dep_3], &agent, &[&agent]),
        ErrorCode::SasPolicyMismatch,
    );

    assert_eq!(fetch_mock_vault(&svm, &vault_pda).total_deposited, 0);
}

// Rejects missing, closed, wrong-owner, wrong-discriminator, wrong-principal, and expired SAS attestations.
#[test]
fn test_reject_invalid_sas_attestations() {
    let mut svm = setup_svm();
    let admin = create_funded_keypair(&mut svm);
    let principal = create_funded_keypair(&mut svm);
    let other_principal = Pubkey::new_unique();
    let agent = create_funded_keypair(&mut svm);
    let sas_cred = Pubkey::new_unique();
    let sas_schema = Pubkey::new_unique();
    let usdc_mint = Pubkey::new_unique();

    let (vault_pda, _) = derive_mock_vault_pda(&admin.pubkey(), 0);
    let init_ix =
        build_initialize_vault_ix(admin.pubkey(), 0, None, Some(sas_cred), Some(sas_schema));
    assert!(send_tx(&mut svm, &[init_ix], &admin, &[&admin]).is_ok());

    let (mandate_pda, _) = derive_mandate_pda(
        &principal.pubkey(),
        &agent.pubkey(),
        &vault_pda,
        &usdc_mint,
        0,
    );
    let create_ix = build_create_mandate_ix(
        principal.pubkey(),
        agent.pubkey(),
        vault_pda,
        usdc_mint,
        0,
        5_000,
        DEFAULT_NOW + 30 * ONE_DAY_SECS,
        None,
        Some(sas_cred),
        Some(sas_schema),
        None,
    );
    assert!(send_tx(&mut svm, &[create_ix], &principal, &[&principal]).is_ok());

    let (sas_pda, _) = derive_sas_attestation_pda(&sas_cred, &sas_schema, &principal.pubkey());

    // 1. Missing SAS account -> SasAttestationRequired.
    let missing_ix = build_mock_deposit_ix(
        agent.pubkey(),
        vault_pda,
        mandate_pda,
        principal.pubkey(),
        500,
        usdc_mint,
        None,
    );
    assert_anchor_error(
        &send_tx(&mut svm, &[missing_ix], &agent, &[&agent]),
        ErrorCode::SasAttestationRequired,
    );

    // 2. Closed / uninitialized SAS PDA -> InvalidSasAttestation.
    let dep_ix = build_mock_deposit_ix(
        agent.pubkey(),
        vault_pda,
        mandate_pda,
        principal.pubkey(),
        500,
        usdc_mint,
        Some(sas_pda),
    );
    assert_anchor_error(
        &send_tx(&mut svm, &[dep_ix.clone()], &agent, &[&agent]),
        ErrorCode::InvalidSasAttestation,
    );

    // 3. Forged account owned by System Program instead of SAS_PROGRAM_ID -> InvalidSasAttestation.
    inject_sas_attestation(
        &mut svm,
        sas_pda,
        system_program::ID,
        SAS_ATTESTATION_DISCRIMINATOR,
        principal.pubkey(),
        sas_cred,
        sas_schema,
        b"forged",
        0,
    );
    assert_anchor_error(
        &send_tx(&mut svm, &[dep_ix.clone()], &agent, &[&agent]),
        ErrorCode::InvalidSasAttestation,
    );

    // 4. Spoofed SAS account type (Schema discriminator 0x01 instead of Attestation 0x02) -> InvalidSasAttestation.
    inject_sas_attestation(
        &mut svm,
        sas_pda,
        SAS_PROGRAM_ID,
        0x01,
        principal.pubkey(),
        sas_cred,
        sas_schema,
        b"schema_spoof",
        0,
    );
    assert_anchor_error(
        &send_tx(&mut svm, &[dep_ix.clone()], &agent, &[&agent]),
        ErrorCode::InvalidSasAttestation,
    );

    // 5. Valid SAS attestation derived for a different principal -> InvalidSasAttestation.
    let (other_sas_pda, _) =
        derive_sas_attestation_pda(&sas_cred, &sas_schema, &other_principal);
    inject_sas_attestation(
        &mut svm,
        other_sas_pda,
        SAS_PROGRAM_ID,
        SAS_ATTESTATION_DISCRIMINATOR,
        other_principal,
        sas_cred,
        sas_schema,
        b"other_user",
        0,
    );
    let wrong_user_ix = build_mock_deposit_ix(
        agent.pubkey(),
        vault_pda,
        mandate_pda,
        principal.pubkey(),
        500,
        usdc_mint,
        Some(other_sas_pda),
    );
    assert_anchor_error(
        &send_tx(&mut svm, &[wrong_user_ix], &agent, &[&agent]),
        ErrorCode::InvalidSasAttestation,
    );

    // 6. Expired SAS attestation (expiry <= now) -> InvalidSasAttestation.
    inject_sas_attestation(
        &mut svm,
        sas_pda,
        SAS_PROGRAM_ID,
        SAS_ATTESTATION_DISCRIMINATOR,
        principal.pubkey(),
        sas_cred,
        sas_schema,
        b"expired_kyc",
        DEFAULT_NOW,
    );
    assert_anchor_error(
        &send_tx(&mut svm, &[dep_ix], &agent, &[&agent]),
        ErrorCode::InvalidSasAttestation,
    );

    assert_eq!(fetch_mandate(&svm, &mandate_pda).spent, 0);
    assert_eq!(fetch_mock_vault(&svm, &vault_pda).total_deposited, 0);
}

// Allows spending up to the exact cap (remaining == 0) and rejects any subsequent 1-unit deposit.
#[test]
fn test_exact_spend_cap_boundary_and_remaining_zero() {
    let mut svm = setup_svm();
    let admin = create_funded_keypair(&mut svm);
    let principal = create_funded_keypair(&mut svm);
    let agent = create_funded_keypair(&mut svm);
    let usdc_mint = Pubkey::new_unique();

    let (vault_pda, _) = derive_mock_vault_pda(&admin.pubkey(), 0);
    let init_ix = build_initialize_vault_ix(admin.pubkey(), 0, None, None, None);
    assert!(send_tx(&mut svm, &[init_ix], &admin, &[&admin]).is_ok());

    let (mandate_pda, _) = derive_mandate_pda(
        &principal.pubkey(),
        &agent.pubkey(),
        &vault_pda,
        &usdc_mint,
        0,
    );
    let create_ix = build_create_mandate_ix(
        principal.pubkey(),
        agent.pubkey(),
        vault_pda,
        usdc_mint,
        0,
        5_000,
        DEFAULT_NOW + 30 * ONE_DAY_SECS,
        None,
        None,
        None,
        None,
    );
    assert!(send_tx(&mut svm, &[create_ix], &principal, &[&principal]).is_ok());

    // Deposit exact 5,000 cap -> succeeds with remaining == 0 in MandateVerified event.
    let exact_ix = build_mock_deposit_ix(
        agent.pubkey(),
        vault_pda,
        mandate_pda,
        principal.pubkey(),
        5_000,
        usdc_mint,
        None,
    );
    let meta = send_tx(&mut svm, &[exact_ix], &agent, &[&agent]).unwrap();
    let events = extract_cpi_events::<MandateVerified>(&meta);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].new_spent, 5_000);
    assert_eq!(events[0].remaining, 0);

    // Any further deposit of even 1 unit must fail with SpendCapExceeded.
    let one_more_ix = build_mock_deposit_ix(
        agent.pubkey(),
        vault_pda,
        mandate_pda,
        principal.pubkey(),
        1,
        usdc_mint,
        None,
    );
    assert_anchor_error(
        &send_tx(&mut svm, &[one_more_ix], &agent, &[&agent]),
        ErrorCode::SpendCapExceeded,
    );
    assert_eq!(fetch_mandate(&svm, &mandate_pda).spent, 5_000);
}

// Enforces opt-in SAS KYC even on an unregulated vault and catches non-None credential/schema mismatches.
#[test]
fn test_opt_in_sas_on_unregulated_vault_and_partial_sas_policy_mismatch() {
    let mut svm = setup_svm();
    let admin = create_funded_keypair(&mut svm);
    let principal = create_funded_keypair(&mut svm);
    let agent = create_funded_keypair(&mut svm);
    let cred_a = Pubkey::new_unique();
    let cred_b = Pubkey::new_unique();
    let schema_a = Pubkey::new_unique();
    let schema_b = Pubkey::new_unique();
    let usdc_mint = Pubkey::new_unique();

    // Unregulated Vault 0 (required_sas = None), yet Principal opts into SAS (cred_a, schema_a).
    let (vault_0, _) = derive_mock_vault_pda(&admin.pubkey(), 0);
    let init_0 = build_initialize_vault_ix(admin.pubkey(), 0, None, None, None);
    assert!(send_tx(&mut svm, &[init_0], &admin, &[&admin]).is_ok());

    let (mandate_0, _) = derive_mandate_pda(
        &principal.pubkey(),
        &agent.pubkey(),
        &vault_0,
        &usdc_mint,
        0,
    );
    let create_0 = build_create_mandate_ix(
        principal.pubkey(),
        agent.pubkey(),
        vault_0,
        usdc_mint,
        0,
        5_000,
        DEFAULT_NOW + 30 * ONE_DAY_SECS,
        None,
        Some(cred_a),
        Some(schema_a),
        None,
    );
    assert!(send_tx(&mut svm, &[create_0], &principal, &[&principal]).is_ok());

    // Omitting SAS attestation must still fail with SasAttestationRequired.
    let missing_sas = build_mock_deposit_ix(
        agent.pubkey(),
        vault_0,
        mandate_0,
        principal.pubkey(),
        100,
        usdc_mint,
        None,
    );
    assert_anchor_error(
        &send_tx(&mut svm, &[missing_sas], &agent, &[&agent]),
        ErrorCode::SasAttestationRequired,
    );

    // Providing the valid SAS attestation allows the deposit.
    let (sas_pda, _) = derive_sas_attestation_pda(&cred_a, &schema_a, &principal.pubkey());
    inject_sas_attestation(
        &mut svm,
        sas_pda,
        SAS_PROGRAM_ID,
        SAS_ATTESTATION_DISCRIMINATOR,
        principal.pubkey(),
        cred_a,
        schema_a,
        b"opt_in",
        0,
    );
    let ok_sas = build_mock_deposit_ix(
        agent.pubkey(),
        vault_0,
        mandate_0,
        principal.pubkey(),
        100,
        usdc_mint,
        Some(sas_pda),
    );
    assert!(send_tx(&mut svm, &[ok_sas], &agent, &[&agent]).is_ok());

    // Regulated Vault 1 requires (cred_a, schema_a); mandate with (cred_b, schema_a) or (cred_a, schema_b) fails.
    let (vault_1, _) = derive_mock_vault_pda(&admin.pubkey(), 1);
    let init_1 =
        build_initialize_vault_ix(admin.pubkey(), 1, None, Some(cred_a), Some(schema_a));
    assert!(send_tx(&mut svm, &[init_1], &admin, &[&admin]).is_ok());

    for (mint_override, m_cred, m_schema) in [
        (Pubkey::new_unique(), cred_b, schema_a),
        (Pubkey::new_unique(), cred_a, schema_b),
    ] {
        let (pda, _) = derive_mandate_pda(
            &principal.pubkey(),
            &agent.pubkey(),
            &vault_1,
            &mint_override,
            0,
        );
        let c_ix = build_create_mandate_ix(
            principal.pubkey(),
            agent.pubkey(),
            vault_1,
            mint_override,
            0,
            5_000,
            DEFAULT_NOW + 30 * ONE_DAY_SECS,
            None,
            Some(m_cred),
            Some(m_schema),
            None,
        );
        assert!(send_tx(&mut svm, &[c_ix], &principal, &[&principal]).is_ok());

        let d_ix = build_mock_deposit_ix(
            agent.pubkey(),
            vault_1,
            pda,
            principal.pubkey(),
            100,
            mint_override,
            None,
        );
        assert_anchor_error(
            &send_tx(&mut svm, &[d_ix], &agent, &[&agent]),
            ErrorCode::SasPolicyMismatch,
        );
    }
}

// Verifies strict status error precedence in verify_and_record: revoked -> frozen -> expired.
#[test]
fn test_status_error_precedence_revoked_over_frozen_over_expired() {
    let mut svm = setup_svm();
    let admin = create_funded_keypair(&mut svm);
    let principal = create_funded_keypair(&mut svm);
    let agent = create_funded_keypair(&mut svm);
    let enforcer = create_funded_keypair(&mut svm);
    let usdc_mint = Pubkey::new_unique();
    let expires_at = DEFAULT_NOW + 10 * ONE_DAY_SECS;

    let (vault_pda, _) = derive_mock_vault_pda(&admin.pubkey(), 0);
    let init_ix = build_initialize_vault_ix(admin.pubkey(), 0, Some(enforcer.pubkey()), None, None);
    assert!(send_tx(&mut svm, &[init_ix], &admin, &[&admin]).is_ok());

    let (mandate_pda, _) = derive_mandate_pda(
        &principal.pubkey(),
        &agent.pubkey(),
        &vault_pda,
        &usdc_mint,
        0,
    );
    let create_ix = build_create_mandate_ix(
        principal.pubkey(),
        agent.pubkey(),
        vault_pda,
        usdc_mint,
        0,
        5_000,
        expires_at,
        Some(enforcer.pubkey()),
        None,
        None,
        None,
    );
    assert!(send_tx(&mut svm, &[create_ix], &principal, &[&principal]).is_ok());

    let deposit_ix = build_mock_deposit_ix(
        agent.pubkey(),
        vault_pda,
        mandate_pda,
        principal.pubkey(),
        100,
        usdc_mint,
        None,
    );

    // Freeze AND expire simultaneously -> must report MandateFrozen (frozen beats expired).
    let freeze_ix = build_freeze_mandate_ix(enforcer.pubkey(), mandate_pda);
    assert!(send_tx(&mut svm, &[freeze_ix], &enforcer, &[&enforcer]).is_ok());
    warp_clock(&mut svm, expires_at + 10);

    assert_anchor_error(
        &send_tx(&mut svm, &[deposit_ix.clone()], &agent, &[&agent]),
        ErrorCode::MandateFrozen,
    );

    // Now ALSO revoke (revoked && frozen && expired) -> must report MandateRevoked.
    let revoke_ix = build_revoke_mandate_ix(principal.pubkey(), mandate_pda);
    assert!(send_tx(&mut svm, &[revoke_ix], &principal, &[&principal]).is_ok());

    assert_anchor_error(
        &send_tx(&mut svm, &[deposit_ix], &agent, &[&agent]),
        ErrorCode::MandateRevoked,
    );
}

// Verifies cross-instruction lifecycle flows into verify_and_record: update cap/clamp/renewal and nonce replacement.
#[test]
fn test_cross_instruction_update_and_nonce_replacement_into_verify() {
    let mut svm = setup_svm();
    let admin = create_funded_keypair(&mut svm);
    let principal = create_funded_keypair(&mut svm);
    let agent = create_funded_keypair(&mut svm);
    let usdc_mint = Pubkey::new_unique();
    let expires_at = DEFAULT_NOW + 10 * ONE_DAY_SECS;

    let (vault_pda, _) = derive_mock_vault_pda(&admin.pubkey(), 0);
    let init_ix = build_initialize_vault_ix(admin.pubkey(), 0, None, None, None);
    assert!(send_tx(&mut svm, &[init_ix], &admin, &[&admin]).is_ok());

    let (pda_0, _) = derive_mandate_pda(
        &principal.pubkey(),
        &agent.pubkey(),
        &vault_pda,
        &usdc_mint,
        0,
    );
    let (pda_1, _) = derive_mandate_pda(
        &principal.pubkey(),
        &agent.pubkey(),
        &vault_pda,
        &usdc_mint,
        1,
    );

    let create_0 = build_create_mandate_ix(
        principal.pubkey(),
        agent.pubkey(),
        vault_pda,
        usdc_mint,
        0,
        2_000,
        expires_at,
        None,
        None,
        None,
        None,
    );
    assert!(send_tx(&mut svm, &[create_0], &principal, &[&principal]).is_ok());

    // Spend 1,500, then clamp cap to 1,000 (-> clamped to 1,500) -> next deposit fails with SpendCapExceeded.
    let dep_1500 = build_mock_deposit_ix(
        agent.pubkey(),
        vault_pda,
        pda_0,
        principal.pubkey(),
        1_500,
        usdc_mint,
        None,
    );
    assert!(send_tx(&mut svm, &[dep_1500], &agent, &[&agent]).is_ok());

    let clamp_ix = build_update_mandate_ix(principal.pubkey(), pda_0, Some(1_000), None);
    assert!(send_tx(&mut svm, &[clamp_ix], &principal, &[&principal]).is_ok());

    let dep_100 = build_mock_deposit_ix(
        agent.pubkey(),
        vault_pda,
        pda_0,
        principal.pubkey(),
        100,
        usdc_mint,
        None,
    );
    assert_anchor_error(
        &send_tx(&mut svm, &[dep_100.clone()], &agent, &[&agent]),
        ErrorCode::SpendCapExceeded,
    );

    // Raise cap to 3,000 and renew after expiry -> deposit now succeeds!
    warp_clock(&mut svm, expires_at + 100);
    let renew_ix = build_update_mandate_ix(
        principal.pubkey(),
        pda_0,
        Some(3_000),
        Some(expires_at + 30 * ONE_DAY_SECS),
    );
    assert!(send_tx(&mut svm, &[renew_ix], &principal, &[&principal]).is_ok());
    assert!(send_tx(&mut svm, &[dep_100.clone()], &agent, &[&agent]).is_ok());
    assert_eq!(fetch_mandate(&svm, &pda_0).spent, 1_600);

    // Replace with nonce 1 -> nonce 0 is auto-revoked and rejected, while nonce 1 starts fresh at 0 spent.
    let create_1 = build_create_mandate_ix(
        principal.pubkey(),
        agent.pubkey(),
        vault_pda,
        usdc_mint,
        1,
        5_000,
        expires_at + 60 * ONE_DAY_SECS,
        None,
        None,
        None,
        Some(pda_0),
    );
    assert!(send_tx(&mut svm, &[create_1], &principal, &[&principal]).is_ok());

    assert_anchor_error(
        &send_tx(&mut svm, &[dep_100], &agent, &[&agent]),
        ErrorCode::MandateRevoked,
    );

    let dep_nonce_1 = build_mock_deposit_ix(
        agent.pubkey(),
        vault_pda,
        pda_1,
        principal.pubkey(),
        700,
        usdc_mint,
        None,
    );
    assert!(send_tx(&mut svm, &[dep_nonce_1], &agent, &[&agent]).is_ok());
    assert_eq!(fetch_mandate(&svm, &pda_1).spent, 700);
}

// Rolls back mandate.spent atomically if the integrating vault fails after verify_and_record succeeds.
#[test]
fn test_vault_post_cpi_failure_rolls_back_mandate_spent() {
    let mut svm = setup_svm();
    let admin = create_funded_keypair(&mut svm);
    let principal = create_funded_keypair(&mut svm);
    let agent = create_funded_keypair(&mut svm);
    let mint_a = Pubkey::new_unique();
    let mint_b = Pubkey::new_unique();

    let (vault_pda, _) = derive_mock_vault_pda(&admin.pubkey(), 0);
    let init_ix = build_initialize_vault_ix(admin.pubkey(), 0, None, None, None);
    assert!(send_tx(&mut svm, &[init_ix], &admin, &[&admin]).is_ok());

    // Mandate A deposits u64::MAX - 10 into the vault.
    let (pda_a, _) = derive_mandate_pda(
        &principal.pubkey(),
        &agent.pubkey(),
        &vault_pda,
        &mint_a,
        0,
    );
    let create_a = build_create_mandate_ix(
        principal.pubkey(),
        agent.pubkey(),
        vault_pda,
        mint_a,
        0,
        u64::MAX,
        DEFAULT_NOW + 30 * ONE_DAY_SECS,
        None,
        None,
        None,
        None,
    );
    assert!(send_tx(&mut svm, &[create_a], &principal, &[&principal]).is_ok());

    let fill_vault = build_mock_deposit_ix(
        agent.pubkey(),
        vault_pda,
        pda_a,
        principal.pubkey(),
        u64::MAX - 10,
        mint_a,
        None,
    );
    assert!(send_tx(&mut svm, &[fill_vault], &agent, &[&agent]).is_ok());

    // Mandate B has plenty of allowance (100), so verify_and_record succeeds,
    // but MockVault's total_deposited overflows -> entire tx reverts and Mandate B's spent stays 0.
    let (pda_b, _) = derive_mandate_pda(
        &principal.pubkey(),
        &agent.pubkey(),
        &vault_pda,
        &mint_b,
        0,
    );
    let create_b = build_create_mandate_ix(
        principal.pubkey(),
        agent.pubkey(),
        vault_pda,
        mint_b,
        0,
        100,
        DEFAULT_NOW + 30 * ONE_DAY_SECS,
        None,
        None,
        None,
        None,
    );
    assert!(send_tx(&mut svm, &[create_b], &principal, &[&principal]).is_ok());

    let overflow_vault = build_mock_deposit_ix(
        agent.pubkey(),
        vault_pda,
        pda_b,
        principal.pubkey(),
        50,
        mint_b,
        None,
    );
    assert!(send_tx(&mut svm, &[overflow_vault], &agent, &[&agent]).is_err());

    assert_eq!(fetch_mandate(&svm, &pda_b).spent, 0);
    assert_eq!(fetch_mock_vault(&svm, &vault_pda).total_deposited, u64::MAX - 10);
}
