use jiff::Timestamp;

#[derive(Debug, toasty::Model)]
pub struct Step {
    #[key]
    #[auto]
    pub id: i64,

    #[index]
    pub thread_id: i64,

    pub agent: String,

    pub outcome: Option<String>,

    pub summary: Option<String>,

    pub started_at: Timestamp,

    pub finished_at: Option<Timestamp>,
}
