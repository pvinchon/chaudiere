use std::{fs, path::PathBuf, process::Command};

pub struct Line {
    pub path: String,
    pub number: usize,
    pub text: String,
}

pub fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

pub fn git(args: &[&str]) -> String {
    let output = Command::new("git")
        .args(args)
        .current_dir(root())
        .output()
        .expect("git runs");
    assert!(output.status.success(), "git {args:?} failed");
    String::from_utf8(output.stdout).expect("git prints UTF-8")
}

pub fn files() -> Vec<String> {
    git(&[
        "ls-files",
        "-z",
        "--cached",
        "--others",
        "--exclude-standard",
    ])
    .split('\0')
    .filter(|path| !path.is_empty() && root().join(path).is_file())
    .map(str::to_owned)
    .collect()
}

pub fn lines_where(paths: &[String], matches: impl Fn(&str, &str) -> bool) -> Vec<Line> {
    paths
        .iter()
        .filter_map(|path| Some((path, fs::read_to_string(root().join(path)).ok()?)))
        .flat_map(|(path, text)| {
            text.lines()
                .enumerate()
                .filter(|(_, line)| matches(path, line))
                .map(|(index, line)| Line {
                    path: path.clone(),
                    number: index + 1,
                    text: line.trim().to_owned(),
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

pub fn report(found: &[Line]) -> String {
    found
        .iter()
        .map(|line| format!("{}:{}  {}", line.path, line.number, line.text))
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn extension(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    match name.rsplit_once('.') {
        Some((_, extension)) => extension,
        None => name,
    }
}
