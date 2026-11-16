// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

import {Script, console2} from "forge-std/Script.sol";
import {AgentVault} from "../src/AgentVault.sol";
import {IERC20} from "../src/interfaces/IERC20.sol";

/// forge script script/Deploy.s.sol --rpc-url $AEVUM_RPC_URL --broadcast
contract Deploy is Script {
    function run() external {
        address tusd8 = vm.envAddress("TUSD8_ADDRESS");
        vm.startBroadcast();
        AgentVault vault = new AgentVault(IERC20(tusd8));
        vm.stopBroadcast();
        console2.log("AgentVault deployed at", address(vault));
        console2.log("Owner", vault.owner());
    }
}
