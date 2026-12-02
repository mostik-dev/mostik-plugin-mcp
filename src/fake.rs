//! Mostik for tests: chats and messages in memory, read as Mostik reads them, with every request noted.

use mostik_plugin_api::guest::{FilePart, Found, Page};
use mostik_plugin_api::{ChatView, Clock, MemberView, MessageView};

use crate::text::fold;
use crate::time::{MINUTE, Now};
use crate::work::Host;

/// 2026-12-01 02:30 in Moscow.
pub const NOW: u64 = 1_796_081_400_000_000;

pub fn now() -> Now {
    Now(Clock {
        ts: NOW,
        utc_offset_min: 180,
    })
}

/// A chat the plugin may read.
pub fn chat(id: &str, title: &str) -> ChatView {
    ChatView {
        id: id.into(),
        title: title.into(),
        read: true,
        ..ChatView::default()
    }
}

/// A message of `chat` written `minutes` before now.
pub fn said(chat: &str, minutes: u64, author: &str, text: &str) -> MessageView {
    MessageView {
        chat: chat.into(),
        ts: NOW - minutes * MINUTE,
        author: author.into(),
        text: text.into(),
        ..MessageView::default()
    }
}

#[derive(Default)]
pub struct Fake {
    pub chats: Vec<ChatView>,
    pub messages: Vec<MessageView>,
    pub people: Vec<MemberView>,
    /// The texts of files by their names: a file not here is not a text.
    pub files: Vec<(String, String)>,
    /// Every request, as `history <chat>`, `search <query>` and so on.
    pub asked: Vec<String>,
    /// Refuse every request after this many, with these words.
    pub refuse_after: Option<(usize, &'static str)>,
    /// Chats a search fails in, and whether the server gives only the newest.
    pub failed: Vec<String>,
    pub partial: bool,
}

impl Fake {
    pub fn new(chats: Vec<ChatView>, messages: Vec<MessageView>) -> Self {
        Fake {
            chats,
            messages,
            ..Fake::default()
        }
    }

    fn ask(&mut self, what: String) -> Result<(), String> {
        self.asked.push(what);
        match self.refuse_after {
            Some((n, why)) if self.asked.len() > n => Err(why.into()),
            _ => Ok(()),
        }
    }

    fn of(&self, chat: &str, thread: Option<u64>) -> Vec<MessageView> {
        let of = |m: &&MessageView| m.chat == chat && m.thread == thread;
        let mut list: Vec<MessageView> = self.messages.iter().filter(of).cloned().collect();
        list.sort_by_key(|m| std::cmp::Reverse(m.ts));
        list
    }

    fn readable(&self, chat: &str) -> Result<(), String> {
        match self.chats.iter().any(|c| c.id == chat && c.read) {
            true => Ok(()),
            false => Err("no access".into()),
        }
    }
}

/// The newest `limit` of `list` (newest first), and where to go on from when there are more.
fn page(list: Vec<MessageView>, limit: u16) -> Page {
    let more = list.len() > usize::from(limit);
    let messages: Vec<MessageView> = list.into_iter().take(usize::from(limit)).collect();
    Page {
        more: messages.last().filter(|_| more).map(|m| m.ts),
        messages,
    }
}

impl Host for Fake {
    fn chats(&mut self) -> Result<Vec<ChatView>, String> {
        Ok(self.chats.clone())
    }

    fn history(&mut self, chat: &str, before: Option<u64>, limit: u16) -> Result<Page, String> {
        self.ask(format!("history {chat}"))?;
        self.readable(chat)?;
        let mut list = self.of(chat, None);
        list.retain(|m| before.is_none_or(|b| m.ts < b));
        Ok(page(list, limit))
    }

    fn after(&mut self, chat: &str, after: u64, limit: u16) -> Result<Page, String> {
        self.ask(format!("after {chat}"))?;
        self.readable(chat)?;
        let mut list = self.of(chat, None);
        list.retain(|m| m.ts > after);
        list.reverse();
        let more = list.len() > usize::from(limit);
        list.truncate(usize::from(limit));
        let next = list.last().filter(|_| more).map(|m| m.ts);
        list.reverse();
        Ok(Page {
            messages: list,
            more: next,
        })
    }

    fn thread(&mut self, chat: &str, thread: u64, before: Option<u64>, limit: u16) -> Result<Page, String> {
        self.ask(format!("thread {chat}"))?;
        self.readable(chat)?;
        let mut list = self.of(chat, Some(thread));
        list.retain(|m| before.is_none_or(|b| m.ts < b));
        Ok(page(list, limit))
    }

    fn search(&mut self, chats: &[String], query: &str, limit: u16) -> Result<Found, String> {
        self.ask(format!("search {query}"))?;
        let words: Vec<String> = fold(query).split_whitespace().map(str::to_owned).collect();
        let mut messages = Vec::new();
        for chat in chats.iter().filter(|c| !self.failed.contains(c)) {
            let mut of: Vec<MessageView> = self
                .messages
                .iter()
                .filter(|m| &m.chat == chat && words.iter().all(|w| fold(&m.text).contains(w.as_str())))
                .cloned()
                .collect();
            of.sort_by_key(|m| std::cmp::Reverse(m.ts));
            of.truncate(usize::from(limit));
            messages.extend(of);
        }
        Ok(Found {
            messages,
            failed: chats.iter().filter(|c| self.failed.contains(c)).cloned().collect(),
            partial: self.partial,
        })
    }

    fn members(&mut self, chat: &str) -> Result<(Vec<MemberView>, bool), String> {
        self.ask(format!("members {chat}"))?;
        self.readable(chat)?;
        Ok((self.people.clone(), false))
    }

    fn file(
        &mut self,
        chat: &str,
        thread: Option<u64>,
        ts: u64,
        file: u16,
        offset: u32,
        limit: u32,
    ) -> Result<FilePart, String> {
        self.ask(format!("file {chat}"))?;
        let m = self
            .messages
            .iter()
            .find(|m| m.chat == chat && m.thread == thread && m.ts == ts)
            .ok_or("no message")?;
        let name = m.files.get(usize::from(file)).ok_or("no file")?.clone();
        let text = &self.files.iter().find(|(n, _)| *n == name).ok_or("not a text file")?.1;
        let length = text.chars().count() as u32;
        let part: String = text.chars().skip(offset as usize).take(limit as usize).collect();
        let end = offset + part.chars().count() as u32;
        Ok(FilePart {
            name,
            size: text.len() as u64,
            length,
            text: part,
            more: (end < length).then_some(end),
        })
    }
}
