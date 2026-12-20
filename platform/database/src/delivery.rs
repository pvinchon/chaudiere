use jiff::Timestamp;

#[derive(Debug, toasty::Model)]
#[table = "deliveries"]
pub struct Delivery {
    #[key]
    pub delivery_id: String,

    pub kind: String,

    pub received_at: Timestamp,
}
