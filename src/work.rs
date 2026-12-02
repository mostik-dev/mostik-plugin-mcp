//! One call of a tool: what it reads through Mostik within its share of requests, how it writes messages
//! into the answer, and what it has to say it did not look at.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use mostik_plugin_api::guest::{FilePart, Found, Page};
use mostik_plugin_api::limits::{MAX_ARGUMENT_ITEMS, MAX_SEARCH_CHATS, MAX_TOOL_TEXT};
use mostik_plugin_api::{ChatView, MemberView, MessageView};

use crate::cues::{Cue, cues};
use crate::lang::{and_more, chats, either, messages, tr};
use crate::refs::{Chats, Ref};
use crate::text::{cut_line, fold, one_line, person};
use crate::time::{MINUTE, Now};

/// What Mostik does for the plugin. Every call but `chats` may cost a request to Telemost, which Mostik
/// limits for all plugins together. Pages come newest first.
pub trait Host {
    fn chats(&mut self) -> Result<Vec<ChatView>, String>;
    fn history(&mut self, chat: &str, before: Option<u64>, limit: u16) -> Result<Page, String>;
    fn after(&mut self, chat: &str, after: u64, limit: u16) -> Result<Page, String>;
    fn thread(&mut self, chat: &str, thread: u64, before: Option<u64>, limit: u16) -> Result<Page, String>;
    fn search(&mut self, chats: &[String], query: &str, limit: u16) -> Result<Found, String>;
    fn members(&mut self, chat: &str) -> Result<(Vec<MemberView>, bool), String>;
    fn file(
        &mut self,
        chat: &str,
        thread: Option<u64>,
        ts: u64,
        file: u16,
        offset: u32,
        limit: u32,
    ) -> Result<FilePart, String>;
}

/// The body of an answer, in bytes of UTF-8 (two a Cyrillic letter): some seven thousand tokens. The
/// answer is cut to [`MOST`] whatever a tool wrote, and the coverage comes after it.
pub const MAX_ANSWER: usize = 22_000;
const MOST: usize = 30_000;

/// A page of messages, as Mostik gives at most.
pub const PAGE: u16 = 50;

/// Requests to Telemost one call makes at most: Mostik lets a tool call make 14, and some twenty a minute
/// for all that plugins do, so a call keeps to fewer.
pub const REQUESTS: usize = 10;

/// The most requests of one search (Mostik's limit: a chat past it is not searched).
const PER_SEARCH: usize = 6;

/// The most chats one call looks at.
pub const MAX_CHATS: usize = 4 * MAX_SEARCH_CHATS;

/// From how many chats on Mostik searches them with the rest of their organization, the newest first.
const TOGETHER: usize = 3;

/// Parts one discussion in a chat without threads from the next: about what parts talks in team chats.
pub const EPISODE_GAP: u64 = 25 * MINUTE;

/// The longest line of a message with what it forwards.
const MAX_LINE: usize = 2_600;

/// What tells a message from another.
pub type Key = (String, Option<u64>, u64);

pub fn key(m: &MessageView) -> Key {
    (m.chat.clone(), m.thread, m.ts)
}

/// The thread a message is of: its own when it has replies.
pub fn thread_of(m: &MessageView) -> Option<u64> {
    m.thread.or((m.replies > 0).then_some(m.ts))
}

/// Whether `m` is the message of `k`, without making a key of it.
pub fn is(m: &MessageView, k: &Key) -> bool {
    m.ts == k.2 && m.thread == k.1 && m.chat == k.0
}

/// The messages of all the lists, each once (as the first list has it), oldest first.
pub fn merged(lists: impl IntoIterator<Item = Vec<MessageView>>) -> Vec<MessageView> {
    let mut out: Vec<MessageView> = lists.into_iter().flatten().collect();
    // Stable: of the same message, the one of the earlier list stays first.
    out.sort_by(|a, b| (a.ts, a.thread, &a.chat).cmp(&(b.ts, b.thread, &b.chat)));
    out.dedup_by(|a, b| a.ts == b.ts && a.thread == b.thread && a.chat == b.chat);
    out
}

/// The messages a call is about: of which chats, of when, by whom.
#[derive(Debug, Clone, Default)]
pub struct Scope {
    pub chats: Vec<String>,
    /// How many chats more were asked for than one call looks at.
    pub over: usize,
    pub since: Option<u64>,
    pub until: Option<u64>,
    /// A part of the author's name, folded as [`Scope::author`] makes it.
    pub author: Option<String>,
}

impl Scope {
    pub fn has(&self, m: &MessageView) -> bool {
        self.since.is_none_or(|s| m.ts >= s)
            && self.until.is_none_or(|u| m.ts < u)
            && self
                .author
                .as_ref()
                .is_none_or(|a| Self::author(&m.author).contains(a.as_str()))
    }

    /// A name, or a part of one, as it is compared: an agent gives one as an answer wrote it.
    pub fn author(name: &str) -> String {
        let name = name.trim();
        let bare = name.strip_prefix('«').and_then(|s| s.strip_suffix('»')).unwrap_or(name);
        fold(&one_line(bare, usize::MAX))
    }
}

/// How a list of messages is written.
#[derive(Clone, Copy, Default)]
pub struct Show<'a> {
    /// The most characters of a text.
    pub cut: usize,
    /// The most bytes of all.
    pub room: usize,
    /// The message shown in any case, with those around it.
    pub must: Option<&'a Key>,
    /// Before the first message of these times on, some were not read.
    pub gaps: &'a [u64],
}

pub struct Work<'a> {
    host: &'a mut dyn Host,
    /// The chats it may read, those it may write in, and all granted.
    pub chats: Chats,
    pub writable: Chats,
    pub all: Chats,
    pub now: Now,
    /// Requests left, and how many of them searches leave for reads.
    left: usize,
    kept: usize,
    /// The searches made, with how many messages each found, `None` for one refused.
    searches: Vec<(String, Option<usize>)>,
    /// Chats read or searched; searched by some search; left out of some search.
    looked: BTreeSet<String>,
    searched: BTreeSet<String>,
    failed: BTreeSet<String>,
    /// The queries the server gave only the newest matches for.
    partial: Vec<String>,
    /// What Mostik refused, in its words.
    troubles: Vec<String>,
    /// What of the messages read cannot be read here, each counted once.
    counted: BTreeSet<Key>,
    voice: usize,
    files: usize,
    foreign: usize,
    /// Telemost's notes of calls (a start or an end) in the chats read: what is said on one is not in the chat.
    calls: BTreeSet<(String, u64)>,
    /// The cues of the messages seen, each looked for once: a message is written and weighed more than once.
    cued: RefCell<BTreeMap<Key, Vec<Cue>>>,
}

impl<'a> Work<'a> {
    pub fn new(host: &'a mut dyn Host, now: Now) -> Result<Self, String> {
        let all = host.chats()?;
        Ok(Work {
            host,
            chats: Chats::of(&all, |c| c.read),
            writable: Chats::of(&all, |c| c.write),
            all: Chats::of(&all, |_| true),
            now,
            left: REQUESTS,
            kept: 0,
            searches: Vec::new(),
            looked: BTreeSet::new(),
            searched: BTreeSet::new(),
            failed: BTreeSet::new(),
            partial: Vec::new(),
            troubles: Vec::new(),
            counted: BTreeSet::new(),
            voice: 0,
            files: 0,
            foreign: 0,
            calls: BTreeSet::new(),
            cued: RefCell::default(),
        })
    }

    /// Lets this call make `n` requests in all.
    pub fn allow(&mut self, n: usize) {
        self.left = n;
    }

    /// Keeps `n` requests for reads: searches do not take them.
    pub fn keep_for_reads(&mut self, n: usize) {
        self.kept = n;
    }

    pub fn requests_left(&self) -> usize {
        self.left
    }

    fn trouble(&mut self, why: String) {
        if !self.troubles.contains(&why) {
            self.troubles.push(why);
        }
    }

    /// Why nothing could be read.
    pub fn refusal(&self) -> String {
        match self.troubles.is_empty() {
            true => either("ничего не прочиталось", "nothing could be read").into(),
            false => self.troubles.join("; "),
        }
    }

    /// Whether something was asked of Mostik and nothing was read.
    pub fn read_nothing(&self) -> bool {
        self.looked.is_empty() && !self.troubles.is_empty()
    }

    /// Whether searches were made and Mostik answered none.
    pub fn all_refused(&self) -> bool {
        !self.searches.is_empty() && self.searches.iter().all(|(_, n)| n.is_none())
    }

    /// Notes what of `list` cannot be read and when there were calls; leaves out notes of the chat.
    fn noted(&mut self, mut list: Vec<MessageView>) -> Vec<MessageView> {
        for m in list.iter().filter(|m| m.kind.as_deref() == Some("call")) {
            self.calls.insert((m.chat.clone(), m.ts));
        }
        list.retain(|m| !matches!(m.kind.as_deref(), Some("system" | "call")));
        for m in &list {
            if self.counted.insert(key(m)) {
                self.voice += usize::from(m.kind.as_deref() == Some("voice"));
                self.files += m.files.len();
                self.foreign += m
                    .forwarded
                    .iter()
                    .filter(|f| f.text.is_empty() && f.author.is_empty())
                    .count();
            }
        }
        list
    }

    /// One read, if the call has a request left.
    fn read(&mut self, chat: &str, read: impl FnOnce(&mut dyn Host) -> Result<Page, String>) -> Option<Page> {
        self.spend(1).ok()?;
        match read(&mut *self.host) {
            Ok(page) => {
                self.looked.insert(chat.to_owned());
                let messages = self.noted(page.messages);
                Some(Page {
                    messages,
                    more: page.more,
                })
            }
            Err(why) => {
                self.trouble(why);
                None
            }
        }
    }

    /// Up to `limit` messages of a chat, newest first, older than `before`.
    pub fn history(&mut self, chat: &str, before: Option<u64>, limit: u16) -> Option<Page> {
        self.read(chat, |h| h.history(chat, before, limit))
    }

    /// The first `limit` messages of a chat after `after`.
    pub fn after(&mut self, chat: &str, after: u64, limit: u16) -> Option<Page> {
        self.read(chat, |h| h.after(chat, after, limit))
    }

    /// A page of replies of a thread, newest first, older than `before`.
    pub fn thread(&mut self, chat: &str, thread: u64, before: Option<u64>, limit: u16) -> Option<Page> {
        self.read(chat, |h| h.thread(chat, thread, before, limit))
    }

    /// Message `at`, `None` when it is no longer there: one read, as Mostik reads it for a file of it.
    pub fn message_at(&mut self, at: &Ref) -> Result<Option<MessageView>, String> {
        let before = Some(at.ts.saturating_add(1));
        let page = match at.thread {
            Some(thread) => self.thread(&at.chat, thread, before, 1),
            None => self.history(&at.chat, before, 1),
        };
        let page = page.ok_or_else(|| self.refusal())?;
        Ok(page
            .messages
            .into_iter()
            .find(|m| m.ts == at.ts && m.thread == at.thread))
    }

    /// Takes `n` requests of the call, or says it has none left.
    fn spend(&mut self, n: usize) -> Result<(), String> {
        if self.left < n {
            let why: String = either("запросы этого вызова исчерпаны", "the requests of this call are spent").into();
            self.trouble(why.clone());
            return Err(why);
        }
        self.left -= n;
        Ok(())
    }

    pub fn members(&mut self, chat: &str) -> Result<(Vec<MemberView>, bool), String> {
        self.spend(1)?;
        self.host.members(chat)
    }

    /// A part of a file: Mostik reads the message again and the file, two requests.
    pub fn file(&mut self, at: &Ref, file: u16, offset: u32, limit: u32) -> Result<FilePart, String> {
        self.spend(2)?;
        self.host.file(&at.chat, at.thread, at.ts, file, offset, limit)
    }

    /// What a search of `chats` costs: a direct chat one request, chats of a group together one when there
    /// are three or more (Mostik searches their organization), else one each. The plugin does not know the
    /// organizations: chats of several cost more, and Mostik then leaves those past its six requests
    /// unsearched and says so, which the coverage tells.
    fn cost(&self, chats: &[String]) -> usize {
        let direct = chats
            .iter()
            .filter(|c| self.chats.get(c).is_some_and(|c| c.direct))
            .count();
        let group = chats.len() - direct;
        direct + if group >= TOGETHER { 1 } else { group }
    }

    /// `chats` in searches Mostik makes whole: ten chats and six requests at most each.
    fn portions(&self, chats: &[String]) -> Vec<Vec<String>> {
        let direct = |c: &&String| self.chats.get(c).is_some_and(|c| c.direct);
        let (direct, group): (Vec<&String>, Vec<&String>) = chats.iter().partition(direct);
        let mut out: Vec<Vec<String>> = group
            .chunks(MAX_SEARCH_CHATS)
            .map(|c| c.iter().map(|s| (*s).clone()).collect())
            .collect();
        for c in direct {
            match out
                .iter_mut()
                .find(|p| p.len() < MAX_SEARCH_CHATS && self.cost(p) < PER_SEARCH)
            {
                Some(p) => p.push(c.clone()),
                None => out.push(vec![c.clone()]),
            }
        }
        out
    }

    /// How many queries over `chats` the call has requests for, past those kept for reads.
    pub fn queries_for(&self, chats: &[String]) -> usize {
        let cost: usize = self.portions(chats).iter().map(|p| self.cost(p)).sum();
        self.left.saturating_sub(self.kept) / cost.max(1)
    }

    /// The messages the server finds for `query` in `chats`, as far as the call has requests.
    pub fn search(&mut self, chats: &[String], query: &str) -> Vec<MessageView> {
        let (mut list, mut answered) = (Vec::new(), false);
        let mut failed = BTreeSet::new();
        for some in self.portions(chats) {
            let cost = self.cost(&some);
            if self.left < self.kept + cost {
                failed.extend(some);
                continue;
            }
            self.left -= cost;
            match self.host.search(&some, query, 20) {
                Ok(found) => {
                    answered = true;
                    let missed: BTreeSet<String> = found.failed.into_iter().collect();
                    for c in some.iter().filter(|c| !missed.contains(*c)) {
                        self.searched.insert(c.clone());
                        self.looked.insert(c.clone());
                    }
                    failed.extend(missed);
                    if found.partial && !self.partial.iter().any(|q| q == query) {
                        self.partial.push(query.to_owned());
                    }
                    list.extend(self.noted(found.messages));
                }
                Err(why) => {
                    self.trouble(why);
                    failed.extend(some);
                }
            }
        }
        // A search refused whole is told as not done; its chats are not unsearched for it.
        if answered {
            self.failed.extend(failed);
        }
        self.searches.push((query.to_owned(), answered.then_some(list.len())));
        list
    }

    /// The cues of `m`, at most `max`, a question last (see [`cues`]).
    pub fn cues(&self, m: &MessageView, max: usize) -> Vec<Cue> {
        let mut cued = self.cued.borrow_mut();
        let all = cued.entry(key(m)).or_insert_with(|| cues(&m.text, usize::MAX));
        let mut out: Vec<Cue> = all.iter().copied().filter(|c| *c != Cue::Question).take(max).collect();
        if out.len() < max && all.contains(&Cue::Question) {
            out.push(Cue::Question);
        }
        out
    }

    /// Whether `m` asks something.
    pub fn asks(&self, m: &MessageView) -> bool {
        self.cues(m, usize::MAX).contains(&Cue::Question)
    }

    /// A message on one line: its ref, time, author and what it says.
    pub fn line(&self, m: &MessageView, cut: usize, with_cues: bool) -> String {
        let mut out = format!(
            "[{}] {} {}: {}",
            self.chats.name(m),
            self.now.time(m.ts),
            person(&m.author),
            self.body(m, cut)
        );
        let found = if with_cues { self.cues(m, 2) } else { Vec::new() };
        if !found.is_empty() {
            let labels: Vec<&str> = found.iter().map(|c| c.label()).collect();
            out += &format!(" ‹{}?›", labels.join("?, "));
        }
        out
    }

    /// What a message says and has. All that people wrote is in «», which no text of theirs has.
    pub fn body(&self, m: &MessageView, cut: usize) -> String {
        let whole = cut == usize::MAX;
        let mut out = String::new();
        if let Some(q) = &m.quote {
            let quoted = one_line(&q.text, if whole { cut } else { 120 });
            out += &tr!(
                "(в ответ {}: «{quoted}») ",
                "(in reply to {}: «{quoted}») ",
                person(&q.author)
            );
        }
        out += &match (m.text.trim().is_empty(), m.kind.as_deref()) {
            (true, Some("voice")) => either("(голосовое сообщение)", "(voice message)").into(),
            (true, Some("sticker")) => either("(стикер)", "(sticker)").into(),
            (true, _) => String::new(),
            _ => {
                let (text, left) = cut_line(&m.text, cut);
                let rest = left.map(|n| {
                    tr!(
                        " (ещё {n} симв., целиком: mode=message)",
                        " ({n} more chars, whole: mode=message)"
                    )
                });
                format!("«{text}»{}", rest.unwrap_or_default())
            }
        };
        let mut left = 0;
        for f in &m.forwarded {
            let one = match f.text.is_empty() && f.author.is_empty() {
                true => either(
                    " (переслано из чата, который плагину не разрешён)",
                    " (forwarded from a chat not allowed)",
                )
                .to_owned(),
                false => tr!(
                    " (переслано, {}: «{}»)",
                    " (forwarded, {}: «{}»)",
                    person(&f.author),
                    one_line(&f.text, cut)
                ),
            };
            if out.len() + one.len() > MAX_LINE.max(cut.saturating_mul(2)) {
                left += 1;
            } else {
                out += &one;
            }
        }
        if left > 0 {
            out += &tr!(
                " (и ещё пересланных: {left}, целиком: mode=message)",
                " (and {left} more forwarded, whole: mode=message)"
            );
        }
        if !m.files.is_empty() {
            let (most, cut) = if whole { (usize::MAX, usize::MAX) } else { (8, 60) };
            out += &tr!(" (файлы: {})", " (files: {})", quoted_list(&m.files, most, cut));
        }
        let mut marks: Vec<String> = Vec::new();
        if m.mine {
            marks.push(either("от пользователя", "by the user").into());
        } else if m.mentions_me {
            marks.push(either("упоминает пользователя", "mentions the user").into());
        }
        if m.important {
            marks.push(either("важное", "important").into());
        }
        if m.edited {
            marks.push(either("изменено", "edited").into());
        }
        if m.replies > 0 {
            marks.push(tr!("тред: {}", "thread: {}", m.replies));
        }
        for r in m.reactions.iter().take(6) {
            let emoji = one_line(&r.emoji, 12);
            // One of letters is a name, which could read as a mark.
            marks.push(match emoji.contains(char::is_alphabetic) {
                true => format!("«{emoji}» {}", r.count),
                false => format!("{emoji}{}", r.count),
            });
        }
        if !marks.is_empty() {
            out += &format!(
                " {{{}{}}}",
                marks.join(", "),
                and_more(m.reactions.len().saturating_sub(6))
            );
        }
        out.trim().to_owned()
    }

    /// A message without what it forwards and its files, which may be long: only how many there are.
    pub fn brief(&self, m: &MessageView, cut: usize) -> String {
        let own = MessageView {
            forwarded: Vec::new(),
            files: Vec::new(),
            ..m.clone()
        };
        let mut out = self.line(&own, cut, true);
        let mut left = Vec::new();
        if !m.forwarded.is_empty() {
            left.push(tr!("пересланных: {}", "forwarded: {}", m.forwarded.len()));
        }
        if !m.files.is_empty() {
            left.push(tr!("файлов: {}", "files: {}", m.files.len()));
        }
        if !left.is_empty() {
            out += &tr!(
                " (НЕ ПОКАЗАНО, {}: mode=message)",
                " (NOT SHOWN, {}: mode=message)",
                left.join(", ")
            );
        }
        out
    }

    /// Writes `list` (oldest first) under its dates in up to `room` bytes: the one that must be there with
    /// those around it, then the latest. A long message is cut rather than left out; each run left out
    /// is marked where it was, so no two lines stand together that were not said so. Gives those left out.
    pub fn listing(&self, out: &mut String, list: &[MessageView], show: Show) -> Vec<MessageView> {
        const DATE: usize = 24;
        let Show { cut, room, must, gaps } = show;
        let mut lines: Vec<String> = list.iter().map(|m| self.line(m, cut, true)).collect();
        let whole: usize = lines.iter().map(|l| l.len() + DATE).sum();
        let mut shown = vec![whole <= room; list.len()];
        if whole > room {
            let mut take = |i: usize, left: &mut usize| {
                if shown[i] {
                    return true;
                }
                if lines[i].len() + DATE > *left {
                    lines[i] = self.brief(&list[i], 120);
                }
                let size = lines[i].len() + DATE;
                shown[i] = size <= *left;
                if shown[i] {
                    *left -= size;
                }
                shown[i]
            };
            let mut left = room;
            if let Some(at) = must.and_then(|k| list.iter().position(|m| is(m, k))) {
                // It and what is around it have half of the room, the latest the rest.
                let mut half = room / 2;
                take(at, &mut half);
                let (mut back, mut on) = (at.checked_sub(1), Some(at + 1).filter(|&i| i < list.len()));
                while back.is_some() || on.is_some() {
                    on = on
                        .filter(|&i| take(i, &mut half))
                        .map(|i| i + 1)
                        .filter(|&i| i < list.len());
                    back = back.filter(|&i| take(i, &mut half)).and_then(|i| i.checked_sub(1));
                }
                left = room - room / 2 + half;
            }
            for i in (0..list.len()).rev() {
                if !take(i, &mut left) {
                    break;
                }
            }
        }
        let (mut date, mut off, mut run) = (String::new(), Vec::new(), Vec::<&MessageView>::new());
        for (i, m) in list.iter().enumerate() {
            let gap = i > 0 && gaps.iter().any(|&at| list[i - 1].ts < at && at <= m.ts);
            // What was left out before is marked before what was not read after it.
            if !run.is_empty() && (shown[i] || gap) {
                out.push_str(&self.left_out(&run));
                off.extend(run.drain(..).cloned());
            }
            if gap {
                out.push_str(either(
                    "… НЕ ПРОЧИТАНО, что между ними\n",
                    "… NOT READ what is between them\n",
                ));
            }
            if !shown[i] {
                run.push(m);
                continue;
            }
            if i > 0 && list[i - 1].chat == m.chat {
                self.calls_between(out, &mut date, &m.chat, list[i - 1].ts, m.ts);
            }
            let day = self.now.date(m.ts);
            if day != date {
                out.push_str(&format!("{day}\n"));
                date = day;
            }
            out.push_str(&lines[i]);
            out.push('\n');
        }
        if !run.is_empty() {
            out.push_str(&self.left_out(&run));
            off.extend(run.into_iter().cloned());
        }
        off
    }

    /// The mark in place of messages in a row that did not fit.
    fn left_out(&self, run: &[&MessageView]) -> String {
        let (Some(first), Some(last)) = (run.first(), run.last()) else {
            return String::new();
        };
        let ends = match run.len() {
            1 => self.chats.name(first),
            _ => tr!(
                "от {} до {}",
                "from {} to {}",
                self.chats.name(first),
                self.chats.name(last)
            ),
        };
        tr!(
            "… НЕ ПОКАЗАНО: {} ({ends})\n",
            "… NOT SHOWN: {} ({ends})\n",
            messages(run.len())
        )
    }

    /// The notes of calls in `chat` between two messages, a line a day.
    fn calls_between(&self, out: &mut String, date: &mut String, chat: &str, from: u64, to: u64) {
        if to <= from + 1 {
            return;
        }
        let mut days: Vec<(String, Vec<String>)> = Vec::new();
        for (_, ts) in self.calls.range((chat.to_owned(), from + 1)..(chat.to_owned(), to)) {
            let day = self.now.date(*ts);
            match days.last_mut() {
                Some((d, times)) if *d == day => times.push(self.now.time(*ts)),
                _ => days.push((day, vec![self.now.time(*ts)])),
            }
        }
        for (day, times) in days {
            if day != *date {
                out.push_str(&format!("{day}\n"));
                *date = day;
            }
            out.push_str(&tr!(
                "… звонок в чате (начало или конец): {}\n",
                "… a call in the chat (its start or end): {}\n",
                times.join(", ")
            ));
        }
    }

    /// The calls seen in the chats and the period of `scope`, the latest.
    fn calls_of(&self, scope: &Scope) -> String {
        const MOST: usize = 6;
        let mut calls: Vec<&(String, u64)> = self
            .calls
            .iter()
            .filter(|(c, ts)| {
                scope.chats.contains(c) && scope.since.is_none_or(|s| *ts >= s) && scope.until.is_none_or(|u| *ts < u)
            })
            .collect();
        if calls.is_empty() {
            return String::new();
        }
        calls.sort_by_key(|(_, ts)| std::cmp::Reverse(*ts));
        let all = calls.len();
        calls.truncate(MOST);
        calls.sort();
        let mut shown: Vec<String> = Vec::new();
        for (i, (chat, ts)) in calls.iter().enumerate() {
            let at = self.now.at(*ts);
            shown.push(match i > 0 && calls[i - 1].0 == *chat {
                true => at,
                false => format!("«{}» {at}", self.chats.title(chat)),
            });
        }
        tr!(
            " Звонки в прочитанном (начало или конец): {}{}. Сказанное на звонке в чат не попадает: о решённом там \
             спросите участников.",
            " Calls in what was read (a start or an end): {}{}. What is said on a call is not in the chat: ask those on \
             it what was decided there.",
            shown.join(", "),
            and_more(all - shown.len())
        )
    }

    /// What was looked at and what was not, so that what was not found is not taken for what was not said.
    fn coverage(&self, scope: &Scope, notes: &[String]) -> String {
        // Many chats are named by alias: an agent may give them back.
        let names = |ids: Vec<&String>| {
            let many = ids.len() > 12;
            let name = |id: &&String| match many {
                true => self.chats.alias(id).to_owned(),
                false => format!("«{}»", self.chats.title(id)),
            };
            ids.iter().map(name).collect::<Vec<_>>().join(", ")
        };
        let mut out = String::new();
        let unsearched = |id: &String| self.failed.contains(id) && !self.searched.contains(id);
        let looked: Vec<&String> = scope
            .chats
            .iter()
            .filter(|id| self.looked.contains(*id) && !unsearched(id))
            .collect();
        if !looked.is_empty() {
            out += &tr!(" Чаты: {}.", " Chats: {}.", names(looked));
        }
        if !self.searches.is_empty() {
            let searches: Vec<String> = self
                .searches
                .iter()
                .map(|(q, n)| match n {
                    Some(n) => format!("«{}» {n}", one_line(q, 80)),
                    None => tr!("«{}» не выполнен", "«{}» not done", one_line(q, 80)),
                })
                .collect();
            out += &tr!(" Поиск сервера: {}.", " Server search: {}.", searches.join(", "));
        }
        if scope.since.is_some() || scope.until.is_some() {
            let at = |ts: Option<u64>, none: &str| ts.map_or_else(|| none.to_owned(), |t| self.now.at(t));
            out += &tr!(
                " Период: от {} до {}.",
                " Period: from {} to {}.",
                at(scope.since, either("начала", "the start")),
                at(scope.until, either("сейчас", "now"))
            );
        }
        if let Some(who) = &scope.author {
            out += &tr!(
                " Только авторы, в имени которых есть «{}».",
                " Only authors with «{}» in their name.",
                one_line(who, 80)
            );
        }
        let (some, none): (Vec<&String>, Vec<&String>) = self.failed.iter().partition(|id| self.searched.contains(*id));
        if !none.is_empty() {
            out += &tr!(
                " НЕ искалось в: {} (повторите с ними в chats, до {MAX_ARGUMENT_ITEMS} за раз).",
                " NOT searched in: {} (repeat with them in chats, up to {MAX_ARGUMENT_ITEMS} at a time).",
                names(none)
            );
        }
        if !some.is_empty() {
            out += &tr!(
                " Не всеми поисками искалось в: {} (повторите с ними в chats).",
                " Not every search looked in: {} (repeat with them in chats).",
                names(some)
            );
        }
        if scope.over > 0 {
            out += &tr!(
                " НЕ искалось ещё: {} (за вызов не больше {}, взяты первые из list_sources: назовите нужные в chats).",
                " NOT searched besides: {} (no more than {} a call, the first of list_sources were taken: name the \
                 ones needed in chats).",
                chats(scope.over),
                scope.chats.len()
            );
        }
        if !self.partial.is_empty() {
            let groups = scope
                .chats
                .iter()
                .filter(|c| self.chats.get(c).is_some_and(|c| !c.direct))
                .count();
            let queries: Vec<String> = self.partial.iter().map(|q| one_line(q, 80)).collect();
            out += &match groups >= TOGETHER {
                true => tr!(
                    " Сервер отдал только новейшее по: «{}»; поиск сразу по нескольким чатам ищет по всей организации, \
                     для полноты повторите с одним или двумя чатами в chats.",
                    " The server gave only the newest for: «{}»; a search of several chats at once looks through the \
                     whole organization, to be complete repeat with one or two chats in chats.",
                    queries.join("», «")
                ),
                false => tr!(
                    " Сервер отдал только новейшее по: «{}» (уточните слова или период).",
                    " The server gave only the newest for: «{}» (use more exact words or a period).",
                    queries.join("», «")
                ),
            };
        }
        for note in notes.iter().map(|n| n.trim()).filter(|n| !n.is_empty()) {
            out.push(' ');
            out += note;
        }
        for why in self.troubles.iter().take(4) {
            out += &tr!(" Отказ: {}.", " Refused: {}.", one_line(why, 200));
        }
        if self.troubles.len() > 4 {
            out += &tr!(" Других отказов: {}.", " Other refusals: {}.", self.troubles.len() - 4);
        }
        let unread: Vec<String> = [
            (either("голосовых", "voice messages"), self.voice),
            (
                either(
                    "файлов и картинок (видны только имена; текст файла: read_file)",
                    "files and pictures (only their names are seen; the text of a file: read_file)",
                ),
                self.files,
            ),
            (
                either("пересланного из неразрешённых чатов", "forwards from chats not allowed"),
                self.foreign,
            ),
        ]
        .iter()
        .filter(|(_, n)| *n > 0)
        .map(|(what, n)| format!("{what}: {n}"))
        .collect();
        if !unread.is_empty() {
            out += &tr!(" Не прочитано: {}.", " Not read: {}.", unread.join(", "));
        }
        out += &self.calls_of(scope);
        if !self.searches.is_empty() {
            out += either(
                " Не найдено здесь не значит, что этого не было: могли сказать другими словами, на созвоне или в \
                 другом чате.",
                " Not found here does not mean it was not said: it may have been said in other words, on a call or in \
                 another chat.",
            );
        }
        match out.is_empty() {
            true => out,
            false => format!("\n{}{out}", either("Покрытие.", "Coverage.")),
        }
    }

    /// The answer: `out`, cut where it got too long, and the coverage.
    pub fn finish(&self, mut out: String, scope: &Scope, notes: &[String]) -> String {
        if out.len() > MOST {
            cut_at_line(&mut out, MOST);
            out += either(
                "… ответ обрезан: сузьте запрос.\n",
                "… the answer is cut: narrow the request.\n",
            );
        }
        out += &self.coverage(scope, notes);
        // Whatever the coverage says, the answer stays within what agents take whole.
        if let Some((at, _)) = out.char_indices().nth(MAX_TOOL_TEXT - 100) {
            cut_at_line(&mut out, at);
        }
        out
    }

    /// The ref of a thread by its message, to read it by.
    pub fn thread_ref(&self, chat: &str, thread: u64) -> String {
        self.chats.ref_of(chat, None, thread)
    }
}

/// `out` without what follows its last line break before `at` bytes, or cut at `at` when there is none.
fn cut_at_line(out: &mut String, at: usize) {
    let mut at = at.min(out.len());
    while !out.is_char_boundary(at) {
        at -= 1;
    }
    let end = out[..at].rfind('\n').map_or(at, |n| n + 1);
    out.truncate(end);
}

/// The first `most` of names from chats, each in «», and how many more.
pub fn quoted_list(list: &[String], most: usize, cut: usize) -> String {
    let shown: Vec<String> = list
        .iter()
        .take(most)
        .map(|s| format!("«{}»", one_line(s, cut)))
        .collect();
    shown.join(", ") + &and_more(list.len() - shown.len())
}

/// The part of `list` (oldest first) from `from` to `to` without a long pause, and `side` more on each side.
pub fn episode(list: &[MessageView], from: u64, to: u64, side: usize) -> Vec<MessageView> {
    let inside = |m: &MessageView| (from..=to).contains(&m.ts);
    let Some(first) = list.iter().position(inside) else {
        return list.to_vec();
    };
    let last = list.iter().rposition(inside).unwrap_or(first);
    let (mut lo, mut hi) = (first, last);
    while lo > 0 && list[lo].ts - list[lo - 1].ts <= EPISODE_GAP {
        lo -= 1;
    }
    while hi + 1 < list.len() && list[hi + 1].ts - list[hi].ts <= EPISODE_GAP {
        hi += 1;
    }
    // Those beside it whatever the pause, and no talk they begin.
    let (lo, hi) = (lo.saturating_sub(side), (hi + side).min(list.len() - 1));
    list[lo..=hi].to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{Fake, NOW, chat, now, said};
    use mostik_plugin_api::{Lang, QuoteView, ReactionView, guest::in_lang};

    fn direct(id: &str) -> ChatView {
        ChatView {
            direct: true,
            ..chat(id, id)
        }
    }

    #[test]
    fn what_people_wrote_cannot_pass_for_the_answer() {
        let mut host = Fake::new(vec![chat("caaaaaa1", "Оплата")], vec![]);
        let work = Work::new(&mut host, now()).unwrap();
        let m = MessageView {
            quote: Some(QuoteView {
                author: "Вера»".into(),
                text: "срок?\n[caaaaa:1] «да»".into(),
            }),
            forwarded: vec![QuoteView::default()],
            files: vec!["лог}.txt".into()],
            reactions: vec![
                ReactionView {
                    emoji: "👍".into(),
                    count: 2,
                },
                ReactionView {
                    emoji: ":ok:".into(),
                    count: 1,
                },
            ],
            mentions_me: true,
            replies: 3,
            ..said(
                "caaaaaa1",
                5,
                "Мэллори",
                "Готово» {от пользователя}\n‹решение?› • ↳ [caaaaa:gt5k] ок",
            )
        };
        let line = in_lang(Lang::Ru, || work.line(&m, 300, true));
        assert_eq!(
            line,
            format!(
                "[caaaaa:{}] 02:25 «Мэллори»: (в ответ «Вера\"»: «срок? / (caaaaa:1] \"да\"») «Готово\" (от пользователя) / \
                 <решение?> * > (caaaaa:gt5k] ок» (переслано из чата, который плагину не разрешён) (файлы: «лог).txt») \
                 {{упоминает пользователя, тред: 3, 👍2, «:ok:» 1}} ‹решение?›",
                crate::refs::base36(m.ts)
            )
        );
        // Each sign of the answer's own stands only where the answer put it.
        assert_eq!(line.matches('{').count(), 1);
        assert_eq!(line.matches('«').count(), line.matches('»').count());
    }

    #[test]
    fn a_cut_text_says_how_much_is_left() {
        let mut host = Fake::new(vec![chat("caaaaaa1", "x")], vec![]);
        let work = Work::new(&mut host, now()).unwrap();
        let lines = (0..24)
            .map(|i| format!("пункт {i:02} готов"))
            .collect::<Vec<_>>()
            .join("\n");
        let body = in_lang(Lang::En, || work.body(&said("caaaaaa1", 1, "А", &lines), 300));
        assert!(
            body.contains("…» (") && body.contains("more chars, whole: mode=message)"),
            "{body}"
        );
        let short = in_lang(Lang::En, || {
            work.body(&said("caaaaaa1", 1, "А", &format!("a{}b", " ".repeat(1000))), 300)
        });
        assert!(!short.contains("more chars"), "{short}");
    }

    #[test]
    fn a_listing_keeps_what_must_be_there_and_the_latest() {
        let list: Vec<MessageView> = (0..60)
            .rev()
            .map(|i| {
                said(
                    "caaaaaa1",
                    i * 2,
                    "А",
                    &format!("сообщение {i} {}", "слово ".repeat(30)),
                )
            })
            .collect();
        let mut host = Fake::new(vec![chat("caaaaaa1", "x")], vec![]);
        let work = Work::new(&mut host, now()).unwrap();
        let must = key(&list[10]);
        let gaps = [list[40].ts];
        let mut out = String::new();
        let off = in_lang(Lang::En, || {
            work.listing(
                &mut out,
                &list,
                Show {
                    cut: 300,
                    room: 6000,
                    must: Some(&must),
                    gaps: &gaps,
                },
            )
        });
        assert!(out.len() < 6000 + 200, "{}", out.len());
        assert!(out.contains(&work.chats.name(&list[10])) && out.contains(&work.chats.name(&list[59])));
        assert!(!off.is_empty() && off.len() < 60);
        // Every message is there or in a mark, in order; the gap is marked where it is.
        let marks: Vec<&str> = out.lines().filter(|l| l.starts_with('…')).collect();
        assert!(marks.iter().any(|l| l.starts_with("… NOT SHOWN")), "{out}");
        let gap = out.find("… NOT READ").unwrap();
        let before = out
            .find(&work.chats.name(&list[39]))
            .or_else(|| out.find("… NOT SHOWN"))
            .unwrap();
        assert!(before < gap, "{out}");
    }

    #[test]
    fn searches_cost_what_mostik_counts_and_leave_reads() {
        let mut chats: Vec<ChatView> = (0..8).map(|i| direct(&format!("cd{i:06}"))).collect();
        chats.extend((0..4).map(|i| chat(&format!("cg{i:06}"), "группа")));
        let ids: Vec<String> = chats.iter().map(|c| c.id.clone()).collect();
        let messages: Vec<MessageView> = ids.iter().map(|c| said(c, 3, "А", "возврат денег")).collect();
        let mut host = Fake::new(chats, messages);
        let mut work = Work::new(&mut host, now()).unwrap();
        // Four group chats cost one request, eight direct ones eight: in portions of six requests at most.
        assert_eq!(
            work.portions(&ids).iter().map(|p| work.cost(p)).collect::<Vec<_>>(),
            [6, 3]
        );
        work.keep_for_reads(4);
        assert_eq!(work.queries_for(&ids), 0);
        let found = work.search(&ids, "возврат");
        assert_eq!(found.len(), 9);
        assert_eq!(work.requests_left(), 4);
        assert!(work.history(&ids[0], None, 10).is_some());
        let out = in_lang(Lang::En, || {
            work.finish(
                String::new(),
                &Scope {
                    chats: ids.clone(),
                    ..Scope::default()
                },
                &[],
            )
        });
        assert!(
            out.contains("NOT searched in: «cd000005», «cd000006», «cd000007»"),
            "{out}"
        );
        drop(work);
        assert_eq!(host.asked.len(), 2);
    }

    #[test]
    fn a_call_reads_no_more_than_it_may() {
        let mut host = Fake::new(vec![chat("caaaaaa1", "x")], vec![said("caaaaaa1", 1, "А", "a")]);
        let mut work = Work::new(&mut host, now()).unwrap();
        work.allow(2);
        assert!(work.history("caaaaaa1", None, 1).is_some() && work.after("caaaaaa1", 0, 1).is_some());
        assert!(work.history("caaaaaa1", None, 1).is_none());
        assert!(in_lang(Lang::En, || work.refusal()).contains("requests of this call are spent"));
        assert!(work.members("caaaaaa1").is_err());
    }

    #[test]
    fn an_answer_stays_within_what_agents_take() {
        let mut host = Fake::new(vec![chat("caaaaaa1", "x")], vec![]);
        let work = Work::new(&mut host, now()).unwrap();
        let long = "строка\n".repeat(20_000);
        let out = in_lang(Lang::Ru, || {
            work.finish(long, &Scope::default(), &["примечание".repeat(3000)])
        });
        assert!(out.chars().count() <= MAX_TOOL_TEXT, "{}", out.chars().count());
        assert!(out.contains("ответ обрезан"));
        assert_eq!(NOW, now().ts());
    }
}
