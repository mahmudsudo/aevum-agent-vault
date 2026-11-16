# Aevum Agent Vault

A spend-capped tUSD8 vault for autonomous agents, built for the **Aevum Builder Challenge #1** on the QDay (Aevum) post-quantum testnet.

> **Status: scaffold.** Contract and tests are in place. Items marked `TODO` need the official starter kit (testnet RPC, tUSD8 address, ERC-8004 details) before they can be filled in.

## Problem

Agents that pay for things need a wallet, but handing an agent a full-balance key means one prompt injection or compromised key can drain everything. Agent Vault gives each agent a scoped, expiring session key that can only spend within limits the owner set, and the owner can revoke it instantly.

## Architecture

```mermaid
flowchart LR
    Owner[Owner wallet] -- fund / authorize / revoke / pause --> Vault[AgentVault.sol]
    Agent[Agent session key] -- pay(to, amount, memo) --> Vault
    Vault -- checks --> Policy{Policy checks}
    Policy -- paused? expired? per-tx cap? period cap? allowlist? --> Vault
    Vault -- tUSD8 transfer --> Merchant[Merchant / service]
    Vault -- events --> Explorer[(Explorer / audit trail)]
    SDK[Rust SDK + CLI] -. retries, confirmations .-> Vault
```

### Contract design (`src/AgentVault.sol`)

| Control | Mechanism |
| --- | --- |
| Least privilege | Agent can only call `pay`; no approvals, no withdrawals |
| Per-transaction cap | `Policy.perTxCap` |
| Spend limit per window | `Policy.periodCap` over `Policy.periodLength` (fixed window, resets on first payment after it elapses) |
| Session expiry | `Policy.expiresAt` |
| Recipient scoping | Optional per-agent allowlist (`restrictRecipients`) |
| Instant revocation | `revoke(agent)`; global kill switch `setPaused(true)` |
| Audit trail | `AgentAuthorized`, `AgentRevoked`, `RecipientSet`, `Payment` (with memo), `Paused`, `Withdrawn` events |

Known constraints: fixed (not rolling) spend windows, so an agent can spend up to `periodCap` at the end of one window and again at the start of the next; single token per vault; owner is immutable (no transfer of ownership).

## How this maps to the judging criteria

| Criterion | Where it's addressed |
| --- | --- |
| Safety, trust and controls | Caps, expiry, allowlist, revocation, pause, event audit trail |
| Technical quality | Checks-effects-interactions, custom errors, tolerant `transfer` handling, Foundry test suite |
| Demo / on-chain proof | Demo script TODO: every step prints tx hash + explorer link |
| Documentation | This README; fill in addresses and repro steps once deployed |
| Ecosystem contribution | MIT license, Rust SDK/CLI planned as a reusable client |
| Innovation | Agent-native spend policy as a primitive rather than a wallet |
| Platform integration | TODO: ERC-8004 agent identity and any smart-account tooling from the starter kit |

## Setup

Requires [Foundry](https://book.getfoundry.sh/).

```bash
forge install foundry-rs/forge-std
forge build
forge test -vv
```

### Environment variables

| Variable | Purpose |
| --- | --- |
| `AEVUM_RPC_URL` | Aevum testnet RPC endpoint (TODO: from starter kit) |
| `TUSD8_ADDRESS` | tUSD8 token address on the testnet (TODO: from starter kit) |
| `PRIVATE_KEY` | Owner/deployer key (testnet only) |
| `AGENT_PRIVATE_KEY` | Agent session key used by the demo (testnet only) |

Copy `.env.example` to `.env` and fill these in. Never commit `.env`.

### Deploy

```bash
source .env
forge script script/Deploy.s.sol --rpc-url $AEVUM_RPC_URL --private-key $PRIVATE_KEY --broadcast
```

### Testnet addresses

| Contract | Address |
| --- | --- |
| tUSD8 | TODO |
| AgentVault | TODO |

## Demo plan (3 to 5 minutes)

1. Owner deploys the vault and funds it with tUSD8.
2. Owner authorizes an agent key: 100 tUSD8 per payment, 250 per day, 7-day expiry.
3. Agent pays a merchant successfully (show tx hash and explorer link).
4. Agent hits the per-payment cap and the daily cap, and both are rejected on-chain.
5. Owner revokes the agent; the next payment fails.
6. Show the event log as the audit trail.

## Roadmap

- Rust SDK and CLI (alloy-based) with retry and async-confirmation handling.
- ERC-8004 identity binding for agents.
- Rolling-window caps, multi-token support, ownership transfer.
- Independent security review before any mainnet use.

## License

MIT
