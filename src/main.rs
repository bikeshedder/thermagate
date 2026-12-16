use std::process::ExitCode;

use clap::{Parser, Subcommand};
use thermagate::{
    catalog::Catalog,
    commands::{can_monitor, default_config, gateway, migrate_hass, set_param},
    config::Config,
};
use tracing_subscriber::FmtSubscriber;

#[derive(Debug, Parser)]
#[command(name = "thermagate")]
#[command(author, version, about, long_about = None)]
struct Cli {
    #[clap(default_value = "config.toml")]
    config_file: String,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    CanMonitor,
    #[clap(about = "Print default configuration")]
    DefaultConfig,
    CheckConfig,
    Gateway,
    #[clap(about = "Remove the Home Assistant entities of thermagate 0.2, keeping their history")]
    MigrateHass(migrate_hass::Args),
    SetParam(set_param::Args),
}

#[tokio::main]
pub async fn main() -> ExitCode {
    match run(Cli::parse()).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::FAILURE
        }
    }
}

async fn run(args: Cli) -> Result<(), Box<dyn std::error::Error>> {
    if matches!(args.command, Command::DefaultConfig) {
        return default_config::cmd();
    }

    let config = Config::load(&args.config_file)?;

    let subscriber = FmtSubscriber::builder()
        .with_max_level(config.log.level)
        .finish();

    tracing::subscriber::set_global_default(subscriber).expect("setting default subscriber failed");

    let catalog = Catalog::load()?;

    config.check_params(&catalog)?;

    match args.command {
        Command::CanMonitor => can_monitor::cmd(config, catalog).await,
        Command::DefaultConfig => unreachable!(),
        Command::CheckConfig => Ok(()),
        Command::Gateway => gateway::cmd(config, catalog).await,
        Command::MigrateHass(args) => migrate_hass::cmd(config, catalog, args).await,
        Command::SetParam(args) => set_param::cmd(config, catalog, args).await,
    }
}
