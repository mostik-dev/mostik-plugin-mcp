//! `read_chat`: a chat in order, for a small chat or a day known to matter.

use mostik_plugin_api::ToolArgs;

use super::scope;
use crate::lang::{either, messages, tr};
use crate::work::{MAX_ANSWER, PAGE, Scope, Show, Work, merged};

/// The most pages one call reads.
const PAGES: usize = 4;

pub fn read(work: &mut Work, args: &ToolArgs) -> Result<String, String> {
    let chat = work.chats.one(args.text("chat").unwrap_or_default())?;
    let given = args.text("before").map(|s| work.chats.parse(s)).transpose()?;
    if given.as_ref().is_some_and(|r| r.chat != chat || r.thread.is_some()) {
        return Err(either("before не из этого чата", "before is not of this chat").into());
    }
    let mut scope = Scope {
        chats: vec![chat.clone()],
        over: 0,
        ..scope(work, args)?
    };
    let mut before = given.map(|r| r.ts).into_iter().chain(scope.until).min();
    scope.until = before;
    // Where the chat is to be read on from, when it goes on within the period.
    let (mut list, mut next) = (Vec::new(), None);
    for _ in 0..PAGES {
        let Some(page) = work.history(&chat, before, PAGE) else {
            if list.is_empty() {
                return Err(work.refusal());
            }
            next = before;
            break;
        };
        list = merged([page.messages, list]);
        next = page.more.filter(|&at| scope.since.is_none_or(|s| at > s));
        before = page.more;
        let size: usize = list.iter().map(|m| m.text.len() + 80).sum();
        if next.is_none() || size > MAX_ANSWER {
            break;
        }
    }
    list.retain(|m| scope.has(m));
    // The latest are kept: the agent pages back.
    let mut body = String::new();
    let off = work.listing(
        &mut body,
        &list,
        Show {
            cut: 600,
            room: MAX_ANSWER,
            ..Show::default()
        },
    );
    let shown = list.len() - off.len();
    let mut out = tr!(
        "«{}», {}, время {}. Ответы тредов читаются отдельно: read_discussion по ссылке с пометкой «тред».\n{body}",
        "«{}», {}, times in {}. Replies in threads are read separately: read_discussion by a ref marked «thread».\n{body}",
        work.chats.title(&chat),
        messages(shown),
        work.now.zone()
    );
    if list.is_empty() {
        out += either("Подходящих сообщений нет.\n", "No messages that fit.\n");
    }
    // Older ones are read on from the oldest shown, or from where reading stopped.
    let from = match off.is_empty() {
        false => Some(work.chats.name(&list[off.len()])),
        true => next.map(|at| work.chats.ref_of(&chat, None, at)),
    };
    let notes = match from {
        Some(from) => vec![tr!(
            "Раньше есть ещё: read_chat с тем же chat и before={from}.",
            "There is more before: read_chat with the same chat and before={from}."
        )],
        None => vec![],
    };
    Ok(work.finish(out, &scope, &notes))
}

#[cfg(test)]
mod tests {
    use super::super::tests::call;
    use crate::fake::{Fake, chat, said};
    use mostik_plugin_api::Lang;
    use serde_json::json;

    fn busy() -> Fake {
        let messages = (0..400)
            .map(|i| {
                said(
                    "caaaaaa001",
                    i,
                    if i % 7 == 0 { "Борис" } else { "Анна" },
                    &format!("п{i}"),
                )
            })
            .collect();
        Fake::new(vec![chat("caaaaaa001", "Оплата")], messages)
    }

    #[test]
    fn a_chat_is_read_from_its_end_and_paged_back_without_rereading() {
        let mut host = busy();
        let out = call(
            &mut host,
            Lang::En,
            "read_chat",
            json!({"chat": "Оплата", "author": "борис"}),
        )
        .unwrap();
        assert_eq!(host.asked.len(), 4);
        let from = out
            .split("before=")
            .nth(1)
            .unwrap()
            .split('.')
            .next()
            .unwrap()
            .to_owned();
        // The next page begins where the reading stopped, not at the oldest of Борис's shown.
        let next = call(
            &mut host,
            Lang::En,
            "read_chat",
            json!({"chat": "Оплата", "author": "борис", "before": from}),
        )
        .unwrap();
        assert!(
            next.contains("«п203»") && !next.contains("«п196»") && next.contains("«п399»"),
            "{next}"
        );
        assert!(out.contains("«п196»") && out.contains("«п0»"), "{out}");
        let since = call(
            &mut busy(),
            Lang::En,
            "read_chat",
            json!({"chat": "Оплата", "since": "1h"}),
        )
        .unwrap();
        assert!(
            since.contains("61 messages") && !since.contains("There is more before"),
            "{since}"
        );
    }
}
