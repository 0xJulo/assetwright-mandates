use anchor_lang::prelude::*;

#[error_code]
pub enum ErrorCode {
    #[msg("Vault deposit total overflowed")]
    DepositOverflow,
    #[msg("Policy public key cannot be the default all-zero address")]
    InvalidPubkey,
    #[msg("Both required_sas_credential and required_sas_schema must be set together or omitted together")]
    InvalidSasConfig,
}
