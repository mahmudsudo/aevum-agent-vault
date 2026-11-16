// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

/// @dev Minimal mock stablecoin for local tests only. Do NOT deploy; use the real tUSD8 address on the testnet.
contract MockTUSD8 {
    string public constant name = "Mock tUSD8";
    string public constant symbol = "tUSD8";
    uint8 public constant decimals = 6;

    mapping(address => uint256) public balanceOf;

    function mint(address to, uint256 amount) external {
        balanceOf[to] += amount;
    }

    function transfer(address to, uint256 amount) external returns (bool) {
        balanceOf[msg.sender] -= amount;
        balanceOf[to] += amount;
        return true;
    }
}
