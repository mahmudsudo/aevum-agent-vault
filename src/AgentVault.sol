// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

import {IERC20} from "./interfaces/IERC20.sol";

/// @title AgentVault
/// @notice A tUSD8 spending vault for autonomous agents. The owner funds the vault and
///         grants each agent key a scoped, expiring spending policy. Agents can only move
///         funds through `pay`, subject to per-transaction and per-period caps, an optional
///         recipient allowlist, and instant owner revocation / global pause.
/// @dev    Every state change emits an event so the full policy and payment history is
///         reconstructable from logs (audit trail).
contract AgentVault {
    /*//////////////////////////////////////////////////////////////
                                 TYPES
    //////////////////////////////////////////////////////////////*/

    struct Policy {
        uint48 expiresAt; // unix seconds; agent is dead after this
        uint32 periodLength; // seconds per spend window (must be > 0)
        uint128 perTxCap; // max amount for a single payment
        uint128 periodCap; // max cumulative amount per window
        bool restrictRecipients; // if true, `to` must be on the agent's allowlist
    }

    struct Usage {
        uint48 periodStart;
        uint128 spent;
    }

    /*//////////////////////////////////////////////////////////////
                                STORAGE
    //////////////////////////////////////////////////////////////*/

    IERC20 public immutable token;
    address public immutable owner;
    bool public paused;

    mapping(address agent => bool) public isAgent;
    mapping(address agent => Policy) public policies;
    mapping(address agent => Usage) public usage;
    mapping(address agent => mapping(address recipient => bool)) public recipientAllowed;

    /*//////////////////////////////////////////////////////////////
                              EVENTS / ERRORS
    //////////////////////////////////////////////////////////////*/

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

    modifier onlyOwner() {
        if (msg.sender != owner) revert NotOwner();
        _;
    }

    constructor(IERC20 _token) {
        token = _token;
        owner = msg.sender;
    }

    /*//////////////////////////////////////////////////////////////
                              OWNER ACTIONS
    //////////////////////////////////////////////////////////////*/

    /// @notice Grant (or replace) an agent's policy. Resets the agent's period usage.
    function authorize(address agent, Policy calldata policy, address[] calldata recipients) external onlyOwner {
        if (agent == address(0) || policy.periodLength == 0 || policy.expiresAt <= block.timestamp) {
            revert InvalidPolicy();
        }
        policies[agent] = policy;
        isAgent[agent] = true;
        delete usage[agent];
        emit AgentAuthorized(agent, policy);

        for (uint256 i = 0; i < recipients.length; ++i) {
            recipientAllowed[agent][recipients[i]] = true;
            emit RecipientSet(agent, recipients[i], true);
        }
    }

    /// @notice Instantly disable an agent. Its policy is kept for audit but it can no longer pay.
    function revoke(address agent) external onlyOwner {
        isAgent[agent] = false;
        emit AgentRevoked(agent);
    }

    function setRecipient(address agent, address recipient, bool allowed) external onlyOwner {
        recipientAllowed[agent][recipient] = allowed;
        emit RecipientSet(agent, recipient, allowed);
    }

    /// @notice Global kill switch for all agent payments.
    function setPaused(bool _paused) external onlyOwner {
        paused = _paused;
        emit Paused(_paused);
    }

    function withdraw(address to, uint256 amount) external onlyOwner {
        if (to == address(0)) revert InvalidRecipient();
        _safeTransfer(to, amount);
        emit Withdrawn(to, amount);
    }

    /*//////////////////////////////////////////////////////////////
                              AGENT ACTION
    //////////////////////////////////////////////////////////////*/

    /// @notice Pay `amount` tUSD8 to `to`. `memo` is an opaque reference (e.g. invoice hash).
    function pay(address to, uint256 amount, bytes32 memo) external {
        if (paused) revert VaultPaused();
        if (!isAgent[msg.sender]) revert NotAuthorized();
        if (to == address(0)) revert InvalidRecipient();

        Policy memory p = policies[msg.sender];
        if (block.timestamp >= p.expiresAt) revert Expired();
        if (amount == 0) revert InvalidAmount();
        if (amount > p.perTxCap) revert PerTxCapExceeded();
        if (p.restrictRecipients && !recipientAllowed[msg.sender][to]) revert RecipientNotAllowed();

        Usage memory u = usage[msg.sender];
        if (block.timestamp >= uint256(u.periodStart) + p.periodLength) {
            u.periodStart = uint48(block.timestamp);
            u.spent = 0;
        }
        uint256 newSpent = uint256(u.spent) + amount;
        if (newSpent > p.periodCap) revert PeriodCapExceeded();
        u.spent = uint128(newSpent); // safe: newSpent <= periodCap (uint128)
        usage[msg.sender] = u;

        _safeTransfer(to, amount); // interaction last (checks-effects-interactions)
        emit Payment(msg.sender, to, amount, memo);
    }

    /*//////////////////////////////////////////////////////////////
                                  VIEWS
    //////////////////////////////////////////////////////////////*/

    /// @notice Amount the agent can still spend in the current window (ignores per-tx cap, expiry, pause).
    function remainingInPeriod(address agent) external view returns (uint256) {
        Policy memory p = policies[agent];
        Usage memory u = usage[agent];
        if (block.timestamp >= uint256(u.periodStart) + p.periodLength) return p.periodCap;
        return p.periodCap - u.spent;
    }

    /*//////////////////////////////////////////////////////////////
                                INTERNALS
    //////////////////////////////////////////////////////////////*/

    /// @dev Tolerates tokens that return no value from `transfer`.
    function _safeTransfer(address to, uint256 amount) internal {
        (bool ok, bytes memory data) = address(token).call(abi.encodeCall(IERC20.transfer, (to, amount)));
        if (!ok || (data.length != 0 && !abi.decode(data, (bool)))) revert TransferFailed();
    }
}
