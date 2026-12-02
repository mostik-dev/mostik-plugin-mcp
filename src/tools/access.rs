//! `request_access`: asks the user for chats. Mostik asks; the user picks from a list the agent never
//! sees, and the plugin learns only of the chats given.

use mostik_plugin_api::guest::Answer;
use mostik_plugin_api::limits::{MAX_LOOKING_FOR, MAX_WHY};
use mostik_plugin_api::{AccessRequest, ToolArgs};

use crate::lang::either;
use crate::text::one_line;

pub fn request(args: &ToolArgs) -> Result<Answer, String> {
    // As much as Mostik shows, on one line.
    let words = |name: &str, most: usize| {
        let s = one_line(args.text(name).unwrap_or_default(), most - 1);
        match s.is_empty() {
            true => Err(either(
                "скажите и что искать (looking_for), и зачем (why)",
                "say both what to look for (looking_for) and why",
            )
            .to_owned()),
            false => Ok(s),
        }
    };
    let rights = args.texts("rights");
    Ok(Answer::Access(AccessRequest {
        looking_for: words("looking_for", MAX_LOOKING_FOR)?,
        why: words("why", MAX_WHY)?,
        read: rights.is_empty() || rights.contains(&"read"),
        write: rights.contains(&"write"),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::tests::args;
    use serde_json::json;

    #[test]
    fn access_is_asked_on_one_line() {
        let asked = request(&args(
            json!({"looking_for": "платежи\npayments", "why": "собрать «требования»", "rights": ["write"]}),
        ));
        let Ok(Answer::Access(r)) = asked else {
            panic!("{asked:?}")
        };
        assert_eq!(
            (r.looking_for.as_str(), r.why.as_str(), r.read, r.write),
            ("платежи / payments", "собрать \"требования\"", false, true)
        );
        let long = request(&args(json!({"looking_for": "x".repeat(500), "why": "y"})));
        let Ok(Answer::Access(r)) = long else { panic!() };
        assert!(r.looking_for.chars().count() <= MAX_LOOKING_FOR && r.read);
        assert!(request(&args(json!({"looking_for": " ", "why": "y"}))).is_err());
    }
}
