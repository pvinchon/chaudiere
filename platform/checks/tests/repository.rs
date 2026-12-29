use checks::{extension, files, git, lines_where, report};

const SLASH_STYLE: [&str; 6] = ["rs", "ts", "js", "mjs", "css", "json"];
const HASH_STYLE: [&str; 7] = [
    "toml",
    "yaml",
    "yml",
    "sh",
    "Makefile",
    "Dockerfile",
    "gitignore",
];

const AI_TYPOGRAPHY: [char; 12] = [
    '\u{2014}', '\u{2013}', '\u{00B7}', '\u{2022}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}',
    '\u{2026}', '\u{2192}', '\u{00A0}', '\u{200B}',
];

fn is_comment(path: &str, line: &str) -> bool {
    let start = line.trim_start();
    let kind = extension(path);
    if SLASH_STYLE.contains(&kind) {
        let trailing = concat!(" /", "/ ");
        return start.starts_with("//") || start.starts_with("/*") || line.contains(trailing);
    }
    if HASH_STYLE.contains(&kind) {
        return start.starts_with('#') && !start.starts_with("#!") || line.contains(" # ");
    }
    false
}

fn looks_like_a_secret(line: &str) -> bool {
    let shapes = [
        concat!("github", "_pat_"),
        concat!("gh", "p_"),
        concat!("gh", "s_"),
        concat!("sk-", "ant-"),
        concat!("-----BEGIN ", "RSA PRIVATE"),
        concat!("-----BEGIN ", "PRIVATE KEY"),
    ];
    shapes.iter().any(|shape| line.contains(shape))
}

#[test]
fn sees_the_whole_repository() {
    let files = files();
    assert!(files.contains(&"Makefile".to_owned()), "{files:?}");
    assert!(
        files.contains(&"apps/service/src/main.rs".to_owned()),
        "{files:?}"
    );
}

#[test]
fn no_comments() {
    let found = lines_where(&files(), is_comment);
    assert!(
        found.is_empty(),
        "The code explains itself: rename or extract instead of commenting.\n{}",
        report(&found)
    );
}

#[test]
fn no_ai_typography() {
    let found = lines_where(&files(), |_, line| line.contains(AI_TYPOGRAPHY));
    assert!(
        found.is_empty(),
        "Use plain punctuation: a full stop, a comma, a colon or straight quotes.\n{}",
        report(&found)
    );
}

#[test]
fn no_secrets() {
    let found: Vec<String> = lines_where(&files(), |_, line| looks_like_a_secret(line))
        .iter()
        .map(|line| format!("{}:{}", line.path, line.number))
        .collect();
    assert!(
        found.is_empty(),
        "Secrets belong in a file git ignores, such as mise.local.toml: {found:?}"
    );
}

#[test]
fn no_co_author_lines_in_commits() {
    let trailer = concat!("co-authored", "-by:");
    let messages = git(&["log", "--format=%H %B%x00"]);
    let found: Vec<&str> = messages
        .split('\0')
        .filter(|message| message.to_lowercase().contains(trailer))
        .map(|message| message.trim().split(' ').next().unwrap_or_default())
        .collect();
    assert!(found.is_empty(), "Commits with a co-author line: {found:?}");
}

#[test]
fn no_slices_in_git() {
    let word = "slice";
    let messages = git(&["log", "--format=%h %B%x00"]);
    let commits: Vec<&str> = messages
        .split('\0')
        .filter(|message| message.to_lowercase().contains(word))
        .map(|message| message.trim().split(' ').next().unwrap_or_default())
        .collect();
    let branches = git(&["branch", "--format=%(refname:short)"]);
    let branches: Vec<&str> = branches
        .lines()
        .filter(|branch| branch.to_lowercase().contains(word))
        .collect();
    assert!(
        commits.is_empty() && branches.is_empty(),
        "Name the change, not the plan's slice. Commits: {commits:?}. Branches: {branches:?}"
    );
}

#[test]
fn comment_detection() {
    assert!(is_comment("a.rs", concat!("    /", "/ note")));
    assert!(is_comment("a.rs", concat!("let x = 1; /", "/ note")));
    assert!(!is_comment("a.rs", "let url = \"https://example.com\";"));
    assert!(is_comment("mise.toml", "# note"));
    assert!(!is_comment("run.sh", "#!/bin/sh"));
    assert!(!is_comment("a.md", "# Heading"));
    assert!(is_comment("Makefile", "\t# note"));
}
