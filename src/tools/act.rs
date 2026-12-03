//! `send_message`, `draft_message`. Prefix, consent and limits are Mostik's job.

use mostik_plugin_api::ToolArgs;
use mostik_plugin_api::guest::Answer;

use crate::lang::{either, tr};
use crate::work::Work;

pub fn message(work: &mut Work, args: &ToolArgs, draft: bool) -> Result<Answer, String> {
    let text = tidy(args.text("text").unwrap_or_default())?;
    if text.is_empty() {
        return Err(either("text пуст", "text is empty").into());
    }
    // Outside code there are none.
    if !draft && text.contains("\n\n\n") {
        return Err(either(
            "в коде больше одной пустой строки подряд: Мостик так не отправит, оставьте одну",
            "more than one blank line in a row in code: Mostik does not send that, leave one",
        )
        .into());
    }
    let allowed = if draft { &work.all } else { &work.writable };
    if allowed.is_empty() {
        return Err(either(
            "писать не разрешено ни в одном чате: попросите пользователя разрешить отправку в нужном чате (настройки, раздел \
             «Плагины», «Доступ к чатам») или через request_access",
            "writing is allowed in no chat: ask the user to allow sending in the chat needed (Preferences, section «Plugins», \
             «Chat access») or with request_access",
        )
        .into());
    }
    // Match among all chats, so a read-only one is not swapped for a namesake.
    let reply = args.text("reply_to").map(|s| work.all.parse(s)).transpose()?;
    let chat = args.text("chat").map(|s| work.all.exact(s)).transpose()?;
    let chat = match (chat, &reply) {
        (Some(chat), Some(r)) if r.chat != chat => {
            return Err(either("reply_to не из этого чата", "reply_to is not of this chat").into());
        }
        (Some(chat), _) => chat,
        (None, Some(r)) => r.chat.clone(),
        (None, None) => return Err(either("укажите chat или reply_to", "give chat or reply_to").into()),
    };
    if !allowed.has(&chat) {
        return Err(tr!(
            "писать в «{}» не разрешено: попросите пользователя разрешить отправку в этом чате (настройки, раздел «Плагины», \
             «Доступ к чатам») или через request_access",
            "writing in «{}» is not allowed: ask the user to allow sending in this chat (Preferences, section «Plugins», «Chat \
             access») or with request_access",
            work.all.title(&chat)
        ));
    }
    let thread = match reply {
        None => None,
        Some(r) => {
            if work.all.get(&chat).is_some_and(|c| c.direct) {
                return Err(either(
                    "в личных чатах тредов нет: напишите в сам чат, без reply_to",
                    "direct chats have no threads: write to the chat itself, without reply_to",
                )
                .into());
            }
            // A thread under a deleted message would be invisible.
            if !work.chats.has(&chat) {
                return Err(either(
                    "ответить в тред можно только в чате, который разрешено читать; напишите в сам чат, без reply_to",
                    "a reply in a thread needs the right to read the chat; write to the chat itself, without reply_to",
                )
                .into());
            }
            let parent = r.thread.unwrap_or(r.ts);
            let page = work.after(&chat, parent - 1, 1).ok_or_else(|| work.refusal())?;
            if !page.messages.iter().any(|m| m.ts == parent) {
                return Err(tr!(
                    "сообщения {} нет: найдите его снова",
                    "there is no message {}: find it again",
                    work.chats.ref_of(&chat, None, parent)
                ));
            }
            Some(parent)
        }
    };
    Ok(Answer::Message { chat, thread, text })
}

/// Normalizes the text outside code as Mostik accepts it: no tabs, indents, double spaces or spaces at
/// line ends, single blank lines, none around code blocks, fences on their own lines. Code goes as
/// written: what Mostik would refuse or change in it is refused, as is anything that would lose content.
fn tidy(text: &str) -> Result<String, String> {
    let bad = || {
        either(
            "блок кода: ``` отдельной строкой до кода и после него, в другом месте ``` не ставьте",
            "a code block: ``` on a line of its own before the code and after it, and nowhere else",
        )
        .to_owned()
    };
    // Mostik shows a word after the opening fence as code, so a language name goes.
    let tag = |s: &str| s.len() <= 20 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"_+#.-".contains(&b));
    let (mut code, mut out, mut prose) = (false, Vec::<String>::new(), Vec::<&str>::new());
    for line in text.trim().lines() {
        if let Some(rest) = line.trim().strip_prefix("```") {
            if !(rest.is_empty() || !code && tag(rest.trim())) || code && out.last().is_some_and(|l| l == "```") {
                return Err(bad());
            }
            if !code {
                tidy_prose(&mut out, &mut prose);
            }
            code = !code;
            out.push("```".into());
            continue;
        }
        if line.contains("```") {
            return Err(bad());
        }
        match code {
            true => out.push(line.into()),
            false => prose.push(line),
        }
    }
    if code {
        return Err(bad());
    }
    tidy_prose(&mut out, &mut prose);
    // Only code may still have these.
    let out = out.join("\n");
    if out.contains('\t') {
        return Err(either(
            "табуляция в коде: отступы делайте пробелами",
            "a tab in code: indent with spaces",
        )
        .into());
    }
    if out.lines().any(|l| l.trim_end() != l) {
        return Err(either(
            "пробелы в конце строки кода: Мостик их уберёт, уберите их сами",
            "spaces at the end of a line of code: Mostik drops them, remove them",
        )
        .into());
    }
    Ok(out)
}

/// Tidies the lines of text between fences as one block: Mostik pairs markup over a whole block.
/// Blank lines around a code block go.
fn tidy_prose(out: &mut Vec<String>, prose: &mut Vec<&str>) {
    let block = spaced(&prose.join("\n"));
    prose.clear();
    if !block.trim().is_empty() {
        out.push(block.trim().to_owned());
    }
}

/// Inline markers, paired as Mostik does: first closing match around non-empty text.
const MARKERS: [&str; 5] = ["`", "**", "__", "~~", "++"];

/// Collapses spaces outside inline code, parsing markup like Mostik: marker pairs and word-initial bare
/// addresses are taken whole. Code keeps its spaces, also at the start of a line.
fn spaced(text: &str) -> String {
    let (mut out, mut plain, mut i) = (String::new(), 0, 0);
    while i < text.len() {
        let rest = &text[i..];
        let pair = MARKERS.iter().find_map(|m| {
            let inner = rest.strip_prefix(m)?.find(m)?;
            (inner > 0).then_some((*m, m.len() * 2 + inner))
        });
        if let Some((marker, len)) = pair {
            if marker == "`" {
                out += &squeeze(&text[plain..i]);
                out += &rest[..len];
                plain = i + len;
            }
            i += len;
            continue;
        }
        let word_start = text[..i].chars().next_back().is_none_or(|c| !c.is_alphanumeric());
        i += word_start
            .then(|| url_len(rest))
            .flatten()
            .unwrap_or_else(|| rest.chars().next().map_or(1, char::len_utf8));
    }
    out + &squeeze(&text[plain..])
}

/// Turns each run of whitespace into a space, or into a line break or one blank line if it has breaks.
fn squeeze(s: &str) -> String {
    let (mut out, mut gap) = (String::new(), None);
    for c in s.chars().map(Some).chain([None]) {
        match c {
            Some(c) if c.is_whitespace() => *gap.get_or_insert(0) += usize::from(c == '\n'),
            c => {
                if let Some(breaks) = gap.take() {
                    out += [" ", "\n", "\n\n"][breaks.min(2)];
                }
                out.extend(c);
            }
        }
    }
    out
}

/// Length of a bare `http(s)://` address, as Mostik finds it: up to space, `<`, `>` or `"`, minus trailing
/// punctuation and unmatched `)`.
fn url_len(rest: &str) -> Option<usize> {
    if !["http://", "https://"].iter().any(|p| starts_ci(rest, p)) {
        return None;
    }
    let url = &rest[..rest
        .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"'))
        .unwrap_or(rest.len())];
    let opened = url.matches('(').count();
    let (mut closed, mut end) = (url.matches(')').count(), url.len());
    while let Some(last) = url[..end].chars().next_back() {
        let unbalanced = last == ')' && opened < closed;
        if !(matches!(last, '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '»') || unbalanced) {
            break;
        }
        end -= last.len_utf8();
        closed -= usize::from(last == ')');
    }
    (end > "https://".len()).then_some(end)
}

fn starts_ci(s: &str, prefix: &str) -> bool {
    s.get(..prefix.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
}

#[cfg(test)]
mod tests {
    use super::super::tests::{call, team};
    use super::*;
    use mostik_plugin_api::Lang;
    use serde_json::json;

    #[test]
    fn spaces_that_do_not_show_go_and_nothing_else() {
        let tidy = |s| tidy(s).unwrap();
        assert_eq!(tidy("  One  two \n\n  - nested\tx  "), "One two\n\n- nested x");
        assert_eq!(
            tidy("See:\n\n```rust\nfn  x() {\n    body\n}\n```\n\nDone."),
            "See:\n```\nfn  x() {\n    body\n}\n```\nDone."
        );
        assert_eq!(tidy("One\n\n\n\nTwo"), "One\n\nTwo");
        // Code goes as written, blank lines too: a send refuses more than one in a row, a draft takes them.
        assert_eq!(tidy("```\na\n\n\nb\n```"), "```\na\n\n\nb\n```");
        assert_eq!(tidy("  run  `printf 'a  b'`  now  `x` "), "run `printf 'a  b'` now `x`");
        assert_eq!(tidy("a  `b  c"), "a `b c");
        assert_eq!(tidy("**literal `**  and `x  y`"), "**literal `** and `x  y`");
        assert_eq!(tidy("a`b  c`  d"), "a`b  c` d");
        assert_eq!(
            tidy("`x = 2 **  3`  and  **bold  `c  d`**"),
            "`x = 2 **  3` and **bold `c d`**"
        );
        assert_eq!(
            tidy("https://example.org/c++  `printf 'a  b'; c++`"),
            "https://example.org/c++ `printf 'a  b'; c++`"
        );
        assert_eq!(tidy("xhttps://e.org/`a  b`"), "xhttps://e.org/`a  b`");
        // Mostik pairs markers over the whole text between fences, not line by line.
        assert_eq!(
            tidy("Шаг 1: открой `config\nШаг 2: выполни `make  all`"),
            "Шаг 1: открой `config\nШаг 2: выполни `make all`"
        );
        assert_eq!(
            tidy("Run:\n  `git log\n    --oneline`  now\n```\nx\n```\n  `a\n```\ny  z\n```"),
            "Run:\n`git log\n    --oneline` now\n```\nx\n```\n`a\n```\ny  z\n```"
        );
        // A language name after the opening fence goes, whatever it is.
        for tag in ["hcl", "console", "mermaid", "jsonc", "dart", "c#", "objective-c"] {
            assert_eq!(
                super::tidy(&format!("```{tag}\nx\n```")).unwrap(),
                "```\nx\n```",
                "{tag}"
            );
        }
        for bad in [
            "So:\n```cargo build```\nok",
            "```ls\n```",
            "```\ncode\n``` and",
            "```\ncode",
            "run ```ls``` now",
            "```rust\n```",
            "```rust ignore\nx\n```",
            "```\nx\n```rust",
            "```\n\tx\n```",
            "```\nx  \n```",
            "run `a\tb`",
        ] {
            assert!(super::tidy(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_message_goes_only_where_it_may() {
        let mut host = team();
        let sent = call(
            &mut host,
            Lang::En,
            "send_message",
            json!({"text": " Готово  ", "chat": "Оплата: разработка"}),
        )
        .unwrap();
        assert!(
            sent.starts_with("Message { chat: \"c0a1b2c3d4\", thread: None, text: \"Готово\""),
            "{sent}"
        );
        let told = |v| call(&mut team(), Lang::En, "send_message", v).unwrap_err();
        assert!(told(json!({"text": "x", "chat": "разработка"})).contains("no chat «разработка»"));
        assert!(told(json!({"text": "x", "chat": "Оплата: поддержка"})).contains("is not allowed"));
        assert!(told(json!({"text": "x"})).contains("give chat or reply_to"));
        let refs = crate::refs::Chats::of(&host.chats, |_| true);
        let direct = refs.name(&host.messages[4]);
        assert!(told(json!({"text": "x", "reply_to": direct})).contains("direct chats have no threads"));
        let root = refs.name(&host.messages[0]);
        let mut host = team();
        let reply = call(
            &mut host,
            Lang::En,
            "send_message",
            json!({"text": "x", "reply_to": root}),
        )
        .unwrap();
        assert!(
            reply.contains(&format!("thread: Some({})", host.messages[0].ts)),
            "{reply}"
        );
        // Drafts are allowed where sending is not.
        let draft = call(
            &mut team(),
            Lang::En,
            "draft_message",
            json!({"text": "x", "chat": "Оплата: поддержка"}),
        )
        .unwrap();
        assert!(draft.starts_with("Message { chat: \"c0a1b2ffff\""), "{draft}");
        let spaced = json!({"text": "```\na\n\n\nb\n```", "chat": "Оплата: разработка"});
        assert!(told(spaced.clone()).contains("more than one blank line in a row in code"));
        assert!(call(&mut team(), Lang::En, "draft_message", spaced).is_ok());
    }
}
