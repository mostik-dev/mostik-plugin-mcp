//! `statement_history`: who said what about a thing, in order. Telling what holds now from what held
//! before is what models do worst, so every statement is given word for word, and none is called the
//! winner.

use std::collections::BTreeSet;

use mostik_plugin_api::{MessageView, ToolArgs};

use super::{Hit, hits, limit, scope, terms};
use crate::lang::{either, messages, tr};
use crate::text::{Matcher, groups_text};
use crate::work::{MAX_ANSWER, PAGE, Show, Work, merged, thread_of};

/// Requests kept from the searches for what came after the latest statements, one a place.
const AFTER: usize = 3;
/// The most statements with fewer groups that are shown, and messages after each latest one.
const MAX_REST: usize = 10;
const NEXT: usize = 6;

pub fn of(work: &mut Work, args: &ToolArgs) -> Result<String, String> {
    let groups = terms(args, true)?;
    let scope = scope(work, args)?;
    let limit = limit(args, 20);
    let matcher = Matcher::new(&groups);
    work.keep_for_reads(AFTER);
    let (hits, left) = hits(work, &scope, &groups, &matcher)?;
    work.keep_for_reads(0);
    // Those with all the groups, or with the most of them; the others may change what those say in fewer words.
    let want = hits.iter().map(|h| h.bits.count_ones()).max().unwrap_or(0);
    let (list, rest): (Vec<Hit>, Vec<Hit>) = hits.into_iter().partition(|h| h.bits.count_ones() == want);
    let mut list: Vec<MessageView> = list.into_iter().map(|h| h.m).collect();
    let mut rest: Vec<MessageView> = rest.into_iter().map(|h| h.m).collect();
    let mut out = tr!(
        "Кто что говорил о {}, от старого к новому, дословно. Что в силе, решайте по текстам: позже не всегда \
         главнее, а отменить могли другими словами. Время {}.\n",
        "Who said what about {}, old to new, word for word. What holds, decide from the texts: later does not always \
         win, and it may have been taken back in other words. Times in {}.\n",
        groups_text(&groups),
        work.now.zone()
    );
    if list.is_empty() {
        out += either("Ничего не найдено.\n", "Nothing found.\n");
    } else if (want as usize) < groups.len() {
        out += &tr!(
            "Ни в одном сообщении нет всех групп сразу, показаны те, где их больше всего ({want}).\n",
            "No message has all the groups at once, those with the most of them are shown ({want}).\n"
        );
    }
    let show = |cut, room| Show {
        cut,
        room,
        ..Show::default()
    };
    let cut = if list.len() > 12 { 300 } else { 500 };
    let room = if rest.is_empty() {
        MAX_ANSWER
    } else {
        MAX_ANSWER * 2 / 3
    };
    let skipped = list.len().saturating_sub(limit);
    if skipped > 0 {
        // The first say how it began, the latest what holds now.
        let later = list.split_off(limit / 4);
        work.listing(&mut out, &list, show(cut, room / 4));
        out += &tr!(
            "… НЕ ПОКАЗАНО: {}; сузьте период (since, until) или чаты\n",
            "… NOT SHOWN: {}; narrow the period (since, until) or the chats\n",
            messages(skipped)
        );
        work.listing(&mut out, &later[skipped..], show(cut, room - room / 4));
        list.extend(later);
    } else {
        work.listing(&mut out, &list, show(cut, room));
    }
    if !rest.is_empty() {
        out += either(
            "\nЕщё, где есть не все группы (могут менять или отменять сказанное выше):\n",
            "\nAlso, where not all the groups are (they may change or take back what is above):\n",
        );
        let skipped = rest.len().saturating_sub(MAX_REST);
        if skipped > 0 {
            out += &tr!(
                "… НЕ ПОКАЗАНО, раньше: {}\n",
                "… NOT SHOWN, earlier: {}\n",
                messages(skipped)
            );
            rest.drain(..skipped);
        }
        work.listing(&mut out, &rest, show(200, MAX_ANSWER / 3));
    }
    if !list.is_empty() {
        out += &after_latest(work, merged([list, rest]));
    }
    Ok(work.finish(out, &scope, &[left, matcher.note()]))
}

/// What was written right after the latest statements, one a place (a chat or a thread): a
/// cancellation is often there and names nothing.
fn after_latest(work: &mut Work, all: Vec<MessageView>) -> String {
    let mut out = either(
        "\nСразу после последних высказываний (отмена часто здесь и ничего не называет):\n",
        "\nRight after the latest statements (a cancellation is often here and names nothing):\n",
    )
    .to_owned();
    let mut places = BTreeSet::new();
    let latest: Vec<&MessageView> = all
        .iter()
        .rev()
        .filter(|m| places.insert((m.chat.clone(), thread_of(m))))
        .take(AFTER)
        .collect();
    for m in &latest {
        let name = work.chats.name(m);
        let Some(next) = following(work, m) else {
            out += &tr!("после [{name}] не прочитано.\n", "after [{name}]: not read.\n");
            continue;
        };
        let place = if next.in_thread {
            either("в треде", "in the thread")
        } else {
            either("в чате", "in the chat")
        };
        out += &match (next.list.is_empty(), next.gap) {
            (true, false) => tr!(
                "после [{name}] {place} никто не писал.\n",
                "after [{name}] {place} nobody wrote.\n"
            ),
            (true, true) => tr!(
                "после [{name}] {place} ближайшее не прочитано (read_discussion ref={name}).\n",
                "after [{name}] {place} what came next was not read (read_discussion ref={name}).\n"
            ),
            (false, true) => tr!(
                "после [{name}] {place} много ответов, ближайшие не прочитаны (read_discussion ref={name}); последние:\n",
                "after [{name}] {place} there are many replies, the next ones were not read (read_discussion \
                 ref={name}); the latest:\n"
            ),
            (false, false) => tr!("после [{name}] {place}:\n", "after [{name}] {place}:\n"),
        };
        for n in &next.list {
            out += &format!("  {} {}\n", work.now.date(n.ts), work.line(n, 260, true));
        }
    }
    if all.len() > latest.len() {
        out += &tr!(
            "… что было после остальных высказываний, не смотрели: {}\n",
            "… what came after the other statements was not looked at: {}\n",
            messages(all.len() - latest.len())
        );
    }
    out
}

/// What was written after a message where it was written.
struct Next {
    in_thread: bool,
    list: Vec<MessageView>,
    /// What came right after was not read: `list` are the last ones, or none.
    gap: bool,
}

fn following(work: &mut Work, m: &MessageView) -> Option<Next> {
    if let Some(thread) = thread_of(m) {
        let page = work.thread(&m.chat, thread, None, PAGE)?;
        // A thread is read from its end: what came right after may be further back.
        let gap = page.more.is_some_and(|next| next > m.ts);
        let mut list = merged([page.messages]);
        list.retain(|x| x.ts > m.ts);
        let n = NEXT.min(list.len());
        let list = if gap {
            list.split_off(list.len() - n)
        } else {
            list[..n].to_vec()
        };
        // A root whose replies were all deleted: what followed is in the chat.
        if m.thread.is_some() || gap || !list.is_empty() {
            return Some(Next {
                in_thread: true,
                list,
                gap,
            });
        }
    }
    // Deleted messages and notes take up a page: there may be nothing else in one.
    let (mut list, mut after) = (Vec::new(), Some(m.ts));
    while let Some(from) = after
        && list.len() < NEXT
    {
        let Some(page) = work.after(&m.chat, from, NEXT as u16) else {
            if list.is_empty() {
                return None;
            }
            break;
        };
        list = merged([list, page.messages]);
        after = page.more;
        if work.requests_left() == 0 {
            break;
        }
    }
    list.truncate(NEXT);
    Some(Next {
        in_thread: false,
        gap: list.is_empty() && after.is_some(),
        list,
    })
}

#[cfg(test)]
mod tests {
    use super::super::tests::call;
    use crate::fake::{Fake, chat, said};
    use mostik_plugin_api::{Lang, MessageView};
    use serde_json::json;

    #[test]
    fn statements_are_in_order_with_what_came_after() {
        let messages = vec![
            said("caaaaaa001", 900, "Анна", "Срок релиза: пятница"),
            said("caaaaaa001", 600, "Борис", "Переносим срок релиза на понедельник"),
            said("caaaaaa001", 300, "Вера", "Срок релиза снова пятница?"),
            said("caaaaaa001", 290, "Анна", "Нет, забудьте, всё отменяем"),
            said("caaaaaa001", 950, "Глеб", "релиз без срока"),
        ];
        let mut host = Fake::new(vec![chat("caaaaaa001", "Оплата")], messages);
        let out = call(
            &mut host,
            Lang::Ru,
            "statement_history",
            json!({"terms": ["срок", "релиз"]}),
        )
        .unwrap();
        let (a, b, c) = (
            out.find("пятница»").unwrap(),
            out.find("понедельник").unwrap(),
            out.find("снова").unwrap(),
        );
        assert!(a < b && b < c, "{out}");
        assert!(
            out.contains("Сразу после последних высказываний") && out.contains("«Нет, забудьте, всё отменяем»"),
            "{out}"
        );
        assert!(out.contains("‹отмена?›"), "{out}");
        assert!(host.asked.len() <= 10, "{:?}", host.asked);
        let mut host = Fake::new(
            vec![chat("caaaaaa001", "Оплата")],
            vec![MessageView {
                replies: 1,
                ..said("caaaaaa001", 5, "А", "срок пятница")
            }],
        );
        let one = call(&mut host, Lang::En, "statement_history", json!({"terms": ["срок"]})).unwrap();
        assert!(
            one.contains("in the thread nobody wrote") || one.contains("in the chat nobody wrote"),
            "{one}"
        );
    }
}
