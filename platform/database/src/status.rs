#[derive(Debug, toasty::Model)]
#[table = "statuses"]
pub struct Status {
    #[key]
    pub issue_id: String,

    pub comment_id: String,

    pub body: String,
}
