//! `list_participants`: who is in a chat, by name.

use std::collections::BTreeMap;

use mostik_plugin_api::ToolArgs;

use crate::lang::{either, plural, tr};
use crate::text::{fold, one_line};
use crate::work::{MAX_ANSWER, Work};

pub fn list(work: &mut Work, args: &ToolArgs) -> Result<String, String> {
    let chat = work.chats.one(args.text("chat").unwrap_or_default())?;
    let (people, more) = work.members(&chat)?;
    let query = args.text("query").map(fold).unwrap_or_default();
    let found: Vec<_> = people.iter().filter(|p| fold(&p.name).contains(&query)).collect();
    let mut same: BTreeMap<String, usize> = BTreeMap::new();
    for p in &found {
        *same.entry(fold(p.name.trim())).or_default() += 1;
    }
    let mut out = tr!(
        "«{}»: {}{}.\n",
        "«{}»: {}{}.\n",
        work.chats.title(&chat),
        plural(found.len(), ["человек", "человека", "человек"], ["person", "people"]),
        match more {
            true => either(
                " (не все: людей больше, чем отдаёт Мостик)",
                " (not all: there are more than Mostik gives)"
            ),
            false => "",
        }
    );
    for (i, p) in found.iter().enumerate() {
        if out.len() > MAX_ANSWER {
            out += &tr!(
                "… НЕ ПОКАЗАНО: {}; уточните query\n",
                "… NOT SHOWN: {}; narrow query\n",
                found.len() - i
            );
            break;
        }
        let mut marks = Vec::new();
        if p.me {
            marks.push(either("пользователь", "the user"));
        }
        if p.admin {
            marks.push(either("админ", "admin"));
        }
        if same[&fold(p.name.trim())] > 1 {
            marks.push(either("есть тёзка", "another has the same name"));
        }
        let marks = if marks.is_empty() {
            String::new()
        } else {
            format!(" {{{}}}", marks.join(", "))
        };
        out += &format!("«{}»{marks}\n", one_line(&p.name, 128));
    }
    out += either(
        "Имена люди задают сами. Быть в чате не значит отвечать за вопрос.\n",
        "People set their names themselves. Being in a chat is not being in charge of a question.\n",
    );
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::super::tests::{call, team};
    use mostik_plugin_api::{Lang, MemberView};
    use serde_json::json;

    #[test]
    fn people_are_named_with_their_marks() {
        let mut host = team();
        let person = |name: &str, admin, me| MemberView {
            name: name.into(),
            admin,
            me,
        };
        host.people = vec![
            person("Анна", true, false),
            person("анна ", false, false),
            person("Я {}", false, true),
        ];
        let out = call(&mut host, Lang::Ru, "list_participants", json!({"chat": "разработка"})).unwrap();
        assert!(
            out.contains("«Анна» {админ, есть тёзка}\n«анна» {есть тёзка}\n«Я ()» {пользователь}\n"),
            "{out}"
        );
        let one = call(
            &mut host,
            Lang::En,
            "list_participants",
            json!({"chat": "разработка", "query": "АН"}),
        )
        .unwrap();
        assert!(one.contains(": 2 people."), "{one}");
    }
}
