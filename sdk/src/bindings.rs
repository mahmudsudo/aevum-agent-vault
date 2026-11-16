//! ABI bindings for `src/AgentVault.sol` (and the slice of ERC-20 the SDK needs).
//!
//! Keep this in sync with the contract; the unit tests in `error.rs` check that error selectors decode.

use alloy::sol;

sol! {
    #[sol(rpc)]
    interface IAgentVault {
        struct Policy {
            uint48 expiresAt;
            uint32 periodLength;
            uint128 perTxCap;
            uint128 periodCap;
            bool restrictRecipients;
        }

        function token() external view returns (address);
        function owner() external view returns (address);
        function paused() external view returns (bool);
        function isAgent(address agent) external view returns (bool);
        function policies(address agent) external view returns (
            uint48 expiresAt, uint32 periodLength, uint128 perTxCap, uint128 periodCap, bool restrictRecipients
        );
        function usage(address agent) external view returns (uint48 periodStart, uint128 spent);
        function recipientAllowed(address agent, address recipient) external view returns (bool);
        function remainingInPeriod(address agent) external view returns (uint256);

        function authorize(address agent, Policy calldata policy, address[] calldata recipients) external;
        function revoke(address agent) external;
        function setRecipient(address agent, address recipient, bool allowed) external;
        function setPaused(bool paused) external;
        function withdraw(address to, uint256 amount) external;
        function pay(address to, uint256 amount, bytes32 memo) external;

        event AgentAuthorized(address indexed agent, Policy policy);
        event AgentRevoked(address indexed agent);
        event RecipientSet(address indexed agent, address indexed recipient, bool allowed);
        event Payment(address indexed agent, address indexed to, uint256 amount, bytes32 memo);
        event Paused(bool paused);
        event Withdrawn(address indexed to, uint256 amount);

        error NotOwner();
        error NotAuthorized();
        error VaultPaused();
        error Expired();
        error InvalidPolicy();
        error InvalidAmount();
        error InvalidRecipient();
        error PerTxCapExceeded();
        error PeriodCapExceeded();
        error RecipientNotAllowed();
        error TransferFailed();
    }

    #[sol(rpc)]
    interface IERC20Meta {
        function decimals() external view returns (uint8);
        function balanceOf(address account) external view returns (uint256);
    }
}

#[cfg(test)]
mod tests {
    use super::IAgentVault::*;
    use alloy::sol_types::SolCall;

    /// Selectors taken from the compiled contract (`forge inspect AgentVault methodIdentifiers`,
    /// verified with solc 0.8.24). If the contract's function signatures change, this test fails
    /// and tells you the bindings above need updating.
    #[test]
    fn selectors_match_compiled_contract() {
        let expected: [(&str, [u8; 4], [u8; 4]); 14] = [
            (
                "authorize",
                authorizeCall::SELECTOR,
                [0x66, 0xe3, 0xb3, 0x5a],
            ),
            ("isAgent", isAgentCall::SELECTOR, [0x1f, 0xfb, 0xb0, 0x64]),
            ("owner", ownerCall::SELECTOR, [0x8d, 0xa5, 0xcb, 0x5b]),
            ("paused", pausedCall::SELECTOR, [0x5c, 0x97, 0x5a, 0xbb]),
            ("pay", payCall::SELECTOR, [0x5e, 0x55, 0x71, 0xac]),
            ("policies", policiesCall::SELECTOR, [0x20, 0xe9, 0x86, 0x98]),
            (
                "recipientAllowed",
                recipientAllowedCall::SELECTOR,
                [0x8c, 0x8a, 0xbe, 0x07],
            ),
            (
                "remainingInPeriod",
                remainingInPeriodCall::SELECTOR,
                [0xda, 0x49, 0x4e, 0x3e],
            ),
            ("revoke", revokeCall::SELECTOR, [0x74, 0xa8, 0xf1, 0x03]),
            (
                "setPaused",
                setPausedCall::SELECTOR,
                [0x16, 0xc3, 0x8b, 0x3c],
            ),
            (
                "setRecipient",
                setRecipientCall::SELECTOR,
                [0x5f, 0x0b, 0x3c, 0x29],
            ),
            ("token", tokenCall::SELECTOR, [0xfc, 0x0c, 0x54, 0x6a]),
            ("usage", usageCall::SELECTOR, [0x1a, 0x42, 0xd1, 0x39]),
            ("withdraw", withdrawCall::SELECTOR, [0xf3, 0xfe, 0xf3, 0xa3]),
        ];
        for (name, got, want) in expected {
            assert_eq!(got, want, "selector mismatch for {name}");
        }
    }
}
