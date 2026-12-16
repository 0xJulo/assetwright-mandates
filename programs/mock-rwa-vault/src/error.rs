use anchor_lang::prelude::*;

#[error_code]
pub enum ErrorCode {
    #[msg("Vault deposit total overflowed")]
    DepositOverflow,
}
