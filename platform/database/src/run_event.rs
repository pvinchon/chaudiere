use jiff::Timestamp;

#[derive(Debug, toasty::Model)]
#[table = "run_events"]
pub struct RunEvent {
    #[key]
    #[auto]
    pub id: i64,

    #[index]
    pub step_id: i64,

    pub at: Timestamp,

    pub kind: String,

    pub name: Option<String>,

    pub body: String,
}
