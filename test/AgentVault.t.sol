// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

import {Test} from "forge-std/Test.sol";
import {AgentVault} from "../src/AgentVault.sol";
import {IERC20} from "../src/interfaces/IERC20.sol";
import {MockTUSD8} from "./mocks/MockTUSD8.sol";

contract AgentVaultTest is Test {
    AgentVault vault;
    MockTUSD8 token;

    address agent = makeAddr("agent");
    address merchant = makeAddr("merchant");
    address other = makeAddr("other");

    function setUp() public {
        token = new MockTUSD8();
        vault = new AgentVault(IERC20(address(token))); // test contract is the owner
        token.mint(address(vault), 1_000e6);
        _authorize(agent, 100e6, 250e6, 1 days, 7 days, false, new address[](0));
    }

    function _authorize(
        address a,
        uint128 perTx,
        uint128 perPeriod,
        uint32 periodLength,
        uint48 ttl,
        bool restrict,
        address[] memory recipients
    ) internal {
        AgentVault.Policy memory p = AgentVault.Policy({
            expiresAt: uint48(block.timestamp + ttl),
            periodLength: periodLength,
            perTxCap: perTx,
            periodCap: perPeriod,
            restrictRecipients: restrict
        });
        vault.authorize(a, p, recipients);
    }

    function test_PayWithinLimits() public {
        vm.prank(agent);
        vault.pay(merchant, 100e6, bytes32("inv-1"));
        assertEq(token.balanceOf(merchant), 100e6);
        assertEq(vault.remainingInPeriod(agent), 150e6);
    }

    function test_EmitsPaymentEvent() public {
        vm.expectEmit(true, true, false, true);
        emit AgentVault.Payment(agent, merchant, 10e6, bytes32("inv-2"));
        vm.prank(agent);
        vault.pay(merchant, 10e6, bytes32("inv-2"));
    }

    function test_RevertWhen_OverPerTxCap() public {
        vm.prank(agent);
        vm.expectRevert(AgentVault.PerTxCapExceeded.selector);
        vault.pay(merchant, 100e6 + 1, 0);
    }

    function test_RevertWhen_OverPeriodCap() public {
        vm.startPrank(agent);
        vault.pay(merchant, 100e6, 0);
        vault.pay(merchant, 100e6, 0);
        vm.expectRevert(AgentVault.PeriodCapExceeded.selector);
        vault.pay(merchant, 100e6, 0); // 300 > 250
        vm.stopPrank();
    }

    function test_PeriodResets() public {
        vm.startPrank(agent);
        vault.pay(merchant, 100e6, 0);
        vault.pay(merchant, 100e6, 0);
        vm.warp(block.timestamp + 1 days);
        vault.pay(merchant, 100e6, 0); // new window
        vm.stopPrank();
        assertEq(token.balanceOf(merchant), 300e6);
    }

    function test_RevertWhen_Expired() public {
        vm.warp(block.timestamp + 8 days);
        vm.prank(agent);
        vm.expectRevert(AgentVault.Expired.selector);
        vault.pay(merchant, 1e6, 0);
    }

    function test_RevokeStopsPayments() public {
        vault.revoke(agent);
        vm.prank(agent);
        vm.expectRevert(AgentVault.NotAuthorized.selector);
        vault.pay(merchant, 1e6, 0);
    }

    function test_RecipientAllowlist() public {
        address[] memory allowed = new address[](1);
        allowed[0] = merchant;
        _authorize(agent, 100e6, 250e6, 1 days, 7 days, true, allowed);

        vm.startPrank(agent);
        vault.pay(merchant, 1e6, 0);
        vm.expectRevert(AgentVault.RecipientNotAllowed.selector);
        vault.pay(other, 1e6, 0);
        vm.stopPrank();
    }

    function test_RevertWhen_Paused() public {
        vault.setPaused(true);
        vm.prank(agent);
        vm.expectRevert(AgentVault.VaultPaused.selector);
        vault.pay(merchant, 1e6, 0);
    }

    function test_RevertWhen_UnknownAgentPays() public {
        vm.prank(other);
        vm.expectRevert(AgentVault.NotAuthorized.selector);
        vault.pay(merchant, 1e6, 0);
    }

    function test_OnlyOwnerCanAuthorize() public {
        AgentVault.Policy memory p = AgentVault.Policy(uint48(block.timestamp + 1 days), 1 days, 1e6, 1e6, false);
        vm.prank(other);
        vm.expectRevert(AgentVault.NotOwner.selector);
        vault.authorize(other, p, new address[](0));
    }

    function test_OwnerCanWithdraw() public {
        vault.withdraw(other, 400e6);
        assertEq(token.balanceOf(other), 400e6);
    }
}
