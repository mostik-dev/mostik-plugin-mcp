//! `open_questions`: questions and how they stand. A question is the best cheap sign of a requirement, and
//! one in five is left without an answer.

use std::collections::BTreeSet;

use mostik_plugin_api::{MessageView, ToolArgs};

use super::discussions::{Discussion, clustered, expand};
use super::{hits, limit, scope, terms};
use crate::cues::question;
use crate::lang::{either, plural, tr};
use crate::text::{Matcher, groups_text};
use crate::work::{EPISODE_GAP, Key, MAX_ANSWER, PAGE, Scope, Work, key, merged, thread_of};

/// How a question stands, by what follows it.
#[derive(Debug, Clone, PartialEq)]
enum Standing {
    Unanswered,
    /// Only questions back.
    Asked,
    /// Something said after it that may answer it.
    Answered(Box<MessageView>),
    /// Its thread has replies, which were not read.
    Unread(u32),
    /// What came after it was not read.
    NotRead,
}

/// The most pages of one chat read, and requests kept from searches for reading around what was found.
const PAGES: usize = 4;
const READS: usize = 4;

pub fn open(work: &mut Work, args: &ToolArgs) -> Result<String, String> {
    let scope = scope(work, args)?;
    let limit = limit(args, 25);
    let groups = terms(args, false)?;
    let mut notes = Vec::new();
    // Of a topic, the messages after which what came was read; of a chat, all up to the end of the period.
    let mut followed: Option<BTreeSet<Key>> = None;
    let (list, about) = if groups.is_empty() {
        let [chat] = &scope.chats[..] else {
            return Err(either(
                "укажите terms (тему) или один чат в chats: все чаты целиком не читаются",
                "give terms (a topic) or one chat in chats: all the chats are not read whole",
            )
            .into());
        };
        let (list, more) = latest(work, chat, &scope)?;
        if let (true, Some(first)) = (more, list.first()) {
            notes.push(tr!(
                "Раньше в чате есть ещё: повторите с until={}.",
                "There is more in the chat before: repeat with until={}.",
                work.now.exact(first.ts)
            ));
        }
        let from = list
            .first()
            .map(|m| tr!(" с {}", " since {}", work.now.at(m.ts)))
            .unwrap_or_default();
        (list, tr!("в «{}»{from}", "in «{}»{from}", work.chats.title(chat)))
    } else {
        let matcher = Matcher::new(&groups);
        work.keep_for_reads(READS);
        let (hits, left) = hits(work, &scope, &groups, &matcher)?;
        work.keep_for_reads(0);
        let mut found = clustered(hits);
        expand(work, &mut found, &matcher);
        notes.extend([left, matcher.note()]);
        followed = Some(
            found
                .iter()
                .flat_map(|d| d.messages().into_iter().filter(|m| d.followed(m)).map(key))
                .collect(),
        );
        let unread = found.iter().filter(|d| d.all.is_none()).count();
        if unread > 0 {
            notes.push(tr!(
                "Вокруг {} не читалось: ответ мог быть рядом (сузьте terms, chats или период).",
                "What is around {} was not read: the answer may be there (narrow terms, chats or the period).",
                plural(
                    unread,
                    ["обсуждения", "обсуждений", "обсуждений"],
                    ["discussion", "discussions"]
                )
            ));
        }
        (
            merged(found.into_iter().map(Discussion::into_messages)),
            tr!("вокруг {}", "around {}", groups_text(&groups)),
        )
    };
    let stand = standing(&list, &scope, followed.as_ref());
    let mut out = tr!(
        "Вопросы {about}: {}. Вопрос узнаётся по «?» и словам, ответ по месту: ответить могли в другом чате или на \
         созвоне, а реплика рядом может быть не об этом. Время {}.\n",
        "Questions {about}: {}. A question is told by «?» and by words, an answer by its place: it may have been \
         answered in another chat or on a call, and a message beside it may be about something else. Times in {}.\n",
        stand.len(),
        work.now.zone()
    );
    type Is = fn(&Standing) -> bool;
    let kinds: [(&str, Is); 5] = [
        (either("Без ответа", "Without an answer"), |s| {
            *s == Standing::Unanswered
        }),
        (
            either("Только встречный вопрос", "Only a counter-question"),
            |s| *s == Standing::Asked,
        ),
        (
            either("Ответы в треде, не прочитаны", "Replies in the thread, not read"),
            |s| matches!(s, Standing::Unread(_)),
        ),
        (
            either("Что было после, не прочитано", "What came after, not read"),
            |s| *s == Standing::NotRead,
        ),
        (
            either(
                "Есть кандидат в ответы (проверьте)",
                "With a candidate answer (check it)",
            ),
            |s| matches!(s, Standing::Answered(_)),
        ),
    ];
    for (head, is) in kinds {
        let of: Vec<&(MessageView, Standing)> = stand.iter().filter(|(_, s)| is(s)).collect();
        if of.is_empty() {
            continue;
        }
        out += &format!("\n{head}: {}\n", of.len());
        for (i, (m, s)) in of.iter().enumerate() {
            if i == limit || out.len() > MAX_ANSWER * 9 / 10 {
                out += &tr!(
                    "… ещё {}: сузьте период или тему\n",
                    "… {} more: narrow the period or the topic\n",
                    of.len() - i
                );
                break;
            }
            out += &format!(
                "{} «{}» {}\n",
                work.now.date(m.ts),
                work.chats.title(&m.chat),
                work.line(m, 300, false)
            );
            if let Standing::Answered(answer) = s {
                out += &format!("    ↳ {}\n", work.line(answer, 220, false));
            }
        }
    }
    Ok(work.finish(out, &scope, &notes))
}

/// The latest pages of a chat in the period, and whether there is more before them.
fn latest(work: &mut Work, chat: &str, scope: &Scope) -> Result<(Vec<MessageView>, bool), String> {
    let (mut list, mut before) = (Vec::new(), scope.until);
    for _ in 0..PAGES {
        let Some(page) = work.history(chat, before, PAGE) else {
            return match list.is_empty() {
                true => Err(work.refusal()),
                false => Ok((list, true)),
            };
        };
        list = merged([page.messages, list]);
        before = page.more;
        if page.more.is_none_or(|at| scope.since.is_some_and(|s| at <= s)) {
            return Ok((list, false));
        }
    }
    Ok((list, true))
}

/// The questions of `list` (oldest first) in the scope and how each stands, the latest first. What came
/// after the messages of `followed` was read; without it, all that came up to the end of the period.
fn standing(list: &[MessageView], scope: &Scope, followed: Option<&BTreeSet<Key>>) -> Vec<(MessageView, Standing)> {
    let asks: Vec<bool> = list.iter().map(|m| question(&m.text)).collect();
    let mut out = Vec::new();
    for (i, m) in list.iter().enumerate().filter(|(i, m)| asks[*i] && scope.has(m)) {
        let mut stands = standing_of(m, &list[i + 1..], &asks[i + 1..]);
        let read = match followed {
            Some(followed) => followed.contains(&key(m)),
            None => scope.until.is_none_or(|until| until.saturating_sub(m.ts) > EPISODE_GAP),
        };
        if !read && matches!(stands, Standing::Unanswered | Standing::Asked) {
            stands = Standing::NotRead;
        }
        out.push((m.clone(), stands));
    }
    out.reverse();
    out
}

fn standing_of(m: &MessageView, later: &[MessageView], asks: &[bool]) -> Standing {
    let thread = thread_of(m);
    let start: String = m.text.chars().take(30).collect();
    let answers = |r: &MessageView| {
        let quotes = r.quote.as_ref().is_some_and(|q| {
            // A part of a message is quoted with … where it is cut.
            let part = q.text.trim_matches('…');
            !part.is_empty() && q.author == m.author && (part.starts_with(&start) || m.text.contains(part))
        });
        let replies = thread.is_some() && r.thread == thread;
        let near = thread.is_none() && r.thread.is_none() && r.ts - m.ts <= EPISODE_GAP;
        r.chat == m.chat && r.author != m.author && (quotes || replies || near) && !r.text.trim().is_empty()
    };
    let mut asked = false;
    for (r, asks) in later.iter().zip(asks).filter(|(r, _)| answers(r)) {
        if !asks {
            return Standing::Answered(Box::new(r.clone()));
        }
        asked = true;
    }
    match (asked, m.replies) {
        (true, _) => Standing::Asked,
        (false, n) if n > 0 => Standing::Unread(n),
        _ => Standing::Unanswered,
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::call;
    use super::*;
    use crate::fake::{Fake, chat, said};
    use mostik_plugin_api::{Lang, QuoteView};
    use serde_json::json;

    fn of(list: &[MessageView]) -> Standing {
        let asks: Vec<bool> = list.iter().map(|m| question(&m.text)).collect();
        standing_of(&list[0], &list[1..], &asks[1..])
    }

    #[test]
    fn an_answer_is_guessed_by_its_place() {
        let q = said("c", 100, "А", "Срок какой?");
        assert_eq!(of(std::slice::from_ref(&q)), Standing::Unanswered);
        assert_eq!(of(&[q.clone(), said("c", 99, "А", "ау")]), Standing::Unanswered);
        assert_eq!(of(&[q.clone(), said("c", 40, "Б", "Пятница")]), Standing::Unanswered);
        assert_eq!(of(&[q.clone(), said("c", 99, "Б", "А зачем?")]), Standing::Asked);
        let answer = said("c", 98, "Б", "Пятница");
        assert_eq!(
            of(&[q.clone(), said("c", 99, "Б", "А зачем?"), answer.clone()]),
            Standing::Answered(Box::new(answer))
        );
        let mut late = said("c", 10, "Б", "Пятница");
        late.quote = Some(QuoteView {
            author: "А".into(),
            text: "Срок какой?".into(),
        });
        assert!(matches!(of(&[q.clone(), late]), Standing::Answered(_)));
        let mut root = q.clone();
        root.replies = 2;
        assert_eq!(of(&[root.clone(), said("c", 99, "Б", "Обед")]), Standing::Unread(2));
        let reply = MessageView {
            thread: Some(root.ts),
            ..said("c", 1, "Б", "Пятница")
        };
        assert!(matches!(of(&[root, reply]), Standing::Answered(_)));
    }

    #[test]
    fn a_chat_is_paged_back_by_an_exact_time() {
        let messages = (0..300)
            .map(|i| said("caaaaaa001", i, "А", &format!("вопрос {i}?")))
            .collect();
        let mut host = Fake::new(vec![chat("caaaaaa001", "Оплата")], messages);
        let out = call(&mut host, Lang::En, "open_questions", json!({"chats": ["Оплата"]})).unwrap();
        let until = out
            .split("until=")
            .nth(1)
            .unwrap()
            .split(". ")
            .next()
            .unwrap()
            .to_owned();
        let next = call(
            &mut host,
            Lang::En,
            "open_questions",
            json!({"chats": ["Оплата"], "until": until}),
        )
        .unwrap();
        assert!(
            out.contains("in «Оплата» since 2026-11-30 23:11: 200.") && out.contains("«вопрос 0?»"),
            "{out}"
        );
        assert!(
            next.contains("«вопрос 200?»") && !next.contains("«вопрос 199?»"),
            "{next}"
        );
        host.chats.push(chat("cbbbbbb002", "Релизы"));
        let told = call(&mut host, Lang::En, "open_questions", json!({})).unwrap_err();
        assert!(told.contains("give terms"), "{told}");
    }
}
