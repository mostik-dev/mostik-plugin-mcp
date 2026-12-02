//! The tools. They have no model of their own and decide nothing about meaning: they find, group, order
//! and quote, and always say what they did not look at.

mod access;
mod act;
mod chat;
mod discussions;
mod evidence;
mod file;
mod history;
mod inbox;
mod people;
mod questions;
mod search;
mod trace;
mod wait;

use mostik_plugin_api::guest::Answer;
use mostik_plugin_api::{Heard, MessageView, ToolArgs};

use crate::lang::{chats, either, tr};
use crate::manifest;
use crate::text::{Group, Matcher, groups, one_line};
use crate::time::Now;
use crate::work::{Host, MAX_ANSWER, MAX_CHATS, Scope, Work};

/// The most groups of terms, and synonyms in all of them.
const MAX_GROUPS: usize = 6;
const MAX_TERMS: usize = 60;

/// Answers a call of tool `name`: with a text, a message for a chat, a wait or a request for access.
pub fn act(host: &mut dyn Host, name: &str, args: &ToolArgs, now: Now) -> Result<Answer, String> {
    match name {
        "request_access" => access::request(args),
        "send_message" | "draft_message" => act::message(&mut Work::new(host, now)?, args, name == "draft_message"),
        "wait_for_messages" => {
            let mut work = Work::new(host, now)?;
            match work.chats.is_empty() {
                true => Err(no_chats()),
                false => wait::begin(&mut work, args),
            }
        }
        _ => run(host, name, args, now).map(Answer::Text),
    }
}

/// Answers with what a wait brought.
pub fn heard(host: &mut dyn Host, name: &str, args: &ToolArgs, heard: &Heard, now: Now) -> Result<String, String> {
    match name {
        "wait_for_messages" => wait::answer(&mut Work::new(host, now)?, args, heard),
        _ => Err(tr!("инструмента {name} нет", "no tool {name}")),
    }
}

/// Answers a tool that only reads.
fn run(host: &mut dyn Host, name: &str, args: &ToolArgs, now: Now) -> Result<String, String> {
    let mut work = Work::new(host, now)?;
    if name == "list_sources" {
        return Ok(sources(&work, args.text("query")));
    }
    if work.chats.is_empty() {
        return Err(no_chats());
    }
    match name {
        "search_messages" => search::find(&mut work, args),
        "find_discussions" => discussions::find(&mut work, args),
        "read_discussion" => discussions::read(&mut work, args),
        "read_chat" => chat::read(&mut work, args),
        "statement_history" => history::of(&mut work, args),
        "open_questions" => questions::open(&mut work, args),
        "trace_artifact" => trace::trace(&mut work, args),
        "check_evidence" => evidence::check(&mut work, args),
        "read_file" => file::read(&mut work, args),
        "waiting_for_me" => inbox::waiting(&mut work, args),
        "list_participants" => people::list(&mut work, args),
        _ => Err(tr!("инструмента {name} нет", "no tool {name}")),
    }
}

fn no_chats() -> String {
    tr!(
        "плагину не разрешён ни один чат: попросите доступ через request_access, или пусть пользователь отметит чаты в \
         «Настройки → Плагины», «Доступ к чатам» плагина «{}»",
        "the plugin may read no chat: ask for access with request_access, or let the user pick chats in «Preferences → \
         Plugins», «Chat access» of the plugin «{}»",
        manifest::name()
    )
}

/// `list_sources`: the chats, and the time now. Asks Mostik for nothing but the list.
fn sources(work: &Work, query: Option<&str>) -> String {
    if work.all.is_empty() {
        return tr!("Чатов нет: {}.", "No chats: {}.", no_chats());
    }
    let query = query.map(|q| one_line(q, 80)).filter(|q| !q.is_empty());
    let (head, lines) = match &query {
        None => (
            either(
                "Чаты, которые разрешил пользователь (он может и прекратить доступ):",
                "The chats the user allowed (they may also end the access):",
            )
            .to_owned(),
            work.all.lines(MAX_ANSWER),
        ),
        Some(q) => {
            let found = work.all.matching(q);
            let lines = match found.is_empty() {
                true => tr!(
                    "Ни в одном названии нет слов «{q}»: list_sources без query покажет все.\n",
                    "No title has the words «{q}»: list_sources without query shows them all.\n"
                ),
                false => found.lines(MAX_ANSWER),
            };
            let head = tr!(
                "Чаты со словами «{q}» в названии (всего разрешено {}):",
                "Chats with the words «{q}» in the title ({} allowed in all):",
                chats(work.all.len())
            );
            (head, lines)
        }
    };
    let write = match work.writable.is_empty() {
        true => either(" Писать нельзя ни в один чат.", " Writing is allowed in no chat."),
        false => either(
            " Писать можно только там, где есть пометка «писать». В личных чатах пишут без reply_to.",
            " Writing is allowed only where it is marked «write». In direct chats write without reply_to.",
        ),
    };
    let many = match work.chats.len() > MAX_CHATS {
        true => tr!(
            " За вызов смотрится не больше {MAX_CHATS} чатов: называйте нужные в chats.",
            " A call looks at no more than {MAX_CHATS} chats: name the ones needed in chats."
        ),
        false => String::new(),
    };
    let now = work.now;
    tr!(
        "{head}\n{lines}\nСейчас {} ({}). Других чатов плагин не видит: если задачу обсуждали не здесь, попросите доступ \
         через request_access.{write}{many}",
        "{head}\n{lines}\nIt is {} now ({}). The plugin sees no other chats: if the task was discussed elsewhere, ask \
         for access with request_access.{write}{many}",
        now.at(now.ts()),
        now.zone()
    )
}

/// The chats, the period and the author a call is about.
fn scope(work: &Work, args: &ToolArgs) -> Result<Scope, String> {
    let time = |name: &str, end| args.text(name).map(|s| work.now.parse(s, end)).transpose();
    let mut chats = work.chats.pick(&args.texts("chats"))?;
    let over = chats.split_off(chats.len().min(MAX_CHATS)).len();
    let scope = Scope {
        chats,
        over,
        since: time("since", false)?,
        until: time("until", true)?,
        author: args.text("author").map(Scope::author).filter(|a| !a.is_empty()),
    };
    match (scope.since, scope.until) {
        (Some(since), Some(until)) if since >= until => {
            Err(either("since позже until", "since is later than until").into())
        }
        _ => Ok(scope),
    }
}

/// The groups of `terms`, which a tool may need.
fn terms(args: &ToolArgs, needed: bool) -> Result<Vec<Group>, String> {
    let found = groups(&args.texts("terms"));
    if found.iter().map(Vec::len).sum::<usize>() > MAX_TERMS {
        return Err(tr!(
            "не больше {MAX_TERMS} синонимов в terms за раз",
            "no more than {MAX_TERMS} synonyms in terms at a time"
        ));
    }
    match found.len() {
        0 if needed => Err(either(
            "terms пуст: напишите хотя бы одну группу, например «оплата|платёж|payment»",
            "terms is empty: write at least one group, for example «payment|charge|invoice»",
        )
        .into()),
        n if n > MAX_GROUPS => Err(tr!(
            "не больше {MAX_GROUPS} групп в terms",
            "no more than {MAX_GROUPS} groups in terms"
        )),
        _ => Ok(found),
    }
}

fn limit(args: &ToolArgs, default: usize) -> usize {
    args.integer("limit")
        .and_then(|n| usize::try_from(n).ok())
        .unwrap_or(default)
}

/// A message found, with the groups it has (as bits) and their terms.
pub struct Hit {
    pub m: MessageView,
    pub bits: u32,
    pub terms: Vec<String>,
}

/// Searches the server for the terms of the first group, which the agent was told to make the most telling,
/// and for the first of the second when the first is a lone term, as far as the call has requests. Gives
/// what was found in the scope, oldest first, and the terms not asked for, in words for the coverage.
fn hits(work: &mut Work, scope: &Scope, groups: &[Group], matcher: &Matcher) -> Result<(Vec<Hit>, String), String> {
    let second = groups.get(1).filter(|_| groups[0].len() == 1).and_then(|g| g.first());
    let wanted: Vec<(u32, &str)> = groups[0]
        .iter()
        .map(|t| (0, t.text.as_str()))
        .chain(second.map(|t| (1, t.text.as_str())))
        .collect();
    let (asked, left) = wanted.split_at(wanted.len().min(work.queries_for(&scope.chats).max(1)));
    // Each message found once, with the groups it was found for: the server knows more forms of a word
    // than the stems here.
    let mut found: Vec<(MessageView, u32)> = Vec::new();
    for (group, query) in asked {
        found.extend(work.search(&scope.chats, query).into_iter().map(|m| (m, 1 << group)));
    }
    if work.all_refused() {
        return Err(work.refusal());
    }
    found.sort_by(|(a, _), (b, _)| (a.ts, a.thread, &a.chat).cmp(&(b.ts, b.thread, &b.chat)));
    found.dedup_by(|(a, bits), (b, kept)| {
        let same = a.ts == b.ts && a.thread == b.thread && a.chat == b.chat;
        if same {
            *kept |= *bits;
        }
        same
    });
    let hits = found
        .into_iter()
        .filter(|(m, _)| scope.has(m))
        .map(|(m, asked)| {
            let (bits, terms) = matcher.matches(&m);
            Hit {
                m,
                bits: bits | asked,
                terms,
            }
        })
        .collect();
    let left: Vec<String> = left.iter().map(|(_, t)| one_line(t, 80)).collect();
    let left = match left.is_empty() {
        true => String::new(),
        false => tr!(
            "Не запрошены (запросы вызова кончились, вызовите отдельно или с меньшим числом чатов): «{}».",
            "Not asked for (the call's requests ran out, call separately or with fewer chats): «{}».",
            left.join("», «")
        ),
    };
    Ok((hits, left))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::fake::{Fake, chat, now, said};
    use mostik_plugin_api::{ChatView, Lang, guest::in_lang};
    use serde_json::{Value, json};

    pub fn args(v: Value) -> ToolArgs {
        ToolArgs(v.as_object().cloned().unwrap_or_default())
    }

    /// The text a tool answers in `lang`, or why it failed.
    pub fn call(host: &mut Fake, lang: Lang, name: &str, v: Value) -> Result<String, String> {
        in_lang(lang, || match act(host, name, &args(v), now())? {
            Answer::Text(text) => Ok(text),
            other => Ok(format!("{other:?}")),
        })
    }

    pub fn team() -> Fake {
        let mut direct = chat("cd00000001", "Анна");
        direct.direct = true;
        direct.write = true;
        let mut dev = chat("c0a1b2c3d4", "Оплата: разработка");
        dev.write = true;
        dev.unasked = true;
        let chats = vec![
            dev,
            chat("c0a1b2ffff", "Оплата: поддержка"),
            direct,
            ChatView {
                read: false,
                write: true,
                ..chat("c9e8d7c6b5", "Релизы")
            },
        ];
        let messages = vec![
            said(
                "c0a1b2c3d4",
                300,
                "Анна Петрова",
                "Возврат денег делаем только по заявке",
            ),
            said("c0a1b2c3d4", 290, "Борис", "Срок возврата 14 дней?"),
            said("c0a1b2c3d4", 280, "Анна Петрова", "Да, 14 дней, решили"),
            said("c0a1b2ffff", 100, "Вера", "Клиент просит возврат, что делать?"),
            said("cd00000001", 10, "Анна", "Посмотришь PAY-12?"),
        ];
        Fake::new(chats, messages)
    }

    #[test]
    fn the_chats_are_listed_with_their_rights() {
        let mut host = team();
        let out = call(&mut host, Lang::Ru, "list_sources", json!({})).unwrap();
        for line in [
            "c0a1b2c «Оплата: разработка» {писать: без вопроса}",
            "c0a1b2f «Оплата: поддержка»\n",
            "cd0000 «Анна» {личный, писать: с подтверждением}",
            "c9e8d7 «Релизы» {только писать, писать: с подтверждением}",
            "Сейчас 01.12.2026 02:30 (UTC+03:00)",
        ] {
            assert!(out.contains(line), "{line}\n{out}");
        }
        assert!(host.asked.is_empty());
        let found = call(&mut host, Lang::En, "list_sources", json!({"query": "поддержке"})).unwrap();
        assert!(
            found.contains("«Оплата: поддержка»") && !found.contains("разработка"),
            "{found}"
        );
        let none = call(&mut Fake::default(), Lang::En, "search_messages", json!({"query": "x"})).unwrap_err();
        assert!(none.contains("request_access"));
    }

    #[test]
    fn both_languages_give_the_same_refs_and_numbers() {
        let refs = |s: &str| -> Vec<String> {
            let found = s
                .split('[')
                .skip(1)
                .filter_map(|r| r.split_once(']').map(|(r, _)| r.to_owned()));
            found.filter(|r| r.contains(':')).collect()
        };
        let digits = |s: &str| -> Vec<String> {
            s.split(|c: char| !c.is_ascii_digit())
                .filter(|d| !d.is_empty())
                .map(str::to_owned)
                .collect()
        };
        for (name, v) in [
            ("search_messages", json!({"query": "возврат"})),
            ("find_discussions", json!({"terms": ["возврат|refund", "срок"]})),
            ("statement_history", json!({"terms": ["возврат"]})),
            ("open_questions", json!({"terms": ["возврат"]})),
            ("waiting_for_me", json!({})),
        ] {
            let [ru, en] = Lang::ALL.map(|l| call(&mut team(), l, name, v.clone()).unwrap());
            assert!(!refs(&ru).is_empty() || name == "waiting_for_me", "{name}: {ru}");
            assert_eq!(refs(&ru), refs(&en), "{name}");
            // Dates are written in two ways: their numbers are the same, in another order.
            let sorted = |mut d: Vec<String>| {
                d.sort();
                d
            };
            assert_eq!(sorted(digits(&ru)), sorted(digits(&en)), "{name}\n{ru}\n{en}");
        }
    }

    #[test]
    fn a_scope_is_checked() {
        let mut host = team();
        let told = |v| call(&mut team(), Lang::En, "search_messages", v).unwrap_err();
        assert!(told(json!({"query": "x", "since": "soon"})).contains("is not a time"));
        assert!(told(json!({"query": "x", "since": "today", "until": "2026-11-01"})).contains("since is later"));
        assert!(told(json!({"query": "x", "chats": ["бухгалтерия"]})).contains("no chat «бухгалтерия»"));
        assert!(
            call(
                &mut host,
                Lang::En,
                "search_messages",
                json!({"query": "возврат", "chats": ["Релизы"]})
            )
            .is_err()
        );
    }
}
