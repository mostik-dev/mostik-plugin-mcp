//! «MCP для агентов»: tools for an AI agent to read, wait for and write messages in the Telemost chats the user
//! allowed. The plugin reads only through Mostik, keeps nothing between calls and sends nothing itself:
//! a message is returned as an answer, and Mostik and the user decide what happens to it.

mod artifact;
mod cues;
#[cfg(test)]
mod fake;
mod lang;
mod manifest;
mod refs;
mod text;
mod time;
mod tools;
mod work;

use mostik_plugin_api::guest::{self, Answer, FilePart, Found, Page, Plugin, export_plugin};
use mostik_plugin_api::{ChatView, Clock, Heard, Manifest, MemberView, ToolArgs};

use manifest::manifest;
use time::Now;
use work::Host;

struct Mostik;

impl Host for Mostik {
    fn chats(&mut self) -> Result<Vec<ChatView>, String> {
        guest::chats()
    }

    fn history(&mut self, chat: &str, before: Option<u64>, limit: u16) -> Result<Page, String> {
        guest::history_page(chat, before, limit)
    }

    fn after(&mut self, chat: &str, after: u64, limit: u16) -> Result<Page, String> {
        guest::after_page(chat, after, limit)
    }

    fn thread(&mut self, chat: &str, thread: u64, before: Option<u64>, limit: u16) -> Result<Page, String> {
        guest::thread_page(chat, thread, before, limit)
    }

    fn search(&mut self, chats: &[String], query: &str, limit: u16) -> Result<Found, String> {
        guest::search(chats, query, limit)
    }

    fn members(&mut self, chat: &str) -> Result<(Vec<MemberView>, bool), String> {
        guest::members(chat)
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
        guest::file_text(chat, thread, ts, file, offset, limit)
    }
}

struct Mcp;

impl Plugin for Mcp {
    fn manifest() -> Manifest {
        manifest()
    }

    fn act(name: &str, args: &ToolArgs, now: Clock) -> Result<Answer, String> {
        tools::act(&mut Mostik, name, args, Now(now))
    }

    fn heard(name: &str, args: &ToolArgs, heard: &Heard, now: Clock) -> Result<String, String> {
        tools::heard(&mut Mostik, name, args, heard, Now(now))
    }
}

export_plugin!(Mcp);
