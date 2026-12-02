//! `trace_artifact`: where a ticket, a page or a file was mentioned, what beside it, and the threads about it.

use std::collections::{BTreeMap, BTreeSet};

use mostik_plugin_api::{MessageView, ToolArgs};

use super::scope;
use crate::artifact::{Points, artifact, artifacts};
use crate::lang::{and_more, either, messages, tr};
use crate::text::one_line;
use crate::work::{MAX_ANSWER, Show, Work, merged, quoted_list, thread_of};

pub fn trace(work: &mut Work, args: &ToolArgs) -> Result<String, String> {
    let what = args.text("artifact").ok_or_else(|| {
        either(
            "artifact пуст: укажите ключ задачи, адрес или имя файла",
            "artifact is empty: give a task's key, an address or a file's name",
        )
    })?;
    let scope = scope(work, args)?;
    let want = artifact(what);
    let wanted = want.queries();
    let (asked, left) = wanted.split_at(wanted.len().min(work.queries_for(&scope.chats).max(1)));
    let left = match left.first() {
        None => String::new(),
        Some(q) => tr!(
            "Не запрошено «{}» (запросы вызова кончились): повторите с меньшим числом чатов.",
            "Not asked for «{}» (the call's requests ran out): repeat with fewer chats.",
            one_line(q, 80)
        ),
    };
    let lists: Vec<Vec<MessageView>> = asked.iter().map(|q| work.search(&scope.chats, q)).collect();
    if work.all_refused() {
        return Err(work.refusal());
    }
    let (mut list, mut near) = (Vec::new(), Vec::new());
    let mut beside: BTreeMap<String, usize> = BTreeMap::new();
    for m in merged(lists).into_iter().filter(|m| scope.has(m)) {
        match want.is_in(&m) {
            Points::Exactly => {
                for a in artifacts(&m).into_iter().filter(|a| a.id != want.id) {
                    *beside.entry(a.shown).or_default() += 1;
                }
                list.push(m);
            }
            Points::Near => near.push(m),
            Points::No => {}
        }
    }
    let mut out = tr!(
        "Где упоминали «{}»: {}, от старого к новому, время {}.\n",
        "Where «{}» was mentioned: {}, old to new, times in {}.\n",
        one_line(&want.shown, 200),
        messages(list.len()),
        work.now.zone()
    );
    let room = MAX_ANSWER.saturating_sub(out.len());
    let room = if near.is_empty() { room } else { room * 2 / 3 };
    if !work
        .listing(
            &mut out,
            &list,
            Show {
                cut: 400,
                room,
                ..Show::default()
            },
        )
        .is_empty()
    {
        out += either(
            "Сузьте период, чтобы увидеть остальное.\n",
            "Narrow the period to see the rest.\n",
        );
    }
    if !near.is_empty() {
        out += &tr!(
            "\nПохожие адреса (тот же путь с другими параметрами или глубже): {}\n",
            "\nSimilar addresses (the same path with other parameters, or deeper): {}\n",
            near.len()
        );
        work.listing(
            &mut out,
            &near,
            Show {
                cut: 200,
                room: MAX_ANSWER / 3,
                ..Show::default()
            },
        );
    }
    let mut beside: Vec<(String, usize)> = beside.into_iter().collect();
    beside.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    if !beside.is_empty() {
        let names: Vec<String> = beside.into_iter().map(|(name, _)| name).collect();
        out += &tr!(
            "\nРядом упоминали: {}\n",
            "\nMentioned beside it: {}\n",
            quoted_list(&names, 15, 150)
        );
    }
    // A message that names a thing often starts the thread where it is discussed.
    let threads: BTreeSet<String> = list
        .iter()
        .chain(&near)
        .filter_map(|m| Some(work.thread_ref(&m.chat, thread_of(m)?)))
        .collect();
    if !threads.is_empty() {
        let more = and_more(threads.len().saturating_sub(15));
        let threads: Vec<String> = threads.into_iter().take(15).collect();
        out += &tr!(
            "\nТреды, где это обсуждали (read_discussion): {}{more}\n",
            "\nThreads where it was discussed (read_discussion): {}{more}\n",
            threads.join(", ")
        );
    }
    Ok(work.finish(out, &scope, &[left]))
}

#[cfg(test)]
mod tests {
    use super::super::tests::call;
    use crate::fake::{Fake, chat, said};
    use mostik_plugin_api::{Lang, MessageView};
    use serde_json::json;

    #[test]
    fn a_ticket_is_traced_with_what_was_beside_it() {
        let messages = vec![
            MessageView {
                replies: 2,
                ..said("caaaaaa001", 100, "Анна", "Начинаем PAY-12, макет https://wiki.ru/pay")
            },
            said("caaaaaa001", 50, "Борис", "pay-12 готов? см. CORE-7"),
            said("caaaaaa001", 40, "Вера", "PAY-123 не путать"),
        ];
        let mut host = Fake::new(vec![chat("caaaaaa001", "Оплата")], messages);
        let out = call(
            &mut host,
            Lang::En,
            "trace_artifact",
            json!({"artifact": "https://tracker.ya.ru/PAY-12"}),
        )
        .unwrap();
        assert!(out.contains("Where «PAY-12» was mentioned: 2 messages"), "{out}");
        assert!(
            out.contains("Mentioned beside it: «https://wiki.ru/pay», «CORE-7»")
                || out.contains("«CORE-7», «https://wiki.ru/pay»"),
            "{out}"
        );
        assert!(
            out.contains("Threads where it was discussed (read_discussion): caaaaa:"),
            "{out}"
        );
    }
}
