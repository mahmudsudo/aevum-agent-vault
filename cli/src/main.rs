use std::process::ExitCode;

use agent_vault_sdk::{
    format_amount, memo_from_str, memo_to_string, parse_amount,
    primitives::{Address, U256},
    ClientConfig, Policy, Signer, TxOutcome, VaultClient, VaultError,
};
use clap::{Parser, Subcommand};

/// Spend-capped tUSD8 vault for autonomous agents.
///
/// Owner commands (authorize, revoke, pause, unpause, withdraw) sign with --owner-key / PRIVATE_KEY.
/// `pay` signs with the agent's session key, --agent-key / AGENT_PRIVATE_KEY.
/// `status` and `history` are read-only and need no key.
#[derive(Parser)]
#[command(name = "agent-vault", version, about)]
struct Cli {
    /// Aevum testnet JSON-RPC endpoint.
    #[arg(long, env = "AEVUM_RPC_URL")]
    rpc_url: String,

    /// Deployed AgentVault address.
    #[arg(long, env = "VAULT_ADDRESS")]
    vault: Address,

    /// Explorer transaction URL prefix, e.g. https://explorer.example/tx/ (enables links in output).
    #[arg(long, env = "AEVUM_EXPLORER_TX_BASE")]
    explorer_tx_base: Option<String>,

    /// Confirmations to wait for after sending a transaction.
    #[arg(long, default_value_t = 1)]
    confirmations: u64,

    /// Owner private key (testnet only). Prefer the environment variable over the flag.
    #[arg(long, env = "PRIVATE_KEY", hide_env_values = true)]
    owner_key: Option<String>,

    /// Agent session private key (testnet only). Prefer the environment variable over the flag.
    #[arg(long, env = "AGENT_PRIVATE_KEY", hide_env_values = true)]
    agent_key: Option<String>,

    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Show vault state and an agent's policy, usage and remaining allowance.
    Status { agent: Address },

    /// Pay from the vault as an agent. AMOUNT is a decimal like 12.5 (token decimals are read on-chain).
    Pay {
        to: Address,
        amount: String,
        /// Reference stored on-chain with the payment (e.g. an invoice id).
        #[arg(long)]
        memo: Option<String>,
    },

    /// Grant or replace an agent's policy (owner).
    Authorize {
        agent: Address,
        /// Maximum amount per payment, e.g. 100.
        #[arg(long)]
        per_tx: String,
        /// Maximum total per period, e.g. 250.
        #[arg(long)]
        per_period: String,
        /// Length of the spending period in seconds (default one day).
        #[arg(long, default_value_t = 86_400)]
        period_secs: u32,
        /// Session lifetime in seconds from the latest block (default seven days).
        #[arg(long, default_value_t = 604_800)]
        ttl_secs: u64,
        /// Restrict the agent to these recipients (repeat the flag). Omit to allow any recipient.
        #[arg(long = "recipient")]
        recipients: Vec<Address>,
    },

    /// Instantly revoke an agent (owner).
    Revoke { agent: Address },

    /// Pause all agent payments (owner).
    Pause,

    /// Resume agent payments (owner).
    Unpause,

    /// Withdraw tokens from the vault (owner).
    Withdraw { to: Address, amount: String },

    /// List Payment events (the on-chain audit trail).
    History {
        /// Only payments by this agent.
        #[arg(long)]
        agent: Option<Address>,
        /// First block to scan.
        #[arg(long, default_value_t = 0)]
        from_block: u64,
    },
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn config(cli: &Cli) -> ClientConfig {
    let mut cfg = ClientConfig::new(cli.rpc_url.clone(), cli.vault);
    cfg.explorer_tx_base = cli.explorer_tx_base.clone();
    cfg.confirmations = cli.confirmations;
    cfg
}

/// Parse a key without ever echoing it back in an error message.
fn signer(key: &Option<String>, which: &str, var: &str) -> Result<Signer, VaultError> {
    let key = key.as_deref().ok_or_else(|| {
        VaultError::Other(format!(
            "{which} key required: set {var} (or pass the flag)"
        ))
    })?;
    key.trim()
        .parse::<Signer>()
        .map_err(|_| VaultError::Other(format!("{var} is not a valid private key")))
}

fn owner_client(cli: &Cli) -> Result<VaultClient, VaultError> {
    VaultClient::with_signer(config(cli), signer(&cli.owner_key, "owner", "PRIVATE_KEY")?)
}

fn agent_client(cli: &Cli) -> Result<VaultClient, VaultError> {
    VaultClient::with_signer(
        config(cli),
        signer(&cli.agent_key, "agent", "AGENT_PRIVATE_KEY")?,
    )
}

fn print_tx(what: &str, out: &TxOutcome) {
    println!("{what}");
    println!("  tx:       {:#x}", out.tx_hash);
    if let Some(b) = out.block_number {
        println!("  block:    {b}");
    }
    println!("  gas used: {}", out.gas_used);
    if let Some(url) = &out.explorer_url {
        println!("  explorer: {url}");
    }
}

async fn run(cli: Cli) -> Result<(), VaultError> {
    match &cli.cmd {
        Cmd::Status { agent } => {
            let c = VaultClient::read_only(config(&cli))?;
            let decimals = c.decimals().await?;
            let fmt = |v: U256| format_amount(v, decimals);
            println!("vault:    {:#x}", c.vault_address());
            println!("owner:    {:#x}", c.owner().await?);
            println!("paused:   {}", c.is_paused().await?);
            println!("balance:  {}", fmt(c.vault_balance().await?));
            let s = c.agent_status(*agent).await?;
            println!("agent:    {:#x}", s.agent);
            let state = if !s.active {
                "inactive (never authorized, or revoked)"
            } else if s.expired() {
                "expired"
            } else {
                "active"
            };
            println!("  state:        {state}");
            println!(
                "  expires_at:   {} (chain time {})",
                s.policy.expires_at, s.chain_time
            );
            println!("  per-tx cap:   {}", fmt(U256::from(s.policy.per_tx_cap)));
            println!(
                "  period cap:   {} per {}s",
                fmt(U256::from(s.policy.period_cap)),
                s.policy.period_length
            );
            println!(
                "  spent (period started {}): {}",
                s.period_start,
                fmt(U256::from(s.spent_in_period))
            );
            println!("  remaining:    {}", fmt(s.remaining_in_period));
            println!(
                "  recipients:   {}",
                if s.policy.restrict_recipients {
                    "restricted to allowlist"
                } else {
                    "any"
                }
            );
        }

        Cmd::Pay { to, amount, memo } => {
            let c = agent_client(&cli)?;
            let memo = memo_from_str(memo.as_deref().unwrap_or(""));
            let out = c.pay_decimal(*to, amount, memo).await?;
            print_tx(&format!("paid {amount} to {to:#x}"), &out);
        }

        Cmd::Authorize {
            agent,
            per_tx,
            per_period,
            period_secs,
            ttl_secs,
            recipients,
        } => {
            let c = owner_client(&cli)?;
            let decimals = c.decimals().await?;
            let per_tx = amount_u128(per_tx, decimals)?;
            let period_cap = amount_u128(per_period, decimals)?;
            let expires_at = c.chain_time().await? + ttl_secs;
            let policy = Policy {
                expires_at,
                period_length: *period_secs,
                per_tx_cap: per_tx,
                period_cap,
                restrict_recipients: !recipients.is_empty(),
            };
            let out = c.authorize(*agent, &policy, recipients.clone()).await?;
            print_tx(&format!("authorized {agent:#x} until {expires_at}"), &out);
        }

        Cmd::Revoke { agent } => {
            let out = owner_client(&cli)?.revoke(*agent).await?;
            print_tx(&format!("revoked {agent:#x}"), &out);
        }

        Cmd::Pause => print_tx("vault paused", &owner_client(&cli)?.set_paused(true).await?),
        Cmd::Unpause => print_tx(
            "vault resumed",
            &owner_client(&cli)?.set_paused(false).await?,
        ),

        Cmd::Withdraw { to, amount } => {
            let c = owner_client(&cli)?;
            let decimals = c.decimals().await?;
            let out = c.withdraw(*to, parse_amount(amount, decimals)?).await?;
            print_tx(&format!("withdrew {amount} to {to:#x}"), &out);
        }

        Cmd::History { agent, from_block } => {
            let c = VaultClient::read_only(config(&cli))?;
            let decimals = c.decimals().await?;
            let records = c.payment_history(*agent, *from_block).await?;
            if records.is_empty() {
                println!("no payments found");
            }
            for r in records {
                let memo = memo_to_string(r.memo).unwrap_or_else(|| format!("{:#x}", r.memo));
                println!(
                    "block {:>8}  {:#x} -> {:#x}  {}  memo={}  tx={}",
                    r.block_number
                        .map(|b| b.to_string())
                        .unwrap_or_else(|| "?".into()),
                    r.agent,
                    r.to,
                    format_amount(r.amount, decimals),
                    memo,
                    r.tx_hash
                        .map(|h| format!("{h:#x}"))
                        .unwrap_or_else(|| "?".into()),
                );
            }
        }
    }
    Ok(())
}

fn amount_u128(s: &str, decimals: u8) -> Result<u128, VaultError> {
    let v = parse_amount(s, decimals)?;
    u128::try_from(v).map_err(|_| VaultError::InvalidAmount(s.to_string()))
}
