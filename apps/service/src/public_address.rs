use std::time::Duration;

use anyhow::Context;
use database::Repo;

use crate::agents::Agents;

const CHECK: Duration = Duration::from_secs(5);

impl Agents {
    pub async fn keep_webhook_pointed(self, tunnel: Option<String>) {
        let mut pointed = String::new();
        loop {
            let address = match &tunnel {
                Some(tunnel) => tunnel_address(tunnel).await.unwrap_or_default(),
                None if self.dashboard_url.starts_with("https://") => {
                    self.dashboard_url.trim_end_matches('/').to_owned()
                }
                None => return,
            };
            if !address.is_empty() && address != pointed {
                match self.point_webhook_at(&address).await {
                    Ok(()) => {
                        eprintln!("webhooks arrive at {address}");
                        pointed = address;
                    }
                    Err(error) => eprintln!("could not point the webhook at {address}: {error:#}"),
                }
            }
            if tunnel.is_none() && !pointed.is_empty() {
                return;
            }
            tokio::time::sleep(CHECK).await;
        }
    }

    async fn point_webhook_at(&self, address: &str) -> anyhow::Result<()> {
        self.code_host
            .point_webhook_at(&format!("{address}/webhooks/github"))
            .await?;
        let mut db = self.db.clone();
        Repo::all().update().catch_up(true).exec(&mut db).await?;
        self.pool.sync.notify_one();
        Ok(())
    }
}

async fn tunnel_address(tunnel: &str) -> anyhow::Result<String> {
    reqwest::get(format!("{tunnel}/ready"))
        .await?
        .error_for_status()?;
    let answer: serde_json::Value = reqwest::get(format!("{tunnel}/quicktunnel"))
        .await?
        .json()
        .await?;
    let host = answer["hostname"]
        .as_str()
        .filter(|host| !host.is_empty())
        .context("the tunnel has no address yet")?;
    Ok(format!("https://{host}"))
}
