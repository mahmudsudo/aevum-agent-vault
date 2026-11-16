use alloy::primitives::B256;
use thiserror::Error;

use crate::bindings::IAgentVault::IAgentVaultErrors;

/// Errors returned by the SDK. Contract reverts are decoded into plain-language variants so that
/// UIs, CLIs and agent frameworks can show (or reason about) *why* a payment was refused.
#[derive(Debug, Error)]
pub enum VaultError {
    #[error("only the vault owner can do that")]
    NotOwner,
    #[error(
        "this key is not an authorized agent (it was never authorized, or it has been revoked)"
    )]
    NotAuthorized,
    #[error("the vault is paused by its owner")]
    VaultPaused,
    #[error("this agent's session has expired")]
    Expired,
    #[error("invalid policy: periodLength must be > 0, expiry must be in the future, agent must not be zero")]
    InvalidPolicy,
    #[error("amount must be greater than zero")]
    InvalidAmount0,
    #[error("recipient must not be the zero address")]
    InvalidRecipient,
    #[error("amount exceeds this agent's per-transaction cap")]
    PerTxCapExceeded,
    #[error("amount would exceed this agent's spending cap for the current period")]
    PeriodCapExceeded,
    #[error("recipient is not on this agent's allowlist")]
    RecipientNotAllowed,
    #[error("token transfer failed (does the vault hold enough tUSD8?)")]
    TransferFailed,

    #[error("invalid amount {0:?}: use a plain decimal number with no more fractional digits than the token has")]
    InvalidAmount(String),
    #[error(
        "this client has no signer; build it with VaultClient::with_signer to send transactions"
    )]
    NoSigner,
    #[error("network error after retries: {0}")]
    Transport(String),
    #[error("transaction {tx_hash:#x} was mined but reverted")]
    Reverted { tx_hash: B256 },
    #[error("transaction {tx_hash:#x} was sent but not confirmed in time; check the explorer before retrying (retrying may pay twice)")]
    ConfirmationTimeout { tx_hash: B256 },
    #[error("{0}")]
    Other(String),
}

impl VaultError {
    /// Decode raw revert data returned by the vault into a typed error, if it matches a known custom error.
    pub fn from_revert_data(data: &[u8]) -> Option<Self> {
        use alloy::sol_types::SolInterface;
        IAgentVaultErrors::abi_decode(data).ok().map(Self::from)
    }
}

impl From<IAgentVaultErrors> for VaultError {
    fn from(e: IAgentVaultErrors) -> Self {
        use IAgentVaultErrors as E;
        match e {
            E::NotOwner(_) => Self::NotOwner,
            E::NotAuthorized(_) => Self::NotAuthorized,
            E::VaultPaused(_) => Self::VaultPaused,
            E::Expired(_) => Self::Expired,
            E::InvalidPolicy(_) => Self::InvalidPolicy,
            E::InvalidAmount(_) => Self::InvalidAmount0,
            E::InvalidRecipient(_) => Self::InvalidRecipient,
            E::PerTxCapExceeded(_) => Self::PerTxCapExceeded,
            E::PeriodCapExceeded(_) => Self::PeriodCapExceeded,
            E::RecipientNotAllowed(_) => Self::RecipientNotAllowed,
            E::TransferFailed(_) => Self::TransferFailed,
        }
    }
}

pub type Result<T> = std::result::Result<T, VaultError>;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bindings::IAgentVault;
    use alloy::sol_types::SolError;

    #[test]
    fn decodes_custom_error_selectors() {
        let data = IAgentVault::PerTxCapExceeded {}.abi_encode();
        assert!(matches!(
            VaultError::from_revert_data(&data),
            Some(VaultError::PerTxCapExceeded)
        ));
        let data = IAgentVault::RecipientNotAllowed {}.abi_encode();
        assert!(matches!(
            VaultError::from_revert_data(&data),
            Some(VaultError::RecipientNotAllowed)
        ));
    }

    #[test]
    fn unknown_revert_data_is_not_decoded() {
        assert!(VaultError::from_revert_data(&[0xde, 0xad, 0xbe, 0xef]).is_none());
        assert!(VaultError::from_revert_data(&[]).is_none());
    }
}
