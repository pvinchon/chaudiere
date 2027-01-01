use anyhow::Context;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use database::{Issue, IssueKind, Step, Thread, ThreadState};
use jiff::Timestamp;
use serde::Deserialize;

use super::{
    Agents, Built, CI_FIXER, DESCRIBER, Decision, IMPLEMENTATION_REVIEWER, IMPLEMENTER, MERGE,
    PLANNER, REBASER, TEST_REVIEWER, TESTER, Work, plan_of, repo_of, retry::Ending, run,
};

const DIFF_LIMIT: usize = 60_000;

struct Checkout {
    work: PathBuf,
    url: String,
    base: String,
    branch: String,
    missing: Vec<codehost::Check>,
    finished: bool,
}

#[derive(Deserialize)]
struct Described {
    description: String,
}

#[derive(Deserialize)]
struct Review {
    approved: bool,
    #[serde(default)]
    reasons: String,
}

fn reviewer_of(builder: &str) -> &'static str {
    if builder == TESTER {
        TEST_REVIEWER
    } else {
        IMPLEMENTATION_REVIEWER
    }
}

fn builder_of(reviewer: &str) -> &'static str {
    if reviewer == TEST_REVIEWER {
        TESTER
    } else {
        IMPLEMENTER
    }
}

fn title_of(agent: &str) -> &'static str {
    match agent {
        TESTER => "Tests",
        IMPLEMENTER => "Implementation",
        TEST_REVIEWER => "Test review",
        CI_FIXER => "CI fix",
        DESCRIBER => "Description",
        _ => "Implementation review",
    }
}

impl Agents {
    pub(super) fn place(&self, issue: &str) -> PathBuf {
        self.data
            .join(issue.replace(|c: char| !c.is_ascii_alphanumeric(), "-"))
    }

    pub(super) async fn git(&self, dir: &Path, args: &[&str]) -> anyhow::Result<String> {
        let name = format!("user.name={}", self.bot_login());
        let email = format!("user.email={}@users.noreply.github.com", self.bot_login());
        run(dir, "git", &[&["-c", &name, "-c", &email], args].concat()).await
    }

    async fn toolchain(&self, work: &Path) -> anyhow::Result<String> {
        let path = std::env::var("PATH").unwrap_or_default();
        if !codehost::MISE_CONFIGS
            .iter()
            .any(|config| work.join(config).exists())
        {
            return Ok(path);
        }
        run(work, "mise", &["trust", "--quiet"]).await?;
        run(work, "mise", &["install", "--quiet"]).await?;
        let env: HashMap<String, String> =
            serde_json::from_str(&run(work, "mise", &["env", "--json"]).await?)?;
        Ok(match env.get("PATH") {
            Some(tools) => format!("{tools}:{path}"),
            None => path,
        })
    }

    async fn fetch(&self, context: &Work<'_>) -> anyhow::Result<(PathBuf, String)> {
        let work = self.place(&context.issue.id).join("work");
        let token = self.code_host.repo_token(&context.repo).await?;
        let url = self.code_host.clone_url(&context.repo, Some(&token)).await;
        let plain = self.code_host.clone_url(&context.repo, None).await;
        if !work.join(".git").exists() {
            std::fs::create_dir_all(&work)?;
            self.git(&work, &["init", "-q"]).await?;
            self.git(&work, &["remote", "add", "origin", &plain])
                .await?;
        }
        self.git(&work, &["remote", "set-url", "origin", &plain])
            .await?;
        self.git(
            &work,
            &["fetch", "-q", &url, "+refs/heads/*:refs/remotes/origin/*"],
        )
        .await?;
        Ok((work, url))
    }

    pub(super) async fn show_code(&self, context: &Work<'_>) -> anyhow::Result<()> {
        let (work, _) = self.fetch(context).await?;
        let base = self.code_host.default_branch(&context.repo).await?;
        for branch in context.thread.branch.iter().chain([&base]) {
            let remote = format!("refs/remotes/origin/{branch}");
            if self.verify(&work, &remote).await {
                self.git(&work, &["checkout", "-q", "--force", "--detach", &remote])
                    .await?;
                self.git(&work, &["clean", "-q", "-fd"]).await?;
                break;
            }
        }
        Ok(())
    }

    async fn finished_work(&self, context: &Work<'_>, work: &Path, remote: &str) -> Option<String> {
        let (before, head) = {
            let kept = context.keeper.kept();
            (kept.before.clone()?, kept.head.clone()?)
        };
        if !self.verify(work, &format!("{head}^{{commit}}")).await {
            return None;
        }
        match self
            .git(work, &["rev-parse", "-q", "--verify", remote])
            .await
        {
            Ok(now) if now != before => self.ancestor(work, &head, &now).await.then_some(now),
            _ => Some(head),
        }
    }

    fn keep_work(&self, context: &Work<'_>, before: &str, head: String) {
        let mut kept = context.keeper.kept();
        kept.before = Some(before.to_owned());
        kept.head = Some(head);
    }

    async fn checkout(&self, context: &Work<'_>) -> anyhow::Result<Checkout> {
        let (work, url) = self.fetch(context).await?;
        let base = self.code_host.default_branch(&context.repo).await?;
        let branch = context
            .thread
            .branch
            .clone()
            .unwrap_or_else(|| match context.thread.part {
                0 => format!("chaudiere/{}", context.issue.number),
                part => format!("chaudiere/{}-{}", context.issue.number, part + 1),
            });
        self.git(&work, &["config", "user.name", &self.bot_login()])
            .await?;
        self.git(
            &work,
            &[
                "config",
                "user.email",
                &format!("{}@users.noreply.github.com", self.bot_login()),
            ],
        )
        .await?;
        let local = format!("refs/heads/{branch}");
        let remote = format!("refs/remotes/origin/{branch}");
        let done = self.finished_work(context, &work, &remote).await;
        let finished = done.is_some();
        let commits = matches!(
            context.thread.stage.as_str(),
            TESTER | IMPLEMENTER | CI_FIXER | REBASER
        );
        if commits && !finished {
            let mut kept = context.keeper.kept();
            kept.lost = kept.answer.take().is_some();
        }
        let start = if let Some(done) = done {
            done
        } else if self.verify(&work, &remote).await {
            format!("origin/{branch}")
        } else if self.verify(&work, &local).await {
            branch.clone()
        } else {
            format!("origin/{base}")
        };
        self.git(&work, &["checkout", "-q", "-B", &branch, &start])
            .await?;
        let files: Vec<String> = self
            .git(&work, &["ls-files"])
            .await?
            .lines()
            .map(str::to_owned)
            .collect();
        let missing = codehost::checks(&files)
            .into_iter()
            .filter(|check| !check.present)
            .collect();
        Ok(Checkout {
            work,
            url,
            base,
            branch,
            missing,
            finished,
        })
    }

    async fn ready_to_merge(
        &self,
        thread: i64,
        work: &Path,
    ) -> anyhow::Result<(ThreadState, &'static str)> {
        let head = self.git(work, &["rev-parse", "HEAD"]).await?;
        let mut db = self.db.clone();
        let thread = Thread::get_by_id(&mut db, thread).await?;
        let failed = thread.ci_passed == Some(false) && thread.ci_sha.as_deref() == Some(&head);
        Ok(if failed {
            (ThreadState::Queued, CI_FIXER)
        } else {
            (ThreadState::WaitingOnUser, MERGE)
        })
    }

    async fn verify(&self, work: &Path, reference: &str) -> bool {
        self.git(work, &["rev-parse", "-q", "--verify", reference])
            .await
            .is_ok()
    }

    async fn ancestor(&self, work: &Path, older: &str, newer: &str) -> bool {
        self.git(work, &["merge-base", "--is-ancestor", older, newer])
            .await
            .is_ok()
    }

    async fn test_files(&self, checkout: &Checkout) -> anyhow::Result<Vec<String>> {
        let range = format!("origin/{}..HEAD", checkout.base);
        Ok(self
            .git(
                &checkout.work,
                &[
                    "log",
                    "--name-only",
                    "--format=",
                    "--grep=^Add tests for",
                    &range,
                ],
            )
            .await?
            .lines()
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect())
    }

    async fn make(
        &self,
        context: &Work<'_>,
        checkout: &Checkout,
        agent: &str,
    ) -> anyhow::Result<Option<Built>> {
        let thread = context.thread;
        let work = &checkout.work;
        let before = self.git(work, &["rev-parse", "HEAD"]).await?;
        let tooled = Work {
            path: Some(self.toolchain(work).await?),
            ..context.clone()
        };
        let feedback = if agent == CI_FIXER {
            if thread.ci_passed != Some(false) || thread.ci_sha.as_deref() != Some(&before) {
                self.set(thread, ThreadState::WaitingOnUser, MERGE).await?;
                return Ok(None);
            }
            if thread.attempts >= self.retry_cap {
                self.escalate(context, CI_FIXER, thread.attempts, "CI still fails.")
                    .await?;
                return Ok(None);
            }
            let logs = self
                .code_host
                .ci_logs(&context.repo, &checkout.branch)
                .await?;
            Some(format!(
                "CI failed on this branch. The failing logs:\n\n```\n{logs}\n```"
            ))
        } else {
            thread
                .feedback
                .as_ref()
                .map(|feedback| format!("Reviewer feedback to address:\n{feedback}"))
        };
        let built: Built = self.converse(&tooled, agent, feedback).await?;
        if !built.done {
            self.blocked(context, &built.problem, &checkout.missing)
                .await?;
            return Ok(None);
        }
        self.git(work, &["add", "-A"]).await?;
        if agent == IMPLEMENTER {
            let tests = self.test_files(checkout).await?;
            let staged = self.git(work, &["diff", "--cached", "--name-only"]).await?;
            let touched: Vec<&str> = staged
                .lines()
                .filter(|path| tests.iter().any(|test| test == path))
                .collect();
            if !touched.is_empty() {
                self.git(work, &["reset", "-q", "--hard"]).await?;
                self.git(work, &["clean", "-q", "-fd"]).await?;
                let reason = format!(
                    "the implementer changed {}, which only the tester may change",
                    touched.join(", ")
                );
                self.progress(
                    context,
                    checkout,
                    &format!("**Implementation refused**: {reason}."),
                )
                .await?;
                self.reject(context, IMPLEMENTER, &reason).await?;
                return Ok(None);
            }
        }
        if !self.git(work, &["status", "--porcelain"]).await?.is_empty() {
            let message = match agent {
                TESTER => format!("Add tests for #{}", context.issue.number),
                CI_FIXER => format!("Fix CI for #{}", context.issue.number),
                _ => format!("Implement #{}", context.issue.number),
            };
            self.git(work, &["commit", "-q", "-m", &message]).await?;
        }
        let head = self.git(work, &["rev-parse", "HEAD"]).await?;
        if agent != IMPLEMENTER && head == before {
            let problem = format!("the {agent} finished without changing anything");
            self.blocked(context, &problem, &checkout.missing).await?;
            return Ok(None);
        }
        self.keep_work(context, &before, head);
        Ok(Some(built))
    }

    pub(super) async fn build(&self, context: &Work<'_>, agent: &str) -> anyhow::Result<()> {
        let thread = context.thread;
        let checkout = self.checkout(context).await?;
        let work = &checkout.work;
        let built: Built = if checkout.finished {
            self.converse(context, agent, None).await?
        } else {
            match self.make(context, &checkout, agent).await? {
                Some(built) => built,
                None => return Ok(()),
            }
        };
        self.git(work, &["push", "-q", &checkout.url, &checkout.branch])
            .await?;
        self.progress(
            context,
            &checkout,
            &format!("**{}**: {}", title_of(agent), built.summary),
        )
        .await?;
        let mut db = self.db.clone();
        let update = Thread::filter_by_id(thread.id)
            .update()
            .feedback(None)
            .updated_at(Timestamp::now());
        if agent == CI_FIXER {
            update.attempts(thread.attempts + 1).exec(&mut db).await?;
            let (state, stage) = self.ready_to_merge(thread.id, work).await?;
            self.set(thread, state, stage).await?;
        } else {
            update
                .state(ThreadState::Queued)
                .stage(reviewer_of(agent))
                .exec(&mut db)
                .await?;
        }
        Ok(())
    }

    async fn diff(&self, checkout: &Checkout) -> anyhow::Result<String> {
        let range = format!("origin/{}...HEAD", checkout.base);
        let mut diff = self.git(&checkout.work, &["diff", &range]).await?;
        if diff.len() > DIFF_LIMIT {
            let mut end = DIFF_LIMIT;
            while !diff.is_char_boundary(end) {
                end -= 1;
            }
            diff.truncate(end);
            diff.push_str("\n[diff truncated; inspect the branch for the rest]");
        }
        Ok(diff)
    }

    pub(super) async fn describe(&self, context: &Work<'_>) -> anyhow::Result<()> {
        let thread = context.thread;
        let pull = thread
            .pull
            .context("there is no pull request to describe")? as u64;
        let checkout = self.checkout(context).await?;
        let work = &checkout.work;
        let diff = self.diff(&checkout).await?;
        let mut db = self.db.clone();
        let mut steps = Step::filter_by_thread_id(thread.id).exec(&mut db).await?;
        steps.sort_by_key(|step| step.id);
        let done: Vec<String> = steps
            .into_iter()
            .filter_map(|step| step.summary)
            .map(|summary| format!("- {summary}"))
            .collect();
        let request = format!(
            "Describe pull request #{pull}, branch {} against {}. What each step did:\n\n{}\n\nThe diff:\n\n```diff\n{diff}\n```",
            checkout.branch,
            checkout.base,
            done.join("\n")
        );
        let tooled = Work {
            path: Some(self.toolchain(work).await?),
            ..context.clone()
        };
        let described: Described = self.converse(&tooled, DESCRIBER, Some(request)).await?;
        self.git(work, &["reset", "-q", "--hard"]).await?;
        self.git(work, &["clean", "-q", "-fd"]).await?;
        let own = context.issue.kind == IssueKind::Issue;
        let section = if own {
            format!(
                "Part of #{}.\n\n{}",
                context.issue.number, described.description
            )
        } else {
            described.description
        };
        self.code_host
            .describe_pull(&context.repo, pull, &section)
            .await?;
        if own {
            self.code_host.ready_pull(&context.repo, pull).await?;
        }
        self.progress(
            context,
            &checkout,
            &format!("**Description**: written on #{pull}."),
        )
        .await?;
        let (state, stage) = self.ready_to_merge(thread.id, work).await?;
        self.set(thread, state, stage).await
    }

    pub(super) async fn review(&self, context: &Work<'_>, agent: &str) -> anyhow::Result<()> {
        let checkout = self.checkout(context).await?;
        let work = &checkout.work;
        let diff = self.diff(&checkout).await?;
        let tooled = Work {
            path: Some(self.toolchain(work).await?),
            ..context.clone()
        };
        let request = format!(
            "Review the changes on branch {} against {}:\n\n```diff\n{diff}\n```",
            checkout.branch, checkout.base
        );
        let review: Review = self.converse(&tooled, agent, Some(request)).await?;
        self.git(work, &["reset", "-q", "--hard"]).await?;
        self.git(work, &["clean", "-q", "-fd"]).await?;
        let verdict = if review.approved {
            "approved"
        } else {
            "changes requested"
        };
        self.progress(
            context,
            &checkout,
            &format!("**{}**: {verdict}. {}", title_of(agent), review.reasons),
        )
        .await?;
        if !review.approved {
            return self
                .reject(context, builder_of(agent), &review.reasons)
                .await;
        }
        let (state, stage) = if agent == TEST_REVIEWER {
            (ThreadState::Queued, IMPLEMENTER)
        } else {
            (ThreadState::Queued, DESCRIBER)
        };
        let mut db = self.db.clone();
        Thread::filter_by_id(context.thread.id)
            .update()
            .state(state)
            .stage(stage)
            .attempts(0)
            .feedback(None)
            .updated_at(Timestamp::now())
            .exec(&mut db)
            .await?;
        Ok(())
    }

    async fn reject(&self, context: &Work<'_>, builder: &str, reasons: &str) -> anyhow::Result<()> {
        let attempts = context.thread.attempts + 1;
        let mut db = self.db.clone();
        let update = Thread::filter_by_id(context.thread.id)
            .update()
            .stage(builder)
            .feedback(Some(reasons.to_owned()))
            .updated_at(Timestamp::now());
        if attempts < self.retry_cap {
            update
                .state(ThreadState::Queued)
                .attempts(attempts)
                .exec(&mut db)
                .await?;
            return Ok(());
        }
        update.exec(&mut db).await?;
        let why = format!(
            "the {} work still is not accepted",
            title_of(builder).to_lowercase()
        );
        let why = format!(
            "{why}. The latest reasons:\n\n> {}",
            reasons.replace('\n', "\n> ")
        );
        self.escalate(context, builder, attempts, &why).await
    }

    pub(super) async fn plan_next(&self, context: &Work<'_>) -> anyhow::Result<()> {
        let thread = context.thread;
        let merged = format!(
            "The pull request for part {} was just merged.",
            thread.part + 1
        );
        let decision: Decision = self.converse(context, PLANNER, Some(merged)).await?;
        self.say(context, context.issue, &decision.comment).await?;
        let mut db = self.db.clone();
        if decision.done {
            let woken = self
                .woken_by_unread(&mut db, thread, ThreadState::Done, PLANNER)
                .await?;
            if woken.is_none() {
                self.tracker
                    .close(&repo_of(&context.issue.repo)?, context.issue.number as u64)
                    .await?;
            }
            return self.set(thread, ThreadState::Done, PLANNER).await;
        }
        let mut plan = plan_of(thread);
        if plan.is_empty() {
            plan.push(context.issue.title.clone());
        }
        let part = thread.part + 1;
        if plan.len() <= part as usize {
            plan.push(decision.next.unwrap_or(decision.comment));
        }
        Thread::filter_by_id(thread.id)
            .update()
            .plan(Some(serde_json::to_string(&plan)?))
            .part(part)
            .branch(None)
            .pull(None)
            .attempts(0)
            .feedback(None)
            .state(ThreadState::Queued)
            .stage(TESTER)
            .updated_at(Timestamp::now())
            .exec(&mut db)
            .await?;
        Ok(())
    }

    async fn resolve(
        &self,
        context: &Work<'_>,
        checkout: &Checkout,
        own: bool,
    ) -> anyhow::Result<Option<(Built, String)>> {
        let thread = context.thread;
        let work = &checkout.work;
        let base = format!("origin/{}", checkout.base);
        let pushed = self.git(work, &["rev-parse", "HEAD"]).await?;
        let clean = self
            .git(work, &["merge-tree", "--write-tree", &base, "HEAD"])
            .await
            .is_ok();
        if clean {
            let (state, stage) = self.ready_to_merge(thread.id, work).await?;
            self.set(thread, state, stage).await?;
            return Ok(None);
        }
        let command = if own {
            format!("git rebase {base}")
        } else {
            format!("git merge --no-edit {base}")
        };
        let request = format!(
            "The pull request no longer merges cleanly with {base}. Run `{command}` in the checkout, resolve every conflict keeping the intent of both sides, run the tests, and finish it. Do not push."
        );
        let tooled = Work {
            path: Some(self.toolchain(work).await?),
            ..context.clone()
        };
        let built: Built = self.converse(&tooled, REBASER, Some(request)).await?;
        let git_dir = work.join(".git");
        let unfinished = ["rebase-merge", "rebase-apply", "MERGE_HEAD"]
            .iter()
            .any(|marker| git_dir.join(marker).exists());
        let based = self.ancestor(work, &base, "HEAD").await;
        let kept = own || self.ancestor(work, &pushed, "HEAD").await;
        if !built.done || unfinished || !based || !kept {
            let problem = if built.done {
                "the rebaser left the branch in a state I cannot push safely".to_owned()
            } else {
                built.problem
            };
            self.git(work, &["rebase", "--abort"]).await.ok();
            self.git(work, &["merge", "--abort"]).await.ok();
            self.git(work, &["reset", "-q", "--hard", &pushed]).await?;
            self.blocked(context, &problem, &[]).await?;
            return Ok(None);
        }
        let head = self.git(work, &["rev-parse", "HEAD"]).await?;
        self.keep_work(context, &pushed, head);
        Ok(Some((built, pushed)))
    }

    pub(super) async fn rebase(&self, context: &Work<'_>) -> anyhow::Result<()> {
        let thread = context.thread;
        let checkout = self.checkout(context).await?;
        let work = &checkout.work;
        let own = context.issue.kind == IssueKind::Issue;
        let before = context.keeper.kept().before.clone();
        let (built, pushed): (Built, String) = match before.filter(|_| checkout.finished) {
            Some(before) => (self.converse(context, REBASER, None).await?, before),
            None => match self.resolve(context, &checkout, own).await? {
                Some(resolved) => resolved,
                None => return Ok(()),
            },
        };
        if own {
            let lease = format!("--force-with-lease={}:{pushed}", checkout.branch);
            self.git(
                work,
                &["push", "-q", &lease, &checkout.url, &checkout.branch],
            )
            .await?;
        } else {
            self.git(work, &["push", "-q", &checkout.url, &checkout.branch])
                .await?;
        }
        let how = if own { "Rebased" } else { "Merged" };
        self.progress(
            context,
            &checkout,
            &format!("**{how} on {}**: {}", checkout.base, built.summary),
        )
        .await?;
        let (state, stage) = self.ready_to_merge(thread.id, work).await?;
        self.set(thread, state, stage).await
    }

    async fn escalate(
        &self,
        context: &Work<'_>,
        stage: &str,
        attempts: i64,
        why: &str,
    ) -> anyhow::Result<()> {
        let mut db = self.db.clone();
        Thread::filter_by_id(context.thread.id)
            .update()
            .attempts(0)
            .exec(&mut db)
            .await?;
        let ending = Ending {
            comment: format!(
                "I tried {attempts} times and {why}\n\nTell me here how to proceed and I will try again."
            ),
            blocked: false,
            stage: stage.to_owned(),
        };
        self.finish(context, ending).await
    }

    async fn progress(
        &self,
        context: &Work<'_>,
        checkout: &Checkout,
        line: &str,
    ) -> anyhow::Result<()> {
        let mut db = self.db.clone();
        let thread = Thread::get_by_id(&mut db, context.thread.id).await?;
        self.heartbeat(&thread.token).await;
        match thread.pull {
            Some(_) => {}
            None => {
                self.git(
                    &checkout.work,
                    &["push", "-q", &checkout.url, &checkout.branch],
                )
                .await?;
                let plan = plan_of(&thread);
                let title = match plan.len() {
                    0 | 1 => context.issue.title.clone(),
                    parts => format!(
                        "{} (part {} of {parts})",
                        context.issue.title,
                        thread.part + 1
                    ),
                };
                let opened = self
                    .code_host
                    .open_pull(
                        &context.repo,
                        &checkout.branch,
                        &checkout.base,
                        &title,
                        &codehost::with_section("", &format!("Part of #{}.", context.issue.number)),
                    )
                    .await?;
                Issue::upsert_by_id(format!("{}#{}", thread.repo, opened.number))
                    .repo(thread.repo.clone())
                    .number(opened.number as i64)
                    .kind(IssueKind::PullRequest)
                    .title(title)
                    .body(format!("Part of #{}.", context.issue.number))
                    .open(true)
                    .merged(false)
                    .author(self.bot_login())
                    .url(opened.url.clone())
                    .writer(Some(true))
                    .updated_at(Timestamp::now())
                    .exec(&mut db)
                    .await?;
                Thread::filter_by_id(thread.id)
                    .update()
                    .branch(Some(checkout.branch.clone()))
                    .pull(Some(opened.number as i64))
                    .exec(&mut db)
                    .await?;
            }
        }
        Thread::filter_by_id(thread.id)
            .update()
            .summary(Some(line.to_owned()))
            .exec(&mut db)
            .await?;
        if let Some(step) = Step::filter_by_thread_id(thread.id)
            .exec(&mut db)
            .await?
            .into_iter()
            .max_by_key(|step| step.id)
        {
            Step::filter_by_id(step.id)
                .update()
                .summary(Some(line.to_owned()))
                .exec(&mut db)
                .await?;
        }
        Ok(())
    }

    async fn blocked(
        &self,
        context: &Work<'_>,
        problem: &str,
        missing: &[codehost::Check],
    ) -> anyhow::Result<()> {
        let mut comment = format!("I could not finish this: {problem}");
        if !missing.is_empty() {
            comment.push_str("\n\nThis repo is missing what I rely on:\n");
            for check in missing {
                comment.push_str(&format!(
                    "\n- **{}**: expected {}",
                    check.name, check.expected
                ));
            }
        }
        comment.push_str(
            "\n\nTo fix it, sort out the above in the repo, then mention me here and I will try again.",
        );
        let ending = Ending {
            comment,
            blocked: true,
            stage: context.thread.stage.clone(),
        };
        self.finish(context, ending).await
    }
}
