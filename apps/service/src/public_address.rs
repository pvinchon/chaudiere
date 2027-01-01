use std::time::Duration;

use anyhow::Context;
use tokio::time::Instant;

use crate::{agents::Agents, redeliveries::Redeliveries};

const CHECK: Duration = Duration::from_secs(5);

impl Agents {
    pub async fn keep_webhook_pointed(self, tunnel: Option<String>) {
        let mut pointed = String::new();
        let mut redeliveries = Redeliveries::default();
        let mut ask_at = Instant::now();
        loop {
            let address = match &tunnel {
                Some(tunnel) => tunnel_address(tunnel).await.unwrap_or_default(),
                None if self.dashboard_url.starts_with("https://") => {
                    self.dashboard_url.trim_end_matches('/').to_owned()
                }
                None => return,
            };
            if !address.is_empty() && address != pointed {
                let url = format!("{address}/webhooks/github");
                match self.code_host.point_webhook_at(&url).await {
                    Ok(()) => {
                        eprintln!("webhooks arrive at {address}");
                        pointed.clone_from(&address);
                        ask_at = Instant::now();
                    }
                    Err(error) => eprintln!("could not point the webhook at {address}: {error:#}"),
                }
            }
            if !address.is_empty() && address == pointed && Instant::now() >= ask_at {
                if let Err(error) = redeliveries.ask(&self.code_host, self.pool.reach).await {
                    eprintln!("could not look for failed webhooks: {error:#}");
                }
                ask_at = Instant::now() + self.pool.redeliver;
            }
            tokio::time::sleep(CHECK.min(self.pool.redeliver)).await;
        }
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
