#![allow(dead_code)]

use anchor_lang::{
    error::ERROR_CODE_OFFSET,
    event::EVENT_IX_TAG_LE,
    prelude::{Clock, Pubkey},
    solana_program::{instruction::Instruction, system_program},
    AccountDeserialize, AccountSerialize, AnchorDeserialize, Discriminator, InstructionData,
    ToAccountMetas,
};
use assetwright_mandates::{
    constants::{MANDATE_SEED, SAS_ATTESTATION_SEED, SAS_PROGRAM_ID},
    error::ErrorCode,
    state::Mandate,
};
use litesvm::{types::TransactionResult, LiteSVM};
use mock_rwa_vault::{constants::VAULT_SEED, state::MockVault};
use solana_keypair::Keypair;
use solana_message::{Message, VersionedMessage};
use solana_signer::Signer;
use solana_transaction::versioned::VersionedTransaction;

pub const DEFAULT_NOW: i64 = 1_700_000_000;
pub const ONE_DAY_SECS: i64 = 86_400;

/// Boots a fresh LiteSVM instance with both compiled programs loaded and a fixed onchain clock.
pub fn setup_svm() -> LiteSVM {
    let mut svm = LiteSVM::new();

    let mandates_bytes = include_bytes!(concat!(
        env!("CARGO_TARGET_TMPDIR"),
        "/../deploy/assetwright_mandates.so"
    ));
    svm.add_program(assetwright_mandates::id(), mandates_bytes)
        .unwrap();

    let vault_bytes = include_bytes!(concat!(
        env!("CARGO_TARGET_TMPDIR"),
        "/../deploy/mock_rwa_vault.so"
    ));
    svm.add_program(mock_rwa_vault::id(), vault_bytes).unwrap();

    let mut clock = svm.get_sysvar::<Clock>();
    clock.unix_timestamp = DEFAULT_NOW;
    svm.set_sysvar(&clock);

    svm
}

/// Creates a new keypair funded with 10 SOL for paying rent and transaction fees.
pub fn create_funded_keypair(svm: &mut LiteSVM) -> Keypair {
    let kp = Keypair::new();
    svm.airdrop(&kp.pubkey(), 10_000_000_000).unwrap();
    kp
}

/// Derives the canonical Mandate PDA and bump seed for a given tuple and nonce.
pub fn derive_mandate_pda(
    principal: &Pubkey,
    agent: &Pubkey,
    target_vault: &Pubkey,
    allowed_mint: &Pubkey,
    nonce: u64,
) -> (Pubkey, u8) {
    Pubkey::find_program_address(
        &[
            MANDATE_SEED,
            principal.as_ref(),
            agent.as_ref(),
            target_vault.as_ref(),
            allowed_mint.as_ref(),
            &nonce.to_le_bytes(),
        ],
        &assetwright_mandates::id(),
    )
}

/// Derives Anchor's canonical `__event_authority` PDA used by `emit_cpi!`.
pub fn derive_event_authority_pda() -> Pubkey {
    Pubkey::find_program_address(&[b"__event_authority"], &assetwright_mandates::id()).0
}

/// Derives a `MockVault` PDA and bump seed scoped by `(authority, vault_id)`.
pub fn derive_mock_vault_pda(authority: &Pubkey, vault_id: u64) -> (Pubkey, u8) {
    Pubkey::find_program_address(
        &[VAULT_SEED, authority.as_ref(), &vault_id.to_le_bytes()],
        &mock_rwa_vault::id(),
    )
}

/// Derives the canonical SAS Attestation PDA for a `(credential, schema, nonce)` tuple.
pub fn derive_sas_attestation_pda(
    credential: &Pubkey,
    schema: &Pubkey,
    nonce: &Pubkey,
) -> (Pubkey, u8) {
    Pubkey::find_program_address(
        &[
            SAS_ATTESTATION_SEED,
            credential.as_ref(),
            schema.as_ref(),
            nonce.as_ref(),
        ],
        &SAS_PROGRAM_ID,
    )
}

/// Builds a `create_mandate` instruction where `principal` also pays rent.
#[allow(clippy::too_many_arguments)]
pub fn build_create_mandate_ix(
    principal: Pubkey,
    agent: Pubkey,
    target_vault: Pubkey,
    allowed_mint: Pubkey,
    nonce: u64,
    max_amount: u64,
    expires_at: i64,
    compliance_enforcer: Option<Pubkey>,
    sas_credential: Option<Pubkey>,
    sas_schema: Option<Pubkey>,
    previous_mandate: Option<Pubkey>,
) -> Instruction {
    build_create_mandate_ix_with_payer(
        principal,
        principal,
        agent,
        target_vault,
        allowed_mint,
        nonce,
        max_amount,
        expires_at,
        compliance_enforcer,
        sas_credential,
        sas_schema,
        previous_mandate,
    )
}

/// Builds a `create_mandate` instruction with an explicit `payer` separate from `principal`.
#[allow(clippy::too_many_arguments)]
pub fn build_create_mandate_ix_with_payer(
    payer: Pubkey,
    principal: Pubkey,
    agent: Pubkey,
    target_vault: Pubkey,
    allowed_mint: Pubkey,
    nonce: u64,
    max_amount: u64,
    expires_at: i64,
    compliance_enforcer: Option<Pubkey>,
    sas_credential: Option<Pubkey>,
    sas_schema: Option<Pubkey>,
    previous_mandate: Option<Pubkey>,
) -> Instruction {
    let program_id = assetwright_mandates::id();
    let (mandate, _) =
        derive_mandate_pda(&principal, &agent, &target_vault, &allowed_mint, nonce);

    let data = assetwright_mandates::instruction::CreateMandate {
        agent,
        target_vault,
        allowed_mint,
        nonce,
        max_amount,
        expires_at,
        compliance_enforcer,
        sas_credential,
        sas_schema,
    }
    .data();

    let accounts = assetwright_mandates::accounts::CreateMandate {
        payer,
        principal,
        mandate,
        previous_mandate,
        system_program: system_program::ID,
        event_authority: derive_event_authority_pda(),
        program: program_id,
    }
    .to_account_metas(None);

    Instruction::new_with_bytes(program_id, &data, accounts)
}

/// Builds a `revoke_mandate` instruction ready to submit to LiteSVM.
pub fn build_revoke_mandate_ix(principal: Pubkey, mandate: Pubkey) -> Instruction {
    let program_id = assetwright_mandates::id();
    let data = assetwright_mandates::instruction::RevokeMandate {}.data();
    let accounts = assetwright_mandates::accounts::RevokeMandate {
        principal,
        mandate,
        event_authority: derive_event_authority_pda(),
        program: program_id,
    }
    .to_account_metas(None);

    Instruction::new_with_bytes(program_id, &data, accounts)
}

/// Builds a `freeze_mandate` instruction ready to submit to LiteSVM.
pub fn build_freeze_mandate_ix(compliance_enforcer: Pubkey, mandate: Pubkey) -> Instruction {
    let program_id = assetwright_mandates::id();
    let data = assetwright_mandates::instruction::FreezeMandate {}.data();
    let accounts = assetwright_mandates::accounts::FreezeMandate {
        compliance_enforcer,
        mandate,
        event_authority: derive_event_authority_pda(),
        program: program_id,
    }
    .to_account_metas(None);

    Instruction::new_with_bytes(program_id, &data, accounts)
}

/// Builds an `unfreeze_mandate` instruction ready to submit to LiteSVM.
pub fn build_unfreeze_mandate_ix(compliance_enforcer: Pubkey, mandate: Pubkey) -> Instruction {
    let program_id = assetwright_mandates::id();
    let data = assetwright_mandates::instruction::UnfreezeMandate {}.data();
    let accounts = assetwright_mandates::accounts::UnfreezeMandate {
        compliance_enforcer,
        mandate,
        event_authority: derive_event_authority_pda(),
        program: program_id,
    }
    .to_account_metas(None);

    Instruction::new_with_bytes(program_id, &data, accounts)
}

/// Builds an `update_mandate` instruction ready to submit to LiteSVM.
pub fn build_update_mandate_ix(
    principal: Pubkey,
    mandate: Pubkey,
    new_max_amount: Option<u64>,
    new_expires_at: Option<i64>,
) -> Instruction {
    let program_id = assetwright_mandates::id();
    let data = assetwright_mandates::instruction::UpdateMandate {
        new_max_amount,
        new_expires_at,
    }
    .data();
    let accounts = assetwright_mandates::accounts::UpdateMandate {
        principal,
        mandate,
        event_authority: derive_event_authority_pda(),
        program: program_id,
    }
    .to_account_metas(None);

    Instruction::new_with_bytes(program_id, &data, accounts)
}

/// Builds a `mock_rwa_vault::initialize_vault` instruction ready to submit to LiteSVM.
pub fn build_initialize_vault_ix(
    authority: Pubkey,
    vault_id: u64,
    required_compliance_enforcer: Option<Pubkey>,
    required_sas_credential: Option<Pubkey>,
    required_sas_schema: Option<Pubkey>,
) -> Instruction {
    let program_id = mock_rwa_vault::id();
    let (vault, _) = derive_mock_vault_pda(&authority, vault_id);

    let data = mock_rwa_vault::instruction::InitializeVault {
        vault_id,
        required_compliance_enforcer,
        required_sas_credential,
        required_sas_schema,
    }
    .data();
    let accounts = mock_rwa_vault::accounts::InitializeVault {
        authority,
        vault,
        system_program: system_program::ID,
    }
    .to_account_metas(None);

    Instruction::new_with_bytes(program_id, &data, accounts)
}

/// Builds a `mock_rwa_vault::deposit` instruction that CPIs into `verify_and_record` via `invoke_signed`.
pub fn build_mock_deposit_ix(
    agent: Pubkey,
    vault: Pubkey,
    mandate: Pubkey,
    principal: Pubkey,
    amount: u64,
    token_mint: Pubkey,
    sas_attestation: Option<Pubkey>,
) -> Instruction {
    let program_id = mock_rwa_vault::id();
    let data = mock_rwa_vault::instruction::Deposit {
        principal,
        amount,
        token_mint,
    }
    .data();
    let accounts = mock_rwa_vault::accounts::Deposit {
        agent,
        vault,
        mandate,
        sas_attestation,
        event_authority: derive_event_authority_pda(),
        mandates_program: assetwright_mandates::id(),
    }
    .to_account_metas(None);

    Instruction::new_with_bytes(program_id, &data, accounts)
}

/// Builds a direct `verify_and_record` instruction (for testing unauthenticated direct calls without a vault CPI).
#[allow(clippy::too_many_arguments)]
pub fn build_direct_verify_and_record_ix(
    agent: Pubkey,
    target_vault: Pubkey,
    mandate: Pubkey,
    principal: Pubkey,
    amount: u64,
    token_mint: Pubkey,
    required_compliance_enforcer: Option<Pubkey>,
    required_sas_credential: Option<Pubkey>,
    required_sas_schema: Option<Pubkey>,
    sas_attestation: Option<Pubkey>,
) -> Instruction {
    let program_id = assetwright_mandates::id();
    let data = assetwright_mandates::instruction::VerifyAndRecord {
        principal,
        amount,
        token_mint,
        required_compliance_enforcer,
        required_sas_credential,
        required_sas_schema,
    }
    .data();
    let accounts = assetwright_mandates::accounts::VerifyAndRecord {
        agent,
        target_vault,
        mandate,
        sas_attestation,
        event_authority: derive_event_authority_pda(),
        program: program_id,
    }
    .to_account_metas(None);

    Instruction::new_with_bytes(program_id, &data, accounts)
}

/// Moves LiteSVM's onchain Clock sysvar to a new Unix timestamp.
pub fn warp_clock(svm: &mut LiteSVM, unix_timestamp: i64) {
    let mut clock = svm.get_sysvar::<Clock>();
    clock.unix_timestamp = unix_timestamp;
    svm.set_sysvar(&clock);
}

/// Sets a Mandate account's `spent` field directly in LiteSVM to test cap clamping and history preservation.
pub fn set_mandate_spent(svm: &mut LiteSVM, address: &Pubkey, spent: u64) {
    let mut account = svm
        .get_account(address)
        .expect("mandate account should exist");
    let mut data_slice: &[u8] = &account.data;
    let mut mandate =
        Mandate::try_deserialize(&mut data_slice).expect("account should deserialize as Mandate");
    mandate.spent = spent;

    let mut buf = Vec::with_capacity(account.data.len());
    mandate
        .try_serialize(&mut buf)
        .expect("mandate should serialize");
    account.data[..buf.len()].copy_from_slice(&buf);
    svm.set_account(*address, account).unwrap();
}

/// Injects a mock SAS Attestation account directly into LiteSVM at `address` with configurable fields.
#[allow(clippy::too_many_arguments)]
pub fn inject_sas_attestation(
    svm: &mut LiteSVM,
    address: Pubkey,
    owner: Pubkey,
    discriminator: u8,
    nonce: Pubkey,
    credential: Pubkey,
    schema: Pubkey,
    payload: &[u8],
    expiry: i64,
) {
    let mut data = Vec::with_capacity(173 + payload.len());
    data.push(discriminator);
    data.extend_from_slice(nonce.as_ref());
    data.extend_from_slice(credential.as_ref());
    data.extend_from_slice(schema.as_ref());
    data.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    data.extend_from_slice(payload);
    data.extend_from_slice(Pubkey::new_unique().as_ref()); // signer
    data.extend_from_slice(&expiry.to_le_bytes());
    data.extend_from_slice(Pubkey::default().as_ref()); // token_account

    svm.airdrop(&address, 10_000_000).unwrap();
    let mut account = svm.get_account(&address).unwrap();
    account.owner = owner;
    account.data = data;
    svm.set_account(address, account).unwrap();
}

/// Signs and sends one or more instructions in a single LiteSVM transaction.
pub fn send_tx(
    svm: &mut LiteSVM,
    ixs: &[Instruction],
    payer: &Keypair,
    signers: &[&Keypair],
) -> TransactionResult {
    // Rotate blockhash so back-to-back identical instructions aren't deduplicated as AlreadyProcessed.
    svm.expire_blockhash();
    let blockhash = svm.latest_blockhash();
    let msg = Message::new_with_blockhash(ixs, Some(&payer.pubkey()), &blockhash);
    let tx = VersionedTransaction::try_new(VersionedMessage::Legacy(msg), signers).unwrap();
    svm.send_transaction(tx)
}

/// Fetches and deserializes a `Mandate` PDA account from LiteSVM.
pub fn fetch_mandate(svm: &LiteSVM, address: &Pubkey) -> Mandate {
    let account = svm
        .get_account(address)
        .expect("mandate account should exist");
    let mut data: &[u8] = &account.data;
    Mandate::try_deserialize(&mut data).expect("account should deserialize as Mandate")
}

/// Fetches and deserializes a `MockVault` PDA account from LiteSVM.
pub fn fetch_mock_vault(svm: &LiteSVM, address: &Pubkey) -> MockVault {
    let account = svm
        .get_account(address)
        .expect("mock vault account should exist");
    let mut data: &[u8] = &account.data;
    MockVault::try_deserialize(&mut data).expect("account should deserialize as MockVault")
}

/// Asserts that a transaction failed with a specific custom Anchor `ErrorCode`.
pub fn assert_anchor_error(res: &TransactionResult, expected: ErrorCode) {
    let err = res
        .as_ref()
        .expect_err("expected transaction to fail, but it succeeded");
    let expected_code = ERROR_CODE_OFFSET + (expected as u32);
    let expected_err_str = format!("Custom({expected_code})");
    let actual_err_str = format!("{:?}", err.err);

    assert!(
        actual_err_str.contains(&expected_err_str),
        "expected Anchor error {:?} ({}), got: {}\nlogs:\n{}",
        expected,
        expected_err_str,
        actual_err_str,
        err.meta.logs.join("\n")
    );
}

/// Decodes all Anchor `emit_cpi!` self-CPI events of type `T` from a LiteSVM transaction result.
pub fn extract_cpi_events<T: Discriminator + AnchorDeserialize>(
    meta: &litesvm::types::TransactionMetadata,
) -> Vec<T> {
    let mut events = Vec::new();
    for ix_inners in &meta.inner_instructions {
        for inner in ix_inners {
            let data = &inner.instruction.data;
            if data.len() >= 16
                && data[..8] == *EVENT_IX_TAG_LE
                && data[8..16] == *T::DISCRIMINATOR
            {
                if let Ok(event) = T::try_from_slice(&data[16..]) {
                    events.push(event);
                }
            }
        }
    }
    events
}
