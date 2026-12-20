use jiff::Timestamp;

#[derive(Debug, toasty::Model)]
pub struct Comment {
    #[key]
    pub id: String,

    #[index]
    pub thread_id: String,

    pub author: String,

    pub body: String,

    pub url: String,

    pub screened: bool,

    pub created_at: Timestamp,
}
