//! `search_messages`: messages with some words, as Mostik's search finds them: for what is known to be
//! written, a phrase, a name, an error. A topic is found by `find_discussions`.

use mostik_plugin_api::limits::MAX_QUERY;
use mostik_plugin_api::{MessageView, ToolArgs};

use super::{limit, scope};
use crate::lang::{either, messages, tr};
use crate::text::one_line;
use crate::work::{MAX_ANSWER, Show, Work, merged};

pub fn find(work: &mut Work, args: &ToolArgs) -> Result<String, String> {
    // As the agent wrote it, on one line: the answer quotes it, the server gets it.
    let query: String = args
        .text("query")
        .unwrap_or_default()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let query: String = query.chars().take(MAX_QUERY).collect();
    if !query.contains(char::is_alphanumeric) {
        return Err(either(
            "query пуст: напишите, что искать",
            "query is empty: write what to look for",
        )
        .into());
    }
    let scope = scope(work, args)?;
    let found = work.search(&scope.chats, &query);
    if work.all_refused() {
        return Err(work.refusal());
    }
    let mut list = merged([found]);
    list.retain(|m| scope.has(m));
    // The newest of all the chats.
    let over = list.len().saturating_sub(limit(args, 20));
    list.drain(..over);
    let shown = one_line(&query, MAX_QUERY);
    let mut out = match list.is_empty() {
        true => tr!(
            "По «{shown}» ничего не нашлось.\n",
            "Nothing was found for «{shown}».\n"
        ),
        false => tr!(
            "По «{shown}»: {}, по чатам, время {}. Контекст: read_discussion по ссылке.\n",
            "For «{shown}»: {}, by chats, times in {}. The context: read_discussion by a ref.\n",
            messages(list.len()),
            work.now.zone()
        ),
    };
    // The chat with the newest first.
    let mut chats: Vec<(String, Vec<MessageView>)> = Vec::new();
    for m in list.into_iter().rev() {
        match chats.iter_mut().find(|(id, _)| *id == m.chat) {
            Some((_, of)) => of.insert(0, m),
            None => chats.push((m.chat.clone(), vec![m])),
        }
    }
    let n = chats.len();
    for (i, (id, of)) in chats.iter().enumerate() {
        out += &format!("\n«{}»\n", work.chats.title(id));
        // Each chat has its share of what room is left.
        let room = MAX_ANSWER.saturating_sub(out.len()) / (n - i);
        work.listing(
            &mut out,
            of,
            Show {
                cut: 300,
                room,
                ..Show::default()
            },
        );
    }
    let notes = match over {
        0 => vec![],
        _ => vec![tr!(
            "Старше показанных найдено ещё: {over} (увеличьте limit, сузьте until или chats).",
            "Older than those shown, also found: {over} (raise limit, or narrow until or chats)."
        )],
    };
    Ok(work.finish(out, &scope, &notes))
}

#[cfg(test)]
mod tests {
    use super::super::tests::{call, team};
    use mostik_plugin_api::Lang;
    use serde_json::json;

    #[test]
    fn found_messages_are_by_chats_with_the_coverage() {
        let mut host = team();
        let out = call(&mut host, Lang::Ru, "search_messages", json!({"query": "возврат"})).unwrap();
        assert!(
            out.contains("По «возврат»: 3 сообщения, по чатам, время UTC+03:00"),
            "{out}"
        );
        let support = out.find("«Оплата: поддержка»").unwrap();
        assert!(support < out.find("«Оплата: разработка»").unwrap(), "{out}");
        assert!(
            out.contains("Покрытие.") && out.contains("Поиск сервера: «возврат» 3."),
            "{out}"
        );
        assert_eq!(host.asked, ["search возврат"]);
        // What the agent wrote goes to the server as it is, and is quoted without marks.
        let mut host = team();
        let out = call(
            &mut host,
            Lang::En,
            "search_messages",
            json!({"query": "{\"code\": 42}  [x:1] «a»"}),
        )
        .unwrap();
        assert_eq!(host.asked, ["search {\"code\": 42} [x:1] «a»"]);
        assert!(
            out.contains("for «(\"code\": 42) (x:1] \"a\"»")
                || out.contains("Nothing was found for «(\"code\": 42) [x:1] \"a\"»"),
            "{out}"
        );
        let mut host = team();
        let out = call(
            &mut host,
            Lang::En,
            "search_messages",
            json!({"query": "возврат", "limit": 1, "author": "«Вера»"}),
        )
        .unwrap();
        assert!(
            out.contains("For «возврат»: 1 message") && out.contains("Only authors with «вера»"),
            "{out}"
        );
    }
}
