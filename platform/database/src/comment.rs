use jiff::Timestamp;

#[derive(Debug, toasty::Model)]
pub struct Comment {
    #[key]
    pub id: String,

    #[index]
    pub issue_id: String,

    pub author: String,

    pub body: String,

    pub url: String,

    pub writer: Option<bool>,

    pub created_at: Timestamp,

    pub stored_at: Timestamp,
}
