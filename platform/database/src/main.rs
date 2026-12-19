use anyhow::Context;
use toasty_cli::{Config, MigrationConfig, ToastyCli};

const MIGRATIONS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/toasty");

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let url = std::env::var("DATABASE_URL").context("DATABASE_URL is not set")?;
    let db = database::connect(&url).await?;
    let config = Config::new().migration(MigrationConfig::new().path(MIGRATIONS));
    ToastyCli::with_config(db, config).parse_and_run().await
}
