#[derive(Debug, toasty::Model)]
#[table = "labels"]
pub struct Labels {
    #[key]
    pub issue_id: String,

    pub names: String,
}
