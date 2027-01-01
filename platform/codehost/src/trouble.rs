use std::fmt;

#[derive(Debug)]
pub struct Unavailable(pub &'static str);

impl fmt::Display for Unavailable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the fake code host answered 502 to {}", self.0)
    }
}

impl std::error::Error for Unavailable {}

fn passing_status(status: u16, message: &str) -> bool {
    status >= 500
        || matches!(status, 408 | 429)
        || (status == 403 && message.to_lowercase().contains("rate limit"))
}

pub fn may_pass(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        if let Some(error) = cause.downcast_ref::<octocrab::Error>() {
            return match error {
                octocrab::Error::GitHub { source, .. } => {
                    passing_status(source.status_code.as_u16(), &source.message)
                }
                octocrab::Error::Service { .. } | octocrab::Error::Hyper { .. } => true,
                _ => false,
            };
        }
        if let Some(error) = cause.downcast_ref::<reqwest::Error>() {
            return match error.status() {
                Some(status) => passing_status(status.as_u16(), ""),
                None => !error.is_builder(),
            };
        }
        cause.is::<Unavailable>()
    })
}

#[cfg(test)]
mod tests {
    use super::passing_status;

    #[test]
    fn outages_and_rate_limits_may_pass_but_refusals_do_not() {
        for (status, message) in [
            (500, ""),
            (502, "Bad Gateway"),
            (429, ""),
            (403, "You have exceeded a secondary rate limit."),
        ] {
            assert!(passing_status(status, message), "{status}");
        }
        for (status, message) in [
            (401, "Bad credentials"),
            (403, "Resource not accessible by integration"),
            (404, "Not Found"),
            (422, "Validation Failed"),
        ] {
            assert!(!passing_status(status, message), "{status}");
        }
    }
}
