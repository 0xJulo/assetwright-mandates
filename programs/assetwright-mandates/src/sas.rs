use anchor_lang::prelude::*;

use crate::constants::{SAS_ATTESTATION_DISCRIMINATOR, SAS_ATTESTATION_SEED, SAS_PROGRAM_ID};
use crate::error::ErrorCode;

// Fixed header before variable-length data: discriminator (1) + nonce (32) + credential (32) + schema (32) + data_len (4) = 101.
const DATA_LEN_OFFSET: usize = 97;
const DATA_OFFSET: usize = 101;
// Fixed trailer after variable-length data: signer (32) + expiry (8) + token_account (32) = 72.
const SIGNER_LEN: usize = 32;
const EXPIRY_LEN: usize = 8;
const TOKEN_ACCOUNT_LEN: usize = 32;
pub const SAS_ATTESTATION_MIN_LEN: usize =
    DATA_OFFSET + SIGNER_LEN + EXPIRY_LEN + TOKEN_ACCOUNT_LEN;

/// Verifies a read-only Solana Attestation Service (SAS) account onchain:
/// ownership, non-closed state, canonical PDA derivation (via cached `sas_bump`),
/// discriminator, matching fields, and expiry.
///
/// Assumes a binary existence-implies-valid SAS KYC schema keyed by `nonce == principal`,
/// where revocation closes the SAS Attestation PDA (via `close_attestation` / `close_tokenized_attestation`).
pub fn verify_sas_attestation(
    account: &AccountInfo,
    expected_credential: &Pubkey,
    expected_schema: &Pubkey,
    expected_principal: &Pubkey,
    sas_bump: u8,
    now: i64,
) -> Result<()> {
    // Must be owned by the hardcoded canonical SAS program and still open (funded).
    require_keys_eq!(*account.owner, SAS_PROGRAM_ID, ErrorCode::InvalidSasAttestation);
    require!(account.lamports() > 0, ErrorCode::InvalidSasAttestation);

    // Must match SAS's canonical PDA derivation using the bump cached at mandate creation.
    let expected_pda = Pubkey::create_program_address(
        &[
            SAS_ATTESTATION_SEED,
            expected_credential.as_ref(),
            expected_schema.as_ref(),
            expected_principal.as_ref(),
            &[sas_bump],
        ],
        &SAS_PROGRAM_ID,
    )
    .map_err(|_| error!(ErrorCode::InvalidSasAttestation))?;
    require_keys_eq!(*account.key, expected_pda, ErrorCode::InvalidSasAttestation);

    let data = account
        .try_borrow_data()
        .map_err(|_| error!(ErrorCode::InvalidSasAttestation))?;
    parse_and_validate_sas_bytes(
        &data,
        expected_credential,
        expected_schema,
        expected_principal,
        now,
    )
}

/// Validates the raw byte layout of a SAS Attestation account without heap allocation.
pub fn parse_and_validate_sas_bytes(
    data: &[u8],
    expected_credential: &Pubkey,
    expected_schema: &Pubkey,
    expected_principal: &Pubkey,
    now: i64,
) -> Result<()> {
    // Reject empty/truncated accounts and non-Attestation SAS account types (e.g. Credential/Schema).
    require!(
        data.len() >= SAS_ATTESTATION_MIN_LEN,
        ErrorCode::InvalidSasAttestation
    );
    require!(
        data[0] == SAS_ATTESTATION_DISCRIMINATOR,
        ErrorCode::InvalidSasAttestation
    );

    // Verify stored nonce (principal), credential, and schema pubkeys match the mandate.
    require!(
        &data[1..33] == expected_principal.as_ref()
            && &data[33..65] == expected_credential.as_ref()
            && &data[65..97] == expected_schema.as_ref(),
        ErrorCode::InvalidSasAttestation
    );

    // Jump past the variable-length attestation payload using checked arithmetic to read expiry.
    let data_len = u32::from_le_bytes(
        data[DATA_LEN_OFFSET..DATA_OFFSET]
            .try_into()
            .map_err(|_| error!(ErrorCode::InvalidSasAttestation))?,
    ) as usize;

    let expiry_start = DATA_OFFSET
        .checked_add(data_len)
        .and_then(|offset| offset.checked_add(SIGNER_LEN))
        .ok_or(ErrorCode::InvalidSasAttestation)?;
    let expiry_end = expiry_start
        .checked_add(EXPIRY_LEN)
        .ok_or(ErrorCode::InvalidSasAttestation)?;
    let expected_total_len = expiry_end
        .checked_add(TOKEN_ACCOUNT_LEN)
        .ok_or(ErrorCode::InvalidSasAttestation)?;

    require!(
        data.len() == expected_total_len,
        ErrorCode::InvalidSasAttestation
    );

    // Expiry of 0 means the attestation never expires; otherwise it must be positive and in the future.
    let expiry = i64::from_le_bytes(
        data[expiry_start..expiry_end]
            .try_into()
            .map_err(|_| error!(ErrorCode::InvalidSasAttestation))?,
    );
    if expiry != 0 {
        require!(expiry > 0 && now < expiry, ErrorCode::InvalidSasAttestation);
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_mock_sas_bytes(
        discriminator: u8,
        nonce: Pubkey,
        credential: Pubkey,
        schema: Pubkey,
        payload: &[u8],
        expiry: i64,
    ) -> Vec<u8> {
        let mut out = Vec::with_capacity(SAS_ATTESTATION_MIN_LEN + payload.len());
        out.push(discriminator);
        out.extend_from_slice(nonce.as_ref());
        out.extend_from_slice(credential.as_ref());
        out.extend_from_slice(schema.as_ref());
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(payload);
        out.extend_from_slice(Pubkey::new_unique().as_ref()); // signer
        out.extend_from_slice(&expiry.to_le_bytes());
        out.extend_from_slice(Pubkey::default().as_ref()); // token_account
        out
    }

    // Accepts a well-formed attestation with future expiry and variable-length payload.
    #[test]
    fn test_valid_sas_bytes_with_future_expiry() {
        let principal = Pubkey::new_unique();
        let cred = Pubkey::new_unique();
        let schema = Pubkey::new_unique();
        let bytes = build_mock_sas_bytes(0x02, principal, cred, schema, b"kyc_tier_1", 2_000);

        assert!(parse_and_validate_sas_bytes(&bytes, &cred, &schema, &principal, 1_500).is_ok());
    }

    // Treats expiry == 0 as non-expiring and accepts the attestation.
    #[test]
    fn test_valid_sas_bytes_non_expiring() {
        let principal = Pubkey::new_unique();
        let cred = Pubkey::new_unique();
        let schema = Pubkey::new_unique();
        let bytes = build_mock_sas_bytes(0x02, principal, cred, schema, &[], 0);

        assert!(
            parse_and_validate_sas_bytes(&bytes, &cred, &schema, &principal, 9_999_999).is_ok()
        );
    }

    // Rejects attestations whose expiry is negative, equal to, or earlier than current time.
    #[test]
    fn test_reject_expired_sas_bytes() {
        let principal = Pubkey::new_unique();
        let cred = Pubkey::new_unique();
        let schema = Pubkey::new_unique();
        let bytes = build_mock_sas_bytes(0x02, principal, cred, schema, b"ok", 2_000);

        assert!(parse_and_validate_sas_bytes(&bytes, &cred, &schema, &principal, 2_000).is_err());
        assert!(parse_and_validate_sas_bytes(&bytes, &cred, &schema, &principal, 2_001).is_err());

        for negative in [-1, i64::MIN] {
            let neg_bytes = build_mock_sas_bytes(0x02, principal, cred, schema, b"ok", negative);
            assert!(
                parse_and_validate_sas_bytes(&neg_bytes, &cred, &schema, &principal, -10).is_err()
            );
        }
    }

    // Rejects wrong discriminators (e.g. Credential 0x00 or Schema 0x01) and mismatched pubkeys.
    #[test]
    fn test_reject_wrong_discriminator_or_fields() {
        let principal = Pubkey::new_unique();
        let cred = Pubkey::new_unique();
        let schema = Pubkey::new_unique();
        let other = Pubkey::new_unique();

        let wrong_disc = build_mock_sas_bytes(0x01, principal, cred, schema, &[], 0);
        assert!(parse_and_validate_sas_bytes(&wrong_disc, &cred, &schema, &principal, 100).is_err());

        let wrong_principal = build_mock_sas_bytes(0x02, other, cred, schema, &[], 0);
        assert!(
            parse_and_validate_sas_bytes(&wrong_principal, &cred, &schema, &principal, 100)
                .is_err()
        );
    }

    // Rejects truncated data or forged data_len values without panicking.
    #[test]
    fn test_reject_truncated_or_forged_length() {
        let principal = Pubkey::new_unique();
        let cred = Pubkey::new_unique();
        let schema = Pubkey::new_unique();

        assert!(parse_and_validate_sas_bytes(&[], &cred, &schema, &principal, 100).is_err());

        let mut forged = build_mock_sas_bytes(0x02, principal, cred, schema, b"abc", 0);
        forged[DATA_LEN_OFFSET..DATA_OFFSET].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(parse_and_validate_sas_bytes(&forged, &cred, &schema, &principal, 100).is_err());
    }
}
