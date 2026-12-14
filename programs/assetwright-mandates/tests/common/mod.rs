#![allow(dead_code)]

use anchor_lang::{
    error::ERROR_CODE_OFFSET,
    prelude::{Clock, Pubkey},
    solana_program::{instruction::Instruction, system_program},
    AccountDeserialize, InstructionData, ToAccountMetas,
};
use assetwright_mandates::{
    constants::MANDATE_SEED, error::ErrorCode, state::Mandate,
};
use litesvm::{types::TransactionResult, LiteSVM};
use solana_keypair::Keypair;
use solana_message::{Message, VersionedMessage};
use solana_signer::Signer;
use solana_transaction::versioned::VersionedTransaction;

pub const DEFAULT_NOW: i64 = 1_700_000_000;
pub const ONE_DAY_SECS: i64 = 86_400;

/// Boots a fresh LiteSVM instance with the compiled program loaded and a fixed onchain clock.
pub fn setup_svm() -> LiteSVM {
    let mut svm = LiteSVM::new();
    let program_id = assetwright_mandates::id();
    let program_bytes = include_bytes!(concat!(
        env!("CARGO_TARGET_TMPDIR"),
        "/../deploy/assetwright_mandates.so"
    ));
    svm.add_program(program_id, program_bytes).unwrap();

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

/// Builds a `create_mandate` instruction ready to submit to LiteSVM.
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
        principal,
        mandate,
        previous_mandate,
        system_program: system_program::ID,
    }
    .to_account_metas(None);

    Instruction::new_with_bytes(program_id, &data, accounts)
}

/// Signs and sends one or more instructions in a single LiteSVM transaction.
pub fn send_tx(
    svm: &mut LiteSVM,
    ixs: &[Instruction],
    payer: &Keypair,
    signers: &[&Keypair],
) -> TransactionResult {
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
