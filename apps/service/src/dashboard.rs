use topcoat::{
    Result,
    asset::{AssetBundle, RouterBuilderAssetExt},
    context::Cx,
    router::{Router, RouterBuilder, RouterBuilderDiscoverExt, Slot, layout, page, route},
    tailwind,
    view::{View, view},
};

pub fn router() -> RouterBuilder {
    Router::builder()
        .discover()
        .assets(AssetBundle::load().unwrap())
}

#[layout("/")]
async fn shell(cx: &Cx, slot: Slot<'_>) -> Result<impl View> {
    Ok(view! {
        <!DOCTYPE html>
        <html lang="en">
            <head>
                <meta charset="utf-8">
                <meta name="viewport" content="width=device-width, initial-scale=1">
                <title>"Chaudiere"</title>
                <link rel="stylesheet" href=(tailwind::stylesheet!())>
                topcoat::dev::script()
            </head>
            <body class="bg-stone-50 text-stone-900">
                <nav class="border-b border-stone-200 bg-white">
                    <div class="mx-auto flex max-w-4xl gap-6 px-6 py-3 text-sm">
                        <a href="/" class="font-semibold">"Chaudiere"</a>
                        <a href="/issues">"Issues"</a>
                        <a href="/deliveries">"Deliveries"</a>
                        <a href="/workers">"Workers"</a>
                        <a href="/metrics">"Metrics"</a>
                        <a href="/repos">"Repos"</a>
                    </div>
                </nav>
                (slot)
            </body>
        </html>
    })
}

#[page("/")]
async fn home(cx: &Cx) -> Result<impl View> {
    Ok(view! {
        <main class="mx-auto max-w-4xl px-6 py-10">
            <h1 class="text-2xl font-semibold">"Chaudiere"</h1>
            <p class="mt-2 text-stone-600">
                "Agents at work on issues and pull requests."
            </p>
        </main>
    })
}

#[route(GET "/health")]
async fn health(cx: &Cx) -> Result<&'static str> {
    database::ping(&crate::db(cx)).await?;
    Ok("ok")
}
