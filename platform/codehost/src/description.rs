const START: &str = "<!-- chaudiere:description -->";
const END: &str = "<!-- /chaudiere:description -->";

pub fn with_section(body: &str, section: &str) -> String {
    let marked = format!("{START}\n{}\n{END}", section.trim());
    if let Some(start) = body.find(START)
        && let Some(end) = body[start..].find(END)
    {
        let after = &body[start + end + END.len()..];
        return format!("{}{marked}{after}", &body[..start]);
    }
    match body.trim_end() {
        "" => marked,
        kept => format!("{kept}\n\n{marked}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_body_holds_only_the_section() {
        assert_eq!(with_section("", "Hello"), format!("{START}\nHello\n{END}"));
    }

    #[test]
    fn text_already_there_is_kept_and_the_section_goes_after_it() {
        assert_eq!(
            with_section("Their words\n", "Hello"),
            format!("Their words\n\n{START}\nHello\n{END}")
        );
    }

    #[test]
    fn a_rewrite_replaces_only_the_section() {
        let first = with_section("Before", "Old");
        let edited = format!("{first}\n\nAfter");
        assert_eq!(
            with_section(&edited, "New"),
            format!("Before\n\n{START}\nNew\n{END}\n\nAfter")
        );
    }
}
