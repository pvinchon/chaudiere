use jiff::Timestamp;

#[derive(Debug, toasty::Model)]
pub struct Session {
    #[key]
    pub id: String,

    pub session_id: String,

    pub path: String,

    pub transcript: String,

    pub updated_at: Timestamp,
}
