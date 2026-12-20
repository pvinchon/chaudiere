use jiff::Timestamp;

#[derive(Debug, toasty::Model)]
pub struct Instance {
    #[key]
    pub id: String,

    pub workers: i64,

    pub seen_at: Timestamp,
}
