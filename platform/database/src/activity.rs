use jiff::Timestamp;

#[derive(Debug, toasty::Model)]
#[table = "activities"]
pub struct Activity {
    #[key]
    #[auto]
    pub id: i64,

    #[index]
    pub thread_id: i64,

    pub at: Timestamp,

    pub who: String,

    pub what: String,

    pub detail: Option<String>,
}
