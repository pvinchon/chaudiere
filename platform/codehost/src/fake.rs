use std::sync::{Arc, Mutex};

use crate::{Posted, Repo};

struct SeededRepo {
    repo: Repo,
    paths: Vec<String>,
}

#[derive(Clone, Default)]
pub struct Fake {
    repos: Arc<Mutex<Vec<SeededRepo>>>,
    comments: Arc<Mutex<Vec<String>>>,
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

    pub fn comment(&self, repo: &Repo, number: u64, body: &str) -> Posted {
        let mut comments = self.comments.lock().unwrap();
        comments.push(body.to_owned());
        let id = comments.len();
        Posted {
            id: format!("fake:{id}"),
            url: format!(
                "https://fake.invalid/{}/issues/{number}#{id}",
                repo.full_name()
            ),
        }
    }
}
