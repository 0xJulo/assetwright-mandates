# Assetwright Mandates

> **Status: Active V1 Development — Unaudited.** This project is being built in the open and is not ready for mainnet use.

An open-source, non-custodial mandate registry on Solana — a **digital power of attorney** that lets AI agents act on regulated Real-World Assets (RWAs) on behalf of verified humans.

---

## Why Assetwright Mandates?

Smart wallets (like Squads or Swig) can cap how much an agent spends out of a wallet, and KYC providers can verify a human investor — but **neither proves to a receiving RWA platform** that a specific AI agent is legally authorised to act inside a specific vault on a verified human's behalf.

- **Smart wallets** enforce the **wallet-level boundary** (how much an agent can send overall).
- **Assetwright Mandates** enforces the **vault-level boundary** (how much an agent can transact inside a single regulated vault, for a specific token mint, before an expiry date, with live KYC checks and an emergency compliance freeze switch).

Assetwright Mandates **holds no funds** and **never forces a specific wallet** — it works alongside standard keypairs, Squads, or Swig.

---

## How It Works

```text
  Verified Human (Principal)            Compliance Enforcer (RWA Issuer)
             │                                         │
             │ create / update / revoke                │ emergency freeze / unfreeze
             ▼                                         ▼
    ┌──────────────────────────────────────────────────────────┐
    │            Assetwright Mandates (Mandate PDA)            │
    │  principal · agent · target_vault · allowed_mint · nonce │
    │  max_amount · spent · expires_at · frozen · revoked      │
    └───────────────────────────▲──────────────────────────────┘
                                │ Direct CPI: verify_and_record
                                │ (+ optional live SAS KYC check)
  AI Agent ──── tx ────▶  Integrating RWA Vault
```

1. A **Principal** records an onchain Mandate PDA granting a specific **Agent** permission to transact in a specific **RWA Vault** for a single **SPL / Token-2022 mint**, up to a cumulative spend cap and expiry timestamp.
2. When the **Agent** interacts with the vault, the vault calls `verify_and_record` via Direct CPI (authenticating with its own vault PDA).
3. Assetwright Mandates verifies the mandate's status, spend cap, expiry, vault-enforced compliance/KYC policy, and (when enabled) the Principal's live **Solana Attestation Service (SAS)** KYC credential — rejecting any transaction that violates a rule.
4. Principals can **revoke** a mandate permanently at any time, and designated **Compliance Enforcers** can **freeze/unfreeze** a mandate in an emergency without ever touching user funds.

---

## Core Design Principles

- **Strictly Non-Custodial:** Never holds, escrows, or transfers SOL or SPL/Token-2022 tokens, and makes no outbound CPIs to vaults or token programs.
- **Per-Vault & Per-Mint Scoping:** Scoped by `(principal, agent, target_vault, allowed_mint, nonce)` with sequential nonces and single-instruction replacement (automatically revoking `nonce - 1`).
- **Vault-Enforced Compliance & SAS KYC:** Integrating vaults can enforce their own required Compliance Enforcer and SAS credential/schema atomically inside `verify_and_record`.
- **Permanent Onchain Audit Trail:** Mandate accounts are never closed or deleted; revocation is strictly one-way, `spent` is strictly monotonic, and every state change emits a typed Anchor event.

---

## Repository Structure

```text
assetwright-mandates/
├── programs/
│   ├── assetwright-mandates/   # Core Anchor mandate registry program
│   └── mock-rwa-vault/         # Minimal example RWA vault for CPI integration & tests
├── sdk/                        # TypeScript SDK (@assetwright/mandates, built on @solana/kit) [planned]
└── .github/workflows/ci.yml    # Rust unit tests, Clippy, and Gitleaks secret scanning
```

---

## Instructions

| Instruction | Description | Source |
| --- | --- | --- |
| `create_mandate` | Creates a new Mandate PDA for a `(principal, agent, target_vault, allowed_mint, nonce)` tuple; supports a separate rent payer and auto-revokes `nonce - 1` when replacing a non-frozen mandate. | [`create_mandate.rs`](programs/assetwright-mandates/src/instructions/create_mandate.rs) |
| `update_mandate` | Updates `max_amount` (clamping to `spent` if lowered below it) and/or `expires_at` in place while preserving `spent` and immutable settings. | [`update_mandate.rs`](programs/assetwright-mandates/src/instructions/update_mandate.rs) |
| `revoke_mandate` | Permanently marks a mandate as revoked (Principal kill switch) without closing the account or altering spend history. | [`revoke_mandate.rs`](programs/assetwright-mandates/src/instructions/revoke_mandate.rs) |
| `freeze_mandate` | Temporarily halts an active mandate in an emergency (designated Compliance Enforcer only) without touching user funds. | [`freeze_mandate.rs`](programs/assetwright-mandates/src/instructions/freeze_mandate.rs) |
| `unfreeze_mandate` | Lifts a compliance freeze hold (designated Compliance Enforcer only), restoring an active mandate or unblocking replacement of a revoked one. | [`unfreeze_mandate.rs`](programs/assetwright-mandates/src/instructions/unfreeze_mandate.rs) |
| `verify_and_record` | Direct CPI check called by integrating RWA vaults to validate status, spend cap, expiry, vault compliance/SAS policy, and live SAS KYC before recording spend. | [`verify_and_record.rs`](programs/assetwright-mandates/src/instructions/verify_and_record.rs) |

---

## Local Development

### Prerequisites

- Rust toolchain (`rustup`, see `rust-toolchain.toml`)
- Solana CLI (`3.1+`)
- Anchor CLI (`1.2+`)
- Surfpool (`1.6+`) & Node.js (`20.18+`) for upcoming SDK / end-to-end tests

### Build & Static Checks

```bash
# Build Anchor programs
anchor build

# Run Rust unit tests
cargo test --lib

# Run Clippy static checks
cargo clippy --lib -- -D warnings
```

---

## V1 Build Progress

- [x] Anchor workspace scaffold & GitHub Actions CI (Rust tests, Clippy, secret scanning)
- [x] Verified Solana Attestation Service (SAS) `Attestation` account byte layout
- [x] Core `Mandate` state, custom errors, events, and `create_mandate` instruction
- [x] LiteSVM unit test suite for `create_mandate`
- [x] Lifecycle instructions (`update_mandate`, `revoke_mandate`, `freeze_mandate`, `unfreeze_mandate`) + tests
- [x] `verify_and_record` CPI instruction (with SAS KYC verification) & `mock-rwa-vault` integration
- [ ] TypeScript SDK (`@assetwright/mandates` on `@solana/kit`)
- [ ] End-to-end Surfpool test suite
- [ ] Devnet deployment & documentation polish

---

## Security

This codebase is under active development and has **not been audited**. Do not use in production or on mainnet.
