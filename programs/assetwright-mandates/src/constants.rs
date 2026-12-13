use anchor_lang::prelude::*;

#[constant]
pub const MANDATE_SEED: &[u8] = b"mandate";

#[constant]
pub const SAS_ATTESTATION_SEED: &[u8] = b"attestation";

#[constant]
pub const SAS_ATTESTATION_DISCRIMINATOR: u8 = 0x02;

pub const SAS_PROGRAM_ID: Pubkey = pubkey!("22zoJMtdu4tQc2PzL74ZUT7FrwgB1Udec8DdW4yw4BdG");

