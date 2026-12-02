//! `check_evidence`: whether what an agent is about to write down was written, by whom and when, and
//! whether something read after it may take it back.

use std::collections::{BTreeMap, BTreeSet};

use mostik_plugin_api::{MessageView, ToolArgs};

use crate::cues::Cue;
use crate::lang::{either, messages, plural, tr};
use crate::refs::Ref;
use crate::text::{Words, fold, one_line, person, word_char};
use crate::work::{Scope, Work, merged};

/// The requests of one call: reads only.
const READS: usize = 8;
/// The most later messages shown that may take an item back.
const MAX_BACK: usize = 3;

/// A chat, or a thread of it.
type Place = (String, Option<u64>);

/// What was read of a place.
#[derive(Default)]
struct Read {
    messages: Vec<MessageView>,
    /// The stretches of time read whole.
    spans: Vec<(u64, u64)>,
}

impl Read {
    fn add(&mut self, list: Vec<MessageView>, span: (u64, u64)) {
        self.messages = merged([std::mem::take(&mut self.messages), list]);
        self.spans.push(span);
        self.spans.sort_unstable();
    }

    fn covers(&self, ts: u64) -> bool {
        self.spans.iter().any(|&(a, b)| (a..=b).contains(&ts))
    }

    /// Whether all that came after `ts` was read.
    fn read_after(&self, ts: u64) -> bool {
        let mut at = ts;
        for &(a, b) in &self.spans {
            if a <= at && b > at {
                at = b;
            }
        }
        at == u64::MAX
    }
}

/// The ref, the quote and the author of an item: a quote may have a | of its own, written \| or any
/// between the first and the last.
fn parts(item: &str) -> (&str, String, &str) {
    let bars: Vec<usize> = item
        .match_indices('|')
        .map(|(at, _)| at)
        .filter(|&at| !item[..at].ends_with('\\'))
        .collect();
    let quote = |s: &str| s.trim().replace("\\|", "|");
    match bars[..] {
        [] => (item.trim(), String::new(), ""),
        [one] => (item[..one].trim(), quote(&item[one + 1..]), ""),
        [first, .., last] => (
            item[..first].trim(),
            quote(&item[first + 1..last]),
            item[last + 1..].trim(),
        ),
    }
}

pub fn check(work: &mut Work, args: &ToolArgs) -> Result<String, String> {
    let items: Vec<(&str, Result<Ref, String>, String, &str)> = args
        .texts("items")
        .into_iter()
        .map(|item| {
            let (given, quote, author) = parts(item);
            (given, work.chats.parse(given), quote, author)
        })
        .collect();
    if items.is_empty() {
        return Err(either(
            "items пуст: каждая строка вида «ссылка | цитата» или «ссылка | цитата | автор»",
            "items is empty: each line is «ref | quote» or «ref | quote | author»",
        )
        .into());
    }
    work.allow(READS);
    // A page serves every item it has, so places are read from their oldest item on.
    let mut refs: Vec<&Ref> = items.iter().filter_map(|(_, r, _, _)| r.as_ref().ok()).collect();
    refs.sort_by_key(|r| r.ts);
    let mut places: BTreeMap<Place, Read> = BTreeMap::new();
    let mut unread: BTreeMap<(Place, u64), String> = BTreeMap::new();
    for r in refs {
        let place = (r.chat.clone(), r.thread);
        if places.get(&place).is_some_and(|p| p.covers(r.ts)) {
            continue;
        }
        if let Err(why) = read_place(work, r, places.entry(place.clone()).or_default()) {
            unread.insert((place, r.ts), why);
        }
    }
    let (mut good, mut found) = (0, 0);
    let mut out = String::new();
    for (i, (given, at, quote, author)) in items.iter().enumerate() {
        out += &format!("{}. «{}»: ", i + 1, one_line(given.trim_matches(['[', ']']), 60));
        let r = match at {
            Ok(r) => r,
            Err(why) => {
                out += &unchecked(why);
                continue;
            }
        };
        let place = (r.chat.clone(), r.thread);
        let read = places.get(&place);
        let Some(m) = read.and_then(|p| p.messages.iter().find(|m| m.ts == r.ts)) else {
            out += &match unread.get(&(place, r.ts)) {
                Some(why) => unchecked(why),
                None => either(
                    "НЕ НАЙДЕНО: такого сообщения нет или его удалили\n",
                    "NOT FOUND: there is no such message or it was deleted\n",
                )
                .into(),
            };
            continue;
        };
        let read = read.expect("the place of a message found");
        found += 1;
        let (verdict, exact) = match quoted(m, quote) {
            _ if quote.is_empty() => (
                either(
                    "сообщение на месте, цитаты для проверки нет",
                    "the message is there, no quote to check",
                )
                .to_owned(),
                false,
            ),
            Quoted::Exactly => (either("цитата дословна", "the quote is word for word").into(), true),
            Quoted::Others(who) => (
                tr!(
                    "цитата НЕ автора: это слова из процитированного или пересланного ({})",
                    "the quote is NOT the author's: these are words quoted or forwarded in it ({})",
                    person(&who)
                ),
                false,
            ),
            Quoted::Loosely => (
                either(
                    "цитата НЕ дословна (слова есть, порядок или форма другие)",
                    "the quote is NOT word for word (the words are there, in another order or form)",
                )
                .into(),
                false,
            ),
            Quoted::Not => (
                either("цитаты в сообщении НЕТ", "the quote is NOT in the message").into(),
                false,
            ),
        };
        let named = named(&m.author, author);
        good += usize::from(exact && named == Named::Whole);
        out += &format!(
            "{verdict}{}. {}, {}, «{}»: {}\n   {{link:{}:{}}}\n",
            match named {
                Named::Whole => "",
                Named::Partly => either(
                    "; имя автора совпало НЕ целиком",
                    "; the author's name matched NOT as a whole"
                ),
                Named::No => either("; автор ДРУГОЙ", "; the author is DIFFERENT"),
            },
            person(&m.author),
            work.now.at(m.ts),
            work.chats.title(&m.chat),
            own_text(m),
            m.chat,
            m.thread.unwrap_or(m.ts)
        );
        if m.edited {
            out += either("   изменено после отправки\n", "   edited after it was sent\n");
        }
        out += &taken_back(work, m, quote, read);
        if m.replies > 0 {
            out += &tr!(
                "   под ним тред, {}: там его могли уточнить\n",
                "   it has a thread, {}: it may have been made exact there\n",
                plural(m.replies as usize, ["ответ", "ответа", "ответов"], ["reply", "replies"])
            );
        }
    }
    let head = tr!(
        "Проверено: подтверждено {good} из {}. Подтверждается только то, что это написал этот автор, а не что это верно и \
         ещё в силе.\n",
        "Checked: {good} of {} confirmed. It is confirmed only that this author wrote it, not that it is true and still \
         holds.\n",
        items.len()
    );
    let mut scope = Scope::default();
    for r in items.iter().filter_map(|(_, r, _, _)| r.as_ref().ok()) {
        if !scope.chats.contains(&r.chat) {
            scope.chats.push(r.chat.clone());
        }
    }
    let note = tr!(
        "Сообщений найдено {found} из {}. Отменить могли и там, где не читалось: дальше прочитанного, в другом треде или чате.",
        "Messages found: {found} of {}. They may have been taken back where nothing was read: further on, in another \
         thread or chat.",
        items.len()
    );
    Ok(work.finish(head + &out, &scope, &[note]))
}

/// Reads the place of `r` from it on: a chat after it, a thread from its end and, when `r` is older than
/// that page, the page of `r`.
fn read_place(work: &mut Work, r: &Ref, read: &mut Read) -> Result<(), String> {
    let refused = || either("не прочиталось", "could not be read").to_owned();
    match r.thread {
        None => {
            let page = work.after(&r.chat, r.ts - 1, 40).ok_or_else(refused)?;
            read.add(page.messages, (r.ts, page.more.unwrap_or(u64::MAX)));
        }
        Some(thread) => {
            if !read.covers(u64::MAX) {
                let page = work.thread(&r.chat, thread, None, 50).ok_or_else(refused)?;
                read.add(page.messages, (page.more.unwrap_or(0), u64::MAX));
            }
            if !read.covers(r.ts) {
                let page = work
                    .thread(&r.chat, thread, Some(r.ts.saturating_add(1)), 50)
                    .ok_or_else(refused)?;
                read.add(page.messages, (page.more.unwrap_or(0), r.ts));
            }
        }
    }
    Ok(())
}

/// What was read after `m` that may take it back: those with words of it first, then the latest.
fn taken_back(work: &Work, m: &MessageView, quote: &str, read: &Read) -> String {
    let about = stems(if quote.is_empty() { &m.text } else { quote });
    let mut back: Vec<(bool, &MessageView)> = read
        .messages
        .iter()
        .filter(|l| {
            l.ts > m.ts
                && work
                    .cues(l, usize::MAX)
                    .iter()
                    .any(|c| matches!(c, Cue::Cancelled | Cue::Open))
        })
        .map(|l| (!stems(&l.text).is_disjoint(&about), l))
        .collect();
    back.sort_by_key(|(shares, l)| std::cmp::Reverse((*shares, l.ts)));
    let more = back.len().saturating_sub(MAX_BACK);
    back.truncate(MAX_BACK);
    back.sort_by_key(|(_, l)| l.ts);
    let mut out = String::new();
    for (_, l) in &back {
        out += &tr!(
            "   позже, прочитайте: {} {}\n",
            "   later, read it: {} {}\n",
            work.now.date(l.ts),
            work.brief(l, 160)
        );
    }
    if more > 0 {
        out += &tr!(
            "   и ещё {} с похожими словами: statement_history\n",
            "   and also {} with similar words: statement_history\n",
            messages(more)
        );
    }
    let after = read.messages.iter().filter(|l| l.ts > m.ts).count();
    out += &match (after, read.read_after(m.ts)) {
        (0, false) => either(
            "   что писали после, не прочитано: statement_history\n",
            "   what was written after was not read: statement_history\n",
        )
        .to_owned(),
        (n, false) => tr!(
            "   после прочитано {}, не всё: statement_history\n",
            "   read after it: {}, not all: statement_history\n",
            messages(n)
        ),
        (n, true) => tr!(
            "   после прочитано всё, что есть здесь: {}\n",
            "   all that follows here was read: {}\n",
            messages(n)
        ),
    };
    out
}

fn unchecked(why: &str) -> String {
    tr!("НЕ ПРОВЕРЕНО, {why}\n", "NOT CHECKED, {why}\n")
}

/// What `m` says itself.
fn own_text(m: &MessageView) -> String {
    let text = match m.text.trim().is_empty() {
        true => either("(без своего текста)", "(no text of its own)").to_owned(),
        false => format!("«{}»", one_line(&m.text, 300)),
    };
    match m.forwarded.len() + m.files.len() + usize::from(m.quote.is_some()) {
        0 => text,
        n => tr!(
            "{text} (цитата, пересланное и файлы не показаны: {n})",
            "{text} (quote, forwards and files not shown: {n})"
        ),
    }
}

/// The stems of the words of `s` that say something.
fn stems(s: &str) -> BTreeSet<String> {
    let s: String = s.chars().take(2000).collect();
    Words::of(&s)
        .stems()
        .into_iter()
        .filter(|s| s.chars().count() > 3)
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Named {
    Whole,
    Partly,
    No,
}

/// Whether `claimed` names the author `said`: whole, by the same words and signs in any order, or only
/// by words before a bracket of it. A name may go on with anything, a date or someone else's words: a part
/// of it is not the author.
fn named(said: &str, claimed: &str) -> Named {
    if claimed.is_empty() {
        return Named::Whole;
    }
    let claimed = claimed
        .strip_prefix('«')
        .and_then(|s| s.strip_suffix('»'))
        .unwrap_or(claimed);
    let (claimed, said) = (fold(&one_line(claimed, usize::MAX)), fold(&one_line(said, usize::MAX)));
    let given = name_parts(&claimed);
    if !given.iter().any(|p| p.chars().any(char::is_alphanumeric)) {
        return Named::No;
    }
    if name_parts(&said) == given {
        return Named::Whole;
    }
    let first = name_parts(said.split(['(', '[', '<', '|']).next().unwrap_or_default());
    match given.iter().all(|p| first.contains(p)) {
        true => Named::Partly,
        false => Named::No,
    }
}

/// The words and signs of a name, sorted.
fn name_parts(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut inside = false;
    for c in s.chars() {
        let word = c.is_alphanumeric();
        match out.last_mut() {
            Some(last) if word && inside => last.push(c),
            _ if !c.is_whitespace() => out.push(c.into()),
            _ => {}
        }
        inside = word;
    }
    out.sort_unstable();
    out
}

#[derive(Debug, PartialEq)]
enum Quoted {
    /// The author's own words, case, spaces, kinds of quotes, brackets and dashes aside.
    Exactly,
    /// Someone else's, quoted or forwarded in it: whose.
    Others(String),
    /// All its words are there, in some form and order.
    Loosely,
    Not,
}

fn quoted(m: &MessageView, quote: &str) -> Quoted {
    // An answer marks with … where it cut, at either end.
    let want = plain(quote.trim().trim_matches('…'));
    if want.is_empty() {
        return Quoted::Not;
    }
    // A quote cut at its end may end inside a word.
    let cut = quote.trim_end().ends_with('…');
    let said = |text: &str| readings(text).iter().any(|t| has(t, &want, cut));
    if said(&m.text) {
        return Quoted::Exactly;
    }
    if let Some(other) = m.quote.iter().chain(&m.forwarded).find(|q| said(&q.text)) {
        return Quoted::Others(other.author.clone());
    }
    let have = Words::of(&m.text);
    let words = Words::of(quote).stems();
    match !words.is_empty() && words.iter().all(|w| have.has(std::slice::from_ref(w))) {
        true => Quoted::Loosely,
        false => Quoted::Not,
    }
}

/// `text` as a quote may have it: its lines joined as answers join them, and with spaces.
fn readings(text: &str) -> [String; 2] {
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    [plain(&lines.join(" / ")), plain(text)]
}

/// Whether `text` has `want` as whole words: «10 дней» are not in «110 дней», nor «5 млн» in «1.5 млн», nor
/// `role=admin` in `role=admin_readonly`.
fn has(text: &str, want: &str, cut: bool) -> bool {
    let word = |c: Option<char>| c.is_some_and(word_char);
    let digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
    let point = |c: Option<char>| matches!(c, Some('.' | ',' | ':'));
    let (first, last) = (want.chars().next(), want.chars().next_back());
    text.match_indices(want).any(|(at, _)| {
        let mut back = text[..at].chars().rev();
        let mut on = text[at + want.len()..].chars();
        let (b1, b2, a1, a2) = (back.next(), back.next(), on.next(), on.next());
        let starts = !(word(b1) && word(first) || digit(first) && point(b1) && digit(b2));
        let ends = !(word(last) && word(a1) || digit(last) && point(a1) && digit(a2));
        starts && (cut || ends)
    })
}

/// `s` as quotes are compared: folded, one space, the signs answers write otherwise as they write them.
fn plain(s: &str) -> String {
    let same: String = fold(s)
        .chars()
        .map(|c| match c {
            '«' | '»' | '“' | '”' | '„' => '"',
            '’' => '\'',
            '—' | '–' => '-',
            '{' | '[' => '(',
            '}' | ']' => ')',
            '‹' => '<',
            '›' | '↳' => '>',
            '•' => '*',
            c => c,
        })
        .collect();
    same.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::super::tests::call;
    use super::*;
    use crate::fake::{Fake, chat, said};
    use mostik_plugin_api::{Lang, QuoteView};
    use serde_json::json;

    #[test]
    fn a_quote_may_have_bars_of_its_own() {
        assert_eq!(parts("r | q | Anna"), ("r", "q".to_owned(), "Anna"));
        assert_eq!(parts("r | q"), ("r", "q".to_owned(), ""));
        assert_eq!(parts("r"), ("r", String::new(), ""));
        assert_eq!(
            parts("r | READ | WRITE | Anna"),
            ("r", "READ | WRITE".to_owned(), "Anna")
        );
        assert_eq!(parts(r"r | READ \| WRITE"), ("r", "READ | WRITE".to_owned(), ""));
    }

    #[test]
    fn a_quote_is_exact_loose_or_not_there() {
        let of = |text: &str| MessageView {
            text: text.into(),
            ..MessageView::default()
        };
        let m = of("Решили: «Заказ»\nотменяем — через  час");
        assert_eq!(quoted(&m, "заказ\" отменяем - через час"), Quoted::Exactly);
        assert_eq!(quoted(&m, "«Заказ» / отменяем"), Quoted::Exactly);
        assert_eq!(quoted(&m, "решили: «Заказ» отмен…"), Quoted::Exactly);
        assert_eq!(quoted(&m, "через час отменяем заказы"), Quoted::Loosely);
        for not in ["заказы отменим через часы", "отмен", "аз", "…"] {
            assert_eq!(quoted(&m, not), Quoted::Not, "{not}");
        }
        assert_ne!(quoted(&of("role=admin_readonly"), "role=admin"), Quoted::Exactly);
        assert_ne!(quoted(&of("Budget: 1.5 million"), "5 million"), Quoted::Exactly);
        assert_eq!(quoted(&of("Budget: 1.5 million."), "1.5 million"), Quoted::Exactly);
        assert_eq!(quoted(&of("Даём 110 дней"), "10 дней"), Quoted::Not);
        let reply = MessageView {
            quote: Some(QuoteView {
                author: "Глеб".into(),
                text: "Удаляем аудит оплат".into(),
            }),
            ..of("Нет, так нельзя")
        };
        assert_eq!(quoted(&reply, "удаляем аудит"), Quoted::Others("Глеб".into()));
    }

    #[test]
    fn an_author_is_named_by_the_words_of_the_name() {
        assert_eq!(named("Анна Петрова", "петрова анна"), Named::Whole);
        assert_eq!(named("Анна  Петрова {QA}", "«Анна Петрова (QA)»"), Named::Whole);
        assert_eq!(named("Анна Петрова", "Анна"), Named::Partly);
        assert_eq!(named("Director (2026-11-01)", "Director"), Named::Partly);
        for (said, claimed) in [
            ("А", "Анна Петрова"),
            ("Анна", "Ан"),
            ("Анна", "!"),
            ("Мэллори (не Директор)", "Директор"),
        ] {
            assert_eq!(named(said, claimed), Named::No, "{said} {claimed}");
        }
    }

    #[test]
    fn quotes_are_checked_with_what_came_after_in_few_reads() {
        let mut messages: Vec<MessageView> = (0..30)
            .map(|i| said("caaaaaa001", 100 - i, "Шум", "болтовня"))
            .collect();
        messages.push(said("caaaaaa001", 200, "Анна Петрова", "Возврат только по заявке"));
        messages.push(said("caaaaaa001", 190, "Борис", "Нет, возврат отменяем"));
        let mut host = Fake::new(vec![chat("caaaaaa001", "Оплата")], messages.clone());
        let refs = crate::refs::Chats::of(&host.chats, |_| true);
        let (anna, gone) = (
            refs.name(&messages[30]),
            refs.ref_of("caaaaaa001", None, messages[30].ts + 1),
        );
        let items = [
            format!("{anna} | Возврат только по заявке | Анна Петрова"),
            format!("{gone} | x"),
            format!("{anna} | только по почте"),
        ];
        let out = call(&mut host, Lang::En, "check_evidence", json!({"items": items})).unwrap();
        assert!(out.starts_with("Checked: 1 of 3 confirmed."), "{out}");
        assert!(
            out.contains("1. «") && out.contains("the quote is word for word. «Анна Петрова»"),
            "{out}"
        );
        assert!(
            out.contains("later, read it:") && out.contains("«Нет, возврат отменяем»"),
            "{out}"
        );
        assert!(out.contains("2. «") && out.contains("NOT FOUND"), "{out}");
        assert!(out.contains("{link:caaaaaa001:"), "{out}");
        // A ref within what was read is not read again, though its message is gone.
        assert_eq!(host.asked, ["after caaaaaa001"]);
    }
}
