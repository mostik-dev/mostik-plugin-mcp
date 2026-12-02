//! `waiting_for_me`: messages to the user nothing of theirs came after: a guess by position, and said so.

use mostik_plugin_api::{MessageView, ToolArgs};

use crate::lang::{either, messages, tr};
use crate::work::{MAX_ANSWER, PAGE, Scope, Show, Work, merged};

/// The most chats read, a page each.
const CHATS: usize = 4;

pub fn waiting(work: &mut Work, args: &ToolArgs) -> Result<String, String> {
    let names = args.texts("chats");
    let mut chats = match names.is_empty() {
        // Direct chats first: what is there is to the user.
        true => {
            let mut all: Vec<&mostik_plugin_api::ChatView> = work.chats.views().collect();
            all.sort_by_key(|c| !c.direct);
            all.into_iter().map(|c| c.id.clone()).collect()
        }
        false => work.chats.pick(&names)?,
    };
    let left: Vec<String> = chats.split_off(chats.len().min(CHATS));
    let since = work.now.parse(args.text("since").unwrap_or("7d"), false)?;
    let mut notes = Vec::new();
    if !left.is_empty() {
        let aliases: Vec<&str> = left.iter().map(|c| work.chats.alias(c)).collect();
        notes.push(tr!(
            "НЕ прочитаны ещё {} (за вызов {CHATS}): {}; назовите их в chats.",
            "NOT read besides: {} ({CHATS} a call): {}; name them in chats.",
            crate::lang::chats(left.len()),
            aliases.join(", ")
        ));
    }
    let (mut out, mut total) = (String::new(), 0);
    for (i, chat) in chats.iter().enumerate() {
        let Some(page) = work.history(chat, None, PAGE) else {
            continue;
        };
        if page.more.is_some_and(|at| at > since) {
            notes.push(tr!(
                "В «{}» прочитаны только последние {}.",
                "In «{}» only the latest {} were read.",
                work.chats.title(chat),
                messages(usize::from(PAGE))
            ));
        }
        let direct = work.chats.get(chat).is_some_and(|c| c.direct);
        let list = merged([page.messages]);
        // Nothing of the user's comes after their last words there.
        let last = list.iter().filter(|m| m.mine).map(|m| m.ts).max().unwrap_or(0);
        let waits: Vec<MessageView> = list
            .into_iter()
            .filter(|m| m.ts >= since && m.ts > last && !m.mine && (direct || m.mentions_me))
            .collect();
        if waits.is_empty() {
            continue;
        }
        total += waits.len();
        out += &format!("\n«{}»\n", work.chats.title(chat));
        let room = MAX_ANSWER.saturating_sub(out.len()) / (chats.len() - i);
        work.listing(
            &mut out,
            &waits,
            Show {
                cut: 400,
                room,
                ..Show::default()
            },
        );
    }
    if work.read_nothing() {
        return Err(work.refusal());
    }
    let head = match total {
        0 => either(
            "Ничего, что явно ждёт ответа пользователя, не нашлось.\n",
            "Nothing that plainly waits for the user's answer was found.\n",
        )
        .to_owned(),
        n => tr!(
            "Возможно, ждут ответа пользователя: {} (упоминают его или в личном чате, и после них он там не писал), время {}. \
             Ответы пользователя в тредах не видны: у сообщений с пометкой «тред» проверьте read_discussion.\n",
            "Possibly waiting for the user's answer: {} (they mention the user or are in a direct chat, and the user wrote \
             nothing there after them), times in {}. The user's answers in threads are not seen: check those marked \
             «thread» with read_discussion.\n",
            messages(n),
            work.now.zone()
        ),
    };
    let scope = Scope {
        chats,
        since: Some(since),
        ..Scope::default()
    };
    Ok(work.finish(head + &out, &scope, &notes))
}

#[cfg(test)]
mod tests {
    use super::super::tests::{call, team};
    use crate::fake::said;
    use mostik_plugin_api::{Lang, MessageView};
    use serde_json::json;

    #[test]
    fn what_waits_is_after_the_users_last_words() {
        let mut host = team();
        host.messages.push(MessageView {
            mentions_me: true,
            ..said("c0a1b2c3d4", 20, "Борис", "Посмотри возврат")
        });
        host.messages.push(MessageView {
            mine: true,
            ..said("c0a1b2ffff", 50, "Я", "Смотрю")
        });
        host.messages.push(MessageView {
            mentions_me: true,
            ..said("c0a1b2ffff", 60, "Вера", "Глянешь?")
        });
        let out = call(&mut host, Lang::En, "waiting_for_me", json!({})).unwrap();
        assert!(
            out.contains("Possibly waiting for the user's answer: 2 messages"),
            "{out}"
        );
        assert!(
            out.contains("«Посмотришь PAY-12?»") && out.contains("«Посмотри возврат»") && !out.contains("Глянешь"),
            "{out}"
        );
        assert_eq!(host.asked[0], "history cd00000001");
        assert!(!out.contains("NOT searched"), "{out}");
    }
}
