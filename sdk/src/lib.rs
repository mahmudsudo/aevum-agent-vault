//! Rust client for the `AgentVault` contract.
//!
//! * Typed reads and writes for owners and agents.
//! * Retries **only** transient network failures when *sending*; a payment is never re-sent after it was
//!   accepted by the node, so a flaky connection can't double-pay.
//! * Contract reverts are decoded into plain-language [`VaultError`]s (the simulation that happens when
//!   estimating gas surfaces them before any gas is spent).
//! * Waits for a configurable number of confirmations and reports explorer links for every transaction.

mod amount;
mod bindings;
mod error;

use std::future::Future;
use std::time::Duration;

use alloy::{
    network::EthereumWallet,
    primitives::{aliases::U48, Address, B256, U256},
    providers::{DynProvider, Provider, ProviderBuilder},
    signers::local::PrivateKeySigner,
};

pub use alloy::primitives;
pub use alloy::signers::local::PrivateKeySigner as Signer;
pub use amount::{format_amount, memo_from_str, memo_to_string, parse_amount};
pub use bindings::{IAgentVault, IERC20Meta};
pub use error::{Result, VaultError};

/// Connection and behaviour settings for [`VaultClient`].
#[derive(Clone, Debug)]
pub struct ClientConfig {
    pub rpc_url: String,
    pub vault: Address,
    /// Prefix used to build explorer links, e.g. `https://explorer.example/tx/`. `None` disables links.
    pub explorer_tx_base: Option<String>,
    /// Confirmations to wait for before returning from a write (min 1).
    pub confirmations: u64,
    /// Extra attempts for transient network errors while sending or reading.
    pub max_retries: u32,
    /// First retry delay; doubles each attempt.
    pub retry_base_delay: Duration,
    /// How long to wait for confirmations before giving up with [`VaultError::ConfirmationTimeout`].
    pub receipt_timeout: Duration,
}

impl ClientConfig {
    pub fn new(rpc_url: impl Into<String>, vault: Address) -> Self {
        Self {
            rpc_url: rpc_url.into(),
            vault,
            explorer_tx_base: None,
            confirmations: 1,
            max_retries: 3,
            retry_base_delay: Duration::from_millis(500),
            receipt_timeout: Duration::from_secs(120),
        }
    }
}

/// An agent's spending policy, in human-friendly types (amounts in token base units).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Policy {
    /// Unix seconds after which the agent can no longer pay.
    pub expires_at: u64,
    /// Length of the spend window in seconds (must be > 0).
    pub period_length: u32,
    pub per_tx_cap: u128,
    pub period_cap: u128,
    pub restrict_recipients: bool,
}

impl Policy {
    fn to_abi(&self) -> Result<IAgentVault::Policy> {
        Ok(IAgentVault::Policy {
            expiresAt: U48::try_from(self.expires_at)
                .map_err(|_| VaultError::Other("expires_at does not fit in uint48".into()))?,
            periodLength: self.period_length,
            perTxCap: self.per_tx_cap,
            periodCap: self.period_cap,
            restrictRecipients: self.restrict_recipients,
        })
    }
}

/// Snapshot of an agent's state, as of the latest block.
#[derive(Clone, Debug)]
pub struct AgentStatus {
    pub agent: Address,
    /// `false` if never authorized or revoked.
    pub active: bool,
    pub policy: Policy,
    pub period_start: u64,
    pub spent_in_period: u128,
    pub remaining_in_period: U256,
    /// Chain time used for the expiry check.
    pub chain_time: u64,
}

impl AgentStatus {
    pub fn expired(&self) -> bool {
        self.chain_time >= self.policy.expires_at
    }
}

/// Result of a confirmed write.
#[derive(Clone, Debug)]
pub struct TxOutcome {
    pub tx_hash: B256,
    pub block_number: Option<u64>,
    pub gas_used: u64,
    pub explorer_url: Option<String>,
}

/// One `Payment` event from the audit trail.
#[derive(Clone, Debug)]
pub struct PaymentRecord {
    pub agent: Address,
    pub to: Address,
    pub amount: U256,
    pub memo: B256,
    pub block_number: Option<u64>,
    pub tx_hash: Option<B256>,
}

/// Client for one deployed `AgentVault`.
pub struct VaultClient {
    cfg: ClientConfig,
    provider: DynProvider,
    signer_address: Option<Address>,
}

impl VaultClient {
    /// Read-only client (status, history). Cannot send transactions.
    pub fn read_only(cfg: ClientConfig) -> Result<Self> {
        let url = parse_url(&cfg.rpc_url)?;
        let provider = ProviderBuilder::new().connect_http(url).erased();
        Ok(Self {
            cfg,
            provider,
            signer_address: None,
        })
    }

    /// Client that signs with `signer` (the owner key or an agent key).
    pub fn with_signer(cfg: ClientConfig, signer: PrivateKeySigner) -> Result<Self> {
        let url = parse_url(&cfg.rpc_url)?;
        let signer_address = signer.address();
        let provider = ProviderBuilder::new()
            .wallet(EthereumWallet::from(signer))
            .connect_http(url)
            .erased();
        Ok(Self {
            cfg,
            provider,
            signer_address: Some(signer_address),
        })
    }

    pub fn vault_address(&self) -> Address {
        self.cfg.vault
    }

    pub fn signer_address(&self) -> Option<Address> {
        self.signer_address
    }

    fn vault(&self) -> IAgentVault::IAgentVaultInstance<&DynProvider> {
        IAgentVault::new(self.cfg.vault, &self.provider)
    }

    fn require_signer(&self) -> Result<()> {
        self.signer_address.map(|_| ()).ok_or(VaultError::NoSigner)
    }

    // ---------------------------------------------------------------- reads

    pub async fn owner(&self) -> Result<Address> {
        self.retry(|| async { self.vault().owner().call().await })
            .await
    }

    pub async fn token(&self) -> Result<Address> {
        self.retry(|| async { self.vault().token().call().await })
            .await
    }

    pub async fn is_paused(&self) -> Result<bool> {
        self.retry(|| async { self.vault().paused().call().await })
            .await
    }

    /// Decimals of the vault's token, read from the chain.
    pub async fn decimals(&self) -> Result<u8> {
        let token = self.token().await?;
        self.retry(|| async {
            IERC20Meta::new(token, &self.provider)
                .decimals()
                .call()
                .await
        })
        .await
    }

    /// Token balance held by the vault.
    pub async fn vault_balance(&self) -> Result<U256> {
        let token = self.token().await?;
        self.retry(|| async {
            IERC20Meta::new(token, &self.provider)
                .balanceOf(self.cfg.vault)
                .call()
                .await
        })
        .await
    }

    /// Timestamp of the latest block. Use this (not the local clock) to compute expiries.
    pub async fn chain_time(&self) -> Result<u64> {
        let block = self
            .retry_provider(|| async {
                self.provider.get_block_by_number(Default::default()).await
            })
            .await?
            .ok_or_else(|| VaultError::Other("node returned no latest block".into()))?;
        Ok(block.header.timestamp)
    }

    pub async fn agent_status(&self, agent: Address) -> Result<AgentStatus> {
        let active = self
            .retry(|| async { self.vault().isAgent(agent).call().await })
            .await?;
        let p = self
            .retry(|| async { self.vault().policies(agent).call().await })
            .await?;
        let u = self
            .retry(|| async { self.vault().usage(agent).call().await })
            .await?;
        let remaining = self
            .retry(|| async { self.vault().remainingInPeriod(agent).call().await })
            .await?;
        let chain_time = self.chain_time().await?;
        Ok(AgentStatus {
            agent,
            active,
            policy: Policy {
                expires_at: p.expiresAt.to::<u64>(),
                period_length: p.periodLength,
                per_tx_cap: p.perTxCap,
                period_cap: p.periodCap,
                restrict_recipients: p.restrictRecipients,
            },
            period_start: u.periodStart.to::<u64>(),
            spent_in_period: u.spent,
            remaining_in_period: remaining,
            chain_time,
        })
    }

    pub async fn is_recipient_allowed(&self, agent: Address, recipient: Address) -> Result<bool> {
        self.retry(|| async { self.vault().recipientAllowed(agent, recipient).call().await })
            .await
    }

    /// `Payment` events from `from_block` to latest, optionally filtered to one agent. This is the audit trail.
    pub async fn payment_history(
        &self,
        agent: Option<Address>,
        from_block: u64,
    ) -> Result<Vec<PaymentRecord>> {
        let logs = self
            .retry(|| async {
                let vault = self.vault();
                let mut filter = vault.Payment_filter().from_block(from_block);
                if let Some(a) = agent {
                    filter = filter.topic1(a);
                }
                filter.query().await
            })
            .await?;
        Ok(logs
            .into_iter()
            .map(|(ev, log)| PaymentRecord {
                agent: ev.agent,
                to: ev.to,
                amount: ev.amount,
                memo: ev.memo,
                block_number: log.block_number,
                tx_hash: log.transaction_hash,
            })
            .collect())
    }

    // --------------------------------------------------------- agent action

    /// Pay `amount` (token base units) to `to`. Must be called with an agent signer.
    ///
    /// The transaction is simulated first (gas estimation), so a policy violation returns a decoded
    /// [`VaultError`] without spending gas.
    pub async fn pay(&self, to: Address, amount: U256, memo: B256) -> Result<TxOutcome> {
        self.require_signer()?;
        let pending = self
            .retry(|| async { self.vault().pay(to, amount, memo).send().await })
            .await?;
        self.confirm(pending).await
    }

    /// Like [`pay`](Self::pay) but takes a decimal string (`"12.5"`), using the token's on-chain decimals.
    pub async fn pay_decimal(&self, to: Address, amount: &str, memo: B256) -> Result<TxOutcome> {
        let decimals = self.decimals().await?;
        self.pay(to, parse_amount(amount, decimals)?, memo).await
    }

    // --------------------------------------------------------- owner actions

    /// Grant or replace an agent's policy. Must be called with the owner signer.
    pub async fn authorize(
        &self,
        agent: Address,
        policy: &Policy,
        recipients: Vec<Address>,
    ) -> Result<TxOutcome> {
        self.require_signer()?;
        let abi_policy = policy.to_abi()?;
        let pending = self
            .retry(|| async {
                self.vault()
                    .authorize(agent, abi_policy.clone(), recipients.clone())
                    .send()
                    .await
            })
            .await?;
        self.confirm(pending).await
    }

    pub async fn revoke(&self, agent: Address) -> Result<TxOutcome> {
        self.require_signer()?;
        let pending = self
            .retry(|| async { self.vault().revoke(agent).send().await })
            .await?;
        self.confirm(pending).await
    }

    pub async fn set_recipient(
        &self,
        agent: Address,
        recipient: Address,
        allowed: bool,
    ) -> Result<TxOutcome> {
        self.require_signer()?;
        let pending = self
            .retry(|| async {
                self.vault()
                    .setRecipient(agent, recipient, allowed)
                    .send()
                    .await
            })
            .await?;
        self.confirm(pending).await
    }

    pub async fn set_paused(&self, paused: bool) -> Result<TxOutcome> {
        self.require_signer()?;
        let pending = self
            .retry(|| async { self.vault().setPaused(paused).send().await })
            .await?;
        self.confirm(pending).await
    }

    pub async fn withdraw(&self, to: Address, amount: U256) -> Result<TxOutcome> {
        self.require_signer()?;
        let pending = self
            .retry(|| async { self.vault().withdraw(to, amount).send().await })
            .await?;
        self.confirm(pending).await
    }

    // -------------------------------------------------------------- internals

    /// Wait for confirmations. Never re-sends: once a transaction was accepted, retrying could pay twice.
    async fn confirm<N>(
        &self,
        pending: alloy::providers::PendingTransactionBuilder<N>,
    ) -> Result<TxOutcome>
    where
        N: alloy::network::Network,
    {
        let tx_hash = *pending.tx_hash();
        let receipt = pending
            .with_required_confirmations(self.cfg.confirmations.max(1))
            .with_timeout(Some(self.cfg.receipt_timeout))
            .get_receipt()
            .await
            .map_err(|e| {
                if matches!(
                    e,
                    alloy::providers::PendingTransactionError::FailedToRegister
                        | alloy::providers::PendingTransactionError::TxWatcher(_)
                ) {
                    VaultError::ConfirmationTimeout { tx_hash }
                } else {
                    VaultError::Other(format!("waiting for {tx_hash:#x}: {e}"))
                }
            })?;
        if !alloy::network::ReceiptResponse::status(&receipt) {
            return Err(VaultError::Reverted { tx_hash });
        }
        Ok(TxOutcome {
            tx_hash,
            block_number: alloy::network::ReceiptResponse::block_number(&receipt),
            gas_used: alloy::network::ReceiptResponse::gas_used(&receipt),
            explorer_url: self.explorer_url(tx_hash),
        })
    }

    fn explorer_url(&self, tx_hash: B256) -> Option<String> {
        self.cfg
            .explorer_tx_base
            .as_ref()
            .map(|base| format!("{base}{tx_hash:#x}"))
    }

    /// Retry a contract call/send on transient transport errors with exponential backoff.
    /// Reverts (error responses) are decoded and returned immediately.
    async fn retry<T, F, Fut>(&self, mut op: F) -> Result<T>
    where
        F: FnMut() -> Fut,
        Fut: Future<Output = std::result::Result<T, alloy::contract::Error>>,
    {
        let mut attempt = 0u32;
        loop {
            match op().await {
                Ok(v) => return Ok(v),
                Err(e) => {
                    if is_transient_contract(&e) && attempt < self.cfg.max_retries {
                        tokio::time::sleep(backoff(self.cfg.retry_base_delay, attempt)).await;
                        attempt += 1;
                        continue;
                    }
                    return Err(map_contract_error(e));
                }
            }
        }
    }

    /// Same as [`retry`](Self::retry) for raw provider calls.
    async fn retry_provider<T, F, Fut>(&self, mut op: F) -> Result<T>
    where
        F: FnMut() -> Fut,
        Fut: Future<Output = std::result::Result<T, alloy::transports::TransportError>>,
    {
        let mut attempt = 0u32;
        loop {
            match op().await {
                Ok(v) => return Ok(v),
                Err(e) => {
                    if e.is_transport_error() && attempt < self.cfg.max_retries {
                        tokio::time::sleep(backoff(self.cfg.retry_base_delay, attempt)).await;
                        attempt += 1;
                        continue;
                    }
                    return Err(VaultError::Transport(e.to_string()));
                }
            }
        }
    }
}

fn backoff(base: Duration, attempt: u32) -> Duration {
    base.saturating_mul(1u32 << attempt.min(6))
}

fn is_transient_contract(e: &alloy::contract::Error) -> bool {
    matches!(e, alloy::contract::Error::TransportError(t) if t.is_transport_error())
}

fn map_contract_error(e: alloy::contract::Error) -> VaultError {
    if let Some(decoded) = e.as_decoded_interface_error::<IAgentVault::IAgentVaultErrors>() {
        return decoded.into();
    }
    if let Some(data) = e.as_revert_data() {
        if let Some(v) = VaultError::from_revert_data(&data) {
            return v;
        }
    }
    match &e {
        alloy::contract::Error::TransportError(t) if t.is_transport_error() => {
            VaultError::Transport(e.to_string())
        }
        _ => VaultError::Other(e.to_string()),
    }
}

fn parse_url(s: &str) -> Result<alloy::transports::http::reqwest::Url> {
    s.parse()
        .map_err(|e| VaultError::Other(format!("invalid RPC URL {s:?}: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_doubles_and_caps() {
        let b = Duration::from_millis(100);
        assert_eq!(backoff(b, 0), Duration::from_millis(100));
        assert_eq!(backoff(b, 1), Duration::from_millis(200));
        assert_eq!(backoff(b, 3), Duration::from_millis(800));
        assert_eq!(backoff(b, 30), backoff(b, 6));
    }

    #[test]
    fn policy_converts_to_abi() {
        let p = Policy {
            expires_at: 1_800_000_000,
            period_length: 86_400,
            per_tx_cap: 100,
            period_cap: 250,
            restrict_recipients: true,
        };
        let abi = p.to_abi().unwrap();
        assert_eq!(abi.expiresAt.to::<u64>(), 1_800_000_000);
        assert_eq!(abi.periodCap, 250);
        assert!(abi.restrictRecipients);
    }

    #[test]
    fn policy_rejects_timestamps_beyond_uint48() {
        let p = Policy {
            expires_at: u64::MAX,
            period_length: 1,
            per_tx_cap: 1,
            period_cap: 1,
            restrict_recipients: false,
        };
        assert!(p.to_abi().is_err());
    }

    #[test]
    fn read_only_client_cannot_send() {
        let cfg = ClientConfig::new("http://127.0.0.1:8545", Address::ZERO);
        let c = VaultClient::read_only(cfg).unwrap();
        assert!(matches!(c.require_signer(), Err(VaultError::NoSigner)));
    }

    #[test]
    fn invalid_rpc_url_is_reported() {
        let cfg = ClientConfig::new("not a url", Address::ZERO);
        assert!(VaultClient::read_only(cfg).is_err());
    }
}
