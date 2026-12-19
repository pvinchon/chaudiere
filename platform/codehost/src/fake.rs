use std::sync::{Arc, Mutex};

use crate::Repo;

struct SeededRepo {
    repo: Repo,
    paths: Vec<String>,
}

#[derive(Clone, Default)]
pub struct Fake {
    repos: Arc<Mutex<Vec<SeededRepo>>>,
}

impl Fake {
    pub fn seed_repo(&self, repo: Repo, paths: Vec<String>) {
        self.repos.lock().unwrap().push(SeededRepo { repo, paths });
    }

    pub fn repos(&self) -> Vec<Repo> {
        let repos = self.repos.lock().unwrap();
        repos.iter().map(|seeded| seeded.repo.clone()).collect()
    }

    pub fn paths(&self, repo: &Repo) -> Vec<String> {
        let repos = self.repos.lock().unwrap();
        repos
            .iter()
            .find(|seeded| &seeded.repo == repo)
            .map(|seeded| seeded.paths.clone())
            .unwrap_or_default()
    }
}
