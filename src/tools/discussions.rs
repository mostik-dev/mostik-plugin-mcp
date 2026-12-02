//! `find_discussions` and `read_discussion`: what people said on one occasion, a thread or messages of a
//! chat close in time. The reply that decides often has none of the words looked for, so it is
//! discussions that are found, not messages.

use std::collections::{BTreeMap, BTreeSet};

use mostik_plugin_api::{MessageView, ToolArgs};

use super::{Hit, hits, limit, scope, terms};
use crate::lang::{and_more, either, messages, tr};
use crate::refs::Ref;
use crate::text::{Group, Matcher, groups_text, person};
use crate::work::{EPISODE_GAP, MAX_ANSWER, PAGE, Scope, Show, Work, episode, is, key, merged, thread_of};

/// Requests kept from the searches for reading the discussions found.
const READS: usize = 4;

/// What was said on one occasion.
pub struct Discussion {
    pub chat: String,
    pub thread: Option<u64>,
    pub hits: Vec<Hit>,
    /// What was read of it, oldest first.
    pub all: Option<Vec<MessageView>>,
    /// It may begin before what was read.
    more: bool,
    /// The times between which what came after a message was read.
    read: (u64, u64),
    bits: u32,
    terms: BTreeSet<String>,
}

impl Discussion {
    fn new(hit: Hit) -> Self {
        let mut d = Discussion {
            chat: hit.m.chat.clone(),
            thread: thread_of(&hit.m),
            hits: Vec::new(),
            all: None,
            more: false,
            read: (u64::MAX, 0),
            bits: 0,
            terms: BTreeSet::new(),
        };
        d.add(hit);
        d
    }

    fn add(&mut self, hit: Hit) {
        self.bits |= hit.bits;
        self.terms.extend(hit.terms.iter().cloned());
        self.hits.push(hit);
    }

    /// What is known of it, oldest first.
    pub fn messages(&self) -> Vec<&MessageView> {
        match &self.all {
            Some(all) => all.iter().collect(),
            None => self.hits.iter().map(|h| &h.m).collect(),
        }
    }

    pub fn into_messages(self) -> Vec<MessageView> {
        self.all.unwrap_or_else(|| self.hits.into_iter().map(|h| h.m).collect())
    }

    /// Whether what came after `m`, one of its messages, was read.
    pub fn followed(&self, m: &MessageView) -> bool {
        (self.read.0..=self.read.1).contains(&m.ts)
    }

    fn last(&self) -> u64 {
        let all = self.all.as_ref().and_then(|a| a.last());
        all.or(self.hits.last().map(|h| &h.m)).map_or(0, |m| m.ts)
    }
}

/// Hits (oldest first) by the occasion they are of, the likeliest first.
pub fn clustered(hits: Vec<Hit>) -> Vec<Discussion> {
    let mut out: Vec<Discussion> = Vec::new();
    for hit in hits {
        let thread = thread_of(&hit.m);
        let near = |d: &&mut Discussion| {
            d.chat == hit.m.chat
                && d.thread == thread
                && (thread.is_some() || d.hits.last().is_some_and(|l| hit.m.ts - l.m.ts <= EPISODE_GAP))
        };
        match out.iter_mut().rev().find(near) {
            Some(d) => d.add(hit),
            None => out.push(Discussion::new(hit)),
        }
    }
    rank(&mut out);
    out
}

/// More groups first, then more terms, more messages found, the latest.
fn rank(list: &mut [Discussion]) {
    list.sort_by_key(|d| std::cmp::Reverse((d.bits.count_ones(), d.terms.len(), d.hits.len().min(5), d.last())));
}

/// Discussions of a chat whose messages read overlap are one: two hits far apart may be bridged by what
/// was said between them.
pub fn merge_overlaps(list: Vec<Discussion>) -> Vec<Discussion> {
    let span = |d: &Discussion| d.all.as_ref().and_then(|a| Some((a.first()?.ts, a.last()?.ts)));
    let (mut talks, mut out): (Vec<Discussion>, Vec<Discussion>) =
        list.into_iter().partition(|d| d.thread.is_none() && span(d).is_some());
    // In order of their chats and starts, each joins the one before it that it overlaps: so do all
    // that overlap one another, whatever their order was.
    talks.sort_by_key(|d| (d.chat.clone(), span(d)));
    let mut merged_talks: Vec<Discussion> = Vec::new();
    for d in talks {
        match merged_talks.last_mut() {
            Some(o) if o.chat == d.chat && span(&d).zip(span(o)).is_some_and(|((start, _), (_, end))| start <= end) => {
                o.bits |= d.bits;
                o.terms.extend(d.terms);
                o.more |= d.more;
                o.read = (o.read.0.min(d.read.0), o.read.1.max(d.read.1));
                o.all = Some(merged([o.all.take().unwrap_or_default(), d.all.unwrap_or_default()]));
                o.hits.extend(d.hits);
                o.hits.sort_by_key(|h| h.m.ts);
            }
            _ => merged_talks.push(d),
        }
    }
    out.extend(merged_talks);
    out
}

/// Whether all of it was read: a thread with no more replies before those read.
pub fn whole(d: &Discussion) -> bool {
    d.all.is_some() && !d.more
}

/// Reads the first discussions of `list` around what was found in them, while the call has requests.
pub fn expand(work: &mut Work, list: &mut [Discussion], matcher: &Matcher) {
    for d in list {
        if work.requests_left() == 0 {
            break;
        }
        expand_one(work, d, matcher);
    }
}

fn expand_one(work: &mut Work, d: &mut Discussion, matcher: &Matcher) {
    let (Some(first), Some(last)) = (d.hits.first().map(|h| h.m.ts), d.hits.last().map(|h| h.m.ts)) else {
        return;
    };
    let until = last.saturating_add(EPISODE_GAP);
    let mut page = d.thread.and_then(|thread| work.thread(&d.chat, thread, None, PAGE));
    // Its replies were deleted: what was said is in the chat.
    if page.as_ref().is_some_and(|p| p.messages.is_empty() && p.more.is_none()) {
        d.thread = None;
        page = None;
    }
    if d.thread.is_none() {
        page = work.history(&d.chat, Some(until), 40);
    }
    let Some(page) = page else {
        return;
    };
    // Where the page begins: its oldest message, when more goes on before it.
    let oldest = page.messages.last().map(|m| m.ts);
    let from = page.more.and(oldest).unwrap_or(0);
    // What may come after the last hit was read in a thread, or in a chat up to now.
    let to = if d.thread.is_some() || until > work.now.ts() {
        u64::MAX
    } else {
        last
    };
    d.read = (from, to);
    let all = merged([page.messages, d.hits.iter().map(|h| h.m.clone()).collect()]);
    let all = match d.thread {
        Some(_) => {
            d.more = from > 0;
            all
        }
        None => {
            let part = episode(&all, first, last, 0);
            // It may go on before the page, or after the time it was read up to.
            let before = from > 0 && part.first().is_some_and(|m| m.ts <= from);
            let after =
                until <= work.now.ts() && part.last().is_some_and(|m| m.ts.saturating_add(EPISODE_GAP) >= until);
            d.more = before || after;
            part
        }
    };
    // What was found was matched already.
    let found: BTreeSet<_> = d.hits.iter().map(|h| key(&h.m)).collect();
    for m in all.iter().filter(|m| !found.contains(&key(m))) {
        let (bits, terms) = matcher.matches(m);
        d.bits |= bits;
        d.terms.extend(terms);
    }
    d.all = Some(all);
}

pub fn find(work: &mut Work, args: &ToolArgs) -> Result<String, String> {
    let groups = terms(args, true)?;
    let scope = scope(work, args)?;
    let limit = limit(args, 5);
    let matcher = Matcher::new(&groups);
    work.keep_for_reads(READS.min(limit));
    let (hits, left) = hits(work, &scope, &groups, &matcher)?;
    work.keep_for_reads(0);
    let mut list = clustered(hits);
    // The best are read: the words of the other groups may be in the replies around.
    let best = limit.min(list.len()).min(READS);
    expand(work, &mut list[..best], &matcher);
    let mut list = merge_overlaps(list);
    rank(&mut list);
    let mut body = String::new();
    let mut shown = 0;
    for d in list.iter().take(limit) {
        if body.len() > MAX_ANSWER * 3 / 4 {
            break;
        }
        shown += 1;
        body += &written(work, shown, d, &groups);
    }
    let mut out = tr!(
        "Ищем: {}. Найдено обсуждений: {}",
        "Looking for: {}. Discussions found: {}",
        groups_text(&groups),
        list.len()
    );
    if list.len() > shown {
        out += &tr!(", показаны первые {shown}", ", shown: the first {shown}");
    }
    out += &tr!(
        ". Время {}. Метки ‹…?› только подсказывают, что прочитать; • отмечает найденное.\n{body}",
        ". Times in {}. Marks ‹…?› only hint at what to read; • marks what was found.\n{body}",
        work.now.zone()
    );
    if list.len() > shown {
        out += either(
            "\nЕщё обсуждения (прочитать: read_discussion):\n",
            "\nMore discussions (to read: read_discussion):\n",
        );
        for d in list.iter().skip(shown).take(10) {
            if let Some(hit) = d.hits.iter().max_by_key(|h| (h.bits.count_ones(), h.terms.len())) {
                out += &format!(
                    "«{}» {} {}\n",
                    work.chats.title(&d.chat),
                    work.now.date(hit.m.ts),
                    work.line(&hit.m, 100, false)
                );
            }
        }
        if list.len() > shown + 10 {
            out += &tr!(
                "… и ещё {}: сузьте terms, chats или период.\n",
                "… and {} more: narrow terms, chats or the period.\n",
                list.len() - shown - 10
            );
        }
    }
    out += &who_took_part(work, &list[..shown]);
    Ok(work.finish(out, &scope, &[left, matcher.note()]))
}

/// One discussion: what was found in it, what has cues, and how it ended.
fn written(work: &Work, n: usize, d: &Discussion, groups: &[Group]) -> String {
    const MOST: usize = 9;
    let all = d.messages();
    let (Some(first), Some(last)) = (all.first(), all.last()) else {
        return String::new();
    };
    let (from, to) = (work.now.date(first.ts), work.now.date(last.ts));
    let mut out = tr!(
        "\n{n}. «{}», {}, {from}{} ({}), совпало групп: {} из {}",
        "\n{n}. «{}», {}, {from}{} ({}), groups matched: {} of {}",
        work.chats.title(&d.chat),
        kind(d.thread),
        if from == to { String::new() } else { format!("–{to}") },
        work.now.ago(last.ts),
        d.bits.count_ones(),
        groups.len()
    );
    out += &match &d.all {
        Some(_) => tr!(
            ", {}{}, пишут: {}\n",
            ", {}{}, by: {}\n",
            if d.more {
                either("не меньше: ", "no fewer than: ")
            } else {
                ""
            },
            messages(all.len()),
            people(all.iter().copied(), 4)
        ),
        None => either(", вокруг не читалось\n", ", what is around was not read\n").into(),
    };
    let found: BTreeSet<_> = d.hits.iter().map(|h| key(&h.m)).collect();
    let mut picked: Vec<usize> = (0..all.len())
        .filter(|&i| found.contains(&key(all[i])) || i + 1 == all.len() || !work.cues(all[i], 1).is_empty())
        .collect();
    if picked.len() > MOST {
        // The ends of a discussion say more than its middle.
        picked.drain(MOST / 2..picked.len() - (MOST - MOST / 2));
    }
    let mut next = 0;
    for &i in &picked {
        // Before the part that was read only what was found is known.
        let unread = i > 0 && all[i - 1].ts < d.read.0;
        if i > next || unread {
            out += &match (i - next, unread) {
                (0, _) => either("  … между ними не прочитано\n", "  … not read between them\n").to_owned(),
                (n, false) => format!("  … {}\n", messages(n)),
                (n, true) => tr!(
                    "  … {} и непрочитанное\n",
                    "  … {} and what was not read\n",
                    messages(n)
                ),
            };
        }
        next = i + 1;
        let mark = if found.contains(&key(all[i])) { '•' } else { ' ' };
        out += &format!("{mark} {}\n", work.line(all[i], 260, true));
    }
    if picked.len() < all.len() {
        out += either(
            "  (пропущенное: read_discussion)\n",
            "  (what is left out: read_discussion)\n",
        );
    }
    out
}

fn kind(thread: Option<u64>) -> &'static str {
    match thread {
        Some(_) => either("тред", "thread"),
        None => either("обсуждение", "discussion"),
    }
}

/// The authors, those who wrote most first.
fn people<'a>(list: impl Iterator<Item = &'a MessageView>, most: usize) -> String {
    let mut count: BTreeMap<&str, usize> = BTreeMap::new();
    for m in list {
        *count.entry(m.author.trim()).or_default() += 1;
    }
    let mut names: Vec<(&str, usize)> = count.into_iter().collect();
    names.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    let shown: Vec<String> = names.iter().take(most).map(|(name, _)| person(name)).collect();
    shown.join(", ") + &and_more(names.len() - shown.len())
}

/// Who asked and who answered in the discussions shown: whom to ask. No score: who writes most is not who
/// knows most.
fn who_took_part(work: &Work, list: &[Discussion]) -> String {
    let mut of: BTreeMap<&str, (usize, usize, u64)> = BTreeMap::new();
    for m in list
        .iter()
        .flat_map(Discussion::messages)
        .filter(|m| !m.author.trim().is_empty())
    {
        let (asked, said, last) = of.entry(m.author.trim()).or_default();
        *if work.asks(m) { asked } else { said } += 1;
        *last = m.ts.max(*last);
    }
    if of.len() < 2 {
        return String::new();
    }
    let mut people: Vec<_> = of.into_iter().collect();
    people.sort_by_key(|(_, (_, said, last))| std::cmp::Reverse((*said, *last)));
    let more = and_more(people.len().saturating_sub(5));
    let people: Vec<String> = people
        .into_iter()
        .take(5)
        .map(|(name, (asked, said, last))| {
            tr!(
                "{} (вопросов {asked}, других сообщений {said}, последнее {})",
                "{} (questions {asked}, other messages {said}, the last one {})",
                person(name),
                work.now.ago(last)
            )
        })
        .collect();
    tr!(
        "\nКто в этом участвовал: {}{more}.\n",
        "\nWho took part: {}{more}.\n",
        people.join("; ")
    )
}

pub fn read(work: &mut Work, args: &ToolArgs) -> Result<String, String> {
    let given = args.text("ref").unwrap_or_default();
    let at = work.chats.parse(given)?;
    let mode = args.text("mode").unwrap_or("auto");
    if mode == "message" {
        return whole_message(work, &at, given, args.integer("offset").unwrap_or(0));
    }
    let around = mode == "around";
    let before = args.text("before").map(|s| work.chats.parse(s)).transpose()?;
    if before.as_ref().is_some_and(|b| b.chat != at.chat) {
        return Err(either("before не из этого чата", "before is not of this chat").into());
    }
    let mut notes = Vec::new();
    let mut gaps = Vec::new();
    // The thread to read: the reply's, or the message's own when it has replies. One message is read
    // first, not a page: a page would cost the user's limit of messages for nothing.
    let mut thread = None;
    let mut root = None;
    if !around {
        match at.thread {
            Some(t) => thread = Some(t),
            None => {
                let m = work.message_at(&at)?.ok_or_else(|| gone(given))?;
                if m.replies > 0 || before.is_some() {
                    thread = Some(m.ts);
                }
                root = Some(m);
            }
        }
    }
    let mut list = Vec::new();
    if let Some(t) = thread {
        let reply = at.thread.map(|_| at.ts);
        list = whole_thread(
            work,
            &at.chat,
            t,
            reply,
            before.as_ref().map(|b| b.ts),
            &mut notes,
            &mut gaps,
        )?;
        if list.is_empty() && before.is_none() && root.is_some() {
            // All its replies were deleted: what was said is in the chat.
            thread = None;
            notes.clear();
            gaps.clear();
        }
    }
    let mut must = Some((at.chat.clone(), at.thread, at.ts));
    if let Some(t) = thread {
        if root.is_none() {
            root = work
                .message_at(&Ref {
                    chat: at.chat.clone(),
                    thread: None,
                    ts: t,
                })
                .ok()
                .flatten();
        }
        match root {
            Some(root) => list = merged([vec![root], list]),
            None => notes.push(
                either(
                    "Сообщение, с которого начался тред, не прочитано.",
                    "The message the thread began with was not read.",
                )
                .into(),
            ),
        }
    } else {
        let earlier = work.history(&at.chat, Some(at.ts), 30);
        let later = work.after(&at.chat, at.ts.saturating_sub(1), 30);
        if earlier.is_none() && later.is_none() {
            return Err(work.refusal());
        }
        if earlier.is_none() {
            notes.push(either("Что было раньше, не прочитано.", "What was before was not read.").into());
        }
        let all = merged([
            earlier.unwrap_or_default().messages,
            later.unwrap_or_default().messages,
            root.into_iter().collect(),
        ]);
        list = if around { all } else { episode(&all, at.ts, at.ts, 3) };
        if at.thread.is_some() {
            // A reply is not in the chat: what came next there stands for it.
            must = list.iter().find(|m| m.ts >= at.ts).or(list.last()).map(key);
            notes.push(tr!(
                "Это чат вокруг времени ответа; сам ответ и его тред: read_discussion ref={}.",
                "This is the chat around the time of the reply; the reply and its thread: read_discussion ref={}.",
                work.chats.ref_of(&at.chat, at.thread, at.ts)
            ));
        }
        if let (Some(first), Some(last)) = (list.first(), list.last()) {
            notes.push(tr!(
                "Раньше: read_discussion ref={} mode=around, позже: ref={} mode=around.",
                "Earlier: read_discussion ref={} mode=around, later: ref={} mode=around.",
                work.chats.name(first),
                work.chats.name(last)
            ));
        }
    }
    if list.is_empty() {
        return Err(gone(given));
    }
    if before.is_none() && !list.iter().any(|m| Some(key(m)) == must) {
        notes.push(tr!(
            "Самого сообщения {given} здесь нет: его удалили или оно не прочиталось.",
            "Message {given} itself is not here: it was deleted or could not be read."
        ));
    }
    let mut out = tr!(
        "«{}», {}, {}, время {}. Пишут: {}.\n",
        "«{}», {}, {}, times in {}. By: {}.\n",
        work.chats.title(&at.chat),
        kind(thread),
        messages(list.len()),
        work.now.zone(),
        people(list.iter(), 8)
    );
    let must = must.as_ref().filter(|_| before.is_none());
    let room = MAX_ANSWER.saturating_sub(out.len());
    let off = work.listing(
        &mut out,
        &list,
        Show {
            cut: 1200,
            room,
            must,
            gaps: &gaps,
        },
    );
    if let Some(last) = off.last() {
        // In a thread, older replies are paged by `before`: the shown one right after those left out.
        let next = list
            .iter()
            .find(|m| m.ts > last.ts && !off.iter().any(|o| is(o, &key(m))));
        notes.push(match (thread, next) {
            (Some(_), Some(next)) => tr!(
                "Не поместилось: {}. Прочитать: read_discussion ref={} before={}.",
                "Did not fit: {}. To read: read_discussion ref={} before={}.",
                messages(off.len()),
                given.trim_matches(['[', ']']),
                work.chats.name(next)
            ),
            _ => tr!(
                "Не поместилось: {}. Прочитать: read_discussion ref={} mode=around.",
                "Did not fit: {}. To read: read_discussion ref={} mode=around.",
                messages(off.len()),
                work.chats.name(last)
            ),
        });
    }
    let scope = Scope {
        chats: vec![at.chat],
        ..Scope::default()
    };
    Ok(work.finish(out, &scope, &notes))
}

pub fn gone(given: &str) -> String {
    tr!(
        "сообщения {given} больше нет: его удалили или чат почистили",
        "message {given} is no longer there: it was deleted or the chat was cleared"
    )
}

/// Up to two pages of a thread's replies: the latest, or those before `before`; and when reply `reply`
/// is older than the first page, the page of it.
fn whole_thread(
    work: &mut Work,
    chat: &str,
    thread: u64,
    reply: Option<u64>,
    before: Option<u64>,
    notes: &mut Vec<String>,
    gaps: &mut Vec<u64>,
) -> Result<Vec<MessageView>, String> {
    let first = work.thread(chat, thread, before, PAGE).ok_or_else(|| work.refusal())?;
    let mut more = first.more;
    let mut list = merged([first.messages]);
    if let Some(next) = more {
        // The next page goes on from the first, or is where the reply asked for is.
        let jump = reply.filter(|r| before.is_none() && *r < next);
        if let Some(older) = work.thread(chat, thread, Some(jump.map_or(next, |r| r.saturating_add(1))), PAGE) {
            if jump.is_some_and(|r| r.saturating_add(1) < next) {
                gaps.push(next);
                notes.push(tr!(
                    "Ответы до {} могли быть пропущены: read_discussion с тем же ref и before={0}.",
                    "Replies before {} may be left out: read_discussion with the same ref and before={0}.",
                    work.chats.ref_of(chat, Some(thread), next)
                ));
            }
            more = older.more;
            list = merged([older.messages, list]);
        }
    }
    if let Some(next) = more {
        gaps.push(next);
        notes.push(tr!(
            "Раньше в треде есть ещё: read_discussion с тем же ref и before={}.",
            "There is more in the thread before: read_discussion with the same ref and before={}.",
            work.chats.ref_of(chat, Some(thread), next)
        ));
    }
    Ok(list)
}

/// The most of one message written at once, in bytes.
const PART: usize = 24_000;

/// One message whole from `offset` on. Only what people wrote is counted, which is in «»: the answer's
/// own words between may be of another language the next time.
fn whole_message(work: &mut Work, at: &Ref, given: &str, offset: i64) -> Result<String, String> {
    let m = work.message_at(at)?.ok_or_else(|| gone(given))?;
    let line = work.line(&m, usize::MAX, true);
    let offset = usize::try_from(offset).unwrap_or(0);
    let total = people_wrote(&line);
    if offset > 0 && offset >= total {
        return Err(tr!(
            "сообщение короче: в нём {total} симв.",
            "the message is shorter: it has {total} chars"
        ));
    }
    let (part, end) = part_of(&line, offset, PART);
    let mut out = format!("«{}» {}\n", work.chats.title(&m.chat), work.now.date(m.ts));
    if offset > 0 {
        out += &tr!(
            "продолжение {}, с {offset}: ",
            "continued {}, from {offset}: ",
            work.chats.name(&m)
        );
    }
    out += part.trim_start();
    out.push('\n');
    let notes = match end < total {
        true => vec![tr!(
            "Показано до {end} из {total} симв. Дальше: read_discussion ref={} mode=message offset={end}.",
            "Shown up to {end} of {total} chars. Next: read_discussion ref={} mode=message offset={end}.",
            work.chats.name(&m)
        )],
        false => vec![],
    };
    let scope = Scope {
        chats: vec![at.chat.clone()],
        ..Scope::default()
    };
    Ok(work.finish(out, &scope, &notes))
}

/// How many characters of `line` are people's: those in «».
fn people_wrote(line: &str) -> usize {
    line.split('«')
        .skip(1)
        .map(|q| q.split('»').next().unwrap_or(q).chars().count())
        .sum()
}

/// The part of `line` from people's character `offset` on, in about `room` bytes, and how many of their
/// characters it goes up to. A quote the part begins or ends inside of is opened or closed there with …;
/// the answer's own words are never cut.
fn part_of(line: &str, offset: usize, room: usize) -> (String, usize) {
    let (mut out, mut inside, mut n) = (String::new(), false, 0);
    for c in line.chars() {
        match c {
            '«' => inside = true,
            '»' => inside = false,
            _ if inside => {
                if n >= offset {
                    if out.is_empty() && offset > 0 {
                        out.push_str("«…");
                    }
                    if out.len() + c.len_utf8() > room && n > offset {
                        out.push_str("…»");
                        return (out, n);
                    }
                    out.push(c);
                }
                n += 1;
                continue;
            }
            _ => {}
        }
        // The answer's own words and quote marks, once what is before them was shown.
        if n >= offset && (n > offset || offset == 0 || c == '»' && !out.is_empty()) {
            out.push(c);
        }
    }
    (out, n)
}

#[cfg(test)]
mod tests {
    use super::super::tests::call;
    use super::*;
    use crate::fake::{Fake, chat, said};
    use mostik_plugin_api::Lang;
    use serde_json::json;

    fn payments() -> Fake {
        let mut root = said("caaaaaa001", 600, "Анна", "Как делаем возврат денег?");
        root.replies = 3;
        let reply = |minutes, author: &str, text: &str| MessageView {
            thread: Some(root.ts),
            ..said("caaaaaa001", minutes, author, text)
        };
        let mut messages = vec![
            root.clone(),
            reply(590, "Борис", "Через заявку в поддержку"),
            reply(580, "Вера", "Срок 14 дней"),
            reply(570, "Анна", "Решили: так и делаем"),
            said("caaaaaa001", 300, "Глеб", "Обед?"),
            said("caaaaaa001", 120, "Борис", "Про возврат: лимит 5000"),
            said("caaaaaa001", 115, "Вера", "Ок, принято"),
        ];
        messages.extend((0..40).map(|i| said("caaaaaa001", 2000 + i, "Шум", "болтовня")));
        Fake::new(vec![chat("caaaaaa001", "Оплата")], messages)
    }

    #[test]
    fn discussions_are_found_with_their_replies() {
        let mut host = payments();
        let out = call(
            &mut host,
            Lang::Ru,
            "find_discussions",
            json!({"terms": ["возврат|refund", "срок|лимит"]}),
        )
        .unwrap();
        assert!(out.contains("Найдено обсуждений: 2"), "{out}");
        // The thread, whose deciding reply has none of the words, is read whole.
        let thread = out.find("тред").unwrap();
        assert!(
            out[thread..].contains("«Решили: так и делаем»") && out.contains("совпало групп: 2 из 2"),
            "{out}"
        );
        assert!(out.contains("• [caaaaa:") && out.contains("‹решение?›"), "{out}");
        assert!(out.contains("Кто в этом участвовал:"), "{out}");
        assert!(host.asked.len() <= 10, "{:?}", host.asked);
    }

    #[test]
    fn a_talk_bridged_by_other_messages_is_one_discussion() {
        let messages = vec![
            said("caaaaaa001", 100, "Анна", "Возврат денег как делаем"),
            said("caaaaaa001", 90, "Борис", "по заявке"),
            said("caaaaaa001", 80, "Вера", "а сроки"),
            said("caaaaaa001", 70, "Борис", "две недели"),
            said("caaaaaa001", 60, "Анна", "Возврат согласовали"),
        ];
        let mut host = Fake::new(vec![chat("caaaaaa001", "Оплата")], messages);
        let out = call(&mut host, Lang::En, "find_discussions", json!({"terms": ["возврат"]})).unwrap();
        assert!(
            out.contains("Discussions found: 1") && out.contains("5 messages"),
            "{out}"
        );
    }

    #[test]
    fn a_discussion_is_read_by_any_ref_of_it() {
        let mut host = payments();
        let root = host.messages[0].clone();
        let reply = host.messages[2].clone();
        let refs = crate::refs::Chats::of(&host.chats, |_| true);
        let out = call(
            &mut host,
            Lang::En,
            "read_discussion",
            json!({"ref": refs.name(&reply)}),
        )
        .unwrap();
        assert!(
            out.contains("thread, 4 messages") && out.contains("«Как делаем возврат денег?»"),
            "{out}"
        );
        // A root is read as one message first, then its thread: no page of the chat.
        host.asked.clear();
        let out = call(&mut host, Lang::En, "read_discussion", json!({"ref": refs.name(&root)})).unwrap();
        assert!(out.contains("thread, 4 messages"), "{out}");
        assert_eq!(host.asked, ["history caaaaaa001", "thread caaaaaa001"]);
        let later = refs.name(&host.messages[5]);
        let around = call(&mut host, Lang::En, "read_discussion", json!({"ref": later})).unwrap();
        assert!(
            around.contains("discussion, 5 messages")
                && around.contains("«Ок, принято»")
                && around.matches("болтовня").count() == 1,
            "{around}"
        );
        let gone = call(&mut host, Lang::En, "read_discussion", json!({"ref": "caaaaa:1"})).unwrap_err();
        assert!(gone.contains("no longer there"), "{gone}");
    }

    #[test]
    fn a_long_message_is_read_in_parts_of_what_people_wrote() {
        let text: String = (0..3000).map(|i| format!("слово{i} ")).collect();
        let m = MessageView {
            forwarded: vec![mostik_plugin_api::QuoteView {
                author: "Вера".into(),
                text: "переслано".into(),
            }],
            ..said("caaaaaa001", 5, "Анна", &text)
        };
        let mut host = Fake::new(vec![chat("caaaaaa001", "Оплата")], vec![m.clone()]);
        let name = crate::refs::Chats::of(&host.chats, |_| true).name(&m);
        let (mut offset, mut parts, mut whole) = (0, 0, String::new());
        for lang in [Lang::Ru, Lang::En, Lang::Ru, Lang::En, Lang::Ru] {
            let out = call(
                &mut host,
                lang,
                "read_discussion",
                json!({"ref": name, "mode": "message", "offset": offset}),
            )
            .unwrap();
            let body = out.lines().nth(1).unwrap();
            for q in body.split('«').skip(1) {
                whole += q
                    .split('»')
                    .next()
                    .unwrap()
                    .trim_start_matches('…')
                    .trim_end_matches('…');
            }
            parts += 1;
            match out.split("offset=").nth(1) {
                Some(next) => {
                    offset = next
                        .chars()
                        .take_while(char::is_ascii_digit)
                        .collect::<String>()
                        .parse()
                        .unwrap()
                }
                None => break,
            }
        }
        assert!(parts > 1, "{parts}");
        assert_eq!(
            whole,
            format!("Анна{}Верапереслано", crate::text::one_line(&text, usize::MAX))
        );
        assert!(host.asked.iter().all(|a| a == "history caaaaaa001"));
    }
}
