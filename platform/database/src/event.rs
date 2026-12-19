use jiff::Timestamp;

#[derive(Debug, toasty::Model)]
pub struct Event {
    #[key]
    pub delivery_id: String,

    pub kind: String,

    pub received_at: Timestamp,
}
