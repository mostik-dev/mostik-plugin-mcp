//! `wait_for_messages`: new messages as they arrive. Mostik does the waiting; it hears only while running
//! and connected, and reports possible gaps.

use mostik_plugin_api::guest::Answer;
use mostik_plugin_api::limits::MAX_AWAIT;
use mostik_plugin_api::{Await, Heard, MessageView, ToolArgs};

use super::terms;
use crate::lang::{either, messages, tr};
use crate::text::{Matcher, unquoted};
use crate::work::{Scope, Work};

pub fn begin(work: &mut Work, args: &ToolArgs) -> Result<Answer, String> {
    let names = args.texts("chats");
    let mut chats = if names.is_empty() {
        Vec::new()
    } else {
        work.chats.pick(&names)?
    };
    let thread = args.text("thread").map(|s| work.chats.parse(s)).transpose()?;
    if let Some(r) = &thread {
        if !chats.is_empty() && chats != [r.chat.clone()] {
            return Err(either("thread не из этого чата", "thread is not of this chat").into());
        }
        chats = vec![r.chat.clone()];
    }
    // Prefilter by a word fragment of the first group; full matching happens on arrival.
    let groups = terms(args, false)?;
    let any_of = groups
        .first()
        .and_then(|g| g.iter().map(|t| t.part()).collect::<Option<Vec<_>>>())
        .unwrap_or_default();
    // Mostik compares the name as written, agents pass it as answers show it: Mostik gets its longest run
    // of letters and digits, the same in both, and answer() compares the shown forms.
    let author = args
        .text("author")
        .and_then(|a| {
            unquoted(a)
                .split(|c: char| !c.is_alphanumeric())
                .max_by_key(|w| w.chars().count())
        })
        .filter(|w| !w.is_empty());
    Ok(Answer::Await(Await {
        chats,
        thread: thread.map(|r| r.thread.unwrap_or(r.ts)),
        after: args.text("cursor").map(str::to_owned),
        seconds: args
            .integer("seconds")
            .and_then(|n| u16::try_from(n).ok())
            .unwrap_or(MAX_AWAIT),
        to_me: args.text("kind") == Some("to_me"),
        author: author.map(str::to_owned),
        any_of,
    }))
}

pub fn answer(work: &mut Work, args: &ToolArgs, heard: &Heard) -> Result<String, String> {
    let groups = terms(args, false)?;
    let matcher = Matcher::new(&groups);
    let all = (1u32 << groups.len()) - 1;
    let author = args.text("author").map(Scope::author);
    // Words not stemmed, out of budget, never drop a message: it is kept, unchecked.
    let mut unchecked = false;
    let came: Vec<_> = heard
        .messages
        .iter()
        .filter(|h| {
            author
                .as_ref()
                .is_none_or(|a| Scope::author(&h.message.author).contains(a.as_str()))
        })
        .filter(|h| {
            let (sure, _, maybe) = matcher.matches(&h.message);
            let kept = maybe & all == all;
            unchecked |= kept && sure & all != all;
            kept
        })
        .collect();
    let mut out = match (came.len(), heard.messages.len()) {
        (0, 0) => either("Новых сообщений нет.\n", "No new messages.\n").to_owned(),
        (0, n) => tr!(
            "Подходящих нет (просмотрено: {}).\n",
            "None that fits (looked at: {}).\n",
            messages(n)
        ),
        (n, _) => tr!(
            "Новых: {}, время {}.\n",
            "New: {}, times in {}.\n",
            messages(n),
            work.now.zone()
        ),
    };
    let mut chats: Vec<&str> = Vec::new();
    for h in &came {
        if !chats.contains(&h.message.chat.as_str()) {
            chats.push(&h.message.chat);
        }
    }
    let n = chats.len();
    for (i, chat) in chats.into_iter().enumerate() {
        let of = || came.iter().filter(|h| h.message.chat == chat);
        let direct = if of().any(|h| h.direct) {
            either(" (личный чат)", " (direct chat)")
        } else {
            ""
        };
        let list: Vec<MessageView> = of().map(|h| h.message.clone()).collect();
        work.chat_listing(&mut out, chat, direct, &list, 800, n - i);
        let to_me: Vec<String> = of().filter(|h| h.to_me).map(|h| work.chats.name(&h.message)).collect();
        if !to_me.is_empty() {
            out += &tr!("Пользователю: [{}]\n", "To the user: [{}]\n", to_me.join("], ["));
        }
    }
    if unchecked {
        out += either(
            "\nНЕ ВСЕ ПРОВЕРЕНЫ по terms: слов было слишком много, некоторые из показанных могут не подходить.",
            "\nNOT ALL CHECKED against terms: there were too many words, some of those shown may not fit.",
        );
    }
    for why in &heard.missed {
        out += "\n";
        out += match why.as_str() {
            "reconnected" => either(
                "МОГЛИ ПРОПАСТЬ: Мостик какое-то время не был подключён. Проверьте read_chat за это время.",
                "SOME MAY BE MISSING: Mostik was not connected for a while. Look with read_chat at that time.",
            ),
            "expired" => either(
                "МОГЛИ ПРОПАСТЬ: сообщений было больше, чем хранится. Проверьте read_chat за это время.",
                "SOME MAY BE MISSING: there were more messages than are kept. Look with read_chat at that time.",
            ),
            "restarted" => either(
                "МОГЛИ ПРОПАСТЬ: курсор от прошлого запуска Мостика, слушаю с этого момента. Проверьте read_chat.",
                "SOME MAY BE MISSING: the cursor is of another run of Mostik, listening from now on. Look with read_chat.",
            ),
            "budget" => either(
                "НЕ ПОКАЗАНЫ: лимит сообщений, который дал пользователь, у какого-то чата кончился.",
                "NOT SHOWN: the limit of messages the user gave is spent for some chat.",
            ),
            _ => either("МОГЛИ ПРОПАСТЬ некоторые сообщения.", "SOME MAY BE MISSING."),
        };
    }
    out += &tr!(
        "\nДальше: wait_for_messages с теми же параметрами и cursor={}{}. Сообщений самого пользователя здесь нет.",
        "\nGo on: wait_for_messages with the same parameters and cursor={}{}. The user's own messages are not here.",
        heard.cursor,
        if heard.more {
            either(" (уже есть ещё)", " (there are more already)")
        } else {
            ""
        }
    );
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::super::tests::{args, team};
    use super::*;
    use crate::fake::{now, said};
    use mostik_plugin_api::{HeardView, Lang, guest::in_lang};
    use serde_json::json;

    #[test]
    fn a_wait_asks_mostik_and_tells_what_came() {
        let mut host = team();
        let mut work = Work::new(&mut host, now()).unwrap();
        // The name as answers show it: Mostik matches its longest word, the shown forms are compared here.
        let given = args(
            json!({"chats": ["разработка"], "terms": ["сборка|build", "готова"], "author": "«Анна Петрова {QA}»", "kind": "to_me"}),
        );
        let Ok(Answer::Await(wait)) = begin(&mut work, &given) else {
            panic!()
        };
        assert_eq!(wait.chats, ["c0a1b2c3d4"]);
        assert_eq!(
            (wait.any_of, wait.author.as_deref(), wait.to_me, wait.seconds),
            (vec!["сбор".to_owned(), "buil".into()], Some("Петрова"), true, 45)
        );
        let heard = Heard {
            messages: vec![
                HeardView {
                    message: said("c0a1b2c3d4", 2, "Анна  Петрова {QA}", "Сборка готова?"),
                    to_me: true,
                    direct: false,
                },
                HeardView {
                    message: said("c0a1b2c3d4", 1, "Анна Петрова-Иванова", "Сборка готова"),
                    ..HeardView::default()
                },
                HeardView {
                    message: said("c0a1b2c3d4", 0, "Борис", "сборка упала"),
                    ..HeardView::default()
                },
            ],
            cursor: "k7".into(),
            more: false,
            missed: vec!["reconnected".into()],
        };
        let out = in_lang(Lang::En, || answer(&mut work, &given, &heard)).unwrap();
        assert!(
            out.starts_with("New: 1 message")
                && out.contains("«Сборка готова?»")
                && !out.contains("упала")
                && !out.contains("Иванова"),
            "{out}"
        );
        assert!(
            out.contains("To the user: [c0a1b2c:") && out.contains("SOME MAY BE MISSING") && out.contains("cursor=k7."),
            "{out}"
        );
        assert!(!out.contains("NOT ALL CHECKED"), "{out}");
    }

    #[test]
    fn a_message_is_not_dropped_on_a_guess() {
        let mut host = team();
        let mut work = Work::new(&mut host, now()).unwrap();
        // Words that start like the term use up the stemming budget, 6000 words.
        let noise: Vec<String> = (0..6000).map(|i| format!("stud{i}")).collect();
        let heard = Heard {
            messages: [noise.join(" "), "A studyx".into(), "Two studies".into()]
                .map(|text| HeardView {
                    message: said("c0a1b2c3d4", 1, "Борис", &text),
                    ..HeardView::default()
                })
                .into(),
            ..Heard::default()
        };
        let out = in_lang(Lang::En, || {
            answer(&mut work, &args(json!({"terms": ["study"]})), &heard)
        })
        .unwrap();
        assert!(
            out.contains("«A studyx»") && out.contains("«Two studies»") && out.contains("NOT ALL CHECKED"),
            "{out}"
        );
        assert!(!out.contains("stud5999"), "{out}");
    }
}
