use jiff::Timestamp;

#[derive(Debug, toasty::Model)]
pub struct Repo {
    #[key]
    pub name: String,

    pub synced_from: Option<Timestamp>,

    pub synced_at: Option<Timestamp>,

    pub catch_up: bool,

    pub resync: bool,

    pub error: Option<String>,

    pub lease_owner: Option<String>,

    pub lease_until: Option<Timestamp>,
}

impl Repo {
    pub fn is_due(&self) -> bool {
        self.synced_from.is_none() || self.catch_up || self.resync
    }

    pub fn is_syncing(&self, now: Timestamp) -> bool {
        self.lease_owner.is_some() && self.lease_until.is_some_and(|until| until >= now)
    }
}
