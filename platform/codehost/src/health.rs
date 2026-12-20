#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    pub name: &'static str,
    pub expected: &'static str,
    pub present: bool,
}

pub const MISE_CONFIGS: [&str; 4] = [
    "mise.toml",
    ".mise.toml",
    "mise/config.toml",
    ".config/mise.toml",
];

fn has_mise_config(paths: &[String]) -> bool {
    paths
        .iter()
        .any(|path| MISE_CONFIGS.contains(&path.as_str()))
}

fn has_ci(paths: &[String]) -> bool {
    paths.iter().any(|path| {
        path.starts_with(".github/workflows/")
            && (path.ends_with(".yml") || path.ends_with(".yaml"))
    })
}

pub fn checks(paths: &[String]) -> Vec<Check> {
    vec![
        Check {
            name: "mise config",
            expected: "a mise.toml at the root listing the tools the repo needs",
            present: has_mise_config(paths),
        },
        Check {
            name: "CI",
            expected: "a GitHub Actions workflow in .github/workflows that runs the tests",
            present: has_ci(paths),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(list: &[&str]) -> Vec<String> {
        list.iter().map(|path| path.to_string()).collect()
    }

    fn missing(list: &[&str]) -> Vec<&'static str> {
        checks(&paths(list))
            .into_iter()
            .filter(|check| !check.present)
            .map(|check| check.name)
            .collect()
    }

    #[test]
    fn a_repo_with_mise_and_ci_is_ready() {
        assert!(missing(&["mise.toml", ".github/workflows/ci.yml", "src/main.rs"]).is_empty());
    }

    #[test]
    fn an_empty_repo_misses_everything() {
        assert_eq!(missing(&[]), ["mise config", "CI"]);
    }

    #[test]
    fn mise_config_can_live_in_any_supported_place() {
        for place in MISE_CONFIGS {
            assert_eq!(
                missing(&[place, ".github/workflows/a.yaml"]),
                Vec::<&str>::new()
            );
        }
    }

    #[test]
    fn only_workflow_files_count_as_ci() {
        assert_eq!(missing(&["mise.toml", ".github/dependabot.yml"]), ["CI"]);
        assert_eq!(
            missing(&["mise.toml", ".github/workflows/readme.md"]),
            ["CI"]
        );
    }
}
