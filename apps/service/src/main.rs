mod dashboard;

use database::Db;
use topcoat::context::{Cx, context};

#[tokio::main]
async fn main() {
    let db = database::connect(&required("DATABASE_URL"))
        .await
        .expect("cannot connect to DATABASE_URL");
    topcoat::start(dashboard::router().with(db).build())
        .await
        .unwrap();
}

pub fn db(cx: &Cx) -> Db {
    context::<Db>(cx).clone()
}

fn required(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"))
}
