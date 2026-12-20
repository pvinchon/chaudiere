use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use database::{Task, TaskState, Thread, ThreadKind};
use jiff::Timestamp;
use serde::Deserialize;

use super::{
    Agents, Built, CI_FIXER, Decision, IMPLEMENTATION_REVIEWER, IMPLEMENTER, MERGE, PLANNER,
    REBASER, TEST_REVIEWER, TESTER, Work, plan_of, run,
};

const DIFF_LIMIT: usize = 60_000;

struct Checkout {
    work: PathBuf,
    base: String,
    branch: String,
    missing: Vec<codehost::Check>,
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
        _ => "Implementation review",
    }
}

impl Agents {
    pub(super) fn place(&self, thread: &Thread) -> PathBuf {
        self.data
            .join(thread.id.replace(|c: char| !c.is_ascii_alphanumeric(), "-"))
    }

    async fn git(&self, dir: &Path, args: &[&str]) -> anyhow::Result<String> {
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
        Ok(env.get("PATH").cloned().unwrap_or(path))
    }

    async fn checkout(&self, context: &Work<'_>) -> anyhow::Result<Checkout> {
        let work = self.place(context.thread).join("work");
        let base = self.code_host.default_branch(&context.repo).await?;
        let branch = context
            .task
            .branch
            .clone()
            .unwrap_or_else(|| match context.task.part {
                0 => format!("chaudiere/{}", context.thread.number),
                part => format!("chaudiere/{}-{}", context.thread.number, part + 1),
            });
        let token = self.code_host.repo_token(&context.repo).await?;
        let url = self.code_host.clone_url(&context.repo, &token).await;
        if work.join(".git").exists() {
            self.git(&work, &["remote", "set-url", "origin", &url])
                .await?;
            self.git(&work, &["fetch", "-q", "origin"]).await?;
        } else {
            std::fs::create_dir_all(&work)?;
            self.git(&work, &["clone", "-q", &url, "."]).await?;
        }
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
        let start = if self.verify(&work, &remote).await {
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
            base,
            branch,
            missing,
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

    pub(super) async fn build(&self, context: &Work<'_>, agent: &str) -> anyhow::Result<()> {
        let task = context.task;
        let checkout = self.checkout(context).await?;
        let work = &checkout.work;
        let before = self.git(work, &["rev-parse", "HEAD"]).await?;
        let tooled = Work {
            path: Some(self.toolchain(work).await?),
            ..context.clone()
        };
        let feedback = if agent == CI_FIXER {
            if task.attempts >= self.retry_cap {
                return self
                    .escalate(context, CI_FIXER, task.attempts, "CI still fails.")
                    .await;
            }
            let logs = self
                .code_host
                .ci_logs(&context.repo, &checkout.branch)
                .await?;
            Some(format!(
                "CI failed on this branch. The failing logs:\n\n```\n{logs}\n```"
            ))
        } else {
            task.feedback
                .as_ref()
                .map(|feedback| format!("Reviewer feedback to address:\n{feedback}"))
        };
        let built: Built = self.converse(&tooled, agent, feedback).await?;
        if !built.done {
            return self
                .blocked(context, &built.problem, &checkout.missing)
                .await;
        }
        self.git(work, &["add", "-A"]).await?;
        if agent == IMPLEMENTER {
            let tests = self.test_files(&checkout).await?;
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
                    &checkout,
                    &format!("**Implementation refused**: {reason}."),
                )
                .await?;
                return self.reject(context, IMPLEMENTER, &reason).await;
            }
        }
        if !self.git(work, &["status", "--porcelain"]).await?.is_empty() {
            let message = match agent {
                TESTER => format!("Add tests for #{}", context.thread.number),
                CI_FIXER => format!("Fix CI for #{}", context.thread.number),
                _ => format!("Implement #{}", context.thread.number),
            };
            self.git(work, &["commit", "-q", "-m", &message]).await?;
        }
        if self.git(work, &["rev-parse", "HEAD"]).await? == before {
            let problem = format!("the {agent} finished without changing anything");
            return self.blocked(context, &problem, &checkout.missing).await;
        }
        self.git(work, &["push", "-q", "origin", &checkout.branch])
            .await?;
        self.progress(
            context,
            &checkout,
            &format!("**{}**: {}", title_of(agent), built.summary),
        )
        .await?;
        let mut db = self.db.clone();
        let update = Task::filter_by_id(task.id)
            .update()
            .feedback(None)
            .updated_at(Timestamp::now());
        if agent == CI_FIXER {
            update
                .state(TaskState::WaitingOnUser)
                .stage(MERGE)
                .attempts(task.attempts + 1)
                .exec(&mut db)
                .await?;
        } else {
            update
                .state(TaskState::Queued)
                .stage(reviewer_of(agent))
                .exec(&mut db)
                .await?;
        }
        Ok(())
    }

    pub(super) async fn review(&self, context: &Work<'_>, agent: &str) -> anyhow::Result<()> {
        let checkout = self.checkout(context).await?;
        let work = &checkout.work;
        let range = format!("origin/{}...HEAD", checkout.base);
        let mut diff = self.git(work, &["diff", &range]).await?;
        if diff.len() > DIFF_LIMIT {
            let mut end = DIFF_LIMIT;
            while !diff.is_char_boundary(end) {
                end -= 1;
            }
            diff.truncate(end);
            diff.push_str("\n[diff truncated; inspect the branch for the rest]");
        }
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
            (TaskState::Queued, IMPLEMENTER)
        } else {
            (TaskState::WaitingOnUser, MERGE)
        };
        let mut db = self.db.clone();
        Task::filter_by_id(context.task.id)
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
        let attempts = context.task.attempts + 1;
        let mut db = self.db.clone();
        let update = Task::filter_by_id(context.task.id)
            .update()
            .stage(builder)
            .feedback(Some(reasons.to_owned()))
            .updated_at(Timestamp::now());
        if attempts < self.retry_cap {
            update
                .state(TaskState::Queued)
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
        let task = context.task;
        let merged = format!(
            "The pull request for part {} was just merged.",
            task.part + 1
        );
        let decision: Decision = self.converse(context, PLANNER, Some(merged)).await?;
        self.reply(context.thread, &decision.comment).await?;
        let mut db = self.db.clone();
        if decision.done {
            self.code_host
                .close_issue(&context.repo, context.thread.number as u64)
                .await?;
            return self.set(task.id, TaskState::Done, None).await;
        }
        let mut plan = plan_of(task);
        if plan.is_empty() {
            plan.push(context.thread.title.clone());
        }
        let part = task.part + 1;
        if plan.len() <= part as usize {
            plan.push(decision.next.unwrap_or(decision.comment));
        }
        Task::filter_by_id(task.id)
            .update()
            .plan(Some(serde_json::to_string(&plan)?))
            .part(part)
            .branch(None)
            .pull(None)
            .attempts(0)
            .feedback(None)
            .state(TaskState::Queued)
            .stage(TESTER)
            .updated_at(Timestamp::now())
            .exec(&mut db)
            .await?;
        Ok(())
    }

    pub(super) async fn rebase(&self, context: &Work<'_>) -> anyhow::Result<()> {
        let task = context.task;
        let checkout = self.checkout(context).await?;
        let work = &checkout.work;
        let base = format!("origin/{}", checkout.base);
        let pushed = self.git(work, &["rev-parse", "HEAD"]).await?;
        let clean = self
            .git(work, &["merge-tree", "--write-tree", &base, "HEAD"])
            .await
            .is_ok();
        if clean {
            return self
                .set(task.id, TaskState::WaitingOnUser, Some(MERGE))
                .await;
        }
        let own = context.thread.kind == ThreadKind::Issue;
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
            return self.blocked(context, &problem, &[]).await;
        }
        if own {
            let lease = format!("--force-with-lease={}:{pushed}", checkout.branch);
            self.git(work, &["push", "-q", &lease, "origin", &checkout.branch])
                .await?;
        } else {
            self.git(work, &["push", "-q", "origin", &checkout.branch])
                .await?;
        }
        let how = if own { "Rebased" } else { "Merged" };
        self.progress(
            context,
            &checkout,
            &format!("**{how} on {}**: {}", checkout.base, built.summary),
        )
        .await?;
        self.set(task.id, TaskState::WaitingOnUser, Some(MERGE))
            .await
    }

    async fn escalate(
        &self,
        context: &Work<'_>,
        stage: &str,
        attempts: i64,
        why: &str,
    ) -> anyhow::Result<()> {
        self.reply(
            context.thread,
            &format!(
                "I tried {attempts} times and {why}\n\nTell me here how to proceed and I will try again."
            ),
        )
        .await?;
        let mut db = self.db.clone();
        Task::filter_by_id(context.task.id)
            .update()
            .state(TaskState::WaitingOnUser)
            .stage(stage)
            .attempts(0)
            .updated_at(Timestamp::now())
            .exec(&mut db)
            .await?;
        Ok(())
    }

    async fn progress(
        &self,
        context: &Work<'_>,
        checkout: &Checkout,
        line: &str,
    ) -> anyhow::Result<()> {
        let mut db = self.db.clone();
        let task = Task::get_by_id(&mut db, context.task.id).await?;
        let pull = match task.pull {
            Some(pull) => pull,
            None => {
                self.git(&checkout.work, &["push", "-q", "origin", &checkout.branch])
                    .await?;
                let plan = plan_of(&task);
                let title = match plan.len() {
                    0 | 1 => context.thread.title.clone(),
                    parts => format!(
                        "{} (part {} of {parts})",
                        context.thread.title,
                        task.part + 1
                    ),
                };
                let opened = self
                    .code_host
                    .open_pull(
                        &context.repo,
                        &checkout.branch,
                        &checkout.base,
                        &title,
                        &format!(
                            "Part of #{}.\n\nOpened by {}.",
                            context.thread.number,
                            self.bot_login(),
                        ),
                    )
                    .await?;
                Thread::upsert_by_id(format!("{}#{}", context.thread.repo, opened.number))
                    .repo(context.thread.repo.clone())
                    .number(opened.number as i64)
                    .kind(ThreadKind::PullRequest)
                    .title(title)
                    .body(format!("Part of #{}.", context.thread.number))
                    .open(true)
                    .author(self.bot_login())
                    .url(opened.url.clone())
                    .screened(true)
                    .updated_at(Timestamp::now())
                    .exec(&mut db)
                    .await?;
                Task::filter_by_id(task.id)
                    .update()
                    .branch(Some(checkout.branch.clone()))
                    .pull(Some(opened.number as i64))
                    .exec(&mut db)
                    .await?;
                self.reply(
                    context.thread,
                    &format!("I opened {} to work on this.", opened.url),
                )
                .await?;
                opened.number as i64
            }
        };
        let pull_thread =
            Thread::get_by_id(&mut db, &format!("{}#{pull}", context.thread.repo)).await?;
        self.reply(&pull_thread, line).await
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
        self.reply(context.thread, &comment).await?;
        self.set(context.task.id, TaskState::Blocked, None).await
    }
}
