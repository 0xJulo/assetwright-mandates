use anchor_lang::prelude::*;

#[error_code]
pub enum ErrorCode {
    // Creation & configuration (IX-01)
    #[msg("Public key cannot be the default all-zero address")]
    InvalidPubkey,
    #[msg("Maximum spend cap must be greater than zero")]
    InvalidMaxAmount,
    #[msg("Expiry timestamp must be in the future")]
    InvalidExpiry,
    #[msg("Invalid or missing previous mandate for this nonce")]
    InvalidPreviousMandate,
    #[msg("Both sas_credential and sas_schema must be set together or omitted together")]
    InvalidSasConfig,

    // Verification & CPI checks (IX-02)
    #[msg("Mandate principal does not match the provided principal")]
    PrincipalMismatch,
    #[msg("Signer does not match the mandate's authorized agent")]
    UnauthorizedAgent,
    #[msg("Signer does not match the mandate's target vault")]
    TargetVaultMismatch,
    #[msg("Requested amount must be greater than zero")]
    InvalidAmount,
    #[msg("Mandate has been permanently revoked")]
    MandateRevoked,
    #[msg("Mandate is currently frozen by the compliance enforcer")]
    MandateFrozen,
    #[msg("Mandate has expired")]
    MandateExpired,
    #[msg("Token mint does not match the mandate's allowed mint")]
    MintMismatch,
    #[msg("Mandate compliance enforcer does not match the vault's required policy")]
    CompliancePolicyMismatch,
    #[msg("Mandate SAS configuration does not match the vault's required policy")]
    SasPolicyMismatch,
    #[msg("Requested amount exceeds the mandate's remaining spend cap")]
    SpendCapExceeded,
    #[msg("Mandate requires a valid SAS attestation account")]
    SasAttestationRequired,
    #[msg("SAS attestation account is invalid, closed, or expired")]
    InvalidSasAttestation,

    // Principal updates & revocation (IX-03, IX-04)
    #[msg("Only the mandate's principal can perform this action")]
    UnauthorizedPrincipal,
    #[msg("At least one field (max_amount or expires_at) must be provided to update")]
    EmptyUpdate,
    #[msg("Mandate is already revoked")]
    MandateAlreadyRevoked,

    // Compliance enforcer freeze/unfreeze (IX-05, IX-06)
    #[msg("No compliance enforcer is configured on this mandate")]
    NoComplianceEnforcer,
    #[msg("Only the mandate's designated compliance enforcer can perform this action")]
    UnauthorizedComplianceEnforcer,
    #[msg("Mandate is already frozen")]
    MandateAlreadyFrozen,
    #[msg("Mandate is not currently frozen")]
    MandateNotFrozen,
}
