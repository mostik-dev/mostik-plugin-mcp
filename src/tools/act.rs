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
                    work.thread_ref(&chat, parent)
                ));
            }
            Some(parent)
        }
    };
    Ok(Answer::Message { chat, thread, text })
}

/// Code fence languages: Mostik shows none, so they are dropped; any other word is code.
const LANGUAGES: &[&str] = &[
    "bash",
    "c",
    "c++",
    "cpp",
    "cs",
    "csharp",
    "css",
    "csv",
    "diff",
    "dockerfile",
    "go",
    "graphql",
    "html",
    "http",
    "ini",
    "java",
    "javascript",
    "js",
    "json",
    "jsx",
    "kotlin",
    "kt",
    "log",
    "lua",
    "makefile",
    "markdown",
    "md",
    "nginx",
    "patch",
    "php",
    "plaintext",
    "powershell",
    "proto",
    "ps1",
    "py",
    "python",
    "rb",
    "ruby",
    "rust",
    "rs",
    "scala",
    "sh",
    "shell",
    "sql",
    "swift",
    "text",
    "toml",
    "ts",
    "tsx",
    "txt",
    "typescript",
    "xml",
    "yaml",
    "yml",
    "zsh",
];

/// Normalizes `text` as Mostik accepts it: no leading/trailing space, no tabs, no indents or double
/// spaces outside code, single blank lines, none around code blocks, fences on their own lines.
/// Anything that would lose content is refused.
fn tidy(text: &str) -> Result<String, String> {
    let bad = || {
        either(
            "блок кода: ``` отдельной строкой до кода и после него, в другом месте ``` не ставьте",
            "a code block: ``` on a line of its own before the code and after it, and nowhere else",
        )
        .to_owned()
    };
    let (mut code, mut out) = (false, Vec::<String>::new());
    for line in text.trim().lines() {
        if let Some(rest) = line.trim().strip_prefix("```") {
            let language = !code && LANGUAGES.contains(&rest.to_lowercase().as_str());
            if !(rest.is_empty() || language) || code && out.last().is_some_and(|l| l == "```") {
                return Err(bad());
            }
            // No blank line before an opening or after a closing fence.
            if !code {
                while out.last().is_some_and(String::is_empty) {
                    out.pop();
                }
            }
            code = !code;
            out.push("```".into());
            continue;
        }
        if line.contains("```") {
            return Err(bad());
        }
        let line = match code {
            true => line.trim_end().replace('\t', "    "),
            false => prose(line),
        };
        let after_fence = !code && out.last().is_some_and(|l| l == "```");
        if line.is_empty() && (out.last().is_some_and(String::is_empty) || after_fence) {
            continue;
        }
        out.push(line);
    }
    if code {
        return Err(bad());
    }
    Ok(out.join("\n").trim().to_owned())
}

/// Collapses spaces outside inline code.
fn prose(line: &str) -> String {
    spaced(line).trim().to_owned()
}

/// Inline markers, paired as Mostik does: first closing match around non-empty text.
const MARKERS: [&str; 5] = ["`", "**", "__", "~~", "++"];

/// Collapses spaces outside inline code, parsing markup like Mostik: marker pairs, `[caption](address)`
/// links and word-initial bare addresses are taken whole.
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
        i += link_len(rest)
            .or_else(|| word_start.then(|| url_len(rest)).flatten())
            .unwrap_or_else(|| rest.chars().next().map_or(1, char::len_utf8));
    }
    out + &squeeze(&text[plain..])
}

/// Collapses runs of spaces.
fn squeeze(s: &str) -> String {
    let (mut out, mut gap) = (String::new(), false);
    for c in s.chars() {
        if c.is_whitespace() {
            gap = true;
            continue;
        }
        if gap {
            out.push(' ');
        }
        gap = false;
        out.push(c);
    }
    if gap {
        out.push(' ');
    }
    out
}

/// Length of a `[caption](address)` link at the start of `rest`, as Mostik finds it: one-line caption
/// without `[`, `http(s)` or `mailto` address, optional `"title"`.
fn link_len(rest: &str) -> Option<usize> {
    let caption = rest.strip_prefix('[')?;
    let mid = caption.find("](")?;
    if mid == 0 || caption[..mid].contains(['[', '\n']) {
        return None;
    }
    let target = &caption[mid + 2..];
    let end = target.find(')')?;
    let target = &target[..end];
    if !["http://", "https://", "mailto:"].iter().any(|p| starts_ci(target, p)) {
        return None;
    }
    if let Some(space) = target.find(|c: char| c.is_whitespace() || c.is_control()) {
        let title = &target[space..];
        let quoted = title.len() >= 3 && title.starts_with(" \"") && title.ends_with('"');
        if space == 0 || !quoted || title.contains('\n') {
            return None;
        }
    }
    Some(1 + mid + 2 + end + 1)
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
            tidy("See:\n\n```rust\nfn  x() {\n\tbody  \n}\n```\n\nDone."),
            "See:\n```\nfn  x() {\n    body\n}\n```\nDone."
        );
        assert_eq!(tidy("One\n\n\n\nTwo"), "One\n\nTwo");
        assert_eq!(tidy("```\na\n\n\nb\n```"), "```\na\n\nb\n```");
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
        assert_eq!(
            tidy("[a  `b](https://e.org)  `c  d`  [x](http)  `e  f`"),
            "[a `b](https://e.org) `c  d` [x](http) `e  f`"
        );
        assert_eq!(tidy("xhttps://e.org/`a  b`"), "xhttps://e.org/`a  b`");
        for bad in [
            "So:\n```cargo build```\nok",
            "```ls\n```",
            "```\ncode\n``` and",
            "```\ncode",
            "run ```ls``` now",
            "```rust\n```",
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
    }
}
