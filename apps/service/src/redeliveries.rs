use std::{collections::HashMap, time::Duration};

use codehost::{Attempt, CodeHost};
use jiff::Timestamp;

const OVERLAP: Duration = Duration::from_secs(60);

#[derive(Default)]
pub struct Redeliveries {
    read_until: Option<Timestamp>,
    failed: HashMap<String, Attempt>,
}

impl Redeliveries {
    fn read(&mut self, mut attempts: Vec<Attempt>) {
        attempts.sort_by_key(|attempt| (attempt.at, attempt.id));
        for attempt in attempts {
            if attempt.arrived() {
                self.failed.remove(&attempt.delivery);
            } else if let Some(first) = self.failed.get_mut(&attempt.delivery) {
                first.status = attempt.status;
            } else if !attempt.redelivery {
                self.failed.insert(attempt.delivery.clone(), attempt);
            }
        }
    }

    pub async fn ask(&mut self, code_host: &CodeHost, reach: Duration) -> anyhow::Result<()> {
        let now = Timestamp::now();
        let oldest = now - reach;
        let starting = self.read_until.is_none();
        let since = self.read_until.map_or(oldest, |until| until - OVERLAP);
        self.read(code_host.attempts(since).await?);
        self.read_until = Some(now);
        self.failed.retain(|_, attempt| attempt.at >= oldest);
        let mut due: Vec<&Attempt> = self
            .failed
            .values()
            .filter(|attempt| starting || !attempt.refused())
            .collect();
        due.sort_by_key(|attempt| (attempt.at, attempt.id));
        for Attempt { id, delivery, .. } in due {
            if let Err(error) = code_host.redeliver(*id).await {
                eprintln!("could not ask for webhook {delivery} again: {error:#}");
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attempt(id: u64, delivery: &str, status: u16, redelivery: bool) -> Attempt {
        Attempt {
            id,
            delivery: delivery.to_owned(),
            at: Timestamp::from_second(id as i64).unwrap(),
            status,
            redelivery,
        }
    }

    #[test]
    fn a_delivery_stays_failed_until_one_of_its_attempts_arrives() {
        let mut redeliveries = Redeliveries::default();
        redeliveries.read(vec![
            attempt(3, "a", 401, true),
            attempt(2, "b", 200, false),
            attempt(1, "a", 502, false),
        ]);
        let failed = &redeliveries.failed["a"];
        assert_eq!((failed.id, failed.refused()), (1, true));
        assert_eq!(redeliveries.failed.len(), 1);
        redeliveries.read(vec![attempt(4, "a", 200, true)]);
        assert!(redeliveries.failed.is_empty());
    }

    #[test]
    fn a_failed_redelivery_of_a_forgotten_delivery_is_not_asked_for_again() {
        let mut redeliveries = Redeliveries::default();
        redeliveries.read(vec![attempt(9, "a", 502, true)]);
        assert!(redeliveries.failed.is_empty());
    }
}
