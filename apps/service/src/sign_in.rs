mod github;

use anyhow::Context;
use codehost::{CodeHost, Repo};
use jiff::Timestamp;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha512};
use topcoat::{
    Result,
    asset::asset,
    context::{Cx, context, try_context},
    cookie::{Cookie, Cookies, Key, SameSite, private_cookies, time::Duration},
    router::{
        Body, LayerFn, LayerFuture, Next, RouterBuilder,
        error::{RouterErrorExt, SeeOther, see_other, service_unavailable, unauthorized},
        page, parse_query_params, path_param_segment,
        request::{headers, method, uri},
        route,
    },
    view::{View, view},
};

pub use github::GitHub;

const SESSION: &str = "session";
const SESSION_SECONDS: i64 = 14 * 24 * 60 * 60;
const ACCESS_SECONDS: i64 = 60 * 60;
const ATTEMPT: &str = "sign-in";
const ATTEMPT_SECONDS: i64 = 10 * 60;
const ASSETS: &str = "/_topcoat/assets";
const REFUSED: &str = "You need write access to a repo where the bot is installed.";
const GITHUB_MARK: &str = "M12 2C6.477 2 2 6.484 2 12.017c0 4.425 2.865 8.18 6.839 9.504.5.092.682-.217.682-.483 0-.237-.008-.868-.013-1.703-2.782.605-3.369-1.343-3.369-1.343-.454-1.158-1.11-1.466-1.11-1.466-.908-.62.069-.608.069-.608 1.003.07 1.53 1.032 1.53 1.032.892 1.53 2.341 1.088 2.91.832.092-.647.35-1.088.636-1.338-2.22-.253-4.555-1.113-4.555-4.951 0-1.093.39-1.988 1.029-2.688-.103-.253-.446-1.272.098-2.65 0 0 .84-.27 2.75 1.026A9.564 9.564 0 0112 6.844c.85.004 1.705.115 2.504.337 1.909-1.296 2.747-1.027 2.747-1.027.546 1.379.202 2.398.1 2.651.64.7 1.028 1.595 1.028 2.688 0 3.848-2.339 4.695-4.566 4.943.359.309.678.92.678 1.855 0 1.338-.012 2.419-.012 2.747 0 .268.18.58.688.482A10.019 10.019 0 0022 12.017C22 6.484 17.522 2 12 2z";

pub struct Public;

pub struct Person {
    pub login: String,
    pub writes_to: Option<String>,
}

pub enum Provider {
    GitHub(GitHub),
    Fake,
}

impl Provider {
    fn id(&self) -> &'static str {
        match self {
            Provider::GitHub(_) => "github",
            Provider::Fake => "fake",
        }
    }

    fn name(&self) -> &'static str {
        match self {
            Provider::GitHub(_) => "GitHub",
            Provider::Fake => "the fake provider",
        }
    }

    fn authorize_url(&self, callback: &str, state: &str) -> String {
        match self {
            Provider::GitHub(github) => github.authorize_url(callback, state),
            Provider::Fake => format!("/_fake/sign-in?state={state}"),
        }
    }

    async fn identify(&self, callback: &str, code: &str) -> anyhow::Result<Person> {
        match self {
            Provider::GitHub(github) => github.identify(callback, code).await,
            Provider::Fake => Ok(Person {
                login: code.to_owned(),
                writes_to: (code == "writer").then(|| "acme/app".to_owned()),
            }),
        }
    }

    async fn still_writes(&self, host: &CodeHost, session: &Session) -> anyhow::Result<bool> {
        match self {
            Provider::GitHub(_) => {
                let (owner, name) = session.repo.split_once('/').context("not a repo")?;
                let repo = Repo {
                    owner: owner.to_owned(),
                    name: name.to_owned(),
                };
                host.can_write(&repo, &session.login).await
            }
            Provider::Fake => Ok(session.login == "writer"),
        }
    }
}

pub struct SignIn {
    providers: Vec<Provider>,
    session_secret: String,
    dashboard_url: String,
}

impl SignIn {
    pub fn new(providers: Vec<Provider>, session_secret: String, dashboard_url: &str) -> Self {
        Self {
            providers,
            session_secret,
            dashboard_url: dashboard_url.trim_end_matches('/').to_owned(),
        }
    }

    fn key(&self) -> Key {
        let mut hash = Sha512::new();
        hash.update("chaudiere sessions");
        hash.update(&self.session_secret);
        Key::from(&hash.finalize())
    }

    fn start_url(&self, provider: &Provider) -> String {
        format!("{}/sign-in/{}", self.dashboard_url, provider.id())
    }

    fn callback_url(&self, provider: &Provider) -> String {
        format!("{}/callback", self.start_url(provider))
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Session {
    pub login: String,
    provider: String,
    repo: String,
    access_until: i64,
    until: i64,
}

impl Session {
    fn remaining(&self) -> i64 {
        self.access_until.min(self.until) - Timestamp::now().as_second()
    }

    async fn renewed(self, cx: &Cx) -> anyhow::Result<Option<Session>> {
        let now = Timestamp::now().as_second();
        let provider = context::<SignIn>(cx)
            .providers
            .iter()
            .find(|provider| provider.id() == self.provider);
        let Some(provider) = provider.filter(|_| self.until > now) else {
            return Ok(None);
        };
        let writes = provider.still_writes(&crate::code_host(cx), &self).await?;
        Ok(writes.then_some(Session {
            access_until: now + ACCESS_SECONDS,
            ..self
        }))
    }

    pub async fn ended(mut self, cx: Cx) {
        loop {
            let seconds = self.remaining().try_into().unwrap_or(0);
            tokio::time::sleep(std::time::Duration::from_secs(seconds)).await;
            match self.renewed(&cx).await {
                Ok(Some(session)) => self = session,
                _ => return,
            }
        }
    }
}

async fn current_session(cx: &Cx) -> Result<Option<Session>> {
    let Some(session) = read::<Session>(cx, SESSION) else {
        return Ok(None);
    };
    if session.remaining() > 0 {
        return Ok(Some(session));
    }
    let login = session.login.clone();
    let renewed = session.renewed(cx).await.map_err(|error| {
        eprintln!("could not check that {login} can still write: {error:#}");
        service_unavailable(30)
    })?;
    match &renewed {
        Some(session) => {
            let left = session.until - Timestamp::now().as_second();
            write(cx, SESSION, session, left)?;
        }
        None => forget(cx, SESSION),
    }
    Ok(renewed)
}

#[derive(Serialize, Deserialize)]
struct Attempt {
    state: String,
    back: String,
}

pub trait RouterBuilderSignInExt {
    fn sign_in(self, sign_in: SignIn) -> Self;
}

impl RouterBuilderSignInExt for RouterBuilder {
    fn sign_in(self, sign_in: SignIn) -> Self {
        self.with(sign_in.key())
            .with(sign_in)
            .layer(LayerFn::new(Some(ASSETS), pass).with(Public))
            .layer(LayerFn::new(Some("/"), guard))
            .layer(topcoat::cookie::CookieLayer::new())
    }
}

fn pass<'a>(cx: &'a Cx, body: Body, next: Next<'a>) -> LayerFuture<'a> {
    next.run(cx, body)
}

fn guard<'a>(cx: &'a Cx, body: Body, next: Next<'a>) -> LayerFuture<'a> {
    Box::pin(async move {
        if try_context::<Public>(cx).is_some() {
            return next.run(cx, body).await;
        }
        match current_session(cx).await? {
            Some(session) => next.run(&cx.with(session), body).await,
            None if wants_a_page(cx) => Err(see_other(sign_in_path(cx)).into()),
            None => Err(unauthorized().into()),
        }
    })
}

fn wants_a_page(cx: &Cx) -> bool {
    headers(cx)
        .get("accept")
        .and_then(|accept| accept.to_str().ok())
        .is_some_and(|accept| accept.starts_with("text/html"))
}

fn sign_in_path(cx: &Cx) -> String {
    let back = uri(cx).path_and_query().map(|path| path.as_str());
    match back {
        Some(back) if method(cx) == "GET" && back != "/" => with_back("/sign-in", back),
        _ => "/sign-in".to_owned(),
    }
}

fn with_back(url: &str, back: &str) -> String {
    let query = reqwest::Url::parse_with_params("http://localhost", [("back", back)]);
    let query = query.expect("a query is always valid");
    format!("{url}?{}", query.query().unwrap_or_default())
}

fn own_path(back: Option<String>) -> String {
    back.filter(|back| {
        back.starts_with('/')
            && !back.starts_with("//")
            && !back.contains(|c: char| c == '\\' || c.is_control())
    })
    .unwrap_or_else(|| "/".to_owned())
}

fn jar(cx: &Cx) -> impl Cookies + '_ {
    let secure = context::<SignIn>(cx).dashboard_url.starts_with("https://");
    private_cookies(cx)
        .override_path("/")
        .override_http_only(true)
        .override_same_site(SameSite::Lax)
        .override_secure(secure)
}

fn read<T: DeserializeOwned>(cx: &Cx, name: &str) -> Option<T> {
    serde_json::from_str(jar(cx).get(name)?.value()).ok()
}

fn write(cx: &Cx, name: &'static str, value: &impl Serialize, seconds: i64) -> Result<()> {
    let mut cookie = Cookie::new(name, serde_json::to_string(value)?);
    cookie.set_max_age(Duration::seconds(seconds));
    jar(cx).add(cookie);
    Ok(())
}

fn forget(cx: &Cx, name: &'static str) {
    let mut cookie = Cookie::from(name);
    cookie.set_path("/");
    jar(cx).remove(cookie);
}

fn chosen(cx: &Cx) -> Result<(&SignIn, &Provider)> {
    let sign_in = context::<SignIn>(cx);
    let id = path_param_segment(cx, "provider");
    let provider = sign_in
        .providers
        .iter()
        .find(|provider| provider.id() == id)
        .ok_or_not_found()?;
    Ok((sign_in, provider))
}

#[derive(Default, Deserialize)]
struct Asked {
    back: Option<String>,
    problem: Option<String>,
}

#[page("/sign-in", with(Public))]
async fn choose(cx: &Cx) -> Result<impl View> {
    let asked: Asked = parse_query_params(cx).unwrap_or_default();
    let problem = match asked.problem.as_deref() {
        Some("refused") => Some(REFUSED),
        Some(_) => Some("Signing in did not work. Try again."),
        None => None,
    };
    let back = own_path(asked.back);
    let sign_in = context::<SignIn>(cx);
    let choices: Vec<(String, &str, bool)> = sign_in
        .providers
        .iter()
        .map(|provider| {
            (
                with_back(&sign_in.start_url(provider), &back),
                provider.name(),
                matches!(provider, Provider::GitHub(_)),
            )
        })
        .collect();
    Ok(view! {
        <main
            class="mx-auto flex min-h-screen max-w-[25rem] flex-col justify-center px-5 py-12"
        >
            <img src=(asset!("src/logo.svg")) alt="" class="h-11 self-start">
            <h1 class="mt-6 text-[1.75rem] leading-9 font-semibold tracking-tight">
                "Sign in to Chaudiere"
            </h1>
            <p class="mt-2.5 text-[#6b7280]">
                "Coding agents that take GitHub issues to reviewed pull requests."
            </p>
            if let Some(problem) = problem {
                <p
                    role="alert"
                    class="mt-6 rounded-lg bg-[#fef2f2] px-3.5 py-2.5 text-[#b60205]"
                >
                    (problem)
                </p>
            }
            <div class="mt-7 flex flex-col gap-3">
                for (href, name, github) in choices {
                    <a
                        href=(href)
                        class="flex h-11 items-center justify-center gap-2.5 rounded-lg bg-[#0066ff] px-4 font-semibold text-white hover:bg-[#0052cc] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[#0066ff]"
                    >
                        if github {
                            <svg
                                viewBox="0 0 24 24"
                                fill="currentColor"
                                aria-hidden="true"
                                class="size-[1.125rem]"
                            >
                                <path fill-rule="evenodd" d=(GITHUB_MARK)></path>
                            </svg>
                        }
                        (format!("Sign in with {name}"))
                    </a>
                }
            </div>
            if problem != Some(REFUSED) {
                <p class="mt-4 text-[0.8125rem] text-[#6b7280]">(REFUSED)</p>
            }
        </main>
    })
}

#[route(GET "/sign-in/{provider}", with(Public))]
async fn start(cx: &Cx) -> Result<SeeOther> {
    let (sign_in, provider) = chosen(cx)?;
    let asked: Asked = parse_query_params(cx).unwrap_or_default();
    let attempt = Attempt {
        state: crate::agents::token(),
        back: own_path(asked.back),
    };
    write(cx, ATTEMPT, &attempt, ATTEMPT_SECONDS)?;
    let callback = sign_in.callback_url(provider);
    Ok(see_other(provider.authorize_url(&callback, &attempt.state)))
}

#[derive(Default, Deserialize)]
struct Answer {
    code: Option<String>,
    state: Option<String>,
}

#[route(GET "/sign-in/{provider}/callback", with(Public))]
async fn finish(cx: &Cx) -> Result<SeeOther> {
    let (sign_in, provider) = chosen(cx)?;
    let answer: Answer = parse_query_params(cx).unwrap_or_default();
    let attempt = read::<Attempt>(cx, ATTEMPT);
    forget(cx, ATTEMPT);
    let (Some(attempt), Some(code)) = (attempt, answer.code) else {
        return Ok(see_other("/sign-in?problem=failed"));
    };
    if answer.state.as_ref() != Some(&attempt.state) {
        return Ok(see_other("/sign-in?problem=failed"));
    }
    let person = match provider
        .identify(&sign_in.callback_url(provider), &code)
        .await
    {
        Ok(person) => person,
        Err(error) => {
            eprintln!("could not sign in with {}: {error:#}", provider.name());
            return Ok(see_other("/sign-in?problem=failed"));
        }
    };
    let Some(repo) = person.writes_to else {
        return Ok(see_other("/sign-in?problem=refused"));
    };
    let now = Timestamp::now().as_second();
    let session = Session {
        login: person.login,
        provider: provider.id().to_owned(),
        repo,
        access_until: now + ACCESS_SECONDS,
        until: now + SESSION_SECONDS,
    };
    write(cx, SESSION, &session, SESSION_SECONDS)?;
    Ok(see_other(&attempt.back))
}

#[route(POST "/sign-out", with(Public))]
async fn sign_out(cx: &Cx) -> Result<SeeOther> {
    forget(cx, SESSION);
    Ok(see_other("/sign-in"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_paths_of_this_site_are_returned_to() {
        let own = |back: &str| own_path(Some(back.to_owned()));
        assert_eq!(own("/threads/1?a=b"), "/threads/1?a=b");
        for foreign in [
            "https://evil.example",
            "//evil.example",
            "/\\evil.example",
            "/\t/evil.example",
            "",
        ] {
            assert_eq!(own(foreign), "/", "{foreign:?}");
        }
        assert_eq!(own_path(None), "/");
    }
}
